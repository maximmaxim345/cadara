//! Undo on the project page: a tap of two fingers, the entry of its menu and the button of the
//! notice that names what was just done there (`docs/specs/projects.md`, Undo on the page).

use crate::home::{ActiveTab, HomeMessage, HomeView};
use crate::{App, Message};
use assembly_module::assembly::AssemblyTransaction;
use assembly_module::AssemblyModule;
use iced::time::{Duration, Instant};
use project::{Change, DataId, FolderPath, HistoryMark, Path as DocPath, Project, ProjectView};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use workspace_kit::history;

/// How long a notice with a button shows at least, so there is time to reach it.
const BUTTON_NOTICE_TIME: Duration = Duration::from_secs(5);
/// Widest line of a notice before its text wraps.
const NOTICE_TEXT_WIDTH: f32 = 480.0;
/// Width beside a notice's text: twice the margin of the page (16) and the notice's own padding
/// (12), and the gap before its button (12).
const BESIDE_TEXT: f32 = 68.0;
/// Left and right inside a pill button, with its outline.
const PILL_PADDING: f32 = 24.0;

/// Names of the documents and inline parts deleted on the page, which Undo names once they are gone.
pub type DeletedNames = HashMap<uuid::Uuid, String>;

/// A notice at the bottom of a project page.
#[derive(Debug, Clone)]
pub struct PageNotice {
    /// The project whose page shows it.
    path: PathBuf,
    text: String,
    pub(crate) until: Instant,
    button: Option<StepButton>,
}

/// Undo or Redo in a notice, offered until the project's history moves on from `mark`.
#[derive(Debug, Clone, Copy)]
struct StepButton {
    undo: bool,
    mark: HistoryMark,
}

impl App {
    fn mark_of(&self, path: &Path) -> Option<HistoryMark> {
        self.project_of(path)
            .map(|(project, _)| project.history_mark())
    }

    /// What Undo, or Redo for `redo`, of the project at `path` reaches on its page, as it reads
    /// after the word Undo. `None` when it reaches nothing.
    pub(crate) fn page_step_name(&self, path: &Path, redo: bool) -> Option<String> {
        let (project, view) = self.project_of(path)?;
        if let Some(from) = project.history_merge(redo) {
            let list = project.branch_list_in(view).unwrap_or_default();
            // The words History has for it.
            let from = list.name(from).unwrap_or("a deleted branch");
            return Some(format!("merge of {from}"));
        }
        let changes = project.history_changes(redo);
        (!changes.is_empty()).then(|| {
            changes_name(changes, view, &self.home.deleted_names)
                .unwrap_or_else(|| "the last change".into())
        })
    }

    /// Steps the history of the project the page shows, with a notice naming what it reached and
    /// a button that takes the step back.
    pub(crate) fn step_page(&mut self, undo: bool) {
        let Some(path) = self.home_view.project_path().map(Path::to_path_buf) else {
            return;
        };
        let before = self.mark_of(&path);
        let name = self.page_step_name(&path, !undo);
        let moved = self.moved_folder(&path, undo);
        self.undo_redo_project(&path, undo);
        let Some(name) = name.filter(|_| self.mark_of(&path) != before) else {
            return;
        };
        if let Some((from, to)) = moved {
            self.follow_folder_move(&path, &from, &to);
        }
        self.leave_what_is_gone(&path);
        self.show_page_notice(&path, history::reached_notice(undo, &name), Some(!undo));
    }

    /// Why the next Undo, or Redo for `!undo`, on the project page does nothing, `None` when it
    /// takes no work away.
    pub(crate) fn step_refusal(&self, path: &Path, undo: bool) -> Option<String> {
        if undo {
            let name = self.kept_document(path)?;
            return Some(format!(
                "{name} was changed since it was made, so Undo can't take it back. Delete it instead."
            ));
        }
        let (project, view) = self.project_of(path)?;
        let (name, _) = next_deleted(project, view).into_iter().find(|(_, data)| {
            project.edited_since_undone_in(&self.reg, data)
                || self.others_have_draft_in(path, data)
                || data.iter().any(|data| {
                    let draft = draft_of(view, *data);
                    draft.is_some() && draft != self.home.returned_drafts.get(data).cloned()
                })
        })?;
        Some(format!(
            "{name} was changed since it came back, so Redo can't delete it again. Use Delete instead."
        ))
    }

