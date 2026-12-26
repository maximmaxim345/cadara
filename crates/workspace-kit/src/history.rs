//! The notices of undo, redo and drafts that both workspaces show, and the
//! draft Cancel closed, which Undo opens again.

use iced::time::Duration;
use uuid::Uuid;

/// The notice of an Esc that leaves a changed draft open.
pub const KEEPS_CHANGES: &str = "Press Cancel to discard the changes";

/// How long a notice of `text` shows: `short` for up to six words, longer for each word past them.
#[must_use]
pub fn notice_time(text: &str, short: Duration) -> Duration {
    let extra = text.split_whitespace().count().saturating_sub(6);
    (short + Duration::from_millis(250) * u32::try_from(extra).unwrap_or(u32::MAX))
        .min(Duration::from_secs(6).max(short))
}

/// An item an undo or redo may change, with its id and the name the user sees.
pub type Named<T> = (Uuid, String, T);

/// What an undo, or a redo for `!undo`, changed among the items from `before` to `after`.
pub fn change_notice<T: PartialEq>(
    undo: bool,
    before: &[Named<T>],
    after: &[Named<T>],
) -> Option<String> {
    let verb = verb(undo);
    let (without, with) = if undo {
        (after, before)
    } else {
        (before, after)
    };
    if let Some((_, name, _)) = with.iter().find(|(id, ..)| find(without, *id).is_none()) {
        return Some(format!("{verb} {name}"));
    }
    if let Some((_, name, _)) = without.iter().find(|(id, ..)| find(with, *id).is_none()) {
        return Some(format!("{verb} {}", deleting(name)));
    }
    after
        .iter()
        .find(|(id, _, item)| find(before, *id).is_some_and(|other| other != item))
        .map(|(_, name, _)| format!("{verb} the change to {name}"))
}

/// The notice of an undo or redo that changed something no item names.
#[must_use]
pub fn last_change_notice(undo: bool) -> String {
    format!("{} the last change", verb(undo))
}

/// The notice of an undo or redo that renamed `data`, from the view `before` it to the one `after`.
#[must_use]
pub fn rename_notice(
    undo: bool,
    before: &project::ProjectView,
    after: &project::ProjectView,
    data: project::DataId,
) -> Option<String> {
    let old = crate::documents::source_name(before, data);
    let new = crate::documents::source_name(after, data);
    (old != new).then(|| {
        let (from, to) = if undo { (new, old) } else { (old, new) };
        format!("{} renaming {from} to {to}", verb(undo))
    })
}

/// The name a module gives `change`, as it reads after the verb of an Undo or Redo tip.
pub fn change_name(change: &str) -> String {
    let mut chars = change.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

/// What deleting the step `name` reads as in an Undo or Redo tip.
#[must_use]
pub fn deleting(name: &str) -> String {
    format!("deleting {name}")
}

/// What moving the step `name` in the Design tree reads as in an Undo or Redo tip.
#[must_use]
pub fn moving(name: &str) -> String {
    format!("moving {name}")
}

/// What putting steps into the folder `name` reads as in an Undo or Redo tip.
#[must_use]
pub fn grouping(name: &str) -> String {
    format!("grouping {name}")
}

/// What removing the folder `name` from around its steps reads as in an Undo or Redo tip.
#[must_use]
pub fn ungrouping(name: &str) -> String {
    format!("ungrouping {name}")
}

/// What suppressing the step `name`, or unsuppressing it for `!suppressed`, reads as in an Undo or Redo tip.
#[must_use]
pub fn suppressing(name: &str, suppressed: bool) -> String {
    let verb = if suppressed {
        "suppressing"
    } else {
        "unsuppressing"
    };
    format!("{verb} {name}")
}

/// What reopening the draft `name` reads as in an Undo tip.
#[must_use]
pub fn cancelling(name: &str) -> String {
    format!("cancelling {name}")
}

/// What setting the parameter `name` to the expression `value` reads as in an Undo or Redo tip.
#[must_use]
pub fn setting(name: &str, value: &str) -> String {
    format!("setting {name} to {value}")
}

/// What a rename to `name` reads as in an Undo or Redo tip.
#[must_use]
pub fn renaming(name: &str) -> String {
    format!("renaming to {name}")
}

/// What renaming the document or inline part `data` among `changes` reads as in an Undo or Redo tip.
#[must_use]
pub fn rename_name(changes: &[project::Change], data: project::DataId) -> Option<String> {
    changes.iter().find_map(|change| match change {
        project::Change::RenameDocument { new_name, .. } => Some(renaming(new_name)),
        _ => match change.transaction::<assembly_module::AssemblyModule>() {
            Some((
                _,
                assembly_module::assembly::AssemblyTransaction::RenameInlinePart {
                    data: part,
                    name,
                },
            )) if *part == data => Some(renaming(name)),
            _ => None,
        },
    })
}

/// What switching the units of an assembly among `changes` reads as in an Undo or Redo tip.
#[must_use]
pub fn units_name(changes: &[project::Change]) -> Option<String> {
    use assembly_module::assembly::{Assembly, AssemblyTransaction as T};
    changes.iter().find_map(|change| {
        let (_, change) = change.transaction::<assembly_module::AssemblyModule>()?;
        matches!(change, T::SetLengthUnit(_) | T::SetAngleUnit(_)).then(|| {
            change_name(&<Assembly as module::DataSection>::undo_history_name(
                change,
            ))
        })
    })
}

/// The notice of an undo or redo that only moved items from the order `before` to `after`, named `reached` as its tip named it.
pub fn moved_notice<T>(
    undo: bool,
    before: &[Named<T>],
    after: &[Named<T>],
    reached: Option<String>,
) -> Option<String> {
    let ids = |items: &[Named<T>]| items.iter().map(|(id, ..)| *id).collect::<Vec<_>>();
    let sorted = |mut ids: Vec<Uuid>| {
        ids.sort_unstable();
        ids
    };
    let (was, now) = (ids(before), ids(after));
    let moved = was != now && sorted(was) == sorted(now);
    reached
        .filter(|_| moved)
        .map(|name| reached_notice(undo, &name))
}

/// The notice of an undo, or a redo for `!undo`, of the change its tip named `reached`.
#[must_use]
pub fn reached_notice(undo: bool, reached: &str) -> String {
    format!("{} {reached}", verb(undo))
}

/// The notice of an undo or redo inside the draft named `name`.
#[must_use]
pub fn draft_notice(undo: bool, name: &str) -> String {
    format!("{} the last change in {name}", verb(undo))
}

fn find<T>(items: &[Named<T>], id: Uuid) -> Option<&T> {
    items.iter().find(|(i, ..)| *i == id).map(|(.., t)| t)
}

const fn verb(undo: bool) -> &'static str {
    if undo {
        "Undid"
    } else {
        "Redid"
    }
}

/// A draft closed with Cancel, which Undo opens again until the project's history moves.
#[derive(Debug)]
pub struct Cancelled<D, N> {
    pub draft: D,
    /// The text of the dialog's number fields, refused values included.
    pub numbers: N,
    mark: project::HistoryMark,
}

impl<D, N> Cancelled<D, N> {
    pub fn new(project: &project::Project, draft: D, numbers: N) -> Self {
        Self {
            draft,
            numbers,
            mark: project.history_mark(),
        }
    }

    /// Whether Undo still opens the draft, as nothing entered the project's history since.
    pub fn holds(&self, project: &project::Project) -> bool {
        self.mark == project.history_mark()
    }
}
