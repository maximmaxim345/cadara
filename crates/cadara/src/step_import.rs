//! Importing STEP files as new documents of a project. A file is read away from the drawing
//! thread first (natively on a thread, on the web in the worker of its project), under a notice
//! that counts it and stops it, and the project changes only once it is read. A file with several
//! parts asks first whether to import them as an Assembly (`step_dialog.rs`).

use crate::project_io::ErrorOn;
use crate::step_dialog::{StepImport, StepImportMessage};
use crate::{App, Message};
use iced::time::{Duration, Instant};
use model_io::step_import;
use modeling_module::operation::import::Outline;
use project::{Attachment, FolderPath, Path as DocPath};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// How long a read runs before its notice shows.
const SHOW_AFTER: Duration = Duration::from_millis(300);

/// A picked file and where it is imported.
pub struct StepTarget {
    /// The project the file is imported into, and the folder in it.
    pub project: PathBuf,
    pub folder: FolderPath,
    /// The picked file, which names the document and its step.
    pub file: PathBuf,
}

/// A file being read for its import.
pub struct StepRead {
    id: Uuid,
    target: StepTarget,
    since: Instant,
    reading: Reading,
}

impl StepTarget {
    pub fn file_name(&self) -> String {
        self.file
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    }
}

/// A file once read.
pub struct StepFile {
    pub contents: Arc<Attachment>,
    pub outline: Outline,
}

/// The file once read, or why it can't be imported.
type Outcome = Result<StepFile, String>;

#[cfg(not(target_arch = "wasm32"))]
mod away {
    use super::{Outcome, StepFile};
    use modeling_module::operation::import;
    use occara::step::ReadWatch;
    use project::Attachment;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    /// A thread reading a file.
    pub struct Reading(Arc<Shared>);

    #[derive(Default)]
    struct Shared {
        watch: ReadWatch,
        outcome: Mutex<Option<Outcome>>,
    }

    impl Reading {
        pub fn start(file: PathBuf) -> Self {
            let shared = Arc::<Shared>::default();
            let reads = Arc::clone(&shared);
            workspace_kit::background::spawner().spawn(Box::new(move || {
                let Some(outcome) = read(&file, &reads.watch) else {
                    return;
                };
                *reads
                    .outcome
                    .lock()
                    .expect("no read panics while holding the lock") = Some(outcome);
            }));
            Self(shared)
        }

        pub fn percent(&self) -> u8 {
            self.0.watch.percent()
        }

        pub fn stop(&self) {
            self.0.watch.stop();
        }

        pub fn take_outcome(&self) -> Option<Outcome> {
            self.0
                .outcome
                .lock()
                .expect("no read panics while holding the lock")
                .take()
        }
    }

    /// `None` once `watch` stopped it.
    fn read(file: &std::path::Path, watch: &ReadWatch) -> Option<Outcome> {
        let bytes = match std::fs::read(file) {
            Ok(bytes) => bytes,
            Err(e) => return Some(Err(e.to_string())),
        };
        let contents = Arc::new(Attachment::new(bytes));
        // The drawing thread asks for the id when it adds the file.
        let _ = contents.id();
        let read = import::read_ahead(&contents, watch)?;
        Some(
            read.map(|outline| StepFile { contents, outline })
                .map_err(|e| e.to_string()),
        )
    }
}

#[cfg(target_arch = "wasm32")]
mod away {
    use super::{Outcome, StepFile};
    use model_cache::{ModelCache, ReadState};
    use modeling_module::operation::import;
    use occara::step::ReadWatch;
    use project::Attachment;
    use std::sync::Arc;

    /// A file the worker of a project reads.
    pub struct Reading {
        cache: Arc<ModelCache>,
        /// `None` without a worker, where the page reads the file.
        request: Option<u64>,
        contents: Arc<Attachment>,
    }

    impl Reading {
        pub fn start(cache: Arc<ModelCache>, bytes: Vec<u8>) -> Self {
            let contents = Arc::new(Attachment::new(bytes));
            Self {
                request: cache.read_file(Arc::clone(&contents)),
                cache,
                contents,
            }
        }

