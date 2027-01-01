//! Autosaving, opening, and importing projects.

use crate::home::words;
use crate::{App, Message};
use std::sync::Arc;
use storage::files::ARCHIVE_EXTENSIONS;
use workspace_kit::kinds::WorkspaceState;
use workspace_kit::ui;

/// What a project held before it takes in what another window saved.
struct BeforeJoin {
    /// Its deleted branches.
    gone: Vec<project::BranchId>,
    typed: crate::typed_text::TypedBefore,
}

/// Where a file error shows and what ends it. Another page showing ends the ones of a page too:
/// `Shell`, `Revert`, `Tab` and `Notice` (`page_message.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorOn {
    /// Every page, until a write succeeds.
    Saving,
    /// Every page, until the browser storage is reached again.
    Lost,
    /// Every page, while a save runs for long.
    SlowSave,
    /// Every page, until the user of the install is stored.
    User,
    /// Every page, until dismissed or replaced.
    Shell,
    /// Every page, like `Shell`, also until the next Revert of an assistant's change or until the
    /// person changes the project, whose log was this long.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    Revert(usize),
    /// The tab showing this, until its next notice or its closing.
    Tab(crate::tabs::Shown),
    /// Every page, until dismissed or replaced, telling of something that went well.
    Notice,
    /// Every page, until dismissed or replaced, telling where changes that could not be saved
    /// are kept.
    Copy,
    /// Every page, until dismissed or replaced, telling of stored settings that start over.
    Reset,
    /// Every page, until dismissed or replaced, asking for a reload of the web app.
    Reload,
}

/// What closing the window would lose, the worse one last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unsaved {
    /// Only user state.
    UserState,
    /// Changes or drafts that could not be kept as a copy either.
    Changes,
}

/// How long closing the window tries again while another window saves the same project.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// A project folder beside the project folder `path`, named for it and the local time.
fn copy_beside(path: &std::path::Path) -> std::path::PathBuf {
    let now = std::time::Duration::from_secs(storage::layout::now_secs());
    let time = workspace_kit::local_time::Local::of(std::time::UNIX_EPOCH + now).stamp();
    let name = format!("{} ({time})", ui::library::project_name(path));
    path.with_file_name(name)
}

/// Says that something is kept under `name` where that is not the name it had.
fn name_unless(name: &str, had: &str) -> String {
    if name == had {
        String::new()
    } else {
        format!(" as \u{201c}{name}\u{201d}")
    }
}

/// Times a flush joins a log another window saved and writes again, in case it keeps saving.
pub const MAX_JOINS: usize = 3;

/// Error editing an open project.
#[derive(Debug, thiserror::Error)]
pub enum EditProjectError<E> {
    #[error("{}", words::projects_not_open())]
    NotOpen,
    /// The project takes no change now, for this reason.
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Edit(E),
}

/// What an export archives: the project file, the attachments the open
/// project holds, and those it lacks.
pub struct ExportContents {
    project_file: Vec<u8>,
    /// The project can't be opened, so nobody knows which attachments it uses.
    pub unopened: bool,
    loaded: Vec<(project::AttachmentId, Arc<project::Attachment>)>,
    /// Each with whether the project was given it, so that it goes along once it is read.
    missing: Vec<(project::AttachmentId, bool)>,
    /// How many it holds that stay out ([`LeftOut::foreign`]).
    foreign: usize,
}

impl ExportContents {
    /// Those of a project that can't be opened, whose attachments are unknown.
    pub const fn unopened(project_file: Vec<u8>) -> Self {
        Self {
            project_file,
            unopened: true,
            loaded: Vec::new(),
            missing: Vec::new(),
            foreign: 0,
        }
    }

    /// What `project` exports, whose log reads `project_file`.
    fn of(project: &project::Project, project_file: Vec<u8>) -> Self {
        let (loaded, foreign): (Vec<_>, Vec<_>) = project
            .attachments()
            .map(|(id, a)| (id, a.clone()))
            .partition(|(id, _)| project.is_given(*id));
        let missing = project.missing_attachments().into_iter();
        Self {
            project_file,
            unopened: false,
            loaded,
            missing: missing.map(|id| (id, project.is_given(id))).collect(),
            foreign: foreign.len(),
        }
    }

    /// The archive, and what it lacks.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn archived(self) -> (Result<Vec<u8>, String>, LeftOut) {
        iced::futures::FutureExt::now_or_never(self.packed()).expect("a disk answers at once")
    }

    /// The archive with the attachments only storage holds yet, and what it lacks.
    #[allow(
        clippy::future_not_send,
        reason = "the browser's stores are bound to its thread"
    )]
    pub async fn packed(self) -> (Result<Vec<u8>, String>, LeftOut) {
        let root = storage::layout::projects_root();
        let mut read = Vec::new();
        let mut left_out = LeftOut {
            missing: 0,
            foreign: self.foreign,
        };
        for (id, given) in self.missing {
            let blob = storage::layout::read_attachment(&root, id).await;
            match blob.and_then(|stored| storage::layout::stored_attachment(&stored)) {
                Ok(bytes) if project::AttachmentId::of(&bytes) == id => {
                    if given {
                        read.push((id, bytes));
                    } else {
                        left_out.foreign += 1;
                    }
                }
                Ok(_) => left_out.missing += 1,
                Err(e) => {
                    log::error!("reading the attachment {id} failed: {e}");
                    left_out.missing += 1;
                }
            }
        }
        let attachments = self.loaded.iter().map(|(id, a)| (*id, &a[..]));
        let archived = storage::files::archive_project(
            &self.project_file,
            attachments.chain(read.iter().map(|(id, bytes)| (*id, &bytes[..]))),
        );
        (archived.map_err(|e| e.to_string()), left_out)
    }
}

/// How many attachments of its project an archive does not hold.
#[derive(Debug, Clone, Copy, Default)]
pub struct LeftOut {
    /// Those that are not on this device.
    pub missing: usize,
    /// Those the project shows but was not given ([`project::Project::is_given`]).
    pub foreign: usize,
}

/// A project loaded besides the one the App fields edit: shown on the
/// Projects tab or by a tab in the background.
pub struct OpenProject {
    pub project: project::Project,
    pub view: Arc<project::ProjectView>,
    pub cache: Arc<model_cache::ModelCache>,
    pub autosave: storage::files::Autosave,
    /// The stored log was compared since a tab or page last showed the project, so it can go.
    pub compared: bool,
}

/// What this window keeps for Undo, without retaining the project, views or models.
pub struct Released {
    folder: storage::fs::FolderId,
    revision: storage::fs::Revision,
    sessions: project::LocalSessions,
}

impl Released {
    fn from_open(open: OpenProject) -> Option<Self> {
        Some(Self {
            folder: open.autosave.folder()?,
            revision: open.autosave.saved_revision(&open.project)?,
            sessions: open.project.into_local_sessions()?,
        })
    }
}

/// File messages, see `App::update_files`.
#[derive(Debug, Clone)]
pub enum FileMessage {
    FlushProject,
    DismissFileError,
}

impl App {
    pub(crate) fn project_path(&self) -> Option<&std::path::Path> {
        self.autosave.as_ref().map(storage::files::Autosave::path)
    }

    /// The folder now at `path`, `None` when it is gone or the open project there has another one.
    /// Another window may put any folder under this name, so what acts on a project picked before
    /// compares this right before it does.
    pub(crate) fn project_folder(&self, path: &std::path::Path) -> Option<storage::fs::FolderId> {
        let folder = storage::fs::store().folder_id(path).ok()?;
        self.autosaves()
            .filter(|save| save.path() == path)
            .all(|save| save.folder() == Some(folder))
            .then_some(folder)
    }

    /// Rescans the projects root for the Projects tab.
    pub(crate) fn rescan(&mut self) {
        self.list_projects(ui::library::Reads::Now);
    }

