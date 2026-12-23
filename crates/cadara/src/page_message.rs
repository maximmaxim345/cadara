//! What ends a message of the file banner besides its close button.

use crate::home::{ActiveTab, HomeView};
use crate::project_io::ErrorOn;
use crate::App;

/// A page a message of the file banner shows on.
#[derive(Debug, PartialEq, Eq)]
pub enum MessagePage {
    /// The tab of this data in the project at the path.
    Document(std::path::PathBuf, project::DataId),
    Projects(HomeView),
}

impl App {
    fn message_page(&self) -> MessagePage {
        self.tab()
            .filter(|_| self.active_tab == ActiveTab::Document)
            .map_or_else(
                || MessagePage::Projects(self.home_view.clone()),
                |tab| MessagePage::Document(tab.path.clone(), tab.home().1),
            )
    }

    /// Ends a message of one page once another page shows. A message reported on the way to a
    /// page belongs to that page. Runs before and after each message is handled, since the work
    /// after a message reports too.
    pub(crate) fn end_message_of_left_page(&mut self) {
        if self.file_error.is_none() && !self.kept_messages.is_empty() {
            self.end_message();
        }
        let shown = match self.file_error {
            Some((_, _, ErrorOn::Shell | ErrorOn::Notice)) => true,
            Some((_, _, ErrorOn::Tab(data))) => {
                self.active_tab == ActiveTab::Document
                    && self.tab().is_some_and(|tab| tab.data == data)
            }
            _ => return,
        };
        let page = self.message_page();
        if self.message_page.is_none() {
            self.message_page = shown.then_some(page);
        } else if self.message_page != Some(page) {
            self.end_message();
        }
    }

    /// Ends the error of an earlier file action once a later one worked.
    pub(crate) fn end_answered_error(&mut self) {
        if self.message_page.is_some() && matches!(self.file_error, Some((_, _, ErrorOn::Shell))) {
            self.end_message();
        }
    }

    /// Ends the messages a project that was just deleted leaves behind: its failed save, which
    /// another project's next try would report again, and the notice of something that went well.
    pub(crate) fn end_messages_of_deleted_project(&mut self) {
        if !self.save_waits() {
            self.end_messages_on(ErrorOn::Saving);
        }
        if self.message_page.is_some()
            && matches!(
                self.file_error,
                Some((_, _, ErrorOn::Shell | ErrorOn::Notice))
            )
        {
            self.end_message();
        }
    }

    /// Ends the message shown and those behind it that show where `on` says.
    pub(crate) fn end_messages_on(&mut self, on: ErrorOn) {
        self.kept_messages.retain(|(_, _, kept_on)| *kept_on != on);
        if matches!(self.file_error, Some((_, _, shown_on)) if shown_on == on) {
            self.end_message();
        }
    }

    /// Whether a project's last write failed, or is held back since another window replaced its
    /// log and joining it failed.
    pub(crate) fn save_waits(&self) -> bool {
        self.autosave
            .iter()
            .chain(self.open_projects.iter().map(|open| &open.autosave))
            .any(|autosave| autosave.held() || autosave.failed())
    }

    /// Takes down the message shown for `message`, `false` when that one was dismissed and stands
    /// behind it.
    pub(crate) fn make_way_for(&mut self, message: &str, on: ErrorOn) -> bool {
        let dismissed = self
            .kept_messages
            .iter()
            .any(|(kept, dismissed, kept_on)| *dismissed && kept == message && *kept_on == on);
        if !dismissed {
            self.keep_replaced_message(on);
            self.message_page = None;
        }
        !dismissed
    }

    /// Puts the message shown behind the next one, shown where `on` says: one that is told only
    /// once, to show again, and a dismissed failed save, which its next try would report again.
    fn keep_replaced_message(&mut self, on: ErrorOn) {
        self.kept_messages.retain(|(_, _, kept_on)| *kept_on != on);
        self.kept_messages
            .extend(
                self.file_error
                    .take()
                    .filter(|(_, dismissed, shown_on)| match shown_on {
                        ErrorOn::Copy | ErrorOn::Reset => !dismissed,
                        ErrorOn::Saving => *dismissed && on != ErrorOn::Saving,
                        _ => false,
                    }),
            );
    }

    /// Dismisses the message shown and shows the last one behind it.
    pub(crate) fn dismiss_message(&mut self) {
        if let Some((_, dismissed, _)) = &mut self.file_error {
            *dismissed = true;
        }
        let behind = self.kept_messages.iter().rposition(|(_, gone, _)| !gone);
        if let Some(behind) = behind {
            let next = self.kept_messages.remove(behind);
            self.keep_replaced_message(next.2);
            self.file_error = Some(next);
        }
        self.tell_user_reset();
    }

    /// Ends the message shown and shows the last one behind it.
    fn end_message(&mut self) {
        self.file_error = None;
        self.message_page = None;
        self.dismiss_message();
    }
}
