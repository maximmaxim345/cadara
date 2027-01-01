//! Importing STEP and STL files as new documents of a project, or into an open one: as a step of a Part,
//! or as documents placed in an Assembly. A file is read away from the drawing thread first
//! (natively on a thread, on the web in the worker of its project), under a notice that counts it
//! and stops it, and the project changes only once it is read. A file with several parts asks
//! first whether to import them as an Assembly (`step_dialog.rs`), except into a Part, and an STL
//! file asks for its unit.

use crate::home::ActiveTab;
use crate::project_io::ErrorOn;
use crate::step_dialog::{StepImport, StepImportMessage};
use crate::undo::{notice_panel, notice_text};
use crate::{App, Message};
use assembly_module::AssemblyModule;
use iced::time::Instant;
use model_io::step_import;
use modeling_module::expression::LengthUnit;
use modeling_module::operation::import::Outline;
use modeling_module::placement::Placement;
use modeling_module::step_error::ImportError;
use modeling_module::ModelingModule;
use project::{
    ChangeBuilder, DataId, DocumentId, FolderPath, ModuleId, Path as DocPath, PathCreationError,
    ProjectView,
};
use std::path::{Path, PathBuf};
use uuid::Uuid;
use workspace_kit::picked_file::SHOW_AFTER;
use workspace_kit::step_file::{self, Reading, StepFile};
use workspace_kit::view_frame;

/// A picked file and where it is imported.
pub struct StepTarget {
    /// The project the file is imported into, and where in it.
    pub project: PathBuf,
    pub place: Place,
    /// The picked file, which names the document and its step.
    pub file: PathBuf,
}

/// Where in a project a file is imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// As new documents in the folder.
    Folder(FolderPath),
    /// Into the Part or Assembly holding the data.
    Document(DataId),
    /// In place of the file the Assembly holding the data was imported from.
    Replace(DataId),
}

impl Place {
    /// The data of the open document it goes to, `None` for a folder.
    pub const fn data(&self) -> Option<DataId> {
        match self {
            Self::Folder(_) => None,
            Self::Document(data) | Self::Replace(data) => Some(*data),
        }
    }
}

/// A file being read for its import.
pub struct StepRead {
    id: Uuid,
    target: StepTarget,
    since: Instant,
    reading: Reading,
}

/// A read file waiting for the Assembly it goes into to be built, to be placed beside its parts.
pub struct StepPlacing {
    target: StepTarget,
    file: StepFile,
    as_assembly: bool,
}

impl StepTarget {
    pub fn file_name(&self) -> String {
        self.file
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    }
}

/// Records the documents `file` becomes in `folder`, which show lengths in `length`, returning the
/// one placing or holding all of it.
fn add_documents(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    folder: &FolderPath,
    name: &Path,
    file: StepFile,
    as_assembly: bool,
    length: LengthUnit,
) -> Result<(DocumentId, DataId), PathCreationError> {
    let StepFile { contents, outline } = file;
    if as_assembly {
        step_import::add_assembly(view, cb, folder, name, contents, &outline, length)
    } else {
        step_import::add_document(view, cb, folder, name, contents, outline.format, length)
    }
}