    /// Notes the drafts in what the last Undo brought back, which a Redo may delete again.
    pub(crate) fn note_returned_drafts(&mut self, path: &Path) {
        let Some((project, view)) = self.project_of(path) else {
            return;
        };
        let back = next_deleted(project, view);
        let back = back.into_iter().flat_map(|(_, data)| data);
        let drafts: Vec<_> = back.map(|data| (data, draft_of(view, data))).collect();
        for (data, draft) in drafts {
            match draft {
                Some(draft) => self.home.returned_drafts.insert(data, draft),
                None => self.home.returned_drafts.remove(&data),
            };
        }
    }

    /// The name of a document the next Undo on the project page would take away with work in it, a
    /// change or an open draft of anybody.
    fn kept_document(&self, path: &Path) -> Option<String> {
        let (project, view) = self.project_of(path)?;
        let kinds = crate::workspaces::kinds();
        let changes = project.history_changes(false);
        // A part moved to its own document goes back into its assembly and keeps its work.
        let goes_back = |part: DataId| {
            changes.iter().any(|change| {
                matches!(
                    change.transaction::<AssemblyModule>(),
                    Some((host, AssemblyTransaction::RemoveInlinePart(moved)))
                        if *moved == part && view.module_of(host).is_some()
                )
            })
        };
        changes.iter().find_map(|change| {
            let (Change::DuplicateDocument { document: id, .. }
            | Change::CreateDocument { id, .. }) = change
            else {
                return None;
            };
            let document = view.open_document(*id)?;
            let data = document.data().iter().copied();
            let lost: BTreeSet<_> = data.filter(|data| !goes_back(*data)).collect();
            (project.edited_in(&self.reg, &lost)
                || lost.iter().any(|data| kinds.has_draft(view, *data))
                || self.others_have_draft_in(path, &lost))
            .then(|| document.name().into_owned())
        })
    }

    /// Undoes for a two-finger tap on the page, saying so when nothing is left to undo.
    pub(crate) fn undo_for_page_tap(&mut self) {
        let Some(path) = self.home_view.project_path().map(Path::to_path_buf) else {
            return;
        };
        if self.page_step_name(&path, false).is_some() {
            self.step_page(true);
        } else {
            self.show_page_notice(&path, "Nothing to undo".into(), None);
        }
    }

    /// Whether a question or dialog over the page waits for its answer, a delete, an import or a
    /// copy, so that nothing may change the page behind it.
    pub(crate) fn page_asks(&self) -> bool {
        self.delete_answer().is_some()
            || self.shown_step_import().is_some()
            || self.copy_dialog.is_some()
    }

    /// Whether two fingers tap the project page itself: no menu, question, name field, dropdown
    /// or drawer is open over it.
    pub(crate) fn page_takes_tap(&self) -> bool {
        let home = &self.home;
        self.home_view.project_path().is_some()
            && home.menu.is_none()
            && home.draft.is_none()
            && !self.page_asks()
            && home.search.text.is_empty()
            && !home.recent_open
            && !self.tab_strip.switcher
            && self.tab_menu().is_none()
            && !self.page().dims()
    }

    /// The entries of the page's menu that undo, greyed when nothing is left, and redo, only while
    /// there is something to bring back.
    pub(crate) fn step_entries(&self) -> Vec<icara::MenuItem<Message>> {
        let entry = |undo: bool| {
            let name = self.page_step_name(self.home_view.project_path()?, !undo)?;
            let verb = if undo { "Undo" } else { "Redo" };
            Some(icara::menu_item(
                format!("{verb} {name}"),
                Some(Message::Home(HomeMessage::Step { undo })),
            ))
        };
        let undo = entry(true).unwrap_or_else(|| icara::menu_item("Undo", None));
        std::iter::once(undo).chain(entry(false)).collect()
    }

    /// Says at the bottom of the page of `path` what was just `done` there, with Undo beside it.
    pub(crate) fn offer_undo(&mut self, path: &Path, done: String) {
        self.show_page_notice(path, done, Some(true));
    }

