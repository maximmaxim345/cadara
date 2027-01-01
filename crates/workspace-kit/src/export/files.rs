//! The files of an export that writes one per part: their names, and a folder or zip of them.

#[cfg(not(target_arch = "wasm32"))]
use super::job::{sync, write_until_stopped, Staged};
use super::{Choices, ExportError, Progress};
use occara::step::Product;

/// Most bytes of a file name without its extension, which leaves room for a number and stays
/// under what file systems take.
const STEM_BYTES: usize = 180;

/// Names Windows keeps for devices, also with an extension.
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// `name` as a file name without its extension that Windows, macOS and Linux take.
#[must_use]
pub fn stem(name: &str) -> String {
    let name = super::without_refused(name);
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
fn contents<'a>(
    files: &'a [(String, Product)],
    choices: Choices,
    progress: &Progress,
) -> Result<Vec<(&'a str, Vec<u8>)>, ExportError> {
    files
        .iter()
        .map(|(name, product)| {
            let bytes = super::bytes(product, choices, progress).map_err(|e| match e {
                ExportError::Stopped => e,
                e => ExportError::Part {
                    part: product.name.clone(),
                    source: Box::new(e),
                },
            })?;
            Ok((name.as_str(), bytes))
        })
        .collect()
}

/// A zip file holding one file per part, their names ending in `stamp`.
///
/// # Errors
/// Returns [`ExportError`] when a part can not be written in the format of `choices` or
/// `progress` was stopped.
pub fn archive(
    parts: Vec<Product>,
    stamp: Option<&str>,
    choices: Choices,
    progress: &Progress,
) -> Result<Vec<u8>, ExportError> {
    use std::io::Write;
    let files = named(parts, stamp, choices);
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in contents(&files, choices, progress)? {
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

/// Where a file of an export goes, past the link at its path.
#[cfg(not(target_arch = "wasm32"))]
struct Place {
    path: std::path::PathBuf,
    /// What is there now.
    old: Option<std::fs::Metadata>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Place {
    /// The place at `path`, which fails when the file there takes no bytes.
    fn of(path: &std::path::Path) -> std::io::Result<Self> {
        let old = match path.metadata() {
            Ok(old) => Some(old),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let place = Self {
            path: followed(path),
            old,
        };
        if place
            .old
            .as_ref()
            .is_some_and(|old| old.is_file() || old.is_dir())
        {
            // Fails where the old file may not be written, which a rename over it would not.
            std::fs::OpenOptions::new().write(true).open(&place.path)?;
        }
        Ok(place)
    }

    /// Whether a pipe or a device is there, which takes the bytes itself.
    fn is_special(&self) -> bool {
        self.old.as_ref().is_some_and(|old| !old.is_file())
    }

    /// Writes `bytes` beside the place, `None` where the folder takes no file but the chosen one,
    /// as in a sandbox, or only what is there can take them.
    fn stage(
        &self,
        staged: &mut Staged<'_>,
        bytes: &[u8],
    ) -> Result<Option<std::path::PathBuf>, ExportError> {
        use std::io::ErrorKind::{PermissionDenied, ReadOnlyFilesystem};
        if self.is_special() {
            return Ok(None);
        }
        let folder = self.path.parent().unwrap_or(&self.path);
        let mut file = match staged.create(folder) {
            Ok(file) => file,
            Err(e) if matches!(e.kind(), PermissionDenied | ReadOnlyFilesystem) => {
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        if let Some(old) = &self.old {
            // Some file systems have no permissions to keep.
            let _ = file.set_permissions(old.permissions());
        }
        staged.write(&mut file, bytes).map(Some)
    }

    /// Has the `staged` file take the place, or the file there the `bytes`, also where nothing may
    /// be moved onto it.
    fn take(&self, staged: Option<std::path::PathBuf>, bytes: &[u8]) -> std::io::Result<()> {
        let Some(staged) = staged else {
            return self.write_into(bytes);
        };
        match std::fs::rename(staged, &self.path) {
            Err(e) if refuses_a_move(&e) => self.write_into(bytes),
            moved => moved,
        }
    }

    /// Writes `bytes` into the file at the place. One made for them goes again when that fails.
    fn write_into(&self, bytes: &[u8]) -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(self.old.is_none())
            .truncate(true)
            .open(&self.path)?;
        let written = file.write_all(bytes).and_then(|()| {
            if self.is_special() {
                Ok(())
            } else {
                sync(&file)
            }
        });
        drop(file);
        if written.is_err() && self.old.is_none() {
            let _ = std::fs::remove_file(&self.path);
        }
        written
    }
}

/// Whether a rename failed with `error` since its place takes no other file: one a sandbox lends
/// alone, or one of somebody else in a shared folder. On Windows the same errors say that another
/// program has the file open. It may allow writing into it even so, but would then see it change
/// halfway, so the older file stays and the export fails.
#[cfg(not(target_arch = "wasm32"))]
fn refuses_a_move(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::{CrossesDevices, PermissionDenied, ResourceBusy, Unsupported};
    !cfg!(windows)
        && matches!(
            error.kind(),
            CrossesDevices | PermissionDenied | ResourceBusy | Unsupported
        )
}

/// The path the link at `path` leads to, also when nothing is there.
#[cfg(not(target_arch = "wasm32"))]
fn followed(path: &std::path::Path) -> std::path::PathBuf {
    if let Ok(path) = path.canonicalize() {
        return path;
    }
    let mut path = path.to_owned();
    while let Ok(target) = path.read_link() {
        path = path.with_file_name("").join(target);
    }
    path
}

/// Puts a file of `bytes` at `path`, all of it or, when this fails or is stopped, nothing. A link
/// keeps pointing to its file, which is replaced and keeps its permissions.
///
/// Only where the folder takes no other file is the place written into, which nothing stops halfway.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn replace(
    path: &std::path::Path,
    bytes: &[u8],
    progress: &Progress,
) -> Result<(), ExportError> {
    let place = Place::of(path)?;
    if place.is_special() {
        let mut file = std::fs::OpenOptions::new().write(true).open(&place.path)?;
        return write_until_stopped(&mut file, bytes, progress);
    }
    let mut staged = Staged::new(progress);
    let ready = place.stage(&mut staged, bytes)?;
    progress.place_files()?;
    Ok(place.take(ready, bytes)?)
}

/// Puts a finished file of `bytes` at `path`, all of it or nothing, so an older file there stays
/// whole until the new one is on the disk.
///
/// # Errors
/// Returns the [`std::io::Error`] of the failed file operation.
#[cfg(not(target_arch = "wasm32"))]
pub fn put(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    replace(path, bytes, &Progress::default()).map_err(|error| match error {
        ExportError::Write(error) => error,
        other => std::io::Error::other(other),
    })
}

/// Writes a file per part, their names ending in `stamp`, into `folder`, replacing only the files named in `agreed`. A file that
/// came to the folder meanwhile stays, and the part gets a numbered name.
///
/// Every file is written beside its place first, like a single one, so an export that fails on
/// the way, like on a full disk, leaves the folder as it was.
///
/// # Errors
/// Returns [`ExportError`] when a part can not be written in the format of `choices`, the folder
/// does not take the files or `progress` was stopped before the first took its place.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_each(
    parts: Vec<Product>,
    stamp: Option<&str>,
    choices: Choices,
    folder: &std::path::Path,
    agreed: &[String],
    progress: &Progress,
) -> Result<Written, ExportError> {
    let files = named(parts, stamp, choices);
    let existing: Vec<String> = files
        .iter()
        .map(|(name, _)| name)
        .filter(|name| has(folder, name))
        .cloned()
        .collect();
    if existing.iter().any(|name| !agreed.contains(name)) {
        progress.asks();
        return Ok(Written::Exists(Replace {
            folder: folder.to_owned(),
            existing,
        }));
    }
    progress.asked();
    let contents = contents(&files, choices, progress)?;
    let places = files
        .iter()
        .map(|(name, _)| {
            let path = folder.join(name);
            if !agreed.contains(name) {
                return Ok(Place { path, old: None });
            }
            Place::of(&path).map_err(|e| ExportError::Part {
                part: name.clone(),
                source: Box::new(e.into()),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut staged = Staged::new(progress);
    let ready = places
        .iter()
        .zip(&contents)
        .map(|(place, (_, bytes))| place.stage(&mut staged, bytes))
        .collect::<Result<Vec<_>, _>>()?;
    progress.place_files()?;
    let mut written = Vec::with_capacity(files.len());
    let made = places.into_iter().zip(ready).zip(&contents);
    for (at, ((mut place, ready), (name, bytes))) in made.enumerate() {
        let mut name = (*name).to_owned();
        if !agreed.contains(&name) {
            name = free_name(folder, &name);
            place.path = folder.join(&name);
        }
        if let Err(source) = place.take(ready, bytes) {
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