    /// Lists the projects root, reading every log without a current card as `reads` says.
    pub(crate) fn list_projects(&mut self, reads: ui::library::Reads) {
        let open: Vec<_> = self
            .project_path()
            .map(|path| (path, &self.project, &*self.project_view))
            .into_iter()
            .chain(
                self.open_projects
                    .iter()
                    .map(|open| (open.autosave.path(), &open.project, &*open.view)),
            )
            .collect();
        self.home_listing = ui::library::scan(
            &storage::layout::projects_root(),
            &self.reg,
            self.user.id(),
            &self.home_listing,
            &open,
            reads,
        );
        self.home_listing_user = self.user.id();
        self.drop_stale_tag_filter();
        self.load_card_thumbnails();
        self.reload_lessons();
        self.reload_backup_answered();
    }

    /// Has the store look for what other windows changed in the library state, which the Projects
    /// page lists once [`Self::poll_library`] finds it read.
    pub(crate) fn look_at_library(&mut self) {
        match ui::library::look_at_state(&storage::layout::projects_root()) {
            Ok(later) => self.home.looking |= later,
            Err(e) => log::error!("reading the library state failed: {e}"),
        }
    }

    pub(crate) fn poll_library(&mut self) {
        if self.home.looking && !storage::fs::store().busy() {
            self.home.looking = false;
            self.rescan();
        }
    }

    /// Moves the project at `path` to the front of the recents.
    pub(crate) fn note_opened(&mut self, path: &std::path::Path) {
        let now = storage::layout::now_secs();
        if let Err(e) = ui::library::record_opened(&storage::layout::projects_root(), path, now) {
            log::error!("recording the opened project failed: {e}");
        }
        self.rescan();
    }

    /// Moves `data` of `document` to the front of the recent documents, recorded as the document when it is its primary data.
    pub(crate) fn note_document_opened(
        &mut self,
        path: &std::path::Path,
        document: project::DocumentId,
        data: project::DataId,
    ) {
        let now = storage::layout::now_secs();
        let root = storage::layout::projects_root();
        let primary = self
            .project_view_of(path)
            .and_then(|view| view.open_document(document))
            .is_some_and(|d| d.primary() == data);
        let data = (!primary).then_some(data);
        if let Err(e) = ui::library::record_document_opened(&root, path, document, data, now) {
            log::error!("recording the opened document failed: {e}");
        }
        self.rescan();
    }

