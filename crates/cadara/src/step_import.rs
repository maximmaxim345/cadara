//! Importing STEP files as new documents of a project. A file is read away from the drawing
//! thread first (natively on a thread, on the web in the worker of its project), under a notice
//! that counts it and stops it, and the project changes only once it is read.

use crate::project_io::ErrorOn;
use crate::{App, Message};
use iced::time::{Duration, Instant};
use model_io::step_import;
use project::{Attachment, FolderPath, Path as DocPath};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// How long a read runs before its notice shows.
const SHOW_AFTER: Duration = Duration::from_millis(300);

/// A file being read for its import.
pub struct StepRead {
    id: Uuid,
    /// The project the file is imported into, and the folder in it.
    project: PathBuf,
    folder: FolderPath,
    /// The picked file, which names the document and its step.
    file: PathBuf,
    since: Instant,
    reading: Reading,
}

impl StepRead {
    fn file_name(&self) -> String {
        self.file
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    }
}

/// The file once read, or why it can't be imported.
type Outcome = Result<Arc<Attachment>, String>;

#[cfg(not(target_arch = "wasm32"))]
mod away {
    use super::Outcome;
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
        Some(read.map(|()| contents).map_err(|e| e.to_string()))
    }
}

#[cfg(target_arch = "wasm32")]
mod away {
    use super::Outcome;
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
                read.map(|()| Arc::clone(&self.contents))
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
            project: path.to_path_buf(),
            folder: folder.clone(),
            file: file.to_path_buf(),
            since: Instant::now(),
            reading,
        });
    }

    /// Imports the files that are read by now.
    pub(crate) fn poll_step_reads(&mut self) {
        let mut index = 0;
        while let Some(read) = self.step_reads.get(index) {
            let Some(outcome) = read.reading.take_outcome() else {
                index += 1;
                continue;
            };
            let read = self.step_reads.remove(index);
            match outcome {
                Ok(contents) => self.import_step(&read, contents),
                Err(e) => {
                    self.report_file_error(format!("Importing {} failed. {e}", read.file_name()));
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
        self.stop_step_reads(|read| read.project == project);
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

    /// Whether a file is being read for the project at `path`, which keeps it open.
    pub(crate) fn reads_into(&self, path: &Path) -> bool {
        self.step_reads.iter().any(|read| read.project == path)
    }

    /// Follows a project moved from `from` to `to` with the files being read for it.
    pub(crate) fn move_step_reads(&mut self, from: &Path, to: &Path) {
        for read in &mut self.step_reads {
            if read.project == from {
                read.project = to.to_path_buf();
            }
        }
    }

    /// Follows a folder of `project` moved from `from` to `to` with the files being read into it.
    pub(crate) fn move_step_folder(&mut self, project: &Path, from: &DocPath, to: &DocPath) {
        for read in &mut self.step_reads {
            if let FolderPath::Path(folder) = &mut read.folder {
                if let Some(moved) = folder.rebased(from, to).filter(|_| read.project == project) {
                    *folder = moved;
                }
            }
        }
    }

    /// Creates a document named after the file of `read`, whose Import step holds `contents`, and
    /// opens it unless the user went elsewhere meanwhile.
    fn import_step(&mut self, read: &StepRead, contents: Arc<Attachment>) {
        let mut created = None;
        let result = self.edit_project(&read.project, None, |view, cb| {
            created = Some(step_import::add_document(
                view,
                cb,
                &read.folder,
                &read.file,
                contents,
            )?);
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

    /// A notice for each file being read, once its read ran [`SHOW_AFTER`]. A `shielded` notice
    /// keeps presses from what lies under it.
    pub(crate) fn read_notice(&self, shielded: bool) -> Option<iced::Element<'_, Message>> {
        let notices: Vec<iced::Element<'_, Message>> = self
            .step_reads
            .iter()
            .filter(|read| read.since.elapsed() >= SHOW_AFTER)
            .map(|read| {
                let text = format!("Reading {}, {} %", read.file_name(), read.reading.percent());
                let notice = iced::widget::container(
                    iced::widget::row![
                        iced::widget::text(text)
                            .size(icara::theme::TEXT_BODY)
                            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                        icara::pill_button("Stop", Some(Message::StopStepRead(read.id))),
                    ]
                    .spacing(12)
                    .align_y(iced::Alignment::Center),
                )
                .style(icara::theme::panel_style)
                .padding([6, 12]);
                if shielded {
                    icara::shield(notice)
                } else {
                    notice.into()
                }
            })
            .collect();
        (!notices.is_empty()).then(|| {
            iced::widget::column(notices)
                .spacing(8)
                .align_x(iced::Alignment::Center)
                .into()
        })
    }
}
