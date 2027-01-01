//! What the user hears of a browser that may delete the projects or lost the connection to them,
//! and the export of all projects.

use crate::home::{words, HomeMessage};
use crate::project_io::{ErrorOn, ExportContents, LeftOut};
use crate::{App, Message};
use workspace_kit::export::files::stems;
use workspace_kit::ui::library;

/// How long the note stays away once answered, also when projects changed since.
const REST: u64 = 7 * 24 * 60 * 60;

/// What the shell knows of the storage besides the store itself.
#[derive(Debug, Default)]
pub struct BrowserStorage {
    /// [`library::LibraryState::backup_answered`].
    answered: Option<u64>,
    lost: bool,
    /// The debug driver has the store look like one the browser may delete.
    #[cfg(debug_driver)]
    may_be_deleted: bool,
}

/// What the debug driver has a browser do to its storage.
#[cfg(debug_driver)]
#[derive(Debug, Clone, Copy)]
pub enum Pretend {
    MayBeDeleted,
    Lost,
    Back,
}

/// What an export of all projects lacks.
#[derive(Debug, Clone, Copy, Default)]
pub struct Lacks {
    /// Attachments of the projects in it.
    files: usize,
    projects: usize,
    /// Projects in it that can't be opened, whose attachments nobody knows.
    unopened: usize,
    /// Steps or sketches that are not finished.
    unfinished: bool,
}

impl Lacks {
    const fn add(&mut self, left_out: LeftOut) {
        self.files += left_out.missing + left_out.foreign;
    }

    /// Says what it lacks, `None` for nothing.
    fn notice(self) -> Option<String> {
        let says = [
            (self.projects > 0).then(|| words::projects_export_all_lacks_projects(self.projects)),
            (self.unopened > 0).then(|| words::projects_export_all_unopened(self.unopened)),
            (self.files > 0).then(|| words::projects_export_all_lacks_files(self.files)),
            (self.unfinished).then(|| words::projects_export_all_unfinished().to_owned()),
        ];
        let says: Vec<String> = says.into_iter().flatten().collect();
        (!says.is_empty()).then(|| says.join(" "))
    }
}

/// One file with the archives of `contents`, each at its path, and what it lacks besides `lacks`.
/// A project that fails is left out, since this may be the last that is left of the others.
#[allow(
    clippy::future_not_send,
    reason = "the browser's stores are bound to its thread"
)]
async fn packed(
    contents: Vec<(String, ExportContents)>,
    mut lacks: Lacks,
) -> (Result<Vec<u8>, String>, Lacks) {
    let mut all = storage::files::AllArchives::new();
    for (path, project) in contents {
        let (archive, left_out) = project.packed().await;
        let added = archive.and_then(|archive| all.add(&path, &archive).map_err(|e| e.to_string()));
        match added {
            Ok(()) => lacks.add(left_out),
            Err(e) => {
                log::error!("exporting {path} failed: {e}");
                lacks.projects += 1;
            }
        }
    }
    (all.finish().map_err(|e| e.to_string()), lacks)
}

impl BrowserStorage {
    pub fn new(answered: Option<u64>) -> Self {
        Self {
            answered,
            ..Self::default()
        }
    }

    pub const fn is_lost(&self) -> bool {
        self.lost
    }

    fn may_be_deleted(&self) -> bool {
        #[cfg(debug_driver)]
        if self.may_be_deleted {
            return true;
        }
        storage::fs::store().may_be_deleted()
    }
}

/// The name of the file holding all projects.
#[cfg(target_arch = "wasm32")]
pub fn file_name() -> String {
    format!("{}.zip", file_stem())
}

fn file_stem() -> String {
    let now = std::time::Duration::from_secs(storage::layout::now_secs());
    let time = workspace_kit::local_time::Local::of(std::time::UNIX_EPOCH + now).stamp();
    let name = workspace_kit::export::without_refused(words::projects_export_all_file());
    format!("{name} {time}")
}

pub fn export_all_button<'a>() -> iced::Element<'a, Message> {
    icara::pill_button(
        words::projects_export_all(),
        Some(Message::Home(HomeMessage::ExportAll)),
    )
    .into()
}

impl App {
    /// Whether the browser may delete changes made since the user last answered the note.
    fn asks_for_backup(&self) -> bool {
        if self.browser_storage.lost || !self.browser_storage.may_be_deleted() {
            return false;
        }
        let example = crate::example::first_path();
        let mut own = (self.home_listing.projects.iter()).filter(|project| project.path != example);
        match self.browser_storage.answered {
            None => own.next().is_some(),
            Some(answered) => {
                let now = storage::layout::now_secs();
                // One in the future is from a clock that was wrong.
                answered > now
                    || now >= answered.saturating_add(REST)
                        && own.any(|project| project.modified > answered)
            }
        }
    }