    /// Asks first while an export runs. Else writes pending changes, then closes the window. When a
    /// write fails, the projects holding changes it could not store are written to copies beside
    /// them and the window closes. When that fails too, the window stays open with the error
    /// showing, and closing again closes anyway.
    pub(crate) fn close_window(&mut self, window: iced::window::Id) -> iced::Task<Message> {
        if self.asks_before_closing(window) {
            // A field of the page behind the question takes no more letters.
            return iced::advanced::widget::operate(
                iced::advanced::widget::operation::focusable::unfocus(),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.assistants.stop_all();
        self.submit_typed_text();
        self.close_settings();
        for index in 0..self.tabs.len() {
            // Every tab saves its camera from before History.
            self.close_history(index);
            self.close_workspace(index);
        }
        self.with_workspace(WorkspaceState::leave);
        let Err(error) = self.flush_autosave_within(CLOSE_WAIT) else {
            return self.close_now(window);
        };
        // Changes autosave could not store go to a copy, so closing loses none.
        let lost = match self.keep_unsaved_as_copies() {
            Some(true) => {
                return self.close_now(window);
            }
            Some(false) => Unsaved::Changes,
            None => Unsaved::UserState,
        };
        if self.close_refused >= Some(lost) {
            return self.close_now(window);
        }
        self.close_refused = Some(lost);
        self.show_failed_save_again();
        self.report_failed_save(&error);
        if let Some((_, dismissed, _)) = &mut self.file_error {
            *dismissed = false;
        }
        self.with_workspace(WorkspaceState::enter);
        iced::Task::none()
    }

    #[cfg_attr(target_arch = "wasm32", allow(clippy::needless_pass_by_ref_mut))]
    fn close_now(&mut self, window: iced::window::Id) -> iced::Task<Message> {
        self.builds.close();
        #[cfg(not(target_arch = "wasm32"))]
        self.leave_sessions();
        iced::window::close(window)
    }

    /// Writes pending changes and the camera of the shown document right away, in History the
    /// camera from before it.
    #[cfg(any(target_arch = "wasm32", debug_driver))]
    pub(crate) fn save_now(&mut self) {
        self.take_in_aside();
        storage::fs::store().find_aside();
        self.look_at_library();
        self.store_typed_text();
        self.in_present(|app| {
            app.with_workspace(WorkspaceState::leave);
            let _ = app.flush_autosave();
            app.leave_projects();
            app.with_workspace(WorkspaceState::enter);
        });
    }

    /// Takes in the logs other tabs set aside for the open projects as they went away.
    #[cfg(any(target_arch = "wasm32", debug_driver))]
    fn take_in_aside(&mut self) {
        let paths: Vec<std::path::PathBuf> = self
            .autosave
            .iter()
            .chain(self.open_projects.iter().map(|open| &open.autosave))
            .map(|autosave| autosave.path().to_path_buf())
            .collect();
        let reg = self.reg.clone();
        for path in paths {
            let before = self.before_join(&path);
            let Some((project, _, autosave)) = self.open_project_mut(&path) else {
                continue;
            };
            let joined = storage::files::join_aside(&path, project, &reg, &autosave.known_aside());
            let grew = joined.grew;
            autosave.note_aside(joined);
            if grew {
                self.show_joined(&path, before);
            }
        }
    }

    /// Sets the logs that may not be stored before the page is gone aside.
    #[cfg(any(target_arch = "wasm32", debug_driver))]
    fn leave_projects(&mut self) {
        let mut results = Vec::new();
        if let Some(autosave) = &mut self.autosave {
            results.push(autosave.leave(&self.project, &self.reg));
        }
        for open in &mut self.open_projects {
            results.push(open.autosave.leave(&open.project, &self.reg));
        }
        for e in results.into_iter().filter_map(Result::err) {
            log::error!("setting a project aside failed: {e}");
        }
    }

    /// Reads or stores the user of the install when an attempt is due.
    pub(crate) fn poll_user(&mut self) {
        let root = storage::layout::projects_root();
        if let Some(stored) = self.user.poll(&root, iced::time::Instant::now()) {
            self.take_user(stored);
        }
    }

    /// Tells of a user file that held no user once no other error shows.
    pub(crate) fn tell_user_reset(&mut self) {
        if self.shows_no_error() {
            if let Some(reset) = self.user.take_reset() {
                self.report_error_on(reset.to_string(), ErrorOn::Reset);
            }
        }
    }

    /// Whether nothing would be lost by showing another error.
    pub(crate) const fn shows_no_error(&self) -> bool {
        matches!(
            self.file_error,
            None | Some((
                _,
                true,
                ErrorOn::SlowSave
                    | ErrorOn::Shell
                    | ErrorOn::Revert(_)
                    | ErrorOn::Tab(_)
                    | ErrorOn::Notice
                    | ErrorOn::Copy
                    | ErrorOn::Reset
                    | ErrorOn::Reload
            ))
        )
    }

    /// Has every open project write as the user once that is stored, with the user state held
    /// back until then, or says once why it is not, never over another error.
    fn take_user(&mut self, stored: Result<(), ui::install_user::InstallUserError>) {
        if let Err(e) = stored {
            log::error!("storing the user of this install failed: {e}");
            if self.shows_no_error() && self.user.tells_error() {
                self.report_error_on(words::projects_view_retrying(&e), ErrorOn::User);
            }
        }
        if !self.user.stored() {
            return;
        }
        self.write_as_user();
        self.end_messages_on(&ErrorOn::User);
        self.tell_user_reset();
        if self.home_listing_user != self.user.id() {
            // The cards were read as another user, who may have other branches open.
            self.home_listing.projects.clear();
            self.card_reads = crate::card_reads::CardReads::default();
            self.thumbnails.forget(|_| true);
            self.list_projects(ui::library::Reads::Later);
        }
    }

    /// Has every open project write as the user of the install, one in a session under the name its
    /// host knows.
    pub(crate) fn write_as_user(&mut self) {
        let open = self
            .open_projects
            .iter_mut()
            .map(|open| (&mut open.project, &mut open.view));
        for (project, view) in
            std::iter::once((&mut self.project, &mut self.project_view)).chain(open)
        {
            self.user.write_as(project);
            *view = Arc::new(
                project
                    .create_view(&self.reg)
                    .expect("modules of a loaded project are registered"),
            );
        }
        let joined: Vec<_> = self.sessions.taking_part().collect();
        for path in joined {
            self.write_as_admitted(&path);
        }
    }

    /// Autosaves every open project once its changes settle.
    pub(crate) fn poll_autosave(&mut self) {
        self.poll_user();
        let now = iced::time::Instant::now();
        let mut results: Vec<Result<(), storage::files::SaveError>> = Vec::new();
        if let Some(autosave) = &mut self.autosave {
            results.extend(autosave.poll(&self.project, &self.project_view, &self.reg, now));
            autosave.take_given(&mut self.project);
        }
        for open in &mut self.open_projects {
            results.extend(
                open.autosave
                    .poll(&open.project, &open.view, &self.reg, now),
            );
            open.autosave.take_given(&mut open.project);
        }
        self.keep_cards();
        self.receive_attachments();
        #[cfg(not(target_arch = "wasm32"))]
        self.store_reads();
        for result in results {
            match result {
                Ok(()) => self.end_save_error(),
                Err(e) => {
                    log::error!("autosave failed: {e}");
                    let message = self.save_failure(words::projects_retrying(&e), &e);
                    self.report_error_on(message, ErrorOn::Saving);
                }
            }
        }
        if self.receive_saves() && cfg!(target_arch = "wasm32") {
            // Nothing else may ask for a write of what was joined before the page goes.
            let _ = self.flush_autosave();
        }
        if let Some(result) = storage::fs::store().poll_writes() {
            self.store_write_failed = result.is_err();
            match result {
                Ok(()) => {
                    self.find_storage_again();
                    self.end_save_error();
                }
                Err(storage::fs::WriteTrouble::Retrying(message)) => {
                    self.report_error_on(message, ErrorOn::Saving);
                }
                Err(storage::fs::WriteTrouble::Lost) => self.tell_of_lost_storage(),
            }
        }
        let slow = self.autosaves().any(|autosave| autosave.slow(now));
        if !slow {
            self.end_messages_on(&ErrorOn::SlowSave);
        }
        match self.file_error {
            // The reason of a failed save says more, and a missing user is told of once.
            Some((_, false, ErrorOn::Saving | ErrorOn::User)) => {}
            _ if slow => {
                self.report_error_on(words::projects_slow_save().into(), ErrorOn::SlowSave);
            }
            _ => {}
        }
    }

    /// Tells of the save that failed with `error` when the shell had to write right away.
    fn report_failed_save(&mut self, error: &storage::files::SaveError) {
        // A log that can't be joined was told of with the reason when keeping a copy failed.
        let held = matches!(error, storage::files::SaveError::Held);
        if held
            && self.close_refused != Some(Unsaved::Changes)
            && matches!(self.file_error, Some((_, _, ErrorOn::Saving)))
        {
            return;
        }
        let message = self.save_failure(words::projects_autosave(error), error);
        self.report_error_on(message, ErrorOn::Saving);
    }

    /// Whether changes of an open project wait, since the log another window saved could be
    /// neither joined nor left for a copy.
    fn holds_changes_back(&self) -> bool {
        let held = |autosave: &storage::files::Autosave, project| {
            autosave.held() && autosave.unsaved(project)
        };
        self.autosave
            .as_ref()
            .is_some_and(|autosave| held(autosave, &self.project))
            || self
                .open_projects
                .iter()
                .any(|open| held(&open.autosave, &open.project))
    }

    /// Writes pending changes of every open project right away, also after joining a log
    /// another window saved in between, which a project with nothing but a draft looks for too.
    pub(crate) fn flush_autosave(&mut self) -> Result<(), storage::files::SaveError> {
        self.flush_autosave_within(std::time::Duration::ZERO)
    }

    /// Like [`Self::flush_autosave`], trying again for `patience` while another window saves.
    fn flush_autosave_within(
        &mut self,
        patience: std::time::Duration,
    ) -> Result<(), storage::files::SaveError> {
        if !self.user.stored() {
            let root = storage::layout::projects_root();
            let stored = self.user.store(&root, iced::time::Instant::now());
            self.take_user(stored);
        }
        let mut result = self.flush_open_projects(patience);
        for _ in 0..MAX_JOINS {
            if !self.receive_saves() {
                break;
            }
            result = self.flush_open_projects(patience);
        }
        if result.is_ok() && self.holds_changes_back() {
            result = Err(storage::files::SaveError::Held);
        }
        if let Err(e) = result {
            log::error!("autosave failed: {e}");
            self.report_failed_save(&e);
            return Err(e);
        }
        self.end_save_error();
        Ok(())
    }

    fn flush_open_projects(
        &mut self,
        patience: std::time::Duration,
    ) -> Result<(), storage::files::SaveError> {
        let mut result = self.autosave.as_mut().map_or(Ok(()), |a| {
            a.check_drafts();
            let flushed = a.flush_within(patience, &self.project, &self.project_view, &self.reg);
            a.compare_stored();
            a.take_given(&mut self.project);
            flushed
        });
        for open in &mut self.open_projects {
            open.autosave.check_drafts();
            let flushed =
                open.autosave
                    .flush_within(patience, &open.project, &open.view, &self.reg);
            open.autosave.compare_stored();
            open.autosave.take_given(&mut open.project);
            if result.is_ok() {
                result = flushed;
            }
        }
        self.keep_cards();
        result
    }

    /// Keeps the card of every open project whose log was just written, for the next listing.
    fn keep_cards(&mut self) {
        if let Some(autosave) = &mut self.autosave {
            keep_card(autosave, &self.project, &self.project_view, &self.reg);
        }
        for open in &mut self.open_projects {
            keep_card(&mut open.autosave, &open.project, &open.view, &self.reg);
        }
    }

    /// Tells of the old logs the last writes kept before an upgrade, and takes in the logs
    /// another window saved in place of those the open projects expected, `true` when it took
    /// in any.
    pub(crate) fn receive_saves(&mut self) -> bool {
        let mut backups = Vec::new();
        let mut changed = Vec::new();
        for autosave in self.autosaves_mut() {
            backups.extend(autosave.take_backup());
            changed.extend(autosave.take_replaced());
        }
        for backup in backups {
            self.report_error_on(upgrade_notice(&backup), ErrorOn::Notice);
        }
        let folders = storage::fs::store().take_folders();
        let (mut notices, mut errors) = (Vec::new(), Vec::new());
        for change in &folders {
            match self.follow_folder(change) {
                Ok(notice) => notices.extend(notice),
                Err(error) => errors.push(error),
            }
        }
        changed.extend(storage::fs::store().take_changed());
        let mut copies = Vec::new();
        for changed in &changed {
            let Some(folder) = changed.path.parent() else {
                continue;
            };
            if changed.path == storage::layout::host_state_path(folder) {
                self.note_host_state_replaced(folder);
                continue;
            }
            match self.take_in_stored(folder, &changed.stored) {
                Ok(copy) => copies.extend(copy),
                Err(error) => errors.push(error),
            }
        }
        if folders.is_empty() && changed.is_empty() {
            return false;
        }
        #[cfg(any(target_arch = "wasm32", debug_driver))]
        self.take_in_aside();
        self.rescan();
        if !copies.is_empty() {
            self.report_error_on(copies.join(" "), ErrorOn::Copy);
        }
        if !errors.is_empty() {
            self.report_error_on(errors.join(" "), ErrorOn::Saving);
        } else if copies.is_empty() && !notices.is_empty() {
            self.report_error_on(notices.join(" "), ErrorOn::Notice);
        }
        true
    }

    /// Follows a project folder another window moved or deleted, and what to say about it, or the
    /// error of keeping the changes to it.
    fn follow_folder(
        &mut self,
        change: &storage::fs::FolderChange,
    ) -> Result<Option<String>, String> {
        use storage::fs::FolderChange;
        let name = ui::library::project_name;
        let root = storage::layout::projects_root();
        Ok(match change {
            FolderChange::Moved { from, to } => {
                let kept = if self.project_view_of(from).is_some() {
                    " Its changes and yours are both kept."
                } else {
                    ""
                };
                self.follow_moved(from, to);
                let (from_name, to_name) = (name(from), name(to));
                Some(if from_name == to_name {
                    let collection = to.parent().filter(|dir| **dir != root);
                    let collection =
                        collection.map_or_else(|| storage::layout::PERSONAL.to_string(), name);
                    format!("Another window moved \u{201c}{from_name}\u{201d} to the collection {collection}.{kept}")
                } else {
                    format!("Another window renamed \u{201c}{from_name}\u{201d} to \u{201c}{to_name}\u{201d}.{kept}")
                })
            }
            FolderChange::Renamed { from, to } => {
                self.follow_moved(from, to);
                let (from, to) = (name(from), name(to));
                Some(format!("Another window already uses the name \u{201c}{from}\u{201d}, so this is \u{201c}{to}\u{201d}."))
            }
            FolderChange::Deleted(path) => {
                let deleted = name(path);
                match self.keep_deleted(path) {
                    Ok(Some(kept)) => {
                        let place = name_unless(&name(&kept), &deleted);
                        Some(format!("Another window deleted \u{201c}{deleted}\u{201d}. It had changes of yours, so it is kept{place}."))
                    }
                    Ok(None) => {
                        self.forget_project(path);
                        Some(format!("Another window deleted \u{201c}{deleted}\u{201d}."))
                    }
                    Err(e) => {
                        return Err(format!("Another window deleted \u{201c}{deleted}\u{201d}, and keeping your changes failed. {e}"));
                    }
                }
            }
            FolderChange::Restored { from, to } => {
                let deleted = name(from);
                let place = name_unless(&name(to), &deleted);
                Some(format!("\u{201c}{deleted}\u{201d} was deleted while another window still had changes to it, so it is back{place}."))
            }
            FolderChange::Aside(_) => None,
        })
    }

    /// Points everything that shows the project or collection folder `from` to `to`.
    fn follow_moved(&mut self, from: &std::path::Path, to: &std::path::Path) {
        let root = storage::layout::projects_root();
        let name = ui::library::project_name;
        let followed = if storage::fs::store().exists(&storage::layout::log_path(to)) {
            self.follow_project_paths(from, to);
            if let Some((_, _, autosave)) = self.open_project_mut(to) {
                // Its drafts were written beside the log at the old place.
                autosave.check_drafts();
            }
            ui::library::rename_opened(&root, from, to)
        } else {
            self.follow_collection(&name(from), &name(to));
            ui::library::follow_collection(&root, &name(from), &name(to))
        };
        if let Err(e) = followed {
            log::error!("updating the recents failed: {e}");
        }
    }

    /// Stores the open project at `path`, which another window deleted, again when this window
    /// has changes to it that the other could not know, and returns where.
    fn keep_deleted(
        &mut self,
        path: &std::path::Path,
    ) -> Result<Option<std::path::PathBuf>, storage::files::SaveError> {
        let holds_changes = self
            .open_project_mut(path)
            .is_some_and(|(project, view, autosave)| autosave.holds_changes(project, view));
        let Some((project, _)) = self.project_of(path).filter(|_| holds_changes) else {
            return Ok(None);
        };
        let target = storage::files::create_deleted_again(path, project, &self.reg)?;
        self.follow_project_copy(path, &target);
        Ok(Some(target))
    }

    /// The open project at `path`, its view and its autosave, to change them.
    pub(crate) fn open_project_mut(
        &mut self,
        path: &std::path::Path,
    ) -> Option<(
        &mut project::Project,
        &mut Arc<project::ProjectView>,
        &mut storage::files::Autosave,
    )> {
        if self.project_path() == Some(path) {
            let autosave = self.autosave.as_mut()?;
            return Some((&mut self.project, &mut self.project_view, autosave));
        }
        self.open_projects
            .iter_mut()
            .find(|p| p.autosave.path() == path)
            .map(|open| (&mut open.project, &mut open.view, &mut open.autosave))
    }

    /// Joins the log `stored`, which another window saved in the project folder `path` since this
    /// one last read or wrote it, into the open project, so the next write keeps the edits of
    /// both. A log this build can not join stays where it is and the open project is kept
    /// beside it as a copy, which the returned notice or error tells.
    fn take_in_stored(
        &mut self,
        path: &std::path::Path,
        stored: &[u8],
    ) -> Result<Option<String>, String> {
        let reg = self.reg.clone();
        let before = self.before_join(path);
        let Some((project, _, autosave)) = self.open_project_mut(path) else {
            return Ok(None);
        };
        let joined = project::Project::load(stored, &reg)
            .map_err(|e| e.to_string())
            .and_then(|loaded| {
                // An entry the merge leaves out would be lost with the next write, so try it first.
                let mut trial = project.fork_replica(project::UserId::local());
                trial
                    .merge_remote(&loaded.project, &reg)
                    .map_err(|e| e.to_string())?;
                let held: std::collections::HashSet<_> =
                    trial.log().iter().map(project::LogEntry::key).collect();
                if !loaded.project.log().iter().all(|e| held.contains(&e.key())) {
                    return Err("Some of its changes do not fit the rest of the project.".into());
                }
                project
                    .merge_remote(&loaded.project, &reg)
                    .map(|()| loaded.upgraded)
                    .map_err(|e| e.to_string())
            });
        let upgraded = match joined {
            Ok(upgraded) => upgraded,
            Err(e) => {
                log::error!("joining the project another window saved failed: {e}");
                return self.keep_as_copy(path, &e);
            }
        };
        autosave.rebase(stored, upgraded);
        // The other window listed what the user gave the project there before it saved the log.
        storage::beside::join_given(path, project);
        self.show_joined(path, before);
        Ok(None)
    }

    /// What [`Self::show_joined`] compares the open project at `path` with.
    fn before_join(&self, path: &std::path::Path) -> BeforeJoin {
        BeforeJoin {
            gone: self.gone_branches(path),
            typed: self.typed_before(path),
        }
    }

    /// Shows what was joined into the open project at `path` from another window, and says so,
    /// also of the branches gone `before` that are back.
    fn show_joined(&mut self, path: &std::path::Path, before: BeforeJoin) {
        let BeforeJoin { gone, typed } = before;
        let reg = self.reg.clone();
        let mut shown = self.shown_of(path);
        let Some((project, view, _)) = self.open_project_mut(path) else {
            return;
        };
        let before = Arc::clone(view);
        *view = Arc::new(
            project
                .create_view(&reg)
                .expect("modules of a joined project are registered"),
        );
        let missing = project.missing_attachments();
        self.request_attachments(missing);
        let told = self.tell_lost_texts(path, typed);
        shown.retain(|(data, _)| !told.contains(data));
        self.close_vanished_tabs();
        self.refresh_outdated(path, &before);
        self.look_for_session(path);
        let joined = match self.deleted_of(path, shown) {
            Some(deleted) => Some(format!("{deleted} in another window.")),
            // The notice of a typed text says it.
            None if !told.is_empty() => None,
            None => Some(
                "This project was also saved from another window. Its changes and yours are both kept."
                    .to_string(),
            ),
        };
        let mut says: Vec<_> = joined.into_iter().collect();
        says.extend(self.tell_returned_branches(path, &gone));
        says.extend(self.follow_deleted_branches(path));
        self.rescan();
        if !says.is_empty() {
            self.report_error_on(says.join(" "), ErrorOn::Notice);
        }
    }

    /// What each tab of the project at `path` shows, with its name.
    pub(crate) fn shown_of(&self, path: &std::path::Path) -> Vec<(project::DataId, String)> {
        let tabs = self.tabs.iter().filter(|tab| tab.path == path);
        tabs.map(|tab| (tab.home().1, self.tab_name(tab))).collect()
    }

    /// Which of what the tabs of the project at `path` `shown` before were deleted since, like
    /// "Bracket was deleted", `None` when all of them stay.
    pub(crate) fn deleted_of(
        &self,
        path: &std::path::Path,
        shown: Vec<(project::DataId, String)>,
    ) -> Option<String> {
        let mut closed: Vec<String> = shown
            .into_iter()
            .filter(|(data, _)| {
                let stays = |tab: &crate::tabs::Tab| tab.path == path && tab.home().1 == *data;
                !self.tabs.iter().any(stays)
            })
            .map(|(_, name)| name)
            .collect();
        closed.dedup();
        let were = if closed.len() == 1 { "was" } else { "were" };
        let names = workspace_kit::documents::and_list(&closed);
        (!closed.is_empty()).then(|| format!("{names} {were} deleted"))
    }

    /// The autosave of every open project.
    pub(crate) fn autosaves(&self) -> impl Iterator<Item = &storage::files::Autosave> {
        self.autosave
            .iter()
            .chain(self.open_projects.iter().map(|open| &open.autosave))
    }

    fn autosaves_mut(&mut self) -> impl Iterator<Item = &mut storage::files::Autosave> {
        self.autosave
            .iter_mut()
            .chain(self.open_projects.iter_mut().map(|open| &mut open.autosave))
    }

    /// Waits for the saves that run, before their folders go. What comes of them no longer
    /// matters there, and any other project tries a failed one again.
    pub(crate) fn wait_for_saves(&mut self) {
        let mut wrote = false;
        for autosave in self.autosaves_mut() {
            wrote |= matches!(autosave.wait(), Some(Ok(true)));
        }
        if wrote {
            self.end_save_error();
        }
    }

    /// The open projects with changes or drafts autosave could not store, beyond per-user state like
    /// the camera, which closing drops.
    pub(crate) fn unsaved_projects(&self) -> Vec<std::path::PathBuf> {
        let open = self.open_projects.iter();
        self.autosave
            .iter()
            .map(|autosave| (autosave, &self.project, &self.project_view))
            .chain(open.map(|open| (&open.autosave, &open.project, &open.view)))
            .filter(|(autosave, project, view)| {
                autosave.unsaved(project) || autosave.unsaved_drafts(project, view)
            })
            .map(|(autosave, ..)| autosave.path().to_path_buf())
            .collect()
    }

    /// Writes every open project whose changes autosave could not store to a new project folder
    /// beside it, as the window closes. `None` when no project has such changes, else whether
    /// every one of them was kept.
    fn keep_unsaved_as_copies(&self) -> Option<bool> {
        let unsaved = self.unsaved_projects();
        if unsaved.is_empty() {
            return None;
        }
        let mut kept = true;
        for path in unsaved {
            let Some((project, view)) = self.project_of(&path) else {
                continue;
            };
            match storage::files::create_project_folder(&copy_beside(&path), project, &self.reg) {
                Ok(target) => {
                    log::warn!(
                        "kept the changes autosave could not store in {} as {}",
                        path.display(),
                        target.display()
                    );
                    // The copy holds the newer work, so it lists before the project it is of.
                    let root = storage::layout::projects_root();
                    let now = storage::layout::now_secs();
                    if let Err(e) = ui::library::record_opened(&root, &target, now) {
                        log::error!("listing the copy first failed: {e}");
                    }
                    let drafts = self
                        .autosaves()
                        .find(|autosave| autosave.path() == path)
                        .map(|autosave| autosave.copy_at(target, project))
                        .map_or(Ok(()), |mut copy| copy.flush(project, view, &self.reg));
                    if let Err(e) = drafts {
                        log::error!("keeping the drafts of the copy failed: {e}");
                        kept = false;
                    }
                }
                Err(e) => {
                    log::error!(
                        "keeping the unsaved changes of {} failed: {e}",
                        path.display()
                    );
                    kept = false;
                }
            }
        }
        Some(kept)
    }

    /// Writes the open project at `path` to a new project folder beside it and follows it there,
    /// leaving the folder to the log another window saved, which reads with `error`. Returns the
    /// notice or the error about it.
    fn keep_as_copy(
        &mut self,
        path: &std::path::Path,
        error: &str,
    ) -> Result<Option<String>, String> {
        let Some((project, _)) = self.project_of(path) else {
            return Ok(None);
        };
        let target = storage::files::create_project_folder(&copy_beside(path), project, &self.reg)
            .map_err(|e| format!("Another window saved this project in a way this Hinagata can't join, and keeping your changes as a copy failed. {e}"))?;
        if let Some((_, _, autosave)) = self.open_project_mut(path) {
            autosave.drop_aside();
        }
        self.follow_project_copy(path, &target);
        let copy = ui::library::project_name(&target);
        Ok(Some(format!("Another window saved this project in a way this Hinagata can't join, so your changes are kept as \u{201c}{copy}\u{201d}. {error}")))
    }

    /// Ends the banner of a failed save, unless a project still waits for one that works.
    pub(crate) fn end_save_error(&mut self) {
        if self.save_waits() {
            return;
        }
        self.close_refused = None;
        self.note_saving(false);
        self.end_messages_on(&ErrorOn::Saving);
    }

    /// Notes whether saving `fails`, on the web also for the page, which says what is lost when the app stops.
    #[cfg_attr(
        not(target_arch = "wasm32"),
        allow(clippy::missing_const_for_fn, reason = "the web build tells the page")
    )]
    fn note_saving(&mut self, fails: bool) {
        if self.saving_fails != fails {
            self.saving_fails = fails;
            #[cfg(target_arch = "wasm32")]
            crate::web::tell_saving(fails);
        }
    }