        fn state(&self) -> ReadState {
            self.request
                .and_then(|request| self.cache.read_state(request))
                .unwrap_or(ReadState::Abandoned)
        }

        pub fn percent(&self) -> u8 {
            match self.state() {
                ReadState::Running(percent) => percent,
                _ => 100,
            }
        }

        pub fn stop(&self) {
            if let Some(request) = self.request {
                self.cache.end_read(request);
            }
        }

        pub fn take_outcome(&self) -> Option<Outcome> {
            let read = match self.state() {
                ReadState::Running(_) => return None,
                ReadState::Read(read) => read,
                ReadState::Failed => {
                    self.stop();
                    return Some(Err(
                        "The browser could not read it. It may be too large for the memory a page gets."
                            .into(),
                    ));
                }
                ReadState::Abandoned => import::read_ahead(&self.contents, &ReadWatch::new())
                    .expect("nothing stops this read"),
            };
            self.stop();
            Some(
                read.map(|outline| StepFile {
                    contents: Arc::clone(&self.contents),
                    outline,
                })
                .map_err(|e| e.to_string()),
            )
        }
    }
}

use away::Reading;

impl App {
    /// Asks for a STEP file to import into `folder` of the project at `path`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn pick_step(&mut self, path: &Path, folder: &FolderPath) -> iced::Task<Message> {
        if let Some(file) = rfd::FileDialog::new()
            .add_filter("STEP", &["step", "stp", "STEP", "STP"])
            .pick_file()
        {
            self.read_step(path, folder, &file);
        }
        iced::Task::none()
    }

    /// Asks for a STEP file to import into `folder` of the project at `path`.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn pick_step(&mut self, path: &Path, folder: &FolderPath) -> iced::Task<Message> {
        let (path, folder) = (path.to_path_buf(), folder.clone());
        iced::Task::perform(
            workspace_kit::ui::upload::pick(Some(".step,.stp")),
            move |picked| Message::StepPicked(path, folder, picked),
        )
    }

    /// Reads `file` for its import into `folder` of the project at `path`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn read_step(&mut self, path: &Path, folder: &FolderPath, file: &Path) {
        let reading = Reading::start(file.to_path_buf());
        self.note_read(path, folder, file, reading);
    }

    /// Reads the `bytes` of `file` for its import into `folder` of the project at `path`.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn read_step(
        &mut self,
        path: &Path,
        folder: &FolderPath,
        file: &Path,
        bytes: Vec<u8>,
    ) {
        let Some(cache) = self.model_cache_of(path).map(Arc::clone) else {
            return;
        };
        self.note_read(path, folder, file, Reading::start(cache, bytes));
    }

    fn note_read(&mut self, path: &Path, folder: &FolderPath, file: &Path, reading: Reading) {
        self.step_reads.push(StepRead {
            id: Uuid::new_v4(),
            target: StepTarget {
                project: path.to_path_buf(),
                folder: folder.clone(),
                file: file.to_path_buf(),
            },
            since: Instant::now(),
            reading,
        });
    }

    /// Imports the files that are read by now, or asks how to.
    pub(crate) fn poll_step_reads(&mut self) {
        let mut index = 0;
        while let Some(read) = self.step_reads.get(index) {
            let Some(outcome) = read.reading.take_outcome() else {
                index += 1;
                continue;
            };
            let target = self.step_reads.remove(index).target;
            match outcome {
                Ok(file) if step_import::counts(&file.outline).placed > 1 => {
                    self.ask_step_import(StepImport::new(target, file));
                }
                Ok(file) => self.import_step(&target, file.contents, None),
                Err(e) => {
                    self.report_file_error(format!("Importing {} failed. {e}", target.file_name()));
                }
            }
        }
    }

    pub(crate) fn stop_step_read(&mut self, id: Uuid) {
        self.stop_step_reads(|read| read.id == id);
    }

    #[cfg(debug_driver)]
    pub(crate) fn oldest_step_read(&self) -> Option<Uuid> {
        self.step_reads.first().map(|read| read.id)
    }

    pub(crate) fn stop_step_reads_into(&mut self, project: &Path) {
        self.stop_step_reads(|read| read.target.project == project);
        self.step_imports
            .retain(|import| import.target.project != project);
    }

    fn stop_step_reads(&mut self, stopped: impl Fn(&StepRead) -> bool) {
        self.step_reads.retain(|read| {
            let stopped = stopped(read);
            if stopped {
                read.reading.stop();
            }
            !stopped
        });
    }

    /// Whether a file is read or asked about for the project at `path`, which keeps it open.
    pub(crate) fn reads_into(&self, path: &Path) -> bool {
        let reads = self.step_reads.iter().map(|read| &read.target);
        let asked = self.step_imports.iter().map(|import| &import.target);
        reads.chain(asked).any(|target| target.project == path)
    }

    /// Where the files being read or waiting for an answer go.
    fn step_targets(&mut self) -> impl Iterator<Item = &mut StepTarget> {
        let reads = self.step_reads.iter_mut().map(|read| &mut read.target);
        let asked = self
            .step_imports
            .iter_mut()
            .map(|import| &mut import.target);
        reads.chain(asked)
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
            if let FolderPath::Path(folder) = &mut target.folder {
                if let Some(moved) = folder.rebased(from, to) {
                    *folder = moved;
                }
            }
        }
    }

    /// Imports the file of `read` holding `contents`, as one Part or as the Assembly of `outline`,
    /// and opens it unless the user went elsewhere meanwhile.
    pub(crate) fn import_step(
        &mut self,
        read: &StepTarget,
        contents: Arc<Attachment>,
        outline: Option<&Outline>,
    ) {
        let (folder, file) = (&read.folder, &read.file);
        let mut created = None;
        let result = self.edit_project(&read.project, None, |view, cb| {
            created = Some(match outline {
                Some(outline) => {
                    step_import::add_assembly(view, cb, folder, file, contents, outline)?
                }
                None => step_import::add_document(view, cb, folder, file, contents)?,
            });
            Ok::<(), project::PathCreationError>(())
        });
        if let Err(e) = result {
            self.report_file_error(format!("Importing the STEP file failed. {e}"));
        }
        if let FolderPath::Path(folder) = &read.folder {
            self.home
                .expanded
                .insert((read.project.clone(), folder.clone()));
        }
        let Some(id) = created else {
            return;
        };
        let stayed = self.active_tab == crate::home::ActiveTab::Projects
            && self.home_view.project_path() == Some(read.project.as_path());
        if stayed {
            self.open_tab(&read.project, id);
        } else {
            let project = workspace_kit::ui::library::project_name(&read.project);
            self.report_error_on(
                format!("{} was imported into {project}.", read.file_name()),
                ErrorOn::Notice,
            );
        }
    }

    /// A notice for each file being read, once its read ran [`SHOW_AFTER`], and for each one that
    /// waits for an answer elsewhere. A `shielded` notice keeps presses from what lies under it.
    pub(crate) fn read_notice(&self, shielded: bool) -> Option<iced::Element<'_, Message>> {
        let notice = |text: String, answers: Vec<iced::Element<'static, Message>>| {
            let text = iced::widget::text(text)
                .size(icara::theme::TEXT_BODY)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
            let line = iced::widget::row![text]
                .extend(answers)
                .spacing(12)
                .align_y(iced::Alignment::Center);
            let notice = iced::widget::container(line)
                .style(icara::theme::panel_style)
                .padding([6, 12]);
            if shielded {
                icara::shield(notice)
            } else {
                notice.into()
            }
        };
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
        let shown = self.shown_step_import().map(|import| import.id);
        let waiting = self
            .step_imports
            .iter()
            .filter(|import| Some(import.id) != shown)
            .map(|import| {
                let ask = |message: fn(Uuid) -> StepImportMessage| {
                    Message::StepImport(message(import.id))
                };
                notice(
                    format!("{} is ready to import.", import.target.file_name()),
                    vec![
                        answer("Import\u{2026}", ask(StepImportMessage::Open)),
                        answer("Cancel", ask(StepImportMessage::Cancel)),
                    ],
                )
            });
        let notices: Vec<iced::Element<'_, Message>> = reading.chain(waiting).collect();
        (!notices.is_empty()).then(|| {
            iced::widget::column(notices)
                .spacing(8)
                .align_x(iced::Alignment::Center)
                .into()
        })
    }
}
