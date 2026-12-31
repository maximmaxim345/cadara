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
    /// Why the tab on screen only reads, `None` while it may write.
    pub(crate) fn read_only(&self) -> Option<&workspace::ReadOnly> {
        self.tab()?.workspace.read_only()
    }

    /// Undo or Redo of the project the Projects tab shows, else of the document on screen.
    pub(crate) fn route_undo_redo(&mut self, undo: bool) -> Option<String> {
        if self.active_tab != home::ActiveTab::Document {
            // Undo belongs to a description or tag while it is being written.
            let writing = (self.home.draft.as_ref()).is_some_and(home::Draft::is_text);
            if writing || self.page_asks() {
                return None;
            }
            self.step_page(undo);
            return None;
        }
        // Undo belongs to the document title while it is being typed.
        if self.tab().is_some_and(|tab| tab.doc_rename.is_some()) {
            return None;
        }
        if let Some(why) = self.read_only() {
            let text = why.text.to_string();
            self.show_notice(text.clone());
            return Some(text);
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
        self.shows_refusal = false;
    }

    #[cfg(debug_driver)]
    pub(crate) fn end_notice(&mut self) {
        self.shell_notice = None;
    }

    /// Notes that the pointer or the ring came onto the notices, or left them.
    pub(crate) const fn rest_on_notice(&mut self, rested_on: bool) {
        self.notice_rested_on = rested_on;
    }

    /// The shell's notice on the page of the tab it belongs to.
    pub(crate) fn shown_shell_notice(&self) -> Option<&str> {
        let (text, _, tab) = self.shell_notice.as_ref()?;
        (self.shows_document() && *tab == self.tab().map(Tab::shown)).then_some(text)
    }

    fn shows_document(&self) -> bool {
        self.active_tab == crate::home::ActiveTab::Document
    }

    /// The ends of the notices on screen that go by themselves.
    fn notice_ends(&mut self) -> impl Iterator<Item = &mut Instant> {
        let document = self.shows_document();
        let shell = self.shown_shell_notice().is_some();
        let page = self.shows_page_notice();
        let workspace = self
            .active_doc
            .filter(|_| document)
            .and_then(|index| self.tabs.get_mut(index))
            .and_then(|tab| tab.workspace.notice_end());
        let shell = (self.shell_notice.as_mut().filter(|_| shell)).map(|(_, end, _)| end);
        let page = (self.home.notice.as_mut().filter(|_| page)).map(|notice| &mut notice.until);
        shell
            .into_iter()
            .chain(page)
            .chain(workspace)
            .chain(self.export.ended_until())
    }

    /// How often the app looks whether the time of a notice of the shell on screen ran out, seldom
    /// while the pointer or the ring keeps it. The next message drops one that is not on screen.
    pub(crate) fn notice_poll(&self) -> Option<Duration> {
        let waits = self.shown_shell_notice().is_some()
            || self.shows_page_notice()
            || self.export_ended_shows();
        waits.then(|| Duration::from_millis(if self.notice_rested_on { 250 } else { 20 }))
    }

    /// Whether a notice shows that stays until its work or its question is done.
    fn shows_lasting_notice(&self) -> bool {
        if self.shows_document() {
            self.running_notice(false, false).is_some()
                || self
                    .shown_workspace()
                    .is_some_and(|(workspace, show)| workspace.panels(show).notice.is_some())
        } else {
            self.running_page_notice().is_some()
        }
    }

    /// Lets the time of every notice run out, on screen or not.
    #[cfg(debug_driver)]
    pub(crate) fn pass_notice_time(&mut self) {
        let now = Instant::now();
        self.notice_ends().for_each(|end| *end = now);
        if let Some((_, end, _)) = &mut self.shell_notice {
            *end = now;
        }
        if let Some(notice) = &mut self.home.notice {
            notice.until = now;
        }
    }

    /// Lets no notice go while the pointer or the ring is on one, nor right after it left.
    fn hold_notices(&mut self) {
        if !self.notice_rested_on {
            return;
        }
        let until = Instant::now() + NOTICE_STAYS;
        let mut held = false;
        for end in self.notice_ends() {
            *end = until.max(*end);
            held = true;
        }
        // With no notice left on screen nothing would say that the pointer went.
        self.notice_rested_on = held || self.shows_lasting_notice();
    }

    pub(crate) fn drop_expired_notice(&mut self) {
        self.hold_notices();
        if self
            .shell_notice
            .as_ref()
            .is_some_and(|(_, until, _)| Instant::now() >= *until)
        {
            self.shell_notice = None;
        }
        self.drop_stale_page_notice();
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
            .shown_shell_notice()
            .map(|text| text.to_owned().into())
            .or(notice)
            .map(|workspace::Notice { text, buttons }| {
                let buttons = buttons.into_iter().map(|(label, message)| {
                    icara::pill_button(label, Some(Message::Workspace(message))).into()
                });
                notice_panel(icara::focus::alert(notice_text(text)), buttons, shielded)
            });
        let running = self.running_notice(shielded, stops);
        // It stays until the user closes it, so taps don't go through it.
        above_each_other(self.lost_text(true), above_each_other(text, running))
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

/// How long a notice stays at least once the pointer and the ring left it.
const NOTICE_STAYS: Duration = Duration::from_secs(1);
/// How long a notice shows.
pub const NOTICE_TIME: Duration = Duration::from_millis(2000);
