//! Comparing an imported part with the same part of a new file.

use super::names::{BodyNames, FileName, ImportNames, Names};
use super::{all_solids, words, Damage, FileFormat, FilePart, Import, ImportChange, Solids};
use crate::operation::ModelingChange;
use crate::persistent_data::{ModelingTransaction, Rename};
use crate::step_error::ImportError;
use crate::ModelingModule;
use occara::matching::Matches;
use occara::shape::Shape;
use occara::step::StepSolid;
use project::{Attachment, AttachmentId, ChangeBuilder, DataView, ProjectView};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BTreeSet;
use uuid::Uuid;

/// How far apart a face, edge or vertex of two files lies at most to be the same one, in mm.
const SAME_PLACE: f64 = 1e-5;

/// What a new file does to an import.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    /// The names of the new part, those of the old one where it is unchanged.
    pub names: ImportNames,
    pub faces: FaceCounts,
    /// The old parts that are damaged, as [`Damage`] shows them, so nothing tells which faces the
    /// new ones share with them.
    pub not_compared: Vec<String>,
}

/// Says that these old parts could not be compared, `None` without any.
#[must_use]
pub fn not_compared(parts: &[String]) -> Option<String> {
    (!parts.is_empty()).then(|| words::import_not_compared(parts.join(", ")))
}

/// Faces of a part before and after its file is replaced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaceCounts {
    pub before: usize,
    /// Faces of both, which keep their names.
    pub kept: usize,
    pub after: usize,
}

impl FaceCounts {
    /// Whether every face stays and none is new.
    #[must_use]
    pub const fn unchanged(self) -> bool {
        self.kept == self.before && self.kept == self.after
    }
}

/// An import and what takes its place.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Replacement {
    pub import: Import,
    /// The part of the new file, `None` for all of it.
    pub part: Option<FilePart>,
    pub format: FileFormat,
}

impl Replacement {
    /// Records in `cb` that `step` of `data` imports the file `attachment` named `name`, with the names
    /// `revision` found for it. A step still named after its file follows it.
    ///
    /// # Panics
    /// If a [`ChangeBuilder`] of a different project was passed.
    pub fn record(
        self,
        data: &DataView<'_, ModelingModule>,
        cb: &mut ChangeBuilder,
        step: Uuid,
        name: &str,
        attachment: AttachmentId,
        revision: &Revision,
    ) {
        let Self {
            import,
            part,
            format,
        } = self;
        let mut steps = data.persistent.steps().iter();
        let follows = steps.any(|s| s.id == step && s.name == import.file_name);
        let names = (!revision.names.is_by_position())
            .then(|| cb.add_attachment(revision.names.to_bytes()));
        let new = Import {
            attachment,
            file_name: name.to_owned(),
            placed_as_written: true,
            part,
            names,
            format,
        };
        let change = ModelingChange::Import(ImportChange::ReplaceFile(new));
        let edit = ModelingTransaction::Edit {
            step_id: step,
            change,
        };
        data.apply_persistent(edit, cb);
        if follows && name != import.file_name {
            let rename = Rename {
                id: step,
                new_name: name.to_owned(),
            };
            data.apply_persistent(ModelingTransaction::Rename(rename), cb);
        }
    }
}