    /// View of the open project at `path`.
    pub(crate) fn project_view_of(
        &self,
        path: &std::path::Path,
    ) -> Option<&Arc<project::ProjectView>> {
        if self.project_path() == Some(path) {
            return Some(&self.project_view);
        }
        self.open_projects
            .iter()
            .find(|p| p.autosave.path() == path)
            .map(|p| &p.view)
    }

    /// The model cache of the open project at `path`.
    pub(crate) fn model_cache_of(
        &self,
        path: &std::path::Path,
    ) -> Option<&Arc<model_cache::ModelCache>> {
        if self.project_path() == Some(path) {
            return Some(&self.model_cache);
        }
        self.open_projects
            .iter()
            .find(|p| p.autosave.path() == path)
            .map(|p| &p.cache)
    }

    /// The open project at `path` with its view.
    pub(crate) fn project_of(
        &self,
        path: &std::path::Path,
    ) -> Option<(&project::Project, &Arc<project::ProjectView>)> {
        if self.project_path() == Some(path) {
            return Some((&self.project, &self.project_view));
        }
        self.open_projects
            .iter()
            .find(|p| p.autosave.path() == path)
            .map(|p| (&p.project, &p.view))
    }

    /// Loads the project at `path` unless it is open already. Shows the
    /// error and returns `false` when it can not be read.
    pub(crate) fn ensure_open(&mut self, path: &std::path::Path) -> bool {
        if self.project_view_of(path).is_some() {
            return true;
        }
        let session = self.hold_session(path);
        match self.read_project(path) {
            Ok((mut project, _, stored, upgraded)) => {
                // Undo must not unwind the load itself.
                project.reset_session();
                let joined_aside = storage::files::join_aside(
                    path,
                    &mut project,
                    &self.reg,
                    &storage::files::Aside::new(),
                );
                // What waited beside the log shows once it is replayed, like what arrives later.
                project.defer_arrivals(true);
                let root = storage::layout::projects_root();
                storage::beside::read(&root, path, &mut project, &self.reg);
                let open = project
                    .open_branch_of_user(&self.reg)
                    .expect("modules of a loaded project are registered");
                project.switch_branch(open);
                // Restoring a draft can start a session, so resume before recovery.
                if let Some(released) = self.released.remove(path) {
                    if storage::fs::store().folder_id(path).ok() == Some(released.folder)
                        && storage::fs::Revision::of(&stored) == released.revision
                    {
                        project.resume_local_sessions(released.sessions);
                    }
                }
                self.preview_guards.open_branch(path, open);
                let mut kept = Vec::new();
                let mut dropped = Vec::new();
                match storage::recovery::read(path, &self.reg) {
                    Ok(read) => {
                        let read = storage::recovery::last_of_each_data(read);
                        kept.clone_from(&read);
                        let reopened = ui::recovery::reopen(
                            path,
                            &mut project,
                            &self.reg,
                            &crate::workspaces::kinds(),
                            read,
                            &mut self.preview_guards,
                        );
                        if let Err(e) = reopened {
                            self.report_file_error(e.to_string());
                            dropped = e.dropped;
                        }
                    }
                    Err(e) => {
                        log::error!("reading the kept drafts failed: {e}");
                        self.report_file_error(words::projects_draft_failed(e));
                    }
                }
                let view = Arc::new(
                    project
                        .create_view(&self.reg)
                        .expect("modules of a loaded project are registered"),
                );
                // Only later edits write back: opening alone leaves the file as is.
                let mut autosave = storage::files::Autosave::opened(
                    path.to_path_buf(),
                    &project,
                    crate::workspaces::shell_drafts,
                    &stored,
                    upgraded,
                )
                .on_threads();
                autosave.note_kept(&kept, &dropped);
                autosave.note_aside(joined_aside);
                self.request_attachments(project.missing_attachments());
                // A viewer opens a project to look at it, so only an edit says why it can't.
                let full = project
                    .write_refusal()
                    .filter(|refusal| *refusal == project::WriteRefusal::ClocksUsedUp);
                self.open_projects.push(OpenProject {
                    project,
                    view,
                    cache: self.builds.model_cache(),
                    autosave,
                    compared: false,
                });
                self.receive_attachments();
                self.join_again(path);
                if let Some(session) = session {
                    self.host_opened(path, session);
                }
                if let Some(full) = full {
                    self.report_file_error(full.to_string());
                }
                true
            }
            Err(e) => {
                log::error!("loading failed: {e}");
                self.report_file_error(words::projects_open_failed(e));
                false
            }
        }
    }

