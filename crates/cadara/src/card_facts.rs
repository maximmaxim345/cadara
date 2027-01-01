//! What the Projects page, the title and the tabs show of an open project and has to be read from
//! its whole log, read once per view of the project instead of with every redraw.

use crate::App;
use project::{DocumentId, ProjectView};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Weak};
use workspace_kit::document_order::{Group, Placed};
use workspace_kit::ui::library::{self, CardDraft};

/// The facts of each open project by its folder.
#[derive(Default)]
pub struct CardFacts(RefCell<HashMap<PathBuf, Rc<Facts>>>);

#[derive(Default)]
struct Facts {
    /// The view they were read from. A change of the project makes a new one.
    view: Weak<ProjectView>,
    edited: OnceCell<Arc<HashMap<DocumentId, u64>>>,
    drafts: OnceCell<Arc<[CardDraft]>>,
    several: OnceCell<bool>,
    groups: OnceCell<Arc<HashMap<DocumentId, Group>>>,
}

impl CardFacts {
    fn of(&self, path: &Path, view: &Arc<ProjectView>) -> Rc<Facts> {
        let mut all = self.0.borrow_mut();
        let known = all
            .get(path)
            .filter(|facts| std::ptr::eq(facts.view.as_ptr(), Arc::as_ptr(view)));
        if let Some(facts) = known {
            return Rc::clone(facts);
        }
        let facts = Rc::new(Facts {
            view: Arc::downgrade(view),
            ..Facts::default()
        });
        all.insert(path.to_path_buf(), Rc::clone(&facts));
        facts
    }
}

impl App {
    /// When each document of the open project at `path` was last edited, in seconds since the
    /// epoch.
    pub(crate) fn edit_times(&self, path: &Path) -> Arc<HashMap<DocumentId, u64>> {
        let Some((project, view)) = self.project_of(path) else {
            return Arc::default();
        };
        let facts = self.card_facts.of(path, view);
        let edited = facts.edited.get_or_init(|| {
            let times = project.document_edit_times(view, &self.reg).into_iter();
            Arc::new(
                times
                    .map(|(id, time)| (id, storage::layout::epoch_secs(time)))
                    .collect(),
            )
        });
        Arc::clone(edited)
    }

    /// What lists show each document of the open project at `path` among.
    pub(crate) fn document_groups(&self, path: &Path) -> Arc<HashMap<DocumentId, Group>> {
        let Some((_, view)) = self.project_of(path) else {
            return Arc::default();
        };
        let facts = self.card_facts.of(path, view);
        let groups = facts.groups.get_or_init(|| {
            let placed = Placed::of(view);
            let group = |d: project::DocumentView| (d.id, placed.group(d.kind(), d.primary()));
            Arc::new(view.documents().map(group).collect())
        });
        Arc::clone(groups)
    }

    /// The drafts of the project at `path` as the Projects page marks them, live when it is open.
    pub(crate) fn card_drafts(&self, path: &Path) -> Arc<[CardDraft]> {
        let Some((project, view)) = self.project_of(path) else {
            let listed = self.home_listing.project(path);
            return listed.map_or_else(|| Arc::from([]), |p| p.kept.as_slice().into());
        };
        let facts = self.card_facts.of(path, view);
        let drafts = facts
            .drafts
            .get_or_init(|| self.read_card_drafts(path, project, view).into());
        Arc::clone(drafts)
    }

    /// Whether the open project at `path` lists several branches, also one that a change its
    /// deletion did not know brought back.
    pub(crate) fn kept_a_deleted_branch(&self, path: &Path) -> bool {
        let Some((project, view)) = self.project_of(path) else {
            return false;
        };
        let several = || project.branches(&self.reg).is_ok_and(|b| b.len() > 1);
        *self.card_facts.of(path, view).several.get_or_init(several)
    }

    fn read_card_drafts(
        &self,
        path: &Path,
        project: &project::Project,
        view: &ProjectView,
    ) -> Vec<CardDraft> {
        let kinds = crate::workspaces::kinds();
        let mut drafts: Vec<_> = view
            .documents()
            .flat_map(|d| {
                d.data()
                    .iter()
                    .map(|&data| (d.id, data))
                    .collect::<Vec<_>>()
            })
            .filter(|&(_, data)| kinds.has_draft(view, data))
            .map(|(document, data)| CardDraft {
                document,
                data,
                branch: None,
            })
            .collect();
        let kept = self
            .autosaves()
            .find(|autosave| autosave.path() == path)
            .map_or(&[][..], storage::files::Autosave::kept);
        let open = project.current_branch();
        let parked: Vec<_> = kept.iter().filter(|draft| draft.branch != open).collect();
        if !parked.is_empty() {
            let branches = library::branch_names(project, &self.reg);
            drafts.extend(parked.into_iter().filter_map(|kept| {
                let place = (kept.branch, kept.document, kept.data);
                library::card_draft(place, open, &branches)
            }));
        }
        drafts
    }
}
