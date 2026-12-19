use crate::compare::{compare, Difference};
use crate::shot::{ReadError, Shot, WriteError};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// How one shot of the tip set compares with the same shot of a base set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Compared {
        differing: usize,
        largest: u8,
    },
    /// One of the two sets has no shot of this name.
    Missing,
    /// The shots cannot be compared, or one could not be read.
    Refused(String),
}

impl Outcome {
    /// Whether the two shots are the same pixels.
    const fn matches(&self) -> bool {
        matches!(
            self,
            Self::Compared {
                differing: 0,
                largest: 0
            }
        )
    }

    /// Whether no pixel differs by more than the tolerance, though some differ.
    const fn within(&self) -> bool {
        matches!(self, Self::Compared { differing: 0, largest } if *largest > 0)
    }
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Compared { differing, largest } => write!(f, "{differing} px, max {largest}"),
            Self::Missing => f.write_str("missing"),
            Self::Refused(_) => f.write_str("refused"),
        }
    }
}

/// What a shot of the tip set amounts to against all base sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// It is the same picture as at least one base run.
    Matches,
    /// It differs from every base run, but from one only within the tolerance.
    MatchesWithin,
    /// It differs from every base run.
    Differs,
    /// A set lacks it, or a comparison was refused.
    Unchecked,
}

/// One shot name across the tip set and the base sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    /// Size and scale of the tip's shot, or of the first base's when the tip has none.
    pub size: String,
    pub renderer: String,
    /// Against each base set, in order.
    pub against: Vec<Outcome>,
    /// The first base set against the second, the run to run noise of the base.
    pub bases: Option<Outcome>,
    pub verdict: Verdict,
    /// Why a comparison was refused.
    pub notes: Vec<String>,
}

/// The comparison of a tip set with one or two base sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetReport {
    pub tip: PathBuf,
    pub bases: Vec<PathBuf>,
    pub tolerance: u8,
    pub rows: Vec<Row>,
}

#[derive(Debug, thiserror::Error)]
pub enum SetError {
    #[error("Compare a tip set with one or two base sets, not {0}.")]
    BaseCount(usize),
    #[error("Could not list the shots in {0}: {1}.")]
    List(PathBuf, std::io::Error),
    #[error("Could not create {0}: {1}.")]
    Out(PathBuf, std::io::Error),
    #[error("Could not write the difference image {0}: {1}")]
    Write(PathBuf, WriteError),
}

/// The shots in `dir` by name without extension, a PNG preferred over a raw shot.
fn list(dir: &Path) -> Result<BTreeMap<String, PathBuf>, SetError> {
    let mut shots = BTreeMap::new();
    let mut paths = std::fs::read_dir(dir)
        .map_err(|e| SetError::List(dir.into(), e))?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| SetError::List(dir.into(), e))?;
    // A raw shot sorts after the PNG of its name.
    paths.sort();
    for path in paths {
        let (Some(stem), Some(ext)) = (path.file_stem(), path.extension()) else {
            continue;
        };
        let stem = stem.to_string_lossy().into_owned();
        match ext.to_string_lossy().to_ascii_lowercase().as_str() {
            "png" if !is_difference_image(&path) => {
                shots.insert(stem, path);
            }
            "raw" => {
                shots.entry(stem).or_insert(path);
            }
            _ => {}
        }
    }
    Ok(shots)
}

const LETTERS: [&str; 2] = ["a", "b"];

/// Whether `path` names a difference image [`compare_sets`] writes.
fn is_difference_image(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy();
        LETTERS
            .iter()
            .any(|letter| name.ends_with(&format!(".vs-{letter}.png")))
    })
}

/// Removes the difference images an earlier comparison wrote into `out`, and nothing else.
fn clear_difference_images(out: &Path) -> Result<(), SetError> {
    let Ok(entries) = std::fs::read_dir(out) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry.map_err(|e| SetError::Out(out.into(), e))?.path();
        if path.is_file() && is_difference_image(&path) {
            std::fs::remove_file(&path).map_err(|e| SetError::Out(path.clone(), e))?;
        }
    }
    Ok(())
}

