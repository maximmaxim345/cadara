//! Edits of the folders in the Design tree and of the order of its rows
//! (`docs/specs/design-panel.md`, Folders).

use super::Writes;
use crate::persistent_data::{ModelingTransaction, PersistentData, Reorder};
use crate::session_data::{Rollback, SessionChange, SessionData};
use std::ops::Range;
use uuid::Uuid;

texts::area!(words, "tree");

/// Why a folder was not changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", texts::untranslated("The part does not hold the folder."))]
pub struct FolderGone;

/// A row of the tree and the gap it moves into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowMove {
    /// The step or folder of the row.
    pub row: Uuid,
    /// The gap it drops into, counted in steps.
    pub to: usize,
    /// The folder that gap lies in.
    pub folder: Option<Uuid>,
}

impl RowMove {
    /// The step the row lands before, `None` at the end of the tree. `None` when the part holds
    /// no such row.
    #[must_use]
    pub fn before(self, data: &PersistentData) -> Option<Option<Uuid>> {
        let places = row_places(data, self.row)?;
        // A step that only changes its folder goes before the one after it.
        let to = if stays(&places, self.to) {
            places.end
        } else {
            self.to
        };
        Some(data.steps().get(to).map(|s| s.id))
    }
}

/// Whether a row at `places` that drops into the gap `to` keeps its place.
fn stays(places: &Range<usize>, to: usize) -> bool {
    (places.start..=places.end).contains(&to)
}

/// The move that puts the step `step` into `folder`, at the end it comes from. `None` when it is
/// in there or the part holds no such step or folder with steps.
#[must_use]
pub fn joining(data: &PersistentData, step: Uuid, folder: Uuid) -> Option<RowMove> {
    let at = data.steps().iter().position(|s| s.id == step)?;
    let held = data.folder_places(folder)?;
    if held.contains(&at) {
        return None;
    }
    Some(RowMove {
        row: step,
        to: if at < held.start {
            held.start
        } else {
            held.end
        },
        folder: Some(folder),
    })
}

/// The move that takes the step `step` out of its folder: its first step stays above it, any
/// other goes below. `None` for a step in no folder.
#[must_use]
pub fn leaving(data: &PersistentData, step: Uuid) -> Option<RowMove> {
    let at = data.steps().iter().position(|s| s.id == step)?;
    let held = data.folder_places(data.folder_of(step)?.id)?;
    Some(RowMove {
        row: step,
        to: if at == held.start { at } else { held.end },
        folder: None,
    })
}

/// Why a row can't go where it moves.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoveRefusal {
    #[error("{}", words::tree_folder_in_folder())]
    FolderInFolder,
    /// The step named `later` uses the one named `earlier`, which the move puts after it.
    #[error("{}", words::tree_uses_earlier(.later, .earlier))]
    Uses { later: String, earlier: String },
}

/// What grouping steps wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grouped {
    /// The folder the steps are in now.
    pub folder: Uuid,
    /// Whether that folder is new.
    pub new: bool,
    pub writes: Writes,
}

/// What grouping steps does.
enum Grouping {
    /// Puts the steps at these places into a new folder.
    New(Range<usize>),
    /// Adds the steps around a folder, up to these places, to it.
    Join(Uuid, Range<usize>),
}

/// The places of the steps the row of the step or folder `id` stands for.
#[must_use]
pub fn row_places(data: &PersistentData, id: Uuid) -> Option<Range<usize>> {
    let step = data.steps().iter().position(|s| s.id == id);
    step.map(|at| at..at + 1).or_else(|| data.folder_places(id))
}

fn grouping(data: &PersistentData, steps: &[Uuid]) -> Option<Grouping> {
    let held = |step: &crate::persistent_data::Step| steps.contains(&step.id);
    let first = data.steps().iter().position(held)?;
    let last = data.steps().iter().rposition(held)?;
    let places = first..last + 1;
    if data.folder_around(places.start, places.end).is_some() {
        return None;
    }
    let whole: Vec<(Uuid, Range<usize>)> = data
        .folders()
        .iter()
        .filter_map(|f| Some((f.id, data.folder_places(f.id)?)))
        .filter(|(_, held)| places.start <= held.start && held.end <= places.end)
        .collect();
    match &whole[..] {
        [(_, held)] if *held == places => None,
        [(folder, _)] => Some(Grouping::Join(*folder, places)),
        _ => Some(Grouping::New(places)),
    }
}

/// Whether [`group`] does anything with `steps`.
#[must_use]
pub fn can_group(data: &PersistentData, steps: &[Uuid]) -> bool {
    grouping(data, steps).is_some()
}

