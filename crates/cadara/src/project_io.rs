//! Autosaving, opening, and importing projects.

use crate::ui;
use crate::{App, Message};
use std::sync::Arc;

/// Error editing an open project.
#[derive(Debug, thiserror::Error)]
pub enum EditProjectError<E> {
    #[error("The project is not open.")]
    NotOpen,
    #[error(transparent)]
    Edit(E),
}

/// A project loaded besides the one the App fields edit: shown on the
/// Projects tab or by a tab in the background.
pub struct OpenProject {
    pub project: project::Project,
    pub view: Arc<project::ProjectView>,
    pub autosave: ui::files::Autosave,
}

impl App {
    pub(crate) fn project_path(&self) -> Option<&std::path::Path> {
        self.autosave.as_ref().map(ui::files::Autosave::path)
    }

    /// Rescans the projects root for the Projects tab.
    pub(crate) fn rescan(&mut self) {
        self.home_listing =
            ui::library::scan(&ui::library::projects_root(), &self.reg, &self.home_listing);
        let latest: Vec<project::DocumentId> = self
            .home_listing
            .projects
            .iter()
            .filter_map(|p| p.last_edited().map(|d| d.id))
            .collect();
        self.load_thumbnails(latest);
    }

    /// Moves the project at `path` to the front of the recents.
    pub(crate) fn note_opened(&mut self, path: &std::path::Path) {
        let now = ui::library::now_secs();
        if let Err(e) = ui::library::record_opened(&ui::library::projects_root(), path, now) {
            log::error!("recording the opened project failed: {e}");
        }
        self.rescan();
    }

    /// Moves `document` to the front of the recent documents.
    pub(crate) fn note_document_opened(
        &mut self,
        path: &std::path::Path,
        document: project::DocumentId,
    ) {
        let now = ui::library::now_secs();
        let root = ui::library::projects_root();
        if let Err(e) = ui::library::record_document_opened(&root, path, document, now) {
            log::error!("recording the opened document failed: {e}");
        }
        self.rescan();
    }

    /// Writes pending changes, then closes the window. A failed write keeps
    /// it open with the error showing, and closing again closes anyway.
    pub(crate) fn close_window(&mut self, window: iced::window::Id) -> iced::Task<Message> {
        let error_showing = matches!(self.file_error, Some((_, false)));
        if self.flush_autosave().is_err() && !error_showing {
            if let Some((_, dismissed)) = &mut self.file_error {
                *dismissed = false;
            }
            return iced::Task::none();
        }
        iced::window::close(window)
    }

    /// Autosaves every open project once its changes settle.
    pub(crate) fn poll_autosave(&mut self) {
        let now = iced::time::Instant::now();
        let mut results: Vec<Result<(), ui::files::SaveError>> = Vec::new();
        if let Some(autosave) = &mut self.autosave {
            results.extend(autosave.poll(&self.project, now));
        }
        for open in &mut self.open_projects {
            results.extend(open.autosave.poll(&open.project, now));
        }
        for result in results {
            match result {
                Ok(()) => self.file_error = None,
                Err(e) => {
                    log::error!("autosave failed: {e}");
                    self.report_file_error(format!("Autosave failed, retrying. {e}"));
                }
            }
        }
        match ui::storage::poll_writes() {
            Some(Ok(())) => self.file_error = None,
            Some(Err(message)) => self.report_file_error(message),
            None => {}
        }
    }