    /// Has storage read the attachments `missing` from an open project.
    pub(crate) fn request_attachments(
        &mut self,
        missing: std::collections::BTreeSet<project::AttachmentId>,
    ) {
        let root = storage::layout::projects_root();
        for id in missing {
            if self.loading_attachments.insert(id) {
                storage::layout::request_attachment(&root, id);
            }
        }
    }

    /// Stores what this session read from the large imported files of the open projects, for the
    /// next session.
    #[cfg(not(target_arch = "wasm32"))]
    fn store_reads(&self) {
        let shown = self.autosave.as_ref().map(|_| &self.project);
        let open = self.open_projects.iter().map(|open| &open.project);
        for (id, file) in shown
            .into_iter()
            .chain(open)
            .flat_map(project::Project::attachments)
        {
            let Some(read) = modeling_module::operation::import::unkept(file) else {
                continue;
            };
            let root = storage::layout::projects_root();
            workspace_kit::background::spawn_kernel_work(move || match read.to_bytes() {
                Ok(bytes) => storage::layout::store_read(&root, id, &bytes),
                Err(e) => log::warn!("{e}"),
            });
        }
    }

    /// Hands the attachments storage read since the last call to the open projects missing them.
    fn receive_attachments(&mut self) {
        let mut arrived = Vec::new();
        for blob in storage::fs::store().take_blobs() {
            let Some(id) = blob
                .path
                .file_name()
                .and_then(|name| name.to_str()?.parse::<project::AttachmentId>().ok())
            else {
                continue;
            };
            self.loading_attachments.remove(&id);
            let read = blob.read;
            match read.and_then(|stored| storage::layout::stored_attachment(&stored)) {
                Ok(bytes) => arrived.push((id, bytes, blob.beside)),
                Err(e) => log::error!("reading the attachment {id} failed: {e}"),
            }
        }
        if arrived.is_empty() {
            return;
        }
        let projects = std::iter::once((
            &mut self.project,
            &mut self.project_view,
            self.autosave.as_mut(),
        ))
        .chain(
            self.open_projects
                .iter_mut()
                .map(|open| (&mut open.project, &mut open.view, Some(&mut open.autosave))),
        );
        let mut received = Vec::new();
        for (project, view, mut autosave) in projects {
            let missing = project.missing_attachments();
            let mut inserted = std::collections::BTreeSet::new();
            for (id, bytes, kept) in arrived.iter().filter(|(id, ..)| missing.contains(id)) {
                match project.insert_attachment(*id, bytes.clone()) {
                    Ok(()) => {
                        inserted.insert(*id);
                        if let (Some(file), Some(kept)) = (project.attachment(*id), kept) {
                            file.keep_read(kept.clone());
                        }
                        if let Some(autosave) = autosave.as_deref_mut() {
                            autosave.note_stored(*id);
                        }
                    }
                    Err(e) => log::error!("the stored attachment {id} is unusable: {e}"),
                }
            }
            if !inserted.is_empty() {
                *view = Arc::new(
                    project
                        .create_view(&self.reg)
                        .expect("modules of a loaded project are registered"),
                );
                received.extend(autosave.map(|a| (a.path().to_path_buf(), inserted)));
            }
        }
        for (path, attachments) in received {
            self.refresh_importers(&path, &attachments);
        }
    }