impl App {
    /// Asks for a STEP or STL file to import at `place` of the project at `path`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn pick_step(&mut self, path: &Path, place: Place) -> iced::Task<Message> {
        if let Some(file) = step_file::pick() {
            self.read_step(path, place, &file);
        }
        iced::Task::none()
    }

    /// Asks for a STEP or STL file to import at `place` of the project at `path`.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn pick_step(&mut self, path: &Path, place: Place) -> iced::Task<Message> {
        let path = path.to_path_buf();
        iced::Task::perform(step_file::pick(), move |picked| {
            Message::StepPicked(path, place, picked)
        })
    }

    /// Reads `file` for its import at `place` of the project at `path`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn read_step(&mut self, path: &Path, place: Place, file: &Path) {
        let reading = Reading::start(file.to_path_buf());
        self.note_read(path, place, file, reading);
    }

    /// Reads the `bytes` of `file` for its import at `place` of the project at `path`.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn read_step(&mut self, path: &Path, place: Place, file: &Path, bytes: Vec<u8>) {
        let Some(cache) = self.model_cache_of(path).map(std::sync::Arc::clone) else {
            return;
        };
        self.note_read(path, place, file, Reading::start(cache, bytes));
    }

    fn note_read(&mut self, path: &Path, place: Place, file: &Path, reading: Reading) {
        self.step_reads.push(StepRead {
            id: Uuid::new_v4(),
            target: StepTarget {
                project: path.to_path_buf(),
                place,
                file: file.to_path_buf(),
            },
            since: Instant::now(),
            reading,
        });
    }

    /// Imports the files that are read by now, or asks how to.
    pub(crate) fn poll_step_reads(&mut self) {
        for placing in std::mem::take(&mut self.step_placings) {
            self.import_step(placing.target, placing.file, placing.as_assembly);
        }
        let mut index = 0;
        while let Some(read) = self.step_reads.get(index) {
            let Some(outcome) = read.reading.take_outcome() else {
                index += 1;
                continue;
            };
            let target = self.step_reads.remove(index).target;
            match outcome {
                Ok(file)
                    if matches!(target.place, Place::Replace(_))
                        && !file.outline.format.is_step() =>
                {
                    self.report_file_error(format!(
                        "{} can't be used. Pick a STEP file, an STL file holds no assembly.",
                        target.file_name()
                    ));
                }
                Ok(file) if matches!(target.place, Place::Replace(_)) => {
                    self.ask_file_replace(target, file);
                }
                Ok(file) if !file.outline.format.is_step() => {
                    self.ask_step_import(StepImport::without_unit(target, file));
                }
                Ok(file) if self.asks_how(&target, &file.outline) => {
                    self.ask_step_import(StepImport::new(target, file));
                }
                Ok(file) if file.outline.bodies == 0 => {
                    let e = ImportError::Numbers;
                    self.report_file_error(format!("Importing {} failed. {e}", target.file_name()));
                }
                Ok(file) => self.import_step(target, file, false),
                Err(e) if matches!(target.place, Place::Replace(_)) => {
                    self.report_file_error(format!("{} can't be used. {e}", target.file_name()));
                }
                Err(e) => {
                    self.report_file_error(format!("Importing {} failed. {e}", target.file_name()));
                }
            }
        }
    }

    pub(crate) fn stop_step_read(&mut self, id: Uuid) {
        self.step_reads.retain(|read| read.id != id);
    }

    #[cfg(debug_driver)]
    pub(crate) fn oldest_step_read(&self) -> Option<Uuid> {
        self.step_reads.first().map(|read| read.id)
    }

    pub(crate) fn stop_step_reads_into(&mut self, project: &Path) {
        self.step_reads
            .retain(|read| read.target.project != project);
        self.step_imports
            .retain(|import| import.target.project != project);
        self.step_placings
            .retain(|placing| placing.target.project != project);
    }

    /// Whether a file is read or asked about for the project at `path`, which keeps it open.
    pub(crate) fn reads_into(&self, path: &Path) -> bool {
        let reads = self.step_reads.iter().map(|read| &read.target);
        let asked = self.step_imports.iter().map(|import| &import.target);
        let placed = self.step_placings.iter().map(|placing| &placing.target);
        reads
            .chain(asked)
            .chain(placed)
            .any(|target| target.project == path)
    }

    /// Where the files being read or waiting for an answer go.
    fn step_targets(&mut self) -> impl Iterator<Item = &mut StepTarget> {
        let reads = self.step_reads.iter_mut().map(|read| &mut read.target);
        let asked = self
            .step_imports
            .iter_mut()
            .map(|import| &mut import.target);
        let placed = self
            .step_placings
            .iter_mut()
            .map(|placing| &mut placing.target);
        reads.chain(asked).chain(placed)
    }

    /// Follows a project moved from `from` to `to` with the files read for it.
    pub(crate) fn move_step_reads(&mut self, from: &Path, to: &Path) {
        for target in self.step_targets() {
            if target.project == from {
                target.project = to.to_path_buf();
            }
        }
    }

    /// Follows a folder of `project` moved from `from` to `to` with the files read into it.
    pub(crate) fn move_step_folder(&mut self, project: &Path, from: &DocPath, to: &DocPath) {
        for target in self
            .step_targets()
            .filter(|target| target.project == project)
        {
            if let Place::Folder(FolderPath::Path(folder)) = &mut target.place {
                if let Some(moved) = folder.rebased(from, to) {
                    *folder = moved;
                }
            }
        }
    }

    /// Whether the parts of the file may become documents of their own, which a Part can't hold.
    /// Also asked for a single one that has no shape where the file places it.
    fn asks_how(&self, target: &StepTarget, outline: &Outline) -> bool {
        !self.goes_into_part(target)
            && (outline.bodies == 0 || step_import::counts(outline).placed > 1)
    }

    /// Whether the file becomes a step of an open Part.
    pub(crate) fn goes_into_part(&self, target: &StepTarget) -> bool {
        matches!(target.place, Place::Document(data)
            if self.module_at(target, data) == Some(ModuleId::from_module::<ModelingModule>()))
    }

    fn module_at(&self, target: &StepTarget, data: DataId) -> Option<ModuleId> {
        self.project_view_of(&target.project)?.module_of(data)
    }

    /// Imports the file read for `target`, as an Assembly with its parts for `as_assembly`.
    pub(crate) fn import_step(&mut self, target: StepTarget, file: StepFile, as_assembly: bool) {
        match &target.place {
            Place::Folder(folder) => self.import_new(&target, folder, file, as_assembly),
            Place::Document(data) if self.scene_builds(&target, *data) => {
                self.step_placings.push(StepPlacing {
                    target,
                    file,
                    as_assembly,
                });
            }
            Place::Document(data) => self.import_into(&target, *data, file, as_assembly),
            Place::Replace(_) => {}
        }
    }

    /// Whether the Assembly `data` still builds, starting its build when nothing asked for it yet.
    fn scene_builds(&self, target: &StepTarget, data: DataId) -> bool {
        if self.module_at(target, data) != Some(ModuleId::from_module::<AssemblyModule>()) {
            return false;
        }
        let project = self
            .model_cache_of(&target.project)
            .zip(self.project_view_of(&target.project));
        project.is_some_and(|(cache, view)| {
            let _ = cache.built_ready(view, data);
            cache.building(data)
        })
    }

    /// Imports `file` as new documents in `folder` and opens them, unless the user went elsewhere
    /// meanwhile.
    fn import_new(
        &mut self,
        target: &StepTarget,
        folder: &FolderPath,
        file: StepFile,
        as_assembly: bool,
    ) {
        let mut created = None;
        let length = self.new_document_length;
        let result = self.edit_project(&target.project, None, |view, cb| {
            created = Some(add_documents(
                view,
                cb,
                folder,
                &target.file,
                file,
                as_assembly,
                length,
            )?);
            Ok::<(), PathCreationError>(())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Importing the file failed. {e}"));
        }
        if let FolderPath::Path(folder) = folder {
            self.home
                .expanded
                .insert((target.project.clone(), folder.clone()));
        }
        let Some((document, _)) = created else {
            return;
        };
        let stayed = self.active_tab == ActiveTab::Projects
            && self.home_view.project_path() == Some(target.project.as_path())
            // Opening the tab would end a question with what was typed for it.
            && self.copy_dialog.is_none()
            && self.delete_answer().is_none();
        if stayed {
            self.open_tab(&target.project, document);
        } else {
            let project = workspace_kit::ui::library::project_name(&target.project);
            self.tell_imported(target, &project);
        }
    }

    fn tell_imported(&mut self, target: &StepTarget, into: &str) {
        self.report_error_on(
            format!("{} was imported into {into}.", target.file_name()),
            ErrorOn::Notice,
        );
    }

    /// Imports `file` into the Part or Assembly holding `data`, as one entry of its undo history.
    fn import_into(
        &mut self,
        target: &StepTarget,
        data: DataId,
        file: StepFile,
        as_assembly: bool,
    ) {
        let owner = self.project_view_of(&target.project).and_then(|view| {
            let document = view.open_document(view.owner_of(data)?)?;
            Some((
                document.name().into_owned(),
                step_import::folder_of(view, data)?,
            ))
        });
        let Some((name, folder)) = owner else {
            self.report_file_error(format!(
                "{} was not imported, its document was deleted.",
                target.file_name()
            ));
            return;
        };
        let into_part =
            self.module_at(target, data) == Some(ModuleId::from_module::<ModelingModule>());
        let placement = if into_part {
            Placement::default()
        } else {
            self.model_beside(target, data, file.outline.corner)
        };
        let length = self.new_document_length;
        let result = self.edit_project(&target.project, Some(data), |view, cb| {
            if into_part {
                let StepFile { contents, outline } = file;
                step_import::add_step(view, cb, data, &target.file, contents, outline.format);
            } else {
                let (_, source) =
                    add_documents(view, cb, &folder, &target.file, file, as_assembly, length)?;
                step_import::add_instance(view, cb, data, source, placement);
            }
            Ok::<(), PathCreationError>(())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Importing the file failed. {e}"));
            return;
        }
        if self.shows_data(&target.project, data) {
            self.import_fit = Some(data);
        } else {
            self.tell_imported(target, &name);
        }
    }

    /// Where a part whose box starts at `corner` goes in the Assembly `data`.
    fn model_beside(&self, target: &StepTarget, data: DataId, corner: [f64; 3]) -> Placement {
        let scene = self
            .model_cache_of(&target.project)
            .zip(self.project_view_of(&target.project))
            .and_then(|(cache, view)| cache.built_ready(view, data));
        scene.map_or_else(Placement::default, |scene| {
            assembly_module::build::corner_beside(&scene, corner)
        })
    }

    /// Whether the tab on screen shows `data` of the project at `path` as it is now.
    pub(crate) fn shows_data(&self, path: &Path, data: DataId) -> bool {
        self.active_tab == ActiveTab::Document
            && self.shown_history().is_none()
            && self
                .tab()
                .is_some_and(|tab| tab.path == path && tab.data == data)
    }

    /// Brings the scene into the free part of the view once a file imported into it is built.
    pub(crate) fn frame_import(&mut self) {
        let Some(data) = self.import_fit else {
            return;
        };
        let shown = self.tab().zip(self.shown_workspace());
        let Some((tab, (workspace, show))) = shown.filter(|(tab, _)| tab.data == data) else {
            self.import_fit = None;
            return;
        };
        let panels = workspace.panels(show);
        if panels.dialog.is_none() {
            if !self.model_cache.shown_landed(&self.project_view, data) {
                return;
            }
            let bar = panels.bar.is_some();
            view_frame::request_idle_fit(&tab.viewport, &self.page().layout(), bar, false);
        }
        drop(panels);
        self.import_fit = None;
    }

    /// A notice for each file being read, once its read ran [`SHOW_AFTER`], and for each one that
    /// waits for an answer elsewhere. A `shielded` notice keeps presses from what lies under it.
    pub(crate) fn read_notice(&self, shielded: bool) -> Option<iced::Element<'_, Message>> {
        let notice = |text, answers: Vec<_>| notice_panel(notice_text(text), answers, shielded);
        let answer = |label: &'static str, message| {
            iced::Element::from(icara::pill_button(label, Some(message)))
        };
        let reading = self
            .step_reads
            .iter()
            .filter(|read| read.since.elapsed() >= SHOW_AFTER)
            .map(|read| {
                let (name, percent) = (read.target.file_name(), read.reading.percent());
                notice(
                    format!("Reading {name}, {percent} %"),
                    vec![answer("Stop", Message::StopStepRead(read.id))],
                )
            });
        #[cfg(target_arch = "wasm32")]
        let unpacking = std::iter::empty();
        #[cfg(not(target_arch = "wasm32"))]
        let unpacking = self.slow_archive_reads().into_iter().map(|(id, name)| {
            let cancel = answer("Cancel", Message::CancelArchiveRead(id));
            notice(format!("Reading {name}"), vec![cancel])
        });
        let shown = self.shown_step_import().map(|import| import.id);
        let waiting = self
            .step_imports
            .iter()
            .filter(|import| Some(import.id) != shown)
            .map(|import| {
                let ask = |message: fn(Uuid) -> StepImportMessage| {
                    Message::StepImport(message(import.id))
                };
                let name = import.target.file_name();
                let (waits, open) = match import.target.place {
                    Place::Replace(_) => (format!("{name} is ready to compare."), "Open"),
                    _ => (format!("{name} is ready to import."), "Import\u{2026}"),
                };
                notice(
                    waits,
                    vec![
                        answer(open, ask(StepImportMessage::Open)),
                        answer("Cancel", ask(StepImportMessage::Cancel)),
                    ],
                )
            });
        let notices: Vec<iced::Element<'_, Message>> =
            reading.chain(unpacking).chain(waiting).collect();
        (!notices.is_empty()).then(|| {
            iced::widget::column(notices)
                .spacing(8)
                .align_x(iced::Alignment::Center)
                .into()
        })
    }
}