    /// Shows `text` at the bottom of the page of `path` for a while, with a button that undoes,
    /// or redoes for `Some(false)`.
    pub(crate) fn show_page_notice(&mut self, path: &Path, text: String, undo: Option<bool>) {
        let button = undo
            .zip(self.mark_of(path))
            .map(|(undo, mark)| StepButton { undo, mark });
        let short = if button.is_some() {
            BUTTON_NOTICE_TIME
        } else {
            crate::undo::NOTICE_TIME
        };
        self.home.notice = Some(PageNotice {
            path: path.to_path_buf(),
            until: Instant::now() + history::notice_time(&text, short),
            text,
            button,
        });
    }

    /// Takes the step the button of the page's notice offers.
    pub(crate) fn press_page_notice(&mut self) {
        self.drop_stale_page_notice();
        let shown = self.shown_page_notice().and_then(|notice| notice.button);
        if let Some(button) = shown {
            self.home.notice = None;
            self.step_page(button.undo);
        }
    }

    /// Drops the page's notice once its time ran out or the change its button takes back is no
    /// longer the last one.
    pub(crate) fn drop_stale_page_notice(&mut self) {
        let stale = self.home.notice.as_ref().is_some_and(|notice| {
            Instant::now() >= notice.until
                || notice
                    .button
                    .is_some_and(|button| self.mark_of(&notice.path) != Some(button.mark))
        });
        if stale {
            self.home.notice = None;
        }
    }

    fn shown_page_notice(&self) -> Option<&PageNotice> {
        self.home
            .notice
            .as_ref()
            .filter(|notice| self.home_view.project_path() == Some(notice.path.as_path()))
    }

    /// Whether the page on screen shows its notice.
    pub(crate) fn shows_page_notice(&self) -> bool {
        self.active_tab == ActiveTab::Projects && self.shown_page_notice().is_some()
    }

    /// The notice of the page on screen.
    pub(crate) fn page_notice(&self) -> Option<iced::Element<'_, Message>> {
        let notice = self.shown_page_notice()?;
        let button = notice
            .button
            .map(|button| if button.undo { "Undo" } else { "Redo" });
        let beside = button.map_or(0.0, |label| {
            icara::text_width(label, icara::theme::TEXT_BODY).ceil() + PILL_PADDING
        });
        let room = (self.window.width - BESIDE_TEXT - beside).clamp(120.0, NOTICE_TEXT_WIDTH);
        let text = iced::widget::container(icara::focus::alert(
            iced::widget::text(notice.text.as_str())
                .size(icara::theme::TEXT_BODY)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        ))
        .max_width(room);
        let row = iced::widget::row![text]
            .push(button.map(|label| {
                icara::pill_button(label, Some(Message::Home(HomeMessage::PressNotice)))
            }))
            .spacing(12)
            .align_y(iced::Alignment::Center);
        Some(icara::shield(
            iced::widget::container(row)
                .style(icara::theme::panel_style)
                .padding([6, 12]),
        ))
    }

    /// What the notice of the page on screen reads.
    #[cfg(debug_driver)]
    pub(crate) fn page_notice_text(&self) -> Option<&str> {
        self.shown_page_notice().map(|notice| notice.text.as_str())
    }

    /// The text and the button of the notice on the page, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn page_notice_dump(&self) -> Option<(&str, Option<&'static str>)> {
        self.shown_page_notice().map(|notice| {
            let button = notice
                .button
                .map(|button| if button.undo { "Undo" } else { "Redo" });
            (notice.text.as_str(), button)
        })
    }

    /// Where the next Undo, or Redo for `!undo`, takes a folder it moves or renames.
    fn moved_folder(&self, path: &Path, undo: bool) -> Option<(DocPath, DocPath)> {
        let (project, _) = self.project_of(path)?;
        project
            .history_changes(!undo)
            .iter()
            .find_map(|change| match change {
                Change::MoveFolder { old_path, new_path } if undo => {
                    Some((new_path.clone(), old_path.clone()))
                }
                Change::MoveFolder { old_path, new_path } => {
                    Some((old_path.clone(), new_path.clone()))
                }
                _ => None,
            })
    }

    /// Clears a selection that is gone from the project at `path`, and shows the nearest folder
    /// left in place of a page whose folder is gone.
    fn leave_what_is_gone(&mut self, path: &Path) {
        let Some(view) = self.project_view_of(path).cloned() else {
            return;
        };
        let folders = view.folders();
        self.home.selected.take_if(|item| !item.is_in(&view));
        let pages = self
            .home
            .history
            .iter_mut()
            .chain(std::iter::once(&mut self.home_view));
        for page in pages {
            if let HomeView::Project {
                path: shown,
                folder,
            } = page
            {
                while shown == path && folder.as_ref().is_some_and(|f| !folders.contains(f)) {
                    *folder = match folder.as_ref().map(DocPath::parent) {
                        Some(FolderPath::Path(parent)) => Some(parent),
                        _ => None,
                    };
                }
            }
        }
    }
}