    /// Applies the changes `record` plans against the open project at `path`,
    /// into the undo history of the data `scope`, or the project's own for `None`,
    /// and lists it anew on the Projects page.
    ///
    /// # Errors
    /// Returns [`EditProjectError`] when the project is not open, `record` fails or the project
    /// takes no change now, which the file banner then says.
    pub(crate) fn edit_project<E: std::error::Error>(
        &mut self,
        path: &std::path::Path,
        scope: Option<project::DataId>,
        record: impl FnOnce(&project::ProjectView, &mut project::ChangeBuilder) -> Result<(), E>,
    ) -> Result<(), EditProjectError<E>> {
        self.write_project(path, |project, view, reg| {
            let mut cb = project::ChangeBuilder::from(view);
            record(view, &mut cb)?;
            match scope {
                Some(scope) => project.apply_changes_in(cb, scope, reg),
                None => project.apply_changes(cb, reg),
            }
            .expect("changes planned against the current view apply");
            Ok(())
        })
    }

    /// Runs `write` on the open project at `path` with its current view, then shows what it wrote.
    pub(crate) fn write_project<E: std::error::Error>(
        &mut self,
        path: &std::path::Path,
        write: impl FnOnce(
            &mut project::Project,
            &project::ProjectView,
            &project::ModuleRegistry,
        ) -> Result<(), E>,
    ) -> Result<(), EditProjectError<E>> {
        if let Some(refusal) = self.refusal(path) {
            self.report_file_error(refusal.clone());
            return Err(EditProjectError::Refused(refusal));
        }
        let (project, view) = if self.project_path() == Some(path) {
            (&mut self.project, &mut self.project_view)
        } else if let Some(open) = self
            .open_projects
            .iter_mut()
            .find(|p| p.autosave.path() == path)
        {
            (&mut open.project, &mut open.view)
        } else {
            return Err(EditProjectError::NotOpen);
        };
        write(project, view, &self.reg).map_err(EditProjectError::Edit)?;
        *view = Arc::new(
            project
                .create_view(&self.reg)
                .expect("modules of an applied change are registered"),
        );
        self.rescan();
        self.end_answered_error();
        Ok(())
    }

    /// Steps the project-level undo history of the open project at `path`, leaving a document
    /// somebody worked in ([`Self::step_refusal`]), and lists the project anew on the
    /// Projects page.
    pub(crate) fn undo_redo_project(&mut self, path: &std::path::Path, undo: bool) {
        if let Some(refusal) = self.refusal(path) {
            self.report_file_error(refusal);
            return;
        }
        if let Some(refused) = self.step_refusal(path, undo) {
            self.show_page_notice(path, refused, None);
            return;
        }
        let (project, view) = if self.project_path() == Some(path) {
            (&mut self.project, &mut self.project_view)
        } else if let Some(open) = self
            .open_projects
            .iter_mut()
            .find(|p| p.autosave.path() == path)
        {
            (&mut open.project, &mut open.view)
        } else {
            return;
        };
        let before = Arc::clone(view);
        if undo {
            project.undo();
        } else {
            project.redo();
        }
        *view = Arc::new(
            project
                .create_view(&self.reg)
                .expect("modules of an applied change are registered"),
        );
        if undo {
            self.note_returned_drafts(path);
        }
        self.rescan();
        self.close_vanished_tabs();
        self.refresh_outdated(path, &before);
        if let Some(crate::explorer::Item::Document(selected)) = self.home.selected {
            let gone = self
                .project_view_of(path)
                .is_some_and(|view| view.open_document(selected).is_none());
            if gone {
                self.home.selected = None;
            }
        }
    }