/// Compares every shot of `tip` with the shot of the same name in each of
/// `bases`, writing the difference images of shots that differ into `out`
/// after removing those of an earlier comparison there.
///
/// # Errors
/// Fails when there are not one or two bases, a folder cannot be listed or
/// an image cannot be written. Shots that cannot be read or compared are
/// rows with a refused outcome.
pub fn compare_sets(
    tip: &Path,
    bases: &[PathBuf],
    out: &Path,
    tolerance: u8,
) -> Result<SetReport, SetError> {
    if !(1..=2).contains(&bases.len()) {
        return Err(SetError::BaseCount(bases.len()));
    }
    clear_difference_images(out)?;
    let tip_shots = list(tip)?;
    let base_shots = bases
        .iter()
        .map(|b| list(b))
        .collect::<Result<Vec<_>, _>>()?;
    let mut names: Vec<&String> = tip_shots.keys().collect();
    for set in &base_shots {
        names.extend(set.keys());
    }
    names.sort();
    names.dedup();
    let read = |path: Option<&PathBuf>| path.map(|p| Shot::read(p));
    let mut rows = Vec::new();
    for name in names {
        let mut notes = Vec::new();
        let tip_shot = read(tip_shots.get(name));
        let base_list: Vec<Option<Result<Shot, ReadError>>> =
            base_shots.iter().map(|set| read(set.get(name))).collect();
        let shown = tip_shot
            .as_ref()
            .and_then(|s| s.as_ref().ok())
            .or_else(|| base_list.iter().flatten().find_map(|s| s.as_ref().ok()));
        let size = shown.map_or_else(|| "?".into(), Shot::describe_size);
        let renderer = shown
            .and_then(|s| s.info.renderer.clone())
            .unwrap_or_else(|| "?".into());
        let mut against = Vec::new();
        for (letter, base) in LETTERS.iter().zip(&base_list) {
            let outcome = outcome(tip_shot.as_ref(), base.as_ref(), tolerance, &mut notes);
            if let Some([left, top, right, bottom]) = outcome.1.as_ref().and_then(|d| d.region) {
                notes.push(format!(
                    "differs from base {letter} in x {left}-{right}, y {top}-{bottom}"
                ));
            }
            if let Some(diff) = outcome.1 {
                let file = out.join(format!("{name}.vs-{letter}.png"));
                std::fs::create_dir_all(out).map_err(|e| SetError::Out(out.into(), e))?;
                diff.image
                    .write_png(&file)
                    .map_err(|e| SetError::Write(file, e))?;
            }
            against.push(outcome.0);
        }
        let bases_outcome = (base_list.len() == 2).then(|| {
            outcome(
                base_list[0].as_ref(),
                base_list[1].as_ref(),
                tolerance,
                &mut notes,
            )
            .0
        });
        let verdict = if against.iter().any(Outcome::matches) {
            Verdict::Matches
        } else if against.iter().any(Outcome::within) {
            Verdict::MatchesWithin
        } else if against
            .iter()
            .all(|o| matches!(o, Outcome::Compared { .. }))
        {
            Verdict::Differs
        } else {
            Verdict::Unchecked
        };
        notes.dedup();
        rows.push(Row {
            name: name.clone(),
            size,
            renderer,
            against,
            bases: bases_outcome,
            verdict,
            notes,
        });
    }
    Ok(SetReport {
        tip: tip.into(),
        bases: bases.to_vec(),
        tolerance,
        rows,
    })
}