    /// The note that the browser may delete the projects, with a way to export them.
    pub(crate) fn backup_note(&self) -> Option<iced::Element<'_, Message>> {
        self.asks_for_backup().then(|| {
            let dismiss = icara::icon_pill_button(
                icara::Icon::Close,
                Some(Message::Home(HomeMessage::DismissBackupNote)),
            )
            .name(words::projects_dismiss());
            crate::undo::notice_panel(
                crate::undo::notice_text(words::projects_may_be_deleted().into()),
                [export_all_button(), dismiss.into()],
                false,
            )
        })
    }

    /// Keeps the note away until there is new work to lose.
    pub(crate) fn note_backup_answered(&mut self) {
        let now = storage::layout::now_secs();
        self.browser_storage.answered = Some(now);
        let root = storage::layout::projects_root();
        let kept = library::change_state(&root, |state| state.backup_answered = Some(now));
        if let Err(e) = kept {
            log::warn!("keeping when the backup note was answered failed: {e}");
        }
    }

    /// Takes in an answer another window got.
    pub(crate) fn reload_backup_answered(&mut self) {
        let root = storage::layout::projects_root();
        let stored = library::load_state(&root).backup_answered;
        self.browser_storage.answered = stored.or(self.browser_storage.answered);
    }

    /// Has the user export and reload, since nothing this tab does is kept.
    pub(crate) fn tell_of_lost_storage(&mut self) {
        self.browser_storage.lost = true;
        self.end_messages_on(&ErrorOn::Saving);
        self.end_messages_on(&ErrorOn::SlowSave);
        self.report_error_on(words::projects_storage_lost().into(), ErrorOn::Lost);
    }

    /// Takes the message back once the storage takes writes again.
    pub(crate) fn find_storage_again(&mut self) {
        if std::mem::take(&mut self.browser_storage.lost) {
            self.end_messages_on(&ErrorOn::Lost);
        }
    }

    #[cfg(debug_driver)]
    pub(crate) fn pretend_storage(&mut self, pretend: Pretend) {
        match pretend {
            Pretend::MayBeDeleted => self.browser_storage.may_be_deleted = true,
            Pretend::Lost => self.tell_of_lost_storage(),
            Pretend::Back => self.find_storage_again(),
        }
    }

    /// Every listed or open project with its path in the file of all projects, and what of them
    /// stays out. One that fails to save goes along as this window has it.
    fn all_contents(&mut self) -> (Vec<(String, ExportContents)>, Lacks) {
        // Takes in what another window saved. A failure was told.
        let _ = self.flush_autosave();
        let root = storage::layout::projects_root();
        let listed = (self.home_listing.projects.iter())
            .map(|card| (card.path.clone(), card.collection.clone()));
        let mut paths: Vec<_> = listed.collect();
        for autosave in self.autosaves() {
            let path = autosave.path();
            if !paths.iter().any(|(listed, _)| listed == path) {
                let collection = path.parent().unwrap_or(&root);
                paths.push((path.to_path_buf(), library::relative(&root, collection)));
            }
        }
        let names: Vec<String> = (paths.iter())
            .map(|(path, _)| library::project_name(path))
            .collect();
        let stems = stems(names.iter().map(String::as_str), None);
        let mut lacks = Lacks::default();
        let mut contents = Vec::with_capacity(paths.len());
        for ((path, collection), stem) in paths.into_iter().zip(stems) {
            let Some((project, unfinished)) = self.export_contents_at_hand(&path) else {
                lacks.projects += 1;
                continue;
            };
            lacks.unopened += usize::from(project.unopened);
            lacks.unfinished |= unfinished;
            let folder = workspace_kit::export::without_refused(&collection);
            let folder = if folder.is_empty() {
                folder
            } else {
                folder + "/"
            };
            let file =
                workspace_kit::export::file_name(&stem, storage::files::ARCHIVE_EXTENSIONS[0]);
            contents.push((folder + &file, project));
        }
        (contents, lacks)
    }

    /// Offers one file with every project: a save dialog natively, a download in the browser.
    pub(crate) fn export_all(&mut self) -> iced::Task<Message> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (archived, lacks) = self.archive_all();
            self.finish_export_all(archived, lacks, |bytes| {
                workspace_kit::save::save(&file_stem(), ("ZIP", "zip"), bytes)
                    .map(|saved| saved.is_some())
                    .map_err(|e| e.to_string())
            });
            iced::Task::none()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let (contents, lacks) = self.all_contents();
            iced::Task::perform(packed(contents, lacks), |(archived, lacks)| {
                Message::AllArchived(archived, lacks)
            })
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn archive_all(&mut self) -> (Result<Vec<u8>, String>, Lacks) {
        let (contents, lacks) = self.all_contents();
        iced::futures::FutureExt::now_or_never(packed(contents, lacks))
            .expect("a disk answers at once")
    }

    #[cfg(all(debug_driver, not(target_arch = "wasm32")))]
    pub(crate) fn export_all_to(&mut self, target: &std::path::Path) {
        let (archived, lacks) = self.archive_all();
        self.finish_export_all(archived, lacks, |bytes| {
            workspace_kit::save::write(target, bytes)
                .map(|_| true)
                .map_err(|e| e.to_string())
        });
    }

    /// Hands the file of all projects to `offer`, which says whether the user took it, and tells
    /// of what it lacks.
    pub(crate) fn finish_export_all(
        &mut self,
        archived: Result<Vec<u8>, String>,
        lacks: Lacks,
        offer: impl FnOnce(&[u8]) -> Result<bool, String>,
    ) {
        match archived.and_then(|bytes| offer(&bytes)) {
            Err(e) => self.report_file_error(words::projects_export_failed(e)),
            Ok(false) => {}
            Ok(true) => {
                if lacks.projects == 0 {
                    self.note_backup_answered();
                }
                if let Some(notice) = lacks.notice() {
                    self.report_file_error(notice);
                }
            }
        }
    }
}
