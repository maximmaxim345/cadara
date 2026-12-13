//! Undo and redo of the document on screen.

use crate::{home, App, Message};
use iced::time::{Duration, Instant};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

impl App {
    /// Undo or Redo of the project the Projects tab shows, else of the document on screen.
    pub(crate) fn route_undo_redo(&mut self, undo: bool) -> Option<String> {
        if self.active_tab != home::ActiveTab::Document {
            if let Some(path) = self
                .home_view
                .project_path()
                .map(std::path::Path::to_path_buf)
            {
                self.undo_redo_project(&path, undo);
            }
            return None;
        }
        // Undo belongs to the document title while it is being typed.
        if self.tab().is_some_and(|tab| tab.doc_rename.is_some()) {
            return None;
        }
        let notice = self
            .with_workspace(|workspace, lend| workspace.undo(lend, !undo))
            .flatten();
        self.close_vanished_tabs();
        notice
    }

    /// Undoes for a two-finger tap on the view on screen, with a notice naming what it undid.
    pub(crate) fn undo_for_tap(&mut self) {
        let tapped = self.tab().is_some_and(|tab| {
            tab.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.outbox.withdraw(|r| matches!(r, ViewRequest::Undo))
                })
                .unwrap_or(false)
        });
        if !tapped {
            return;
        }
        let text = self
            .route_undo_redo(true)
            .unwrap_or_else(|| "Nothing to undo".into());
        self.show_notice(text);
    }

    pub(crate) fn show_notice(&mut self, text: String) {
        let until = Instant::now() + notice_time(&text, NOTICE_TIME);
        self.shell_notice = Some((text, until, self.tab().map(|tab| tab.data)));
    }

    pub(crate) fn drop_expired_notice(&mut self) {
        if self
            .shell_notice
            .as_ref()
            .is_some_and(|(_, until, _)| Instant::now() >= *until)
        {
            self.shell_notice = None;
        }
    }

    /// The shell's notice until its time runs out, else the workspace's
    /// `notice`, above the notice of a long build.
    pub(crate) fn notice(&self, notice: Option<String>) -> Option<iced::Element<'_, Message>> {
        let text = self
            .shell_notice
            .as_ref()
            .filter(|(_, _, tab)| *tab == self.tab().map(|tab| tab.data))
            .map(|(text, _, _)| text.clone())
            .or(notice)
            .map(|text| {
                icara::shield(
                    iced::widget::container(
                        iced::widget::text(text)
                            .size(icara::theme::TEXT_BODY)
                            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                    )
                    .style(icara::theme::panel_style)
                    .padding([6, 12]),
                )
            });
        match (text, self.build_notice()) {
            (Some(text), Some(building)) => Some(
                iced::widget::column![text, building]
                    .spacing(8)
                    .align_x(iced::Alignment::Center)
                    .into(),
            ),
            (text, building) => text.or(building),
        }
    }
}

/// How long a notice shows.
const NOTICE_TIME: Duration = Duration::from_millis(2000);

/// How long a notice of `text` shows: `short` for up to six words, longer for each word past them.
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
pub fn last_change_notice(undo: bool) -> String {
    format!("{} the last change", verb(undo))
}

/// The notice of an undo or redo that renamed `data`, from the view `before` it to the one `after`.
pub fn rename_notice(
    undo: bool,
    before: &project::ProjectView,
    after: &project::ProjectView,
    data: project::DataId,
) -> Option<String> {
    let old = crate::assembly::source_name(before, data);
    let new = crate::assembly::source_name(after, data);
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
pub fn deleting(name: &str) -> String {
    format!("deleting {name}")
}

/// What moving the step `name` in the Design tree reads as in an Undo or Redo tip.
pub fn moving(name: &str) -> String {
    format!("moving {name}")
}

/// What suppressing the step `name`, or unsuppressing it for `!suppressed`, reads as in an Undo or Redo tip.
pub fn suppressing(name: &str, suppressed: bool) -> String {
    let verb = if suppressed {
        "suppressing"
    } else {
        "unsuppressing"
    };
    format!("{verb} {name}")
}

/// What reopening the draft `name` reads as in an Undo tip.
pub fn cancelling(name: &str) -> String {
    format!("cancelling {name}")
}

/// What a rename to `name` reads as in an Undo or Redo tip.
pub fn renaming(name: &str) -> String {
    format!("renaming to {name}")
}

/// What renaming the document or inline part `data` among `changes` reads as in an Undo or Redo tip.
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
pub fn reached_notice(undo: bool, reached: &str) -> String {
    format!("{} {reached}", verb(undo))
}

/// The notice of an undo or redo inside the draft named `name`.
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