    /// Writes and drops open projects that no tab and no page shows and no file is read for, except
    /// those holding user state back until the user of the install is stored.
    pub(crate) fn release_unused_projects(&mut self) {
        let shown = self
            .home_view
            .project_path()
            .map(std::path::Path::to_path_buf);
        let mut released = Vec::new();
        let mut index = 0;
        let mut joins = 0;
        while index < self.open_projects.len() {
            let path = self.open_projects[index].autosave.path().to_path_buf();
            let used = shown.as_ref() == Some(&path)
                || self.tabs.iter().any(|t| t.path == path)
                || self.open_projects[index].project.holds_user_state()
                || self.reads_into(&path)
                || self.sessions.holds(&path);
            let open = &mut self.open_projects[index];
            if used {
                open.compared = false;
                index += 1;
                continue;
            }
            // In the browser the look is a transaction, which would hold the project open below.
            if cfg!(not(target_arch = "wasm32")) {
                open.autosave.check_drafts();
            }
            if let Err(e) = open.autosave.flush(&open.project, &open.view, &self.reg) {
                self.report_failed_save(&e);
                index += 1;
                continue;
            }
            keep_card(&mut open.autosave, &open.project, &open.view, &self.reg);
            if !std::mem::replace(&mut open.compared, true) {
                open.autosave.compare_stored();
            }
            // A log another window saved is joined and written before the project goes.
            if joins < MAX_JOINS && self.receive_saves() {
                joins += 1;
                continue;
            }
            // In the browser another tab's log turns up only once the write lands.
            if cfg!(target_arch = "wasm32") && storage::fs::store().busy() {
                index += 1;
                continue;
            }
            let open = &self.open_projects[index];
            if open.autosave.held() && open.autosave.unsaved(&open.project) {
                self.report_failed_save(&storage::files::SaveError::Held);
                index += 1;
                continue;
            }
            if let Some(history) = Released::from_open(self.open_projects.remove(index)) {
                self.released.insert(path.clone(), history);
            }
            released.push(path);
        }
        if !released.is_empty() {
            // The write above may fall into the second of the last listing, which would keep the card.
            self.home_listing
                .projects
                .retain(|project| !released.contains(&project.path));
            self.rescan();
        }
    }

    /// Shows `message` in the file error banner, unless that same error is
    /// already showing or was dismissed.
    pub(crate) fn report_file_error(&mut self, message: String) {
        self.report_error_on(message, ErrorOn::Shell);
    }

    /// Shows `message` where `on` says. A notice tells of something that just happened, so it
    /// shows again also after the same one was dismissed.
    pub(crate) fn report_error_on(&mut self, message: String, on: ErrorOn) {
        if matches!(on, ErrorOn::Saving | ErrorOn::Lost) {
            self.note_saving(true);
        }
        // Each write fails while the storage is lost, which the user heard of already.
        if self.browser_storage.is_lost() && matches!(on, ErrorOn::Saving | ErrorOn::SlowSave) {
            return;
        }
        if on != ErrorOn::Notice
            && self
                .file_error
                .as_ref()
                .is_some_and(|(shown, _, shown_on)| *shown == message && *shown_on == on)
        {
            return;
        }
        if !self.make_way_for(&message, &on) {
            return;
        }
        self.file_error = Some((message, false, on));
    }

    /// Forgets an error dismissed before, so what the user tries again says when it fails again.
    pub(crate) fn forget_dismissed_error(&mut self) {
        let dismissed = |(_, dismissed, on): &mut (_, bool, _)| *dismissed && *on == ErrorOn::Shell;
        self.file_error.take_if(dismissed);
    }

    /// Another value whenever the log of the shown project changed, also where it got shorter.
    pub(crate) const fn log_mark(&self) -> (u64, usize) {
        (self.project.times_dropped(), self.project.log_len())
    }

    /// Shows the project page of a project folder.
    pub(crate) fn open_project_file(&mut self, path: &std::path::Path) {
        if self.ensure_open(path) {
            self.note_opened(path);
            self.navigate(crate::home::HomeView::Project {
                path: path.to_path_buf(),
                folder: None,
            });
        }
    }