/// Compares what the import of `replacement` brings in on `view` with its part of `new`.
///
/// Damaged parts have nothing to compare. One keeps its body when its name pairs it.
///
/// # Errors
/// Returns [`ImportError`] when a step could not import one of them, but for a damaged one.
pub fn compare(
    view: &ProjectView,
    replacement: &Replacement,
    new: &Attachment,
) -> Result<Revision, ImportError> {
    let Replacement {
        import,
        part,
        format,
    } = replacement;
    let attached = |id| view.attachment(id).ok_or(ImportError::MissingFile);
    let (old, new) = (
        import.contents(attached(import.attachment)?),
        format.contents(new),
    );
    let after = all_solids(&new, part.as_ref())?;
    let mut not_compared = BTreeSet::new();
    let before = match all_solids(&old, import.part.as_ref()) {
        Ok(before) => {
            not_compared.extend(Damage::of(&before, &[]).iter().map(ToString::to_string));
            Some(before)
        }
        Err(error) if error.may_pass() => return Err(error),
        // The step brings in nothing, which must not keep a better file out.
        Err(error) => {
            if matches!(error, ImportError::Damaged | ImportError::TooSlow) {
                not_compared.insert(import.file_name.clone());
            }
            None
        }
    };
    let solids = before.as_deref().unwrap_or_default();
    let shapes = || solids.iter().map(|solid| &solid.shape);
    let names = match import.names.map(attached).transpose()? {
        None => ImportNames::by_position(shapes()),
        Some(file) => {
            let saved = ImportNames::saved_in(file);
            let saved = saved.as_ref().as_ref().ok_or(ImportError::Names)?;
            if before.is_some() {
                saved.of(shapes()).ok_or(ImportError::Names)?;
            }
            saved.clone()
        }
    };
    let fresh = Fresh::apart_from(&names, &after);
    Ok(Revision {
        not_compared: not_compared.into_iter().collect(),
        ..revise(solids, &names, &after, fresh)
    })
}

/// Numbers no import gave before.
struct Fresh(u32);

impl Fresh {
    /// Numbers for `solids` that none of `names` has. They start at random, so two people replacing
    /// one file at once give no number twice.
    fn apart_from(names: &ImportNames, solids: &Solids) -> Self {
        // Positions in a file stay below the first one, and a file holds fewer than those above the last.
        const FIRST: u32 = 1 << 31;
        const STARTS: u32 = 7 << 28;
        let most = solids.iter().map(|StepSolid { shape: solid, .. }| {
            1 + solid.faces().count() + solid.edges().count() + solid.vertices().count()
        });
        let most = u32::try_from(most.sum::<usize>()).expect("a file has fewer subshapes");
        loop {
            let [a, b, c, d, ..] = Uuid::new_v4().into_bytes();
            let start = FIRST + u32::from_le_bytes([a, b, c, d]) % STARTS;
            if !names.meet(&(start..start.saturating_add(most))) {
                return Self(start);
            }
        }
    }

    const fn next(&mut self) -> u32 {
        let next = self.0;
        self.0 += 1;
        next
    }
}

fn revise(before: &Solids, names: &ImportNames, after: &Solids, mut fresh: Fresh) -> Revision {
    let pairs = pair_bodies(before, after);
    let mut faces = FaceCounts {
        before: names.bodies.iter().map(|b| b.faces.iter().count()).sum(),
        ..FaceCounts::default()
    };
    let bodies = after
        .iter()
        .zip(pairs)
        .map(|(StepSolid { shape: solid, .. }, pair)| {
            let old = pair.map(|(index, matches)| (&names.bodies[index], matches));
            let identity = old.as_ref().and_then(|(old, _)| old.identity());
            let body = identity.map_or_else(|| fresh.next(), |name| name.body);
            let mut renamed =
                |old: Option<&Names>, matches: &[(usize, usize)], count: usize| -> Names {
                    let mut kept = vec![None; count];
                    if let Some(old) = old {
                        let old: Vec<FileName> = old.iter().collect();
                        for &(before, after) in matches {
                            kept[after] = Some(old[before]);
                        }
                    }
                    kept.into_iter()
                        .map(|name| {
                            name.unwrap_or_else(|| FileName {
                                body,
                                index: fresh.next(),
                            })
                        })
                        .collect()
                };
            let none = Matches::default();
            let matches = old.as_ref().map_or(&none, |(_, matches)| matches);
            let old = old.as_ref().map(|(old, _)| *old);
            let count = solid.faces().count();
            faces.kept += matches.faces.len();
            faces.after += count;
            let mut now = BodyNames {
                seed: None,
                faces: renamed(old.map(|o| &o.faces), &matches.faces, count),
                edges: renamed(old.map(|o| &o.edges), &matches.edges, solid.edges().count()),
                vertices: renamed(
                    old.map(|o| &o.vertices),
                    &matches.vertices,
                    solid.vertices().count(),
                ),
            };
            if now.identity() != identity {
                now.seed = identity;
            }
            now
        });
    let names = ImportNames {
        bodies: bodies.collect(),
    };
    Revision {
        names,
        faces,
        not_compared: Vec::new(),
    }
}

