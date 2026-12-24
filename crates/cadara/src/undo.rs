//! Undo and redo of the document on screen.

use crate::{home, App, Message};
use iced::time::{Duration, Instant};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace_kit::history::notice_time;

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
        if self.shown_history().is_some() {
            self.show_notice(workspace::READ_ONLY.into());
            return Some(workspace::READ_ONLY.into());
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
    /// `notice`, above the notices of an export and a long build. A `shielded` notice keeps
    /// presses from what lies under it.
    pub(crate) fn notice(
        &self,
        notice: Option<String>,
        shielded: bool,
        stops: bool,
    ) -> Option<iced::Element<'_, Message>> {
        let text = self
            .shell_notice
            .as_ref()
            .filter(|(_, _, tab)| *tab == self.tab().map(|tab| tab.data))
            .map(|(text, _, _)| text.clone())
            .or(notice)
            .map(|text| {
                let text = iced::widget::container(
                    iced::widget::text(text)
                        .size(icara::theme::TEXT_BODY)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                )
                .style(icara::theme::panel_style)
                .padding([6, 12]);
                if shielded {
                    icara::shield(text)
                } else {
                    text.into()
                }
            });
        above_each_other(text, self.running_notice(shielded, stops))
    }

    /// The notices of the export and the build that run, for [`Self::export_notice`].
    pub(crate) fn running_notice(
        &self,
        shielded: bool,
        stops: bool,
    ) -> Option<iced::Element<'_, Message>> {
        above_each_other(
            self.export_notice(shielded, stops),
            self.build_notice(shielded),
        )
    }
}

fn above_each_other<'a>(
    above: Option<iced::Element<'a, Message>>,
    below: Option<iced::Element<'a, Message>>,
) -> Option<iced::Element<'a, Message>> {
    match (above, below) {
        (Some(above), Some(below)) => Some(
            iced::widget::column![above, below]
                .spacing(8)
                .align_x(iced::Alignment::Center)
                .into(),
        ),
        (above, below) => above.or(below),
    }
}

/// How long a notice shows.
const NOTICE_TIME: Duration = Duration::from_millis(2000);
