//! Duplicate: a copy of a document beside it, from its row or its title menu
//! (`docs/specs/duplicate.md`).

use crate::explorer::Item;
use crate::{App, Message};
use iced::advanced::widget::operation::{self, Operation, Outcome};
use project::{DocumentId, FolderPath, Path as DocPath};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use workspace_kit::kinds::WorkspaceState;

/// What the copy says when a draft of the original stays with the original.
pub const ONLY_ACCEPTED: &str = "Only accepted changes were copied.";

/// Id of the scrolling body of the Projects tab.
pub const PAGE_SCROLL_ID: &str = "home-scroll";
/// Id of the selected document row, which a copy scrolls into view.
pub const SELECTED_ROW_ID: &str = "selected-row";

/// Error duplicating a document.
#[derive(Debug, thiserror::Error)]
pub enum DuplicateError {
    #[error("The document no longer exists.")]
    Gone,
    #[error("The document lost its content.")]
    LostContent,
    #[error(transparent)]
    Name(#[from] project::PathCreationError),
    #[error(transparent)]
    Library(#[from] project::ApplyError),
    #[error(transparent)]
    Copy(#[from] project::DuplicateDocumentError),
}

impl App {
    /// Copies `document` of the open project at `path` beside it: from the title menu of its tab
    /// on screen into a new tab, else selected on the page.
    pub(crate) fn duplicate(
        &mut self,
        path: &Path,
        document: DocumentId,
        from_tab: bool,
    ) -> iced::Task<Message> {
        if from_tab {
            self.with_workspace(WorkspaceState::leave);
        }
        let copied = self.copy_document(path, document);
        let (copy, left_out) = match copied {
            Ok(copied) => copied,
            Err(e) => {
                if from_tab {
                    self.with_workspace(WorkspaceState::enter);
                }
                self.report_file_error(format!("Duplicating failed. {e}"));
                return iced::Task::none();
            }
        };
        if from_tab {
            self.open_tab(path, copy);
            if let Some(tab) = self.tab_mut().filter(|tab| tab.document == copy) {
                tab.duplicated = true;
            }
            if left_out {
                self.show_notice(ONLY_ACCEPTED.into());
            }
            return iced::Task::none();
        }
        if left_out {
            self.show_page_notice(path, ONLY_ACCEPTED.into(), None);
        }
        self.reveal(path, copy)
    }

    /// Makes the copy of `document` with its user state and thumbnails, saying whether a draft
    /// of it stayed with the original.
    fn copy_document(
        &mut self,
        path: &Path,
        document: DocumentId,
    ) -> Result<(DocumentId, bool), DuplicateError> {
        let kinds = crate::workspaces::kinds();
        let view = Arc::clone(self.project_view_of(path).ok_or(DuplicateError::Gone)?);
        let original = view.open_document(document).ok_or(DuplicateError::Gone)?;
        if original
            .kind()
            .and_then(crate::workspaces::kind_of)
            .is_none()
        {
            return Err(DuplicateError::LostContent);
        }
        let at = free_path(&view, &original)?;
        let left_out = original.data().iter().any(|d| kinds.has_draft(&view, *d));
        let reg = &self.reg;
        let (project, shown) = if self.project_path() == Some(path) {
            (&mut self.project, &mut self.project_view)
        } else {
            let open = self
                .open_projects
                .iter_mut()
                .find(|p| p.autosave.path() == path)
                .ok_or(DuplicateError::Gone)?;
            (&mut open.project, &mut open.view)
        };
        // The copy outlives the Undo of a merge, so what its bodies are made of has to as well.
        let library = materials::library_id(project);
        let mut cb = project::ChangeBuilder::from(&*view);
        materials::plan_keep_named(project, &view, library, original.data(), &mut cb);
        project.apply_changes_in(cb, library, reg)?;
        let copy = project.duplicate_document(document, at, reg)?;
        let made = project
            .create_view(reg)
            .expect("modules of an applied change are registered");
        let pairs: Vec<_> = made.open_document(copy).map_or_default(|copied| {
            original
                .data()
                .iter()
                .copied()
                .zip(copied.data().iter().copied())
                .collect()
        });
        let mut cb = project::ChangeBuilder::from(&made);
        for (from, to) in &pairs {
            kinds.copy_user_state([&made, &made], *from, *to, &mut cb);
        }
        copy_user_state(project, cb, reg);
        *shown = Arc::new(
            project
                .create_view(reg)
                .expect("modules of an applied change are registered"),
        );
        for (from, to) in pairs {
            if let Some(handle) = self.thumbnails.handle(path, from) {
                self.thumbnails.show_until_rendered(path, to, handle);
            }
            self.refresh_thumbnail(path, to);
        }
        Ok((copy, left_out))
    }

    /// Selects the row of `copy` on the page in its open folder, clearing a filter hiding it, and
    /// scrolls it into view.
    pub(crate) fn reveal(&mut self, path: &Path, copy: DocumentId) -> iced::Task<Message> {
        let Some(view) = self.project_view_of(path).cloned() else {
            return iced::Task::none();
        };
        let Some(document) = view.open_document(copy) else {
            return iced::Task::none();
        };
        if !document
            .name()
            .to_lowercase()
            .contains(&self.home.filter.to_lowercase())
        {
            self.home.filter.clear();
        }
        if let Some(FolderPath::Path(mut folder)) = document.path().map(DocPath::parent) {
            loop {
                self.home
                    .expanded
                    .insert((path.to_path_buf(), folder.clone()));
                match folder.parent() {
                    FolderPath::Path(parent) => folder = parent,
                    FolderPath::Root => break,
                }
            }
        }
        self.home.selected = Some(Item::Document(copy));
        iced::advanced::widget::operate(Reveal::default()).discard()
    }

    /// Whether Undo on the project page may take back the copy it would take back next, else
    /// the name of a document of it: no change of the copy is in effect and no draft is open on it.
    pub(crate) fn kept_copy(&self, path: &Path) -> Option<String> {
        let (project, view) = self.project_of(path)?;
        let kinds = crate::workspaces::kinds();
        let mut copies =
            (project.history_changes(false).iter()).filter_map(|change| match change {
                project::Change::DuplicateDocument { document, .. } => Some(*document),
                project::Change::CreateDocument { id, .. } if self.home.copies.contains(id) => {
                    Some(*id)
                }
                _ => None,
            });
        copies.find_map(|copy| {
            let document = view.open_document(copy)?;
            let owned: BTreeSet<_> = document.data().iter().copied().collect();
            (project.edited_in(&owned) || owned.iter().any(|d| kinds.has_draft(view, *d)))
                .then(|| document.name().into_owned())
        })
    }
}

/// Gives a copy of a document the user state in `cb`, or none of it where the project does not take
/// it, as with a Section on a face whose name nests too deeply to be shared.
pub fn copy_user_state(
    project: &mut project::Project,
    cb: project::ChangeBuilder,
    reg: &project::ModuleRegistry,
) {
    match project.apply_user_state(cb, reg) {
        Err(project::ApplyError::Refused(refusal)) => {
            log::warn!("a copy starts without the user state of its original: {refusal}");
        }
        applied => applied.expect("user state of a registered module applies"),
    }
}

/// Where the copy of `original` lands: beside it, named with the first free number in brackets
/// after its name, counting on from a number it ends in.
///
/// # Errors
/// Returns the [`project::PathCreationError`] of a name that can't be a path.
fn free_path(
    view: &project::ProjectView,
    original: &project::DocumentView<'_>,
) -> Result<DocPath, project::PathCreationError> {
    let mut at = match original.path() {
        Some(path) => path.clone(),
        None => DocPath::in_folder(&FolderPath::Root, &original.name())?,
    };
    loop {
        at = at.increment_name_suffix();
        if !view.path_taken(&at) {
            return Ok(at);
        }
    }
}

/// Finds the selected row and the page around it, then scrolls the page to show the row.
#[derive(Default)]
pub struct Reveal {
    page: Option<(iced::Rectangle, iced::Vector)>,
    row: Option<iced::Rectangle>,
}

impl Reveal {
    /// How far the page is scrolled down, and whether the selected row it found shows whole.
    #[cfg(debug_driver)]
    pub fn shown(&self) -> Option<(f32, bool)> {
        let ((page, scrolled), row) = (self.page?, self.row?);
        let top = row.y - page.y - scrolled.y;
        Some((scrolled.y, top >= 0.0 && top + row.height <= page.height))
    }
}

impl Operation for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::widget::Id>,
        bounds: iced::Rectangle,
        _content_bounds: iced::Rectangle,
        translation: iced::Vector,
        _state: &mut dyn operation::Scrollable,
    ) {
        if id == Some(&iced::widget::Id::new(PAGE_SCROLL_ID)) {
            self.page = Some((bounds, translation));
        }
    }

    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        if id == Some(&iced::widget::Id::new(SELECTED_ROW_ID)) {
            self.row = Some(bounds);
        }
    }

    fn finish(&self) -> Outcome<()> {
        let (Some((page, scrolled)), Some(row)) = (self.page, self.row) else {
            return Outcome::None;
        };
        let top = row.y - page.y;
        let bottom = top + row.height;
        let y = if top < scrolled.y {
            top - REVEAL_MARGIN
        } else if bottom > scrolled.y + page.height {
            bottom - page.height + REVEAL_MARGIN
        } else {
            return Outcome::None;
        };
        Outcome::Chain(Box::new(operation::scrollable::scroll_to(
            iced::widget::Id::new(PAGE_SCROLL_ID),
            operation::scrollable::AbsoluteOffset {
                x: None,
                y: Some(y.max(0.0)),
            },
        )))
    }
}

/// Room kept above or below a row scrolled into view.
const REVEAL_MARGIN: f32 = 24.0;
