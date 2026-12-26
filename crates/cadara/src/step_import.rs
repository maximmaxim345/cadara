//! Importing STEP files as new documents of a project.

use crate::{App, Message};
use model_io::step_import;
use project::FolderPath;
use std::path::Path;

impl App {
    /// Asks for a STEP file to import into `folder` of the project at `path`.
    pub(crate) fn pick_step(&mut self, path: &Path, folder: &FolderPath) -> iced::Task<Message> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(source) = rfd::FileDialog::new()
                .add_filter("STEP", &["step", "stp", "STEP", "STP"])
                .pick_file()
            else {
                return iced::Task::none();
            };
            match std::fs::read(&source) {
                Ok(bytes) => self.import_step(path, folder, &source, bytes),
                Err(e) => self.report_file_error(format!("Import failed. {e}")),
            }
            iced::Task::none()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let (path, folder) = (path.to_path_buf(), folder.clone());
            iced::Task::perform(
                workspace_kit::ui::upload::pick(Some(".step,.stp")),
                move |picked| Message::StepPicked(path, folder, picked),
            )
        }
    }

    /// Creates a document named after `file` in `folder` of the project at
    /// `path`, whose Import step holds `bytes`, and opens it.
    pub(crate) fn import_step(
        &mut self,
        path: &Path,
        folder: &FolderPath,
        file: &Path,
        bytes: Vec<u8>,
    ) {
        let mut created = None;
        let length = self.new_document_length;
        let result = self.edit_project(path, None, |view, cb| {
            let id = step_import::add_document(view, cb, folder, file, bytes, length)?;
            created = Some(id);
            Ok::<(), project::PathCreationError>(())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Importing the STEP file failed. {e}"));
        }
        if let FolderPath::Path(folder) = folder {
            self.home
                .expanded
                .insert((path.to_path_buf(), folder.clone()));
        }
        if let Some(id) = created {
            self.open_tab(path, id);
        }
    }
}