/// Puts `steps` and those between them into the new folder `id`, or into the one folder they hold
/// all steps of.
///
/// A new folder is named `name`, or by [`next_name`]. `None` when the steps are exactly one folder
/// or lie between two steps of one.
#[must_use]
pub fn group(
    data: &PersistentData,
    steps: &[Uuid],
    id: Uuid,
    name: Option<String>,
) -> Option<Grouped> {
    let order: Vec<Uuid> = data.steps().iter().map(|s| s.id).collect();
    let mut writes = Writes::new();
    let (folder, new) = match grouping(data, steps)? {
        Grouping::New(places) => {
            writes.persistent(ModelingTransaction::Group {
                id,
                name: name.unwrap_or_else(|| next_name(data)),
                steps: order[places].to_vec(),
            });
            (id, true)
        }
        Grouping::Join(folder, places) => {
            let held = data.folder_places(folder)?;
            // The nearest first, so each lands beside a step of the folder.
            for at in (places.start..held.start).rev().chain(held.end..places.end) {
                writes.persistent(ModelingTransaction::Reorder(Reorder {
                    id: order[at],
                    before: order.get(at + 1).copied(),
                    folder: Some(folder),
                }));
            }
            (folder, false)
        }
    };
    Some(Grouped {
        folder,
        new,
        writes,
    })
}

/// "Folder N" with the lowest number no folder shown has.
#[must_use]
pub fn next_name(data: &PersistentData) -> String {
    let named = |n: usize| format!("{} {n}", texts::untranslated("Folder"));
    let taken = |name: &String| {
        let mut shown = data.folders().iter().filter(|f| !f.steps.is_empty());
        shown.any(|f| f.name == *name)
    };
    let mut n = 1;
    while taken(&named(n)) {
        n += 1;
    }
    named(n)
}

/// Names the folder `id` `name`, nothing when it has that name.
///
/// # Errors
/// When the part holds no such folder.
pub fn rename(data: &PersistentData, id: Uuid, name: &str) -> Result<Writes, FolderGone> {
    let folder = data.folder(id).ok_or(FolderGone)?;
    let mut writes = Writes::new();
    if folder.name != name {
        writes.persistent(ModelingTransaction::RenameFolder {
            id,
            new_name: name.to_owned(),
        });
    }
    Ok(writes)
}

/// Removes the folder `id`, whose steps stay where they are.
///
/// # Errors
/// When the part holds no such folder.
pub fn ungroup(data: &PersistentData, id: Uuid) -> Result<Writes, FolderGone> {
    let name = data.folder(id).ok_or(FolderGone)?.name.clone();
    let mut writes = Writes::new();
    writes.persistent(ModelingTransaction::Ungroup { id, name });
    Ok(writes)
}

/// Why `moved` can't go where it drops.
#[must_use]
pub fn move_refusal(data: &PersistentData, moved: RowMove) -> Option<MoveRefusal> {
    let places = row_places(data, moved.row)?;
    let whole_folder = data.folder(moved.row).is_some();
    if whole_folder && moved.folder.is_some_and(|f| f != moved.row) {
        return Some(MoveRefusal::FolderInFolder);
    }
    let (later, earlier) = data.order_blocker(places, moved.to)?;
    let name = |at: usize| data.steps()[at].name.clone();
    Some(MoveRefusal::Uses {
        later: name(later),
        earlier: name(earlier),
    })
}

/// Moves a step, or all steps of a folder, into a gap. Nothing when it is there already or the
/// part holds no such row. The rollback bar stays in its gap when the step it follows moves away.
///
/// # Errors
/// [`move_refusal`] says why it can't go there.
pub fn move_row(
    data: &PersistentData,
    session: &SessionData,
    moved: RowMove,
) -> Result<Writes, MoveRefusal> {
    if let Some(refusal) = move_refusal(data, moved) {
        return Err(refusal);
    }
    let mut writes = Writes::new();
    let Some(places) = row_places(data, moved.row) else {
        return Ok(writes);
    };
    let steps = data.steps();
    let stays = stays(&places, moved.to);
    let folder = data.folder(moved.row);
    let same_folder = folder.is_some() || data.folder_of(moved.row).map(|f| f.id) == moved.folder;
    if stays && same_folder {
        return Ok(writes);
    }
    let before = moved.before(data).flatten();
    writes.persistent(folder.map_or_else(
        || {
            ModelingTransaction::Reorder(Reorder {
                id: moved.row,
                before,
                folder: moved.folder,
            })
        },
        |folder| ModelingTransaction::MoveFolder {
            id: folder.id,
            before,
            steps: folder.steps.clone(),
        },
    ));
    let followed = Rollback::After(steps[places.end - 1].id);
    if !stays && session.rollback == followed {
        let above = places.start.checked_sub(1);
        writes.session(SessionChange::SetRollback(
            above.map_or(Rollback::Start, |i| Rollback::After(steps[i].id)),
        ));
    }
    Ok(writes)
}