    /// Writes pending changes of every open project right away.
    pub(crate) fn flush_autosave(&mut self) -> Result<(), ui::files::SaveError> {
        let mut result = self
            .autosave
            .as_mut()
            .map_or(Ok(()), |a| a.flush(&self.project));
        for open in &mut self.open_projects {
            let flushed = open.autosave.flush(&open.project);
            if result.is_ok() {
                result = flushed;
            }
        }
        if let Err(e) = result {
            log::error!("autosave failed: {e}");
            self.report_file_error(format!("Autosave failed. {e}"));
            return Err(e);
        }
        self.file_error = None;
        Ok(())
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
        match self.read_project(path) {
            Ok((mut project, view)) => {
                // Undo must not unwind the load itself.
                project.reset_session();
                // Only later edits write back: opening alone leaves the file as is.
                let autosave = ui::files::Autosave::new(path.to_path_buf(), &project);
                self.open_projects.push(OpenProject {
                    project,
                    view,
                    autosave,
                });
                true
            }
            Err(e) => {
                log::error!("loading failed: {e}");
                self.report_file_error(format!("Opening failed. {e}"));
                false
            }
        }
    }

    /// Applies the changes `record` plans against the open project at `path`,
    /// into the undo history of `document`, or the project's own for `None`.
    ///
    /// # Errors
    /// Returns [`EditProjectError`] when the project is not open or `record` fails.
    pub(crate) fn edit_project<E: std::error::Error>(
        &mut self,
        path: &std::path::Path,
        document: Option<project::DocumentId>,
        record: impl FnOnce(&project::ProjectView, &mut project::ChangeBuilder) -> Result<(), E>,
    ) -> Result<(), EditProjectError<E>> {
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
        let mut cb = project::ChangeBuilder::from(view.as_ref());
        record(view, &mut cb).map_err(EditProjectError::Edit)?;
        match document {
            Some(document) => project.apply_changes_in(cb, document, &self.reg),
            None => project.apply_changes(cb, &self.reg),
        }
        .expect("changes planned against the current view apply");
        *view = Arc::new(
            project
                .create_view(&self.reg)
                .expect("modules of an applied change are registered"),
        );
        Ok(())
    }

    /// Steps the project-level undo history of the open project at `path`.
    pub(crate) fn undo_redo_project(&mut self, path: &std::path::Path, undo: bool) {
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
        self.close_vanished_tabs();
    }

    /// Writes and drops open projects that no tab and no page shows.
    pub(crate) fn release_unused_projects(&mut self) {
        let shown = self
            .home_view
            .project_path()
            .map(std::path::Path::to_path_buf);
        let mut index = 0;
        while index < self.open_projects.len() {
            let path = self.open_projects[index].autosave.path().to_path_buf();
            let used = shown.as_ref() == Some(&path) || self.tabs.iter().any(|t| t.path == path);
            if used {
                index += 1;
                continue;
            }
            let open = &mut self.open_projects[index];
            if let Err(e) = open.autosave.flush(&open.project) {
                self.report_file_error(format!("Autosave failed. {e}"));
                index += 1;
                continue;
            }
            self.open_projects.remove(index);
        }
    }

    /// Shows `message` in the file error banner, unless that same error is
    /// already showing or was dismissed.
    pub(crate) fn report_file_error(&mut self, message: String) {
        if self
            .file_error
            .as_ref()
            .is_some_and(|(shown, _)| *shown == message)
        {
            return;
        }
        self.file_error = Some((message, false));
    }

    /// Shows the project page of a project file.
    pub(crate) fn open_project_file(&mut self, path: &std::path::Path) {
        if self.ensure_open(path) {
            self.note_opened(path);
            self.navigate(crate::home::HomeView::Project {
                path: path.to_path_buf(),
                folder: None,
            });
        }
    }

