//! Undo and redo of the document on screen.

use crate::tabs::Tab;
use crate::{home, App, Message};
use iced::time::{Duration, Instant};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace_kit::history::notice_time;
use workspace_kit::kinds::WorkspaceMessage;

/// The text of a notice.
pub fn notice_text(text: String) -> iced::widget::Text<'static> {
    iced::widget::text(text)
        .size(icara::theme::TEXT_BODY)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
}

/// A notice at the bottom of a page, whose `buttons` go below `text` where both don't fit beside
/// each other. A `shielded` one keeps presses from what lies under it.
pub fn notice_panel(
    text: impl Into<iced::Element<'static, Message>>,
    buttons: impl IntoIterator<Item = iced::Element<'static, Message>>,
    shielded: bool,
) -> iced::Element<'static, Message> {
    let line = iced::widget::row![text.into()]
        .extend(buttons)
        .spacing(12)
        .align_y(iced::Alignment::Center)
        .wrap()
        .vertical_spacing(6)
        .align_x(iced::alignment::Horizontal::Right);
    let notice = iced::widget::container(line)
        .style(icara::theme::panel_style)
        .padding([6, 12]);
    if shielded {
        icara::shield(notice)
    } else {
        notice.into()
    }
}

impl App {
    /// Undo or Redo of the project the Projects tab shows, else of the document on screen.
    pub(crate) fn route_undo_redo(&mut self, undo: bool) -> Option<String> {
        if self.active_tab != home::ActiveTab::Document {
            // Undo belongs to a description or tag while it is being written.
            if (self.home.draft.as_ref()).is_some_and(home::Draft::is_text) {
                return None;
            }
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

    /// Undoes for a two-finger tap on the view on screen.
    pub(crate) fn undo_for_tap(&mut self) {
        let tapped = self.tab().is_some_and(|tab| {
            tab.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.outbox.withdraw(|r| matches!(r, ViewRequest::Undo))
                })
                .unwrap_or(false)
        });
        if tapped {
            self.tap_undo();
        }
    }

    /// Undoes for a two-finger tap, with a notice naming what it undid.
    pub(crate) fn tap_undo(&mut self) {
        let text = self
            .route_undo_redo(true)
            .unwrap_or_else(|| "Nothing to undo".into());
        self.show_notice(text);
    }

    pub(crate) fn show_notice(&mut self, text: String) {
        let until = Instant::now() + notice_time(&text, NOTICE_TIME);
        self.shell_notice = Some((text, until, self.tab().map(Tab::shown)));
    }

    /// Shows `text` at the bottom of the Projects tab for a while.
    pub(crate) fn show_page_notice(&mut self, text: String) {
        let until = Instant::now() + notice_time(&text, NOTICE_TIME);
        self.home.notice = Some((text, until));
    }

    /// The page's notice until its time runs out.
    pub(crate) fn page_notice(&self) -> Option<iced::Element<'_, Message>> {
        let (text, _) = self.home.notice.as_ref()?;
        Some(notice_panel(
            icara::focus::alert(notice_text(text.clone())),
            None,
            true,
        ))
    }

    #[cfg(debug_driver)]
    pub(crate) fn end_notice(&mut self) {
        self.shell_notice = None;
    }

    pub(crate) fn drop_expired_notice(&mut self) {
        if self
            .shell_notice
            .as_ref()
            .is_some_and(|(_, until, _)| Instant::now() >= *until)
        {
            self.shell_notice = None;
        }
        if self
            .home
            .notice
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.home.notice = None;
        }
    }

    /// The shell's notice until its time runs out, else the workspace's
    /// `notice`, above the notices of an export, of files being read and of a long build. A
    /// `shielded` notice keeps presses from what lies under it.
    pub(crate) fn notice(
        &self,
        notice: Option<workspace::Notice<WorkspaceMessage>>,
        shielded: bool,
        stops: bool,
    ) -> Option<iced::Element<'_, Message>> {
        let text = self
            .shell_notice
            .as_ref()
            .filter(|(_, _, tab)| *tab == self.tab().map(Tab::shown))
            .map(|(text, _, _)| text.clone().into())
            .or(notice)
            .map(|workspace::Notice { text, button }| {
                let button = button.map(|(label, message)| {
                    icara::pill_button(label, Some(Message::Workspace(message))).into()
                });
                notice_panel(icara::focus::alert(notice_text(text)), button, shielded)
            });
        above_each_other(text, self.running_notice(shielded, stops))
    }

    /// The notices of the export, the file reads and the build that run, for [`Self::export_notice`].
    pub(crate) fn running_notice(
        &self,
        shielded: bool,
        stops: bool,
    ) -> Option<iced::Element<'_, Message>> {
        above_each_other(
            self.export_notice(shielded, stops),
            above_each_other(self.read_notice(shielded), self.build_notice(shielded)),
        )
    }
}

/// `above` over `below`, or the one there is.
pub fn above_each_other<'a>(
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
