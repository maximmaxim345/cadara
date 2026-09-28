//! Autosaving, opening, importing, and exporting projects.

use crate::ui;
use crate::{App, Message};
#[cfg(not(target_arch = "wasm32"))]
use modeling_module::session_data::SessionChange;
#[cfg(not(target_arch = "wasm32"))]
use modeling_module::ModelingModule;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

impl App {
    pub(crate) fn project_path(&self) -> Option<&std::path::Path> {
        self.autosave.as_ref().map(ui::files::Autosave::path)
    }

    /// Rescans the projects root for the Projects tab.
    pub(crate) fn rescan(&mut self) {
        self.home_listing =
            ui::library::scan(&ui::library::projects_root(), &self.reg, &self.home_listing);
    }

    /// Moves the project at `path` to the front of the recents.
    pub(crate) fn note_opened(&mut self, path: &std::path::Path) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let now = ui::library::epoch_secs(std::time::SystemTime::now());
            if let Err(e) = ui::library::record_opened(&ui::library::projects_root(), path, now) {
                log::error!("recording the opened project failed: {e}");
            }
            self.rescan();
        }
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

    /// Autosaves the opened project once its changes settle.
    pub(crate) fn poll_autosave(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(autosave) = &mut self.autosave else {
                return;
            };
            match autosave.poll(&self.project, std::time::Instant::now()) {
                None => {}
                Some(Ok(())) => self.file_error = None,
                Some(Err(e)) => {
                    log::error!("autosave failed: {e}");
                    self.report_file_error(format!("Autosave failed, retrying. {e}"));
                }
            }
        }
    }

    /// Writes pending changes of the opened project right away.
    pub(crate) fn flush_autosave(&mut self) -> Result<(), ui::files::SaveError> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(autosave) = &mut self.autosave {
            if let Err(e) = autosave.flush(&self.project) {
                log::error!("autosave failed: {e}");
                self.report_file_error(format!("Autosave failed. {e}"));
                return Err(e);
            }
            self.file_error = None;
        }
        Ok(())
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

    /// Opens a project file and shows its overview. Keeps the current
    /// project when its pending changes cannot be written first.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_project_file(&mut self, path: &std::path::Path) {
        if self.flush_autosave().is_err() {
            return;
        }
        match self.try_load(path) {
            Ok(()) => {
                self.note_opened(path);
                self.home_view = crate::home::HomeView::ProjectOverview;
            }
            Err(e) => {
                log::error!("loading failed: {e}");
                self.report_file_error(format!("Opening failed. {e}"));
            }
        }
    }

    /// Copies a picked project file into the projects root and opens it.
    pub(crate) fn import_project(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.flush_autosave().is_err() {
                return;
            }
            let Some(source) = rfd::FileDialog::new()
                .add_filter("CADara project", &["cadara"])
                .pick_file()
            else {
                return;
            };
            let project = match self.read_project(&source) {
                Ok((project, _, _)) => project,
                Err(e) => {
                    self.report_file_error(format!("Import failed. {e}"));
                    return;
                }
            };
            let root = ui::library::projects_root();
            let stem = source
                .file_stem()
                .map_or_else(|| "Imported".into(), |s| s.to_string_lossy().into_owned());
            let target = ui::library::free_project_path(&root, &stem);
            if let Err(e) = std::fs::create_dir_all(&root)
                .map_err(ui::files::SaveError::from)
                .and_then(|()| ui::files::write_project(&target, &project))
            {
                self.report_file_error(format!("Import failed. {e}"));
                return;
            }
            self.rescan();
            self.open_project_file(&target);
        }
    }

    /// Reads a project file, its view, and the modeling data it opens on.
    #[cfg(not(target_arch = "wasm32"))]
    fn read_project(
        &self,
        path: &std::path::Path,
    ) -> Result<(project::Project, Arc<project::ProjectView>, project::DataId), ui::files::LoadError>
    {
        let bytes = std::fs::read(path)?;
        let project = ui::files::deserialize_project(&bytes, &self.reg)?;
        let view = Arc::new(project.create_view(&self.reg).unwrap());
        // The first ModelingModule data becomes the edited model.
        let data_uuid = view
            .open_data_by_type::<ModelingModule>()
            .next()
            .map(|d| d.id)
            .ok_or(ui::files::LoadError::NoPart)?;
        Ok((project, view, data_uuid))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn try_load(&mut self, path: &std::path::Path) -> Result<(), ui::files::LoadError> {
        let (mut project, view, data_uuid) = self.read_project(path)?;
        // Undo must not unwind the load itself.
        project.reset_session();
        self.project = project;
        self.document_id = view
            .documents()
            .find(|d| d.open_data_by_id::<ModelingModule>(data_uuid).is_some())
            .map_or(self.document_id, |d| d.id);
        self.project_view = view;
        self.data_uuid = data_uuid;
        self.selected_step = None;
        self.edge_pick_for = None;
        self.region_pick_for = None;
        self.assembly_data = None;
        // The viewport plugin binds one data id: rebind it to the loaded
        // project's data.
        self.rebuild_viewport();
        // Leave any sketch mode from the previous project.
        self.commit(|data, cb| {
            data.apply_session(SessionChange::LeaveSketch, cb);
        });
        // Only later edits write back: opening alone leaves the file as is.
        self.autosave = Some(ui::files::Autosave::new(path.to_path_buf(), &self.project));
        Ok(())
    }

    /// Exports the current body as a STEP file (native only).
    pub(crate) fn export_step(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("STEP", &["step", "stp"])
                .save_file()
            else {
                return;
            };
            let Some(data) = self
                .project_view
                .open_data_by_id::<ModelingModule>(self.data_uuid)
            else {
                return;
            };
            let shape = data.persistent.shape();
            match path.to_str().map(|p| shape.write_step(p)) {
                Some(Ok(())) => {}
                Some(Err(e)) => log::error!("STEP export failed: {e}"),
                None => log::error!("STEP export failed: invalid path"),
            }
        }
    }
}
