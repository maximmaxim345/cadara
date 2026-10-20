//! Undo and redo of the document on screen.

use crate::{home, App, Message};
use iced::time::{Duration, Instant};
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
        if self
            .undo_notice
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.undo_notice = None;
        }
        let tapped = self.tab().is_some_and(|tab| {
            tab.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    std::mem::take(&mut s.undo_requested)
                })
                .unwrap_or(false)
        });
        if !tapped {
            return;
        }
        let text = self
            .route_undo_redo(true)
            .unwrap_or_else(|| "Nothing to undo".into());
        self.undo_notice = Some((text, Instant::now() + NOTICE_TIME));
    }

    /// Bottom-centered notice of the last two-finger tap undo, `bottom` above the edge, until its time runs out.
    pub(crate) fn undo_notice_banner(&self, bottom: f32) -> Option<iced::Element<'_, Message>> {
        let (text, _) = self.undo_notice.as_ref()?;
        let notice = iced::widget::container(
            iced::widget::text(text.as_str()).size(icara::theme::TEXT_BODY),
        )
        .style(icara::theme::panel_style)
        .padding([6, 12]);
        Some(
            iced::widget::container(icara::shield(notice))
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Bottom)
                .padding(iced::Padding {
                    bottom,
                    ..iced::Padding::new(16.0)
                })
                .into(),
        )
    }
}

/// How long the notice of a two-finger tap undo shows.
const NOTICE_TIME: Duration = Duration::from_millis(2000);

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
        return Some(format!("{verb} deleting {name}"));
    }
    with.iter()
        .find(|(id, _, item)| find(without, *id).is_some_and(|other| other != item))
        .map(|(_, name, _)| format!("{verb} the change to {name}"))
}

/// The notice of an undo or redo that changed something no item names.
pub fn last_change_notice(undo: bool) -> String {
    format!("{} the last change", verb(undo))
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