/// The outcome of `a` against `b`, with the difference when pixels differ.
fn outcome(
    a: Option<&Result<Shot, ReadError>>,
    b: Option<&Result<Shot, ReadError>>,
    tolerance: u8,
    notes: &mut Vec<String>,
) -> (Outcome, Option<Difference>) {
    let (Some(a), Some(b)) = (a, b) else {
        return (Outcome::Missing, None);
    };
    let (a, b) = match (a, b) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            notes.push(e.to_string());
            return (Outcome::Refused(e.to_string()), None);
        }
    };
    if a.info.refining == Some(true) || b.info.refining == Some(true) {
        notes.push("A ray traced shot was taken while the view still refined.".into());
    }
    match compare(a, b, tolerance) {
        Ok(diff) => {
            let outcome = Outcome::Compared {
                differing: diff.differing,
                largest: diff.largest,
            };
            (outcome, (diff.largest > 0).then_some(diff))
        }
        Err(e) => {
            notes.push(e.to_string());
            (Outcome::Refused(e.to_string()), None)
        }
    }
}

impl SetReport {
    /// 0 when every shot matches a base run, also within the tolerance, 1 when one differs
    /// from all, 2 when one is unchecked.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        let any = |verdict| self.rows.iter().any(|r| r.verdict == verdict);
        if any(Verdict::Unchecked) {
            2
        } else {
            u8::from(any(Verdict::Differs))
        }
    }
}

impl std::fmt::Display for SetReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = String::new();
        let _ = writeln!(out, "tip: {}", self.tip.display());
        for (letter, base) in LETTERS.iter().zip(&self.bases) {
            let _ = writeln!(out, "base {letter}: {}", base.display());
        }
        let _ = writeln!(
            out,
            "tolerance: {} (a pixel differs when a channel differs by more)\n",
            self.tolerance
        );
        let mut header = vec!["shot".to_string(), "size".into(), "renderer".into()];
        header.extend(
            LETTERS
                .iter()
                .take(self.bases.len())
                .map(|l| format!("vs {l}")),
        );
        if self.bases.len() == 2 {
            header.push("a vs b".into());
        }
        header.push("verdict".into());
        let two = self.bases.len() == 2;
        let tolerance = self.tolerance;
        let mut table = vec![header];
        for row in &self.rows {
            let mut cells = vec![row.name.clone(), row.size.clone(), row.renderer.clone()];
            cells.extend(row.against.iter().map(ToString::to_string));
            if let Some(bases) = &row.bases {
                cells.push(bases.to_string());
            }
            cells.push(match (row.verdict, two) {
                (Verdict::Matches, true) => "matches a base run".into(),
                (Verdict::Matches, false) => "matches the base".into(),
                (Verdict::MatchesWithin, true) => {
                    format!("within tolerance {tolerance} of a base run")
                }
                (Verdict::MatchesWithin, false) => {
                    format!("within tolerance {tolerance} of the base")
                }
                (Verdict::Differs, true) => "differs from both".into(),
                (Verdict::Differs, false) => "differs from the base".into(),
                (Verdict::Unchecked, _) => "unchecked".into(),
            });
            table.push(cells);
        }
        let columns = table[0].len();
        let widths: Vec<usize> = (0..columns)
            .map(|c| {
                table
                    .iter()
                    .map(|r| r[c].chars().count())
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        for cells in &table {
            let line: Vec<String> = cells
                .iter()
                .zip(&widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect();
            let _ = writeln!(out, "{}", line.join("  ").trim_end());
        }
        for row in &self.rows {
            for note in &row.notes {
                let _ = writeln!(out, "{}: {note}", row.name);
            }
        }
        let count = |v: Verdict| self.rows.iter().filter(|r| r.verdict == v).count();
        let within = match count(Verdict::MatchesWithin) {
            0 => String::new(),
            n => format!("{n} within tolerance {tolerance}, "),
        };
        let _ = writeln!(
            out,
            "\n{} shots: {} match, {within}{} differ, {} unchecked",
            self.rows.len(),
            count(Verdict::Matches),
            count(Verdict::Differs),
            count(Verdict::Unchecked)
        );
        f.write_str(&out)
    }
}