/// For each solid of `after` the one of `before` it is a revision of: the one it has most faces
/// in common with, else the one in its place when either is damaged and the names of all are the
/// same, else the only one of the same name that is left.
fn pair_bodies(before: &Solids, after: &Solids) -> Vec<Option<(usize, Matches)>> {
    let boxes = |solids: &Solids| -> Vec<_> {
        solids
            .iter()
            .map(|solid| solid.shape.bounding_box())
            .collect()
    };
    let named_alike = before.len() == after.len()
        && (before.iter().zip(after)).all(|(before, after)| before.name == after.name);
    // Nothing but its place among the others tells what a damaged one is.
    let mut solids = before.iter().chain(after);
    let by_place = named_alike && solids.any(StepSolid::is_damaged);
    let (old_boxes, new_boxes) = (boxes(before), boxes(after));
    let mut candidates: Vec<(usize, usize, Matches)> = Vec::new();
    for (new, StepSolid { shape: solid, .. }) in after.iter().enumerate() {
        for (old, StepSolid { shape: earlier, .. }) in before.iter().enumerate() {
            if touch(old_boxes[old], new_boxes[new]) {
                let matches = same_places(earlier, solid);
                if !matches.faces.is_empty() {
                    candidates.push((old, new, matches));
                }
            }
        }
    }
    candidates.sort_by_key(|(old, new, matches)| {
        let elsewhere = by_place && old != new;
        (Reverse(matches.faces.len()), elsewhere, *old, *new)
    });
    let mut taken = vec![false; before.len()];
    let mut pairs: Vec<Option<(usize, Matches)>> = vec![None; after.len()];
    for (old, new, matches) in candidates {
        if !taken[old] && pairs[new].is_none() {
            taken[old] = true;
            pairs[new] = Some((old, matches));
        }
    }
    for place in (0..after.len()).filter(|_| by_place) {
        let damaged = before[place].is_damaged() || after[place].is_damaged();
        if damaged && !taken[place] && pairs[place].is_none() {
            taken[place] = true;
            pairs[place] = Some((place, Matches::default()));
        }
    }
    let left: Vec<usize> = (0..after.len()).filter(|n| pairs[*n].is_none()).collect();
    for &new in &left {
        let name = &after[new].name;
        let mut same = (0..before.len()).filter(|old| !taken[*old] && before[*old].name == *name);
        let alone = left.iter().filter(|n| after[**n].name == *name).count() == 1;
        if let (Some(old), None, true, true) = (same.next(), same.next(), alone, name.is_some()) {
            pairs[new] = Some((old, Matches::default()));
        }
    }
    pairs
}

type Bounds = Option<([f64; 3], [f64; 3])>;

fn touch(a: Bounds, b: Bounds) -> bool {
    let (Some((a_min, a_max)), Some((b_min, b_max))) = (a, b) else {
        return false;
    };
    (0..3).all(|i| a_min[i] <= b_max[i] + SAME_PLACE && b_min[i] <= a_max[i] + SAME_PLACE)
}

/// Nothing pairs where the kernel can't compare, so nothing keeps a name by mistake.
fn same_places(before: &Shape, after: &Shape) -> Matches {
    Matches::between(before, after, SAME_PLACE).unwrap_or_default()
}
