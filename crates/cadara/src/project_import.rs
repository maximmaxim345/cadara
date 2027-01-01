//! `.hinagata` archives imported as new projects. Natively a thread reads and unpacks the file, in
//! the browser the page does. Nothing is written before all of it is read.

use crate::home::words;
use crate::App;
use std::path::Path;
use storage::files::LoadError;

/// An archive once unpacked.
struct Unpacked {
    project_file: Vec<u8>,
    /// Attachments the way the store holds them.
    deflated: Vec<(project::AttachmentId, Vec<u8>)>,
}

/// `None` once `stopped` says so.
fn unpack(bytes: &[u8], stopped: impl Fn() -> bool) -> Option<Result<Unpacked, LoadError>> {
    let archive = match storage::files::unarchive_project(bytes) {
        Ok(archive) => archive,
        Err(e) => return Some(Err(e)),
    };
    let mut deflated = Vec::with_capacity(archive.attachments.len());
    for (id, contents) in archive.attachments {
        if stopped() {
            return None;
        }
        deflated.push((id, project::format::deflate(&contents)));
    }
    Some(Ok(Unpacked {
        project_file: archive.project_file,
        deflated,
    }))
}

/// Why an archive can't become a project.
#[derive(Debug, thiserror::Error)]
enum ImportError {
    #[error(transparent)]
    Load(LoadError),
    #[error("{}", words::projects_damaged())]
    Damaged,
    #[error(transparent)]
    Save(#[from] storage::files::SaveError),
}

impl From<LoadError> for ImportError {
    /// What a parser found wrong goes to the log, since it says nothing to whoever picked the file.
    fn from(e: LoadError) -> Self {
        use project::format::DecodeError;
        use project::FromBytesError;
        let damaged = matches!(
            e,
            // The bytes of the archive are in memory by now, so this is no failed read.
            LoadError::Io(_)
                | LoadError::Format(
                    FromBytesError::Decode(DecodeError::Inflate(_))
                        | FromBytesError::Json(_)
                        | FromBytesError::NamesAhead(_)
                )
        );
        if damaged {
            log::error!("the picked project is damaged: {e:?}");
            Self::Damaged
        } else {
            Self::Load(e)
        }
    }
}

impl App {
    /// Asks for a `.hinagata` archive to import.
    pub(crate) fn import_project(&mut self) -> iced::Task<crate::Message> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(source) = rfd::FileDialog::new()
                .add_filter(
                    texts::untranslated("Hinagata project"),
                    &storage::files::ARCHIVE_EXTENSIONS,
                )
                .pick_file()
            {
                self.read_archive(source);
            }
            iced::Task::none()
        }
        #[cfg(target_arch = "wasm32")]
        iced::Task::perform(
            workspace_kit::ui::upload::pick(None),
            crate::Message::ProjectPicked,
        )
    }

    /// Stores the archive picked in the browser as a new project and opens it.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn import_project_bytes(&mut self, name: &Path, bytes: &[u8]) {
        self.forget_dismissed_error();
        let unpacked = unpack(bytes, || false).expect("nothing stops this read");
        let stored = unpacked
            .map_err(ImportError::from)
            .and_then(|archive| self.store_archive(name, &archive));
        match stored {
            Ok(target) => {
                self.rescan();
                self.open_project_file(&target);
            }
            Err(e) => self.report_file_error(words::projects_import_failed(e)),
        }
    }

    /// The page reads an archive in one go, so there is none to drop.
    #[cfg(target_arch = "wasm32")]
    pub(crate) const fn cancel_last_archive_read(&mut self) -> bool {
        false
    }

    /// Writes `archive` as a new project named after the file `name`.
    fn store_archive(
        &mut self,
        name: &Path,
        archive: &Unpacked,
    ) -> Result<std::path::PathBuf, ImportError> {
        let mut project = self.parse_project(&archive.project_file)?.0;
        project.take_given(archive.deflated.iter().map(|(id, _)| *id));
        let stem = name.file_stem().map_or_else(
            || texts::untranslated("Imported").into(),
            |s| s.to_string_lossy().into_owned(),
        );
        let root = storage::layout::projects_root();
        for (id, deflated) in &archive.deflated {
            storage::layout::store_deflated(&root, *id, deflated)
                .map_err(storage::files::SaveError::from)?;
        }
        let target = storage::files::create_project_folder(&root.join(&stem), &project, &self.reg)?;
        self.forget_thumbnails(&target);
        Ok(target)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::ArchiveRead;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::{unpack, App, ImportError, Path, Unpacked};
    use crate::home::{words, ActiveTab, HomeView};
    use crate::project_io::ErrorOn;
    use iced::time::Instant;
    use std::path::PathBuf;
    use uuid::Uuid;
    use workspace_kit::picked_file::{Reading, SHOW_AFTER};

    /// An archive read for a new project.
    pub struct ArchiveRead {
        id: Uuid,
        file: PathBuf,
        reading: Reading<Unpacked>,
        since: Instant,
        /// The page the import started on, which the new project takes the place of.
        page: HomeView,
    }

    impl App {
        /// Reads the archive `file` and imports it once it is read.
        pub(crate) fn read_archive(&mut self, file: PathBuf) {
            self.forget_dismissed_error();
            let reading = Reading::bytes(file.clone(), |bytes, watch| {
                Some(
                    unpack(&bytes, || watch.stopped())?
                        .map_err(|e| ImportError::from(e).to_string()),
                )
            });
            self.archive_reads.push(ArchiveRead {
                id: Uuid::new_v4(),
                file,
                reading,
                since: Instant::now(),
                page: self.home_view.clone(),
            });
        }

        /// Imports every archive read by now.
        pub(crate) fn poll_archive_reads(&mut self) {
            let mut index = 0;
            while let Some(read) = self.archive_reads.get(index) {
                let Some(outcome) = read.reading.take_outcome() else {
                    index += 1;
                    continue;
                };
                let ArchiveRead { file, page, .. } = self.archive_reads.remove(index);
                let stored = outcome.and_then(|archive| {
                    self.store_archive(&file, &archive)
                        .map_err(|e: ImportError| e.to_string())
                });
                match stored {
                    Ok(target) => self.show_imported(&target, &page),
                    Err(e) => self.report_file_error(words::projects_import_failed(e)),
                }
            }
        }

        /// Opens the imported project at `target` unless the user went on elsewhere since `page`.
        fn show_imported(&mut self, target: &Path, page: &HomeView) {
            self.rescan();
            if self.active_tab == ActiveTab::Projects
                && self.home_view == *page
                && !self.home_busy()
            {
                self.open_project_file(target);
            } else {
                let name = workspace_kit::ui::library::project_name(target);
                self.report_error_on(words::projects_imported(name), ErrorOn::Notice);
            }
        }

        /// Whether the user is in the middle of something on the Projects page.
        fn home_busy(&self) -> bool {
            let home = &self.home;
            home.draft.is_some()
                || home.menu.is_some()
                || home.confirm_delete.is_some()
                || home.confirm_delete_project.is_some()
                || home.confirm_delete_collection.is_some()
                || home.drag.is_some()
                || home.project_drag.is_some()
                || self.shown_step_import().is_some()
                || self.copy_dialog.is_some()
        }

        pub(crate) fn cancel_archive_read(&mut self, id: Uuid) {
            self.archive_reads.retain(|read| read.id != id);
        }

        /// Drops the archive picked last, `false` when none is read.
        pub(crate) fn cancel_last_archive_read(&mut self) -> bool {
            self.archive_reads.pop().is_some()
        }

        /// The archives read for a while, by file name.
        pub(crate) fn slow_archive_reads(&self) -> Vec<(Uuid, String)> {
            self.archive_reads
                .iter()
                .filter(|read| read.since.elapsed() >= SHOW_AFTER)
                .map(|read| {
                    let name = read.file.file_name().unwrap_or_default();
                    (read.id, name.to_string_lossy().into_owned())
                })
                .collect()
        }
    }
}
