//! The files of an export that writes one per part: their names, and a folder or zip of them.

use super::{Choices, ExportError};
use occara::step::Product;

/// Most bytes of a file name without its extension, which leaves room for a number and stays
/// under what file systems take.
const STEM_BYTES: usize = 180;

/// Names Windows keeps for devices, also with an extension.
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// `name` as a file name without its extension that Windows, macOS and Linux take.
#[must_use]
pub fn stem(name: &str) -> String {
    let taken = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    let name: String = name
        .chars()
        .map(|c| if taken(c) { '_' } else { c })
        .collect();
    let name = name.trim().trim_start_matches('.');
    let name = &name[..name.floor_char_boundary(STEM_BYTES)];
    let name = name.trim_end_matches([' ', '.']);
    if name.is_empty() {
        return "Part".into();
    }
    let device = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_lowercase();
    let numbered = ["com", "lpt"].iter().any(|port| {
        device
            .strip_prefix(port)
            .is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
    });
    if numbered || DEVICES.contains(&device.as_str()) {
        return format!("_{name}");
    }
    name.to_owned()
}

/// [`stem`] of `name` ending in `stamp`, which stays whole however long the name is.
#[must_use]
pub fn stamped(name: &str, stamp: Option<&str>) -> String {
    let stem = stem(name);
    match stamp {
        Some(stamp) => format!("{stem} {stamp}"),
        None => stem,
    }
}

/// `stem` as it compares where file names ignore case and how accents are encoded, as on macOS.
fn folded(stem: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    stem.nfd()
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .nfd()
        .collect()
}

/// A file name without its extension for each of `names`, ending in `stamp`, a second one that some file system takes
/// for the same, like one in another case, numbered like `Lid (2)`.
#[must_use]
pub fn stems<'a>(names: impl IntoIterator<Item = &'a str>, stamp: Option<&str>) -> Vec<String> {
    let stems: Vec<String> = names.into_iter().map(|name| stamped(name, stamp)).collect();
    let mut taken: std::collections::HashSet<String> =
        stems.iter().map(|stem| folded(stem)).collect();
    let mut used = std::collections::HashSet::new();
    stems
        .into_iter()
        .map(|stem| {
            if used.insert(folded(&stem)) {
                return stem;
            }
            let mut n = 2;
            loop {
                let numbered = format!("{stem} ({n})");
                if taken.insert(folded(&numbered)) {
                    return numbered;
                }
                n += 1;
            }
        })
        .collect()
}

/// `parts` with the file name of each, ending in `stamp`, as `choices` say.
fn named(parts: Vec<Product>, stamp: Option<&str>, choices: Choices) -> Vec<(String, Product)> {
    let stems = stems(parts.iter().map(|part| part.name.as_str()), stamp);
    stems
        .into_iter()
        .map(|stem| format!("{stem}.{}", choices.format.extension()))
        .zip(parts)
        .collect()
}

/// The contents of `files`, all made before the first is written.
fn contents(
    files: &[(String, Product)],
    choices: Choices,
) -> Result<Vec<(&str, Vec<u8>)>, ExportError> {
    files
        .iter()
        .map(|(name, product)| {
            let bytes = super::bytes(product, choices).map_err(|e| ExportError::Part {
                part: product.name.clone(),
                source: Box::new(e),
            })?;
            Ok((name.as_str(), bytes))
        })
        .collect()
}

/// A zip file holding one file per part, their names ending in `stamp`.
///
/// # Errors
/// Returns [`ExportError`] when a part can not be written in the format of `choices`.
pub fn archive(
    parts: Vec<Product>,
    stamp: Option<&str>,
    choices: Choices,
) -> Result<Vec<u8>, ExportError> {
    use std::io::Write;
    let files = named(parts, stamp, choices);
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in contents(&files, choices)? {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(&bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}

/// Files of an export a folder already has, which it only replaces once the user says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replace {
    pub folder: std::path::PathBuf,
    /// Names of the files, at least one.
    pub existing: Vec<String>,
}

/// What an export of one file per part into a folder did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Written {
    /// The names of the files.
    Files(Vec<String>),
    /// Nothing yet, since the folder has files of these names.
    Exists(Replace),
}

/// Whether `folder` has something named `name`, also a link to a file that is gone.
#[cfg(not(target_arch = "wasm32"))]
fn has(folder: &std::path::Path, name: &str) -> bool {
    folder.join(name).symlink_metadata().is_ok()
}

/// `name`, numbered when `folder` has something of that name.
#[cfg(not(target_arch = "wasm32"))]
fn free_name(folder: &std::path::Path, name: &str) -> String {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut free = name.to_owned();
    let mut n = 2;
    while has(folder, &free) {
        free = format!("{stem} ({n}).{extension}");
        n += 1;
    }
    free
}

/// Writes a file per part, their names ending in `stamp`, into `folder`, replacing only the files named in `agreed`. A file that
/// came to the folder meanwhile stays, and the part gets a numbered name.
///
/// Every file is written beside its place first, so an export that fails on the way, like on a
/// full disk, leaves the folder as it was.
///
/// # Errors
/// Returns [`ExportError`] when a part can not be written in the format of `choices` or the
/// folder does not take the files.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_each(
    parts: Vec<Product>,
    stamp: Option<&str>,
    choices: Choices,
    folder: &std::path::Path,
    agreed: &[String],
) -> Result<Written, ExportError> {
    let files = named(parts, stamp, choices);
    let existing: Vec<String> = files
        .iter()
        .map(|(name, _)| name)
        .filter(|name| has(folder, name))
        .cloned()
        .collect();
    if existing.iter().any(|name| !agreed.contains(name)) {
        return Ok(Written::Exists(Replace {
            folder: folder.to_owned(),
            existing,
        }));
    }
    let staged = |at: usize| folder.join(format!(".cadara-export-{}-{at}", std::process::id()));
    let discard = |from: usize| {
        for at in from..files.len() {
            // A file that was never staged has nothing to remove.
            let _ = std::fs::remove_file(staged(at));
        }
    };
    let contents = contents(&files, choices)?;
    for (at, (_, bytes)) in contents.iter().enumerate() {
        if let Err(e) = std::fs::write(staged(at), bytes) {
            discard(0);
            return Err(e.into());
        }
    }
    let mut written = Vec::with_capacity(files.len());
    for (at, (name, _)) in files.iter().enumerate() {
        let name = if agreed.contains(name) {
            name.clone()
        } else {
            free_name(folder, name)
        };
        if let Err(source) = std::fs::rename(staged(at), folder.join(&name)) {
            discard(at);
            return Err(if at == 0 {
                source.into()
            } else {
                ExportError::Partly {
                    written: at,
                    files: files.len(),
                    file: name,
                    source,
                }
            });
        }
        written.push(name);
    }
    Ok(Written::Files(written))
}
