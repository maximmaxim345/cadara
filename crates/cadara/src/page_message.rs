//! What a message of the file banner says of a failed save and what ends it besides its close
//! button.

use crate::home::{words, ActiveTab, HomeView};
use crate::project_io::{ErrorOn, Unsaved};
use crate::App;
use project::LogPayload;
use workspace_kit::ui::library;

/// A page a message of the file banner shows on.
#[derive(Debug, PartialEq, Eq)]
pub enum MessagePage {
    /// The tab of this data in the project at the path.
    Document(std::path::PathBuf, project::DataId),
    Projects(HomeView),
}

/// Whether the user knows that a web worker did not start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MissingWorker {
    /// None is missing.
    #[default]
    No,
    /// The user is not told yet, or only under a message that took the banner.
    Waits,
    Told,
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
        if matches!(self.file_error, Some((_, _, ErrorOn::Revert(len))) if self.person_changed_since(len))
        {
            self.end_message();
        }
        let shown = match &self.file_error {
            Some((_, _, ErrorOn::Shell | ErrorOn::Revert(_) | ErrorOn::Notice)) => true,
            Some((_, _, ErrorOn::Tab(on))) => {
                self.active_tab == ActiveTab::Document
                    && self.tab().is_some_and(|tab| tab.shown() == *on)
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

    /// Whether the log of the shown project got a change, an undo or a redo of this window past
    /// its entry `len`. What an assistant or another person writes meanwhile doesn't count, or a
    /// message would be gone before it is read.
    fn person_changed_since(&self, len: usize) -> bool {
        let own = self.project.current_session();
        self.project.changes_since(len)
            && self.project.log()[len..].iter().any(|entry| {
                Some(entry.key().session) == own
                    && !matches!(
                        entry.payload(),
                        LogPayload::UserState(_) | LogPayload::NewSession { .. }
                    )
            })
    }

    /// Says that a change of an assistant could not be taken back.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn report_revert_error(&mut self) {
        let message = crate::assistants::words::assistants_conflict().to_owned();
        self.report_error_on(message, ErrorOn::Revert(self.project.log_len()));
    }

    /// Ends what the last Revert said once another one starts.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn end_revert_error(&mut self) {
        if matches!(self.file_error, Some((_, _, ErrorOn::Revert(_)))) {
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
            self.end_messages_on(&ErrorOn::Saving);
        }
        if self.message_page.is_some()
            && matches!(
                self.file_error,
                Some((_, _, ErrorOn::Shell | ErrorOn::Revert(_) | ErrorOn::Notice))
            )
        {
            self.end_message();
        }
    }

    /// Ends the message shown and those behind it that show where `on` says.
    pub(crate) fn end_messages_on(&mut self, on: &ErrorOn) {
        self.kept_messages.retain(|(_, _, kept_on)| kept_on != on);
        if matches!(&self.file_error, Some((_, _, shown_on)) if shown_on == on) {
            self.end_message();
        }
    }

    /// Whether a project's last write failed, or is held back since another window replaced its
    /// log and joining it failed.
    pub(crate) fn save_waits(&self) -> bool {
        self.store_write_failed
            || self
                .autosaves()
                .any(|autosave| autosave.held() || autosave.failed())
    }

    /// Takes down the message shown for `message`, `false` when that one was dismissed and stands
    /// behind it.
    pub(crate) fn make_way_for(&mut self, message: &str, on: &ErrorOn) -> bool {
        let dismissed = self
            .kept_messages
            .iter()
            .any(|(kept, dismissed, kept_on)| *dismissed && kept == message && kept_on == on);
        if !dismissed {
            self.keep_replaced_message(on);
            self.message_page = None;
        }
        !dismissed
    }

    /// Puts the message shown behind the next one, shown where `on` says: one that is told only
    /// once, to show again, and a dismissed failed or slow save, which its next try would report again.
    fn keep_replaced_message(&mut self, on: &ErrorOn) {
        self.kept_messages.retain(|(_, _, kept_on)| kept_on != on);
        let replaced = self.file_error.take();
        if matches!(replaced, Some((_, false, ErrorOn::Reload))) {
            // It says that all is saved, which may no longer hold once the banner is free.
            self.missing_worker = MissingWorker::Waits;
        }
        self.kept_messages
            .extend(replaced.filter(|(_, dismissed, shown_on)| match shown_on {
                ErrorOn::Copy | ErrorOn::Reset | ErrorOn::Lost => !dismissed,
                ErrorOn::Saving | ErrorOn::SlowSave => *dismissed && on != shown_on,
                _ => false,
            }));
    }

    /// Forgets that the message of a failed save was dismissed behind a later one.
    pub(crate) fn show_failed_save_again(&mut self) {
        (self.kept_messages).retain(|(_, _, kept_on)| *kept_on != ErrorOn::Saving);
    }

    /// Dismisses the message shown and shows the last one behind it.
    pub(crate) fn dismiss_message(&mut self) {
        if let Some((_, dismissed, _)) = &mut self.file_error {
            *dismissed = true;
        }
        let behind = self.kept_messages.iter().rposition(|(_, gone, _)| !gone);
        if let Some(behind) = behind {
            let next = self.kept_messages.remove(behind);
            self.keep_replaced_message(&next.2);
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

    /// Notes that a web worker did not start, which the user is told of once.
    #[cfg(any(target_arch = "wasm32", debug_driver))]
    pub(crate) fn note_missing_worker(&mut self) {
        if self.missing_worker == MissingWorker::No {
            self.missing_worker = MissingWorker::Waits;
        }
    }

    /// Asks for a reload once a worker did not start, after any other error and never while a
    /// reload could lose changes.
    pub(crate) fn tell_missing_worker(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if crate::worker::take_not_started() {
            self.note_missing_worker();
        }
        if self.missing_worker == MissingWorker::Waits
            && !self.saving_fails
            && self.shows_no_error()
            && self.unsaved_projects().is_empty()
        {
            self.missing_worker = MissingWorker::Told;
            let text = crate::build_notice::words::building_reload_page();
            self.report_error_on(text.to_owned(), ErrorOn::Reload);
        }
    }

    /// What the banner says of the failed save `e`, in words of its own when the project's folder
    /// is gone.
    pub(crate) fn save_failure(&self, failure: String, e: &storage::files::SaveError) -> String {
        let not_found = matches!(e, storage::files::SaveError::Io(e) if e.kind() == std::io::ErrorKind::NotFound);
        let Some(gone) = not_found.then(|| self.project_gone()).flatten() else {
            return if self.unsaved_projects().is_empty() {
                failure
            } else if self.close_refused == Some(Unsaved::Changes) {
                words::projects_unsaved(failure)
            } else if cfg!(target_arch = "wasm32") {
                failure
            } else {
                words::projects_saving_copy(failure)
            };
        };
        let name = library::project_name(gone);
        if !self.unsaved_projects().iter().any(|path| path == gone) {
            return words::projects_gone(name);
        }
        if self.close_refused == Some(Unsaved::Changes) {
            return words::projects_unsaved(words::projects_gone(name));
        }
        words::projects_gone_changes(name)
    }

    /// An open project whose folder is gone while the projects folder is still there, one with
    /// unsaved changes first.
    fn project_gone(&self) -> Option<&std::path::Path> {
        let store = storage::fs::store();
        if !store.exists(&storage::layout::projects_root()) {
            return None;
        }
        let unsaved = self.unsaved_projects();
        self.autosaves()
            .map(storage::files::Autosave::path)
            .filter(|path| !store.exists(path))
            .max_by_key(|path| unsaved.iter().any(|unsaved| unsaved == path))
    }
}
