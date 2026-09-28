//! Saving, opening, and exporting projects.

#[cfg(not(target_arch = "wasm32"))]
use crate::ui;
use crate::App;
#[cfg(not(target_arch = "wasm32"))]
use modeling_module::session_data::SessionChange;
#[cfg(not(target_arch = "wasm32"))]
use modeling_module::ModelingModule;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

impl App {
    /// Saves the project through a blocking native dialog.
    // ponytail: blocking dialog, switch to rfd async + iced Task if it bothers
    pub(crate) fn save_project(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // A project loaded from or already saved to a file writes back
            // in place, only unsaved projects ask where to go.
            let path = if let Some(path) = &self.project_path {
                path.clone()
            } else {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("CADara project", &["cadara"])
                    .save_file()
                else {
                    return;
                };
                self.project_path = Some(path.clone());
                path
            };
            match ui::files::serialize_project(&self.project) {
                Ok(bytes) => {
                    if let Err(e) = std::fs::write(&path, bytes) {
                        log::error!("saving failed: {e}");
                    }
                }
                Err(e) => log::error!("serialization failed: {e}"),
            }
        }
    }

    /// Opens a project through a blocking native dialog. Failures log and
    /// leave the current project untouched.
    pub(crate) fn open_project(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("CADara project", &["cadara"])
                .pick_file()
            else {
                return;
            };
            match self.try_load(&path) {
                Ok(()) => {}
                Err(e) => log::error!("loading failed: {e}"),
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn try_load(&mut self, path: &std::path::Path) -> Result<(), ui::files::LoadError> {
        let bytes = std::fs::read(path)?;
        let mut project = ui::files::deserialize_project(&bytes, &self.reg)?;
        // Undo must not unwind the load itself.
        project.reset_session();
        let view = Arc::new(project.create_view(&self.reg).unwrap());
        // The first ModelingModule data becomes the edited model.
        let data_uuid = view
            .open_data_by_type::<ModelingModule>()
            .next()
            .map(|d| d.id)
            .expect("a CADara project holds one modeling data");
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
        self.project_path = Some(path.to_path_buf());
        self.assembly_data = None;
        // The viewport plugin binds one data id: rebind it to the loaded
        // project's data.
        self.rebuild_viewport();
        // Leave any sketch mode from the previous project.
        self.commit(|data, cb| {
            data.apply_session(SessionChange::LeaveSketch, cb);
        });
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