    /// Copies a picked project file into the projects root and opens it.
    pub(crate) fn import_project(&mut self) -> iced::Task<Message> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(source) = rfd::FileDialog::new()
                .add_filter("CADara project", &["cadara"])
                .pick_file()
            else {
                return iced::Task::none();
            };
            match ui::storage::read(&source) {
                Ok(bytes) => self.import_project_bytes(&source, &bytes),
                Err(e) => {
                    self.report_file_error(format!(
                        "Import failed. {}",
                        ui::files::LoadError::from(e)
                    ));
                }
            }
            iced::Task::none()
        }
        #[cfg(target_arch = "wasm32")]
        iced::Task::perform(ui::upload::pick(), Message::ProjectPicked)
    }

    /// Offers a copy of the project file at `path`: a save dialog natively, a download in the browser.
    pub(crate) fn export_project(&mut self, path: &std::path::Path) {
        self.home.menu = None;
        let file_name = format!("{}.cadara", crate::home::project_name(path));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(target) = rfd::FileDialog::new()
                .add_filter("CADara project", &["cadara"])
                .set_file_name(&file_name)
                .save_file()
            else {
                return;
            };
            self.export_project_to(path, &target);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(bytes) = self.saved_project_bytes(path) {
            ui::download::offer(&file_name, &bytes);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn export_project_to(&mut self, path: &std::path::Path, target: &std::path::Path) {
        let Some(bytes) = self.saved_project_bytes(path) else {
            return;
        };
        if let Err(e) = std::fs::write(target, bytes) {
            self.report_file_error(format!("Export failed. {}", ui::files::SaveError::from(e)));
        }
    }

    /// The project file at `path` with every pending change written, reporting failures.
    fn saved_project_bytes(&mut self, path: &std::path::Path) -> Option<Vec<u8>> {
        self.flush_autosave().ok()?;
        match ui::storage::read(path) {
            Ok(bytes) => Some(bytes),
            Err(e) => {
                self.report_file_error(format!("Export failed. {}", ui::files::LoadError::from(e)));
                None
            }
        }
    }

    /// Stores the bytes of the picked project file `name` as a new project and opens it.
    pub(crate) fn import_project_bytes(&mut self, name: &std::path::Path, bytes: &[u8]) {
        let project = match self.parse_project(bytes) {
            Ok((project, _)) => project,
            Err(e) => {
                self.report_file_error(format!("Import failed. {e}"));
                return;
            }
        };
        let stem = name
            .file_stem()
            .map_or_else(|| "Imported".into(), |s| s.to_string_lossy().into_owned());
        let root = ui::library::projects_root();
        let target = ui::library::free_project_path(&root, &stem);
        if let Err(e) = ui::storage::create_dir_all(&root)
            .map_err(ui::files::SaveError::from)
            .and_then(|()| ui::files::write_project(&target, &project))
        {
            self.report_file_error(format!("Import failed. {e}"));
            return;
        }
        self.rescan();
        self.open_project_file(&target);
    }

    /// Reads a project file and its view.
    fn read_project(
        &self,
        path: &std::path::Path,
    ) -> Result<(project::Project, Arc<project::ProjectView>), ui::files::LoadError> {
        self.parse_project(&ui::storage::read(path)?)
    }

    fn parse_project(
        &self,
        bytes: &[u8],
    ) -> Result<(project::Project, Arc<project::ProjectView>), ui::files::LoadError> {
        let project = ui::files::deserialize_project(bytes, &self.reg)?;
        let view = Arc::new(project.create_view(&self.reg)?);
        Ok((project, view))
    }

    /// File actions and Projects-tab navigation.
    pub(crate) fn update_files(&mut self, message: &Message) {
        match message {
            Message::FlushProject => {
                let _ = self.flush_autosave();
            }
            Message::DismissFileError => {
                if let Some((_, dismissed)) = &mut self.file_error {
                    *dismissed = true;
                }
            }
            _ => {}
        }
    }

    /// Bottom-centered notice of the last failed file operation.
    pub(crate) fn file_error_banner(&self) -> Option<iced::Element<'_, Message>> {
        let Some((error, false)) = &self.file_error else {
            return None;
        };
        let banner = iced::widget::row![
            icara::error_banner(error.as_str()),
            icara::pill_button("\u{2715}", Some(Message::DismissFileError)),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        Some(
            iced::widget::container(icara::shield(banner))
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Bottom)
                .padding(16)
                .into(),
        )
    }
}