    /// Offers the archive of the project at `path`: a save dialog natively, a download in the browser.
    pub(crate) fn export_project(&mut self, path: &std::path::Path) -> iced::Task<Message> {
        self.home.menu = None;
        let name = workspace_kit::ui::library::project_name(path);
        let file_name = workspace_kit::export::file_name(&name, ARCHIVE_EXTENSIONS[0]);
        let folder = self.project_folder(path);
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(target) = rfd::FileDialog::new()
                .add_filter(
                    texts::untranslated("Hinagata project"),
                    &ARCHIVE_EXTENSIONS[..1],
                )
                .set_file_name(&file_name)
                .save_file()
            {
                let target = workspace_kit::export::with_extension(target, &ARCHIVE_EXTENSIONS);
                self.export_project_to(path, folder, &target);
            }
            iced::Task::none()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let Some(contents) = self.export_contents(path, folder) else {
                return iced::Task::none();
            };
            iced::Task::perform(contents.packed(), move |(archived, left)| {
                Message::ProjectArchived(file_name, archived, left)
            })
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn export_project_to(
        &mut self,
        path: &std::path::Path,
        folder: Option<storage::fs::FolderId>,
        target: &std::path::Path,
    ) {
        let Some(contents) = self.export_contents(path, folder) else {
            return;
        };
        let (archived, left_out) = contents.archived();
        let Some(bytes) = self.finish_export(archived, left_out) else {
            return;
        };
        if let Err(e) = workspace_kit::export::files::put(target, &bytes) {
            self.report_file_error(words::projects_export_failed(
                storage::files::SaveError::from(e),
            ));
        }
    }

    /// Writes the project at `path` with its history to a new project beside it, which takes
    /// changes also where this one doesn't, and opens it.
    pub(crate) fn save_a_copy(&mut self, path: &std::path::Path) {
        self.home.menu = None;
        if !self.ensure_open(path) {
            return;
        }
        let Some((project, _)) = self.project_of(path) else {
            return;
        };
        let copy = project.editable_copy();
        // Autosave may not have stored an attachment added just before.
        let written =
            storage::files::store_attachments(&copy, &mut std::collections::BTreeSet::new())
                .and_then(|()| {
                    storage::files::create_project_folder(&copy_beside(path), &copy, &self.reg)
                });
        let target = match written {
            Ok(target) => target,
            Err(e) => {
                self.report_file_error(words::projects_copy_failed(e));
                return;
            }
        };
        // What the banner said of the project copied is not true of the copy, but a failed save
        // still is of the project, and an unstored user of the install.
        if !matches!(
            self.file_error,
            Some((_, _, ErrorOn::Saving | ErrorOn::User))
        ) {
            self.file_error = None;
        }
        self.rescan();
        self.open_project_file(&target);
    }

    /// What the project at `path` exports, with every pending change written, reporting failures.
    /// It had the folder `folder` when the user chose it.
    fn export_contents(
        &mut self,
        path: &std::path::Path,
        folder: Option<storage::fs::FolderId>,
    ) -> Option<ExportContents> {
        // Edits a closed tab left beside the log belong to the archive too. Opening the project
        // joins them, one open already looks for them here.
        if !self.ensure_open(path) {
            return None;
        }
        #[cfg(any(target_arch = "wasm32", debug_driver))]
        self.take_in_aside();
        self.flush_autosave().ok()?;
        let project_file = match storage::fs::store().read(&storage::layout::log_path(path)) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.report_file_error(words::projects_export_failed(
                    storage::files::LoadError::from(e),
                ));
                return None;
            }
        };
        // Attachment ownership and missing files below describe only our revision, and another
        // window may have put another project here.
        if folder.is_none()
            || self.project_folder(path) != folder
            || !self
                .autosaves()
                .any(|save| save.path() == path && save.matches_log(&project_file))
        {
            self.report_file_error(words::projects_export_changed().to_string());
            return None;
        }
        let (project, _) = self.project_of(path)?;
        Some(ExportContents::of(project, project_file))
    }

    /// What the project at `path` exports as this window has it, also what it could not save, and
    /// whether steps or sketches not finished yet stay out of it.
    ///
    /// One that isn't open is only read, so that it takes no memory after. `None` when nothing of
    /// it can be read.
    pub(crate) fn export_contents_at_hand(
        &self,
        path: &std::path::Path,
    ) -> Option<(ExportContents, bool)> {
        let stored = || storage::fs::store().read(&storage::layout::log_path(path));
        let serialized = |project| {
            storage::files::serialize_project(project, &self.reg)
                .inspect_err(|e| log::error!("writing {} failed: {e}", path.display()))
                .ok()
        };
        if let Some((project, view)) = self.project_of(path) {
            let branch = project.current_branch();
            let unfinished = crate::workspaces::shell_drafts(view, branch)
                .map_or(true, |drafts| !drafts.is_empty())
                || (self.autosaves().filter(|autosave| autosave.path() == path))
                    .flat_map(storage::files::Autosave::kept)
                    .any(|draft| draft.branch != branch);
            let file = serialized(project).or_else(|| stored().ok())?;
            return Some((ExportContents::of(project, file), unfinished));
        }
        let unfinished =
            (self.home_listing.project(path)).is_some_and(|card| !card.kept.is_empty());
        let contents = match self.read_project(path) {
            Ok((mut project, _, stored, _)) => {
                let joined = storage::files::join_aside(
                    path,
                    &mut project,
                    &self.reg,
                    &storage::files::Aside::new(),
                );
                let root = storage::layout::projects_root();
                storage::beside::read(&root, path, &mut project, &self.reg);
                let joined = joined.grew.then(|| serialized(&project)).flatten();
                ExportContents::of(&project, joined.unwrap_or(stored))
            }
            Err(e) => {
                log::error!("exporting {} as it is stored: {e}", path.display());
                ExportContents::unopened(stored().ok()?)
            }
        };
        Some((contents, unfinished))
    }

    /// The finished archive, reporting a failure or attachments it lacks.
    pub(crate) fn finish_export(
        &mut self,
        archived: Result<Vec<u8>, String>,
        left_out: LeftOut,
    ) -> Option<Vec<u8>> {
        match archived {
            Ok(bytes) => {
                let LeftOut { missing, foreign } = left_out;
                let notice = match (missing, foreign) {
                    (0, 0) => None,
                    (_, 0) => Some(words::projects_export_incomplete(missing)),
                    (0, _) => Some(words::projects_export_foreign(foreign)),
                    _ => Some(words::projects_export_incomplete_foreign(
                        words::projects_export_incomplete(missing),
                        foreign,
                    )),
                };
                if let Some(notice) = notice {
                    self.report_file_error(notice);
                }
                Some(bytes)
            }
            Err(e) => {
                self.report_file_error(words::projects_export_failed(e));
                None
            }
        }
    }

    /// Reads the log of a project folder, its view, the bytes it was read from and whether
    /// loading upgraded them from an older version.
    fn read_project(
        &self,
        path: &std::path::Path,
    ) -> Result<
        (project::Project, Arc<project::ProjectView>, Vec<u8>, bool),
        storage::files::LoadError,
    > {
        let stored = storage::fs::store().read(&storage::layout::log_path(path))?;
        let mut loaded =
            project::Project::load(&stored, &self.reg).map_err(storage::files::LoadError::from)?;
        self.user.write_as(&mut loaded.project);
        let view = Arc::new(loaded.project.create_view(&self.reg)?);
        Ok((loaded.project, view, stored, loaded.upgraded))
    }

    pub(crate) fn parse_project(
        &self,
        bytes: &[u8],
    ) -> Result<(project::Project, Arc<project::ProjectView>), storage::files::LoadError> {
        let mut project = storage::files::deserialize_project(bytes, &self.reg)?;
        self.user.write_as(&mut project);
        let view = Arc::new(project.create_view(&self.reg)?);
        Ok((project, view))
    }

    /// File actions and Projects-tab navigation.
    pub(crate) fn update_files(&mut self, message: &FileMessage) {
        match message {
            FileMessage::FlushProject => {
                let _ = self.flush_autosave();
            }
            FileMessage::DismissFileError => {
                self.dismiss_message();
            }
        }
    }

    /// Whether the page shows the banner of the last failed file operation.
    pub(crate) fn shows_file_error(&self) -> bool {
        self.shown_file_error().is_some()
    }

    /// Whether the file banner says that something went wrong, rather than how it went.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn shows_failure(&self) -> bool {
        let shown = self.shown_file_error();
        shown.is_some_and(|(_, on)| !matches!(on, ErrorOn::Notice))
    }

    /// The last failed file operation and what it belongs to, until closed, on the page it
    /// belongs to.
    fn shown_file_error(&self) -> Option<(&str, &ErrorOn)> {
        let Some((error, false, on)) = &self.file_error else {
            return None;
        };
        let shown = self
            .tab()
            .filter(|_| self.active_tab == crate::home::ActiveTab::Document)
            .map(crate::tabs::Tab::shown);
        if matches!(on, ErrorOn::Tab(on) if Some(on) != shown.as_ref()) {
            return None;
        }
        Some((error, on))
    }

    /// `notice` with the banner of the last failed file operation below it, on the page the
    /// failure belongs to, both in the width right of a side sheet `sheet` wide.
    pub(crate) fn notice_and_file_error<'a>(
        &'a self,
        notice: Option<iced::Element<'a, Message>>,
        sheet: f32,
    ) -> Option<iced::Element<'a, Message>> {
        let Some((error, on)) = self.shown_file_error() else {
            return notice.map(|notice| self.staying(notice));
        };
        // The message wraps before the close button, which a narrow window would squeeze out.
        let text_width = (self.window.width - sheet - BESIDE_MESSAGE).max(120.0);
        let banner = iced::widget::row![
            if matches!(on, ErrorOn::Notice | ErrorOn::Copy) {
                icara::notice_banner(error)
            } else {
                icara::error_banner(error)
            }
            .max_width(text_width),
            icara::icon_pill_button(
                icara::Icon::Close,
                Some(Message::File(FileMessage::DismissFileError))
            )
            .name(words::projects_dismiss()),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        let notice = notice.map(|notice| self.staying(notice));
        let export = (*on == ErrorOn::Lost)
            .then(|| icara::shield(crate::browser_storage::export_all_button()));
        Some(
            iced::widget::column![notice, icara::shield(banner), export]
                .spacing(8)
                .align_x(iced::Alignment::Center)
                .into(),
        )
    }

    /// The notices in `content`, which stay while the pointer or the ring is on them.
    fn staying<'a>(&self, content: iced::Element<'a, Message>) -> iced::Element<'a, Message> {
        icara::rested_on(content, self.notice_rested_on, Message::NoticeRestedOn)
    }
}

/// Width beside a file banner's message: its margins of 16, the gap and its close button.
const BESIDE_MESSAGE: f32 = 96.0;

/// What the file banner says once the log of a project was kept at `backup` before its upgrade.
fn upgrade_notice(backup: &std::path::Path) -> String {
    if cfg!(target_arch = "wasm32") {
        return words::projects_upgraded_web().into();
    }
    let folder = backup.parent().and_then(std::path::Path::parent);
    let kept = folder
        .and_then(|folder| backup.strip_prefix(folder).ok())
        .unwrap_or(backup);
    words::projects_upgraded(kept.display())
}

/// Keeps the card of `project` when `autosave` just wrote its log.
fn keep_card(
    autosave: &mut storage::files::Autosave,
    project: &project::Project,
    view: &project::ProjectView,
    reg: &project::ModuleRegistry,
) {
    if let Some(log) = autosave.take_written(project) {
        let root = storage::layout::projects_root();
        ui::library::keep_card(&root, autosave.path(), log, project, view, reg);
    }
}
