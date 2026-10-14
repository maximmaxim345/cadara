//! Importing STEP files as new documents of a project.

use crate::{App, Message};
use modeling_module::operation::import::Import;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{FolderPath, Path as DocPath};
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
            iced::Task::perform(crate::ui::upload::pick(Some(".step,.stp")), move |picked| {
                Message::StepPicked(path, folder, picked)
            })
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
        let file_name = file
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let stem = file
            .file_stem()
            .map_or_else(|| "Imported".into(), |s| s.to_string_lossy().into_owned());
        let mut created = None;
        let result = self.edit_project(path, None, |view, cb| {
            let taken: Vec<String> = view.documents().map(|d| d.name().into_owned()).collect();
            let name = std::iter::once(stem.clone())
                .chain((2..=taken.len() + 1).map(|n| format!("{stem} {n}")))
                .find(|n| !taken.contains(n))
                .expect("one more name than documents leaves one free");
            let attachment = cb.add_attachment(bytes);
            let mut doc =
                view.create_document::<ModelingModule>(cb, DocPath::in_folder(folder, &name)?);
            created = Some(doc.id);
            doc.primary_data::<ModelingModule>()
                .apply_persistent(ModelingTransaction::Create(Create {
                    id: uuid::Uuid::new_v4(),
                    before: None,
                    name: file_name.clone(),
                    operation: ModelingOperation::Import(Import {
                        attachment,
                        file_name,
                    }),
                    part_number: None,
                }));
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