/// The documents and inline parts the next Redo of the project deletes, with the data of each.
fn next_deleted(project: &Project, view: &ProjectView) -> Vec<(String, BTreeSet<DataId>)> {
    let changes = project.history_changes(true).iter();
    let deleted = changes.filter_map(|change| match change {
        Change::DeleteDocument(id) => {
            let document = view.open_document(*id)?;
            let data = document.data().iter().copied().collect();
            Some((document.name().into_owned(), data))
        }
        Change::DeleteData(part) => {
            let (_, name) = workspace_kit::documents::inline_host(view, *part)?;
            Some((name, BTreeSet::from([*part])))
        }
        _ => None,
    });
    deleted.collect()
}

/// The open draft of `data` on this device, as the recovery file keeps it.
fn draft_of(view: &ProjectView, data: DataId) -> Option<String> {
    let kinds = crate::workspaces::kinds();
    if !kinds.has_draft(view, data) {
        return None;
    }
    let kept = kinds.kept_draft(view.module_of(data)?, view, data);
    Some(kept.ok().flatten().unwrap_or_default())
}

/// What `changes` made on the page did, as it reads after the word Undo.
fn changes_name(changes: &[Change], view: &ProjectView, deleted: &DeletedNames) -> Option<String> {
    let first = |name: &dyn Fn(&Change) -> Option<String>| changes.iter().find_map(name);
    let gone = |id: uuid::Uuid, fallback: &str| {
        deleted
            .get(&id)
            .cloned()
            .unwrap_or_else(|| fallback.to_owned())
    };
    let document = |id: project::DocumentId| {
        view.open_document(id).map_or_else(
            || gone(id.uuid(), "a document"),
            |document| document.name().into_owned(),
        )
    };
    let own_document = |part: project::DataId| {
        first(&|change| match change {
            Change::CreateDocument { primary, path, .. } if *primary == part => {
                Some(format!("moving {} to its own document", path.get_name()))
            }
            _ => None,
        })
    };
    first(&|change| match change {
        Change::DeleteFolder(folder) => Some(history::deleting(&folder.get_name())),
        _ => None,
    })
    .or_else(|| {
        first(&|change| match change.transaction::<AssemblyModule>()?.1 {
            AssemblyTransaction::RemoveInlinePart(part) => own_document(*part).or_else(|| {
                Some(history::deleting(
                    &workspace_kit::documents::inline_host(view, *part)
                        .map_or_else(|| gone(part.uuid(), "a part"), |(_, name)| name),
                ))
            }),
            AssemblyTransaction::RenameInlinePart { name, .. } => Some(history::renaming(name)),
            _ => None,
        })
    })
    .or_else(|| {
        first(&|change| match change {
            Change::DeleteDocument(id) => Some(history::deleting(&document(*id))),
            Change::MoveFolder { old_path, new_path } => {
                let name = new_path.get_name();
                Some(if old_path.parent() == new_path.parent() {
                    history::renaming(&name)
                } else {
                    history::moving(&name)
                })
            }
            Change::MoveDocument { id, .. } => Some(history::moving(&document(*id))),
            Change::RenameDocument { new_name, .. } => Some(history::renaming(new_name)),
            Change::DuplicateDocument { path, .. } => Some(format!("creating {}", path.get_name())),
            Change::CreateDocument { path, .. } | Change::CreateFolder(path) => {
                Some(format!("creating {}", path.get_name()))
            }
            _ => None,
        })
    })
}

/// Where something moved to, as it reads after "Moved Block to".
pub fn place(folder: &FolderPath) -> String {
    match folder {
        FolderPath::Path(folder) => folder.get_name().into_owned(),
        FolderPath::Root => "the top level".into(),
    }
}
