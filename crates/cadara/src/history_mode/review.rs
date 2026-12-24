//! The review of a merge in a tab in History (`docs/specs/branches.md` sections 5 and 6).
//!
//! The open branch before the merge, the source and the result show as read only copies in the
//! place of the selected point, and the dialog lists what there is to look at. What replays the
//! project runs in a [`Worker`], which has the session meanwhile, so the dialog draws what was
//! [`Listed`] last. Nothing is written before `Merge`.

#[cfg(debug_driver)]
mod debug;
mod dialog;
mod show;
mod work;

use super::follow::{Follow, Landing};
use super::HistoryMode;
use crate::tabs::Tab;
use crate::App;
use iced::time::Instant;
use merge_review::{Progress, Session};
use model_cache::ModelCache;
use project::{AcceptMergeError, BranchId, DataId, ProjectView, UserStateAt};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use work::{Listed, Outcome, Step, Worked, Worker};
use workspace_kit::kinds::WorkspaceState;

/// Names the dialog of the review.
pub const KEY: &str = "merge-review";

/// Messages of the review, see `App::update_review`.
#[derive(Debug, Clone)]
pub enum ReviewMessage {
    /// Reviews the merge of this branch into the open one.
    Open(BranchId),
    Show(State),
    Select(Place),
    Merge,
    Cancel,
    /// Works the merge out again after it failed.
    Retry,
    /// The dialog is this tall.
    Measured(f32),
}

/// The states of a merge the view shows one of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The open branch before the merge.
    Before,
    Source,
    Result,
}

impl State {
    const ALL: [Self; 3] = [Self::Before, Self::Source, Self::Result];
}

/// What an item is about, to show and select it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    data: DataId,
    /// The name of its document.
    document: String,
    object: Option<Value>,
    /// The name of the object.
    name: Option<String>,
}

/// An open review.
#[allow(clippy::struct_excessive_bools)]
pub struct MergeReview {
    from: BranchId,
    /// The names of the open branch and the source.
    names: [String; 2],
    worker: Worker,
    /// `None` while the worker has it.
    session: Option<Box<Session>>,
    /// `None` until the merge is worked out.
    listed: Option<Listed>,
    /// The worker works the merge out again.
    refreshing: bool,
    /// The project changed, so the open branch may have.
    changed: bool,
    /// One of the two branches has another name than the listed texts say.
    renamed: bool,
    /// The open branch changed, which the review says once it is worked out again.
    moved: bool,
    failed: bool,
    /// `Merge` was pressed.
    merging: bool,
    working_since: Instant,
    /// What changed without a press, as the open branch did.
    notes: Vec<String>,
    progress: Option<Progress>,
    /// The check of the models goes on without waiting for a build.
    checks_on: bool,
    /// The names of what did not build, so its problems may be missing.
    unbuilt: Vec<String>,
    /// Length of the project's log when it was looked at last.
    log_len: usize,
    state: State,
    follow: Follow<Option<State>>,
    /// The data the view shows, or would where the state has it.
    data: DataId,
    /// The name of its document.
    document: String,
    /// The shown state lacks the data.
    absent: bool,
    selected: Option<Place>,
    /// The view has yet to select the object of the selected item.
    selects: bool,
    /// The shown state lacks that object.
    missing: bool,
    /// The views of the documents shown before.
    left: HashMap<DataId, viewport::Viewport>,
    /// The view shows a document for the first time, whose model has yet to come clear of the
    /// dialog.
    frames: bool,
    /// Height of the dialog.
    height: f32,
}

impl MergeReview {
    fn new(from: BranchId, names: [String; 2], data: DataId, document: String) -> Self {
        Self {
            from,
            names,
            worker: Worker::default(),
            session: None,
            listed: None,
            refreshing: false,
            changed: false,
            renamed: false,
            moved: false,
            failed: false,
            merging: false,
            working_since: Instant::now(),
            notes: Vec::new(),
            progress: None,
            checks_on: false,
            unbuilt: Vec::new(),
            log_len: 0,
            state: State::Result,
            follow: Follow::new(None),
            data,
            document,
            absent: false,
            selected: None,
            selects: false,
            missing: false,
            left: HashMap::new(),
            frames: false,
            height: 0.0,
        }
    }

    /// Whether `Merge` takes a press.
    const fn can_merge(&self) -> bool {
        self.listed.is_some() && !self.failed && !self.refreshing
    }

    /// A state of the merge shows, in place of the point from before the review.
    pub(super) const fn shows(&self) -> bool {
        self.listed.is_some()
    }

    /// Height of the dialog, 0 until it is measured.
    pub(crate) const fn height(&self) -> f32 {
        self.height
    }

    /// The shown state lacks the document.
    pub(super) const fn absent(&self) -> bool {
        self.absent
    }

    /// Something goes on that no landing build wakes the app for.
    pub(crate) const fn busy(&self) -> bool {
        self.worker.busy() || self.checks_on || self.selects
    }

    /// Something of the review is still being worked out or checked.
    #[cfg(debug_driver)]
    pub(crate) fn unsettled(&self) -> bool {
        self.busy() || self.progress.is_some() || self.follow.landing != Landing::Landed
    }

    fn state_name(&self, state: State) -> String {
        let [into, from] = &self.names;
        match state {
            State::Before => format!("{into} before merge"),
            State::Source => from.clone(),
            State::Result => "Result preview".into(),
        }
    }

    /// `state` as a place inside a sentence.
    fn state_place(&self, state: State) -> String {
        match state {
            State::Result => "the result".into(),
            _ => self.state_name(state),
        }
    }

    /// What the tag calls the model on screen.
    pub(super) fn tag(&self) -> String {
        let shown = self.state_name(self.state);
        if self.absent {
            return shown;
        }
        let missing = matches!(self.follow.landing, Landing::Missing(_));
        let on_screen = self.follow.on_screen;
        let landed = self.follow.landing == Landing::Landed;
        match on_screen.map(|state| self.state_name(state)) {
            Some(_) if on_screen == Some(self.state) => {
                let object = self.selected.as_ref().and_then(|place| place.name.as_ref());
                match object.filter(|_| self.missing) {
                    _ if missing => format!("{shown} · did not build"),
                    _ if !landed => format!("{shown} · Building"),
                    Some(object) => {
                        let place = self.state_place(self.state);
                        format!("{object} doesn't exist in {place}")
                    }
                    None => shown,
                }
            }
            Some(before) if missing => format!("{before} · {shown} did not build"),
            Some(before) => format!("{before} · Building {shown}"),
            None if missing => format!("{shown} · did not build"),
            None => format!("{shown} · Building"),
        }
    }

    /// Why the view is empty.
    pub(super) fn absent_text(&self) -> String {
        let place = self.state_place(self.state);
        format!("{} doesn't exist in {place}.", self.document)
    }

    /// What tells the file of an export of the shown state from others.
    pub(super) fn stamp(&self) -> Option<String> {
        match self.state {
            State::Before => None,
            State::Source => {
                let safe = |c: char| if c.is_alphanumeric() { c } else { '-' };
                Some(self.names[1].chars().map(safe).collect())
            }
            State::Result => Some("merge preview".into()),
        }
    }

    /// Notes what the view drew of `data` for the shown state, whose copy has the view `view`.
    pub(super) fn follow(
        &mut self,
        view: &Arc<ProjectView>,
        viewport: &viewport::Viewport,
        cache: &ModelCache,
        data: DataId,
    ) {
        if !self.absent {
            let state = Some(self.state);
            self.follow.go_on(state, view, viewport, cache, data);
        }
    }

    /// Takes up what the worker worked out. Gives back whether the view shows another state now.
    fn take(&mut self, worked: Worked) -> bool {
        let Worked { session, listed } = worked;
        let first = self.listed.is_none();
        let refreshed = std::mem::take(&mut self.refreshing);
        if std::mem::take(&mut self.moved) {
            let [into, _] = &self.names;
            self.notes = vec![format!("{into} changed, review the result again.")];
        }
        self.session = Some(Box::new(session));
        self.listed = Some(listed);
        self.checks_on = true;
        first || refreshed
    }
}

/// The review open in the tab at `index`.
fn review_in(tabs: &mut [Tab], index: usize) -> Option<&mut MergeReview> {
    tabs.get_mut(index)?.history.as_deref_mut()?.review_mut()
}

impl HistoryMode {
    fn review_mut(&mut self) -> Option<&mut MergeReview> {
        self.review.as_deref_mut()
    }

    /// Why `branch` can't be merged into the open one, `None` where it can.
    pub(crate) fn merge_blocked(&self) -> Option<String> {
        let source = self.row();
        (!self.unmerged).then(|| {
            let open = self.branch_name(self.open);
            format!("{} has no changes {open} doesn't have.", source.name)
        })
    }
}

impl App {
    /// The review on screen waits for time to pass or a thread to end.
    pub(crate) fn reviews_on_time(&self) -> bool {
        let review = self.shown_history().and_then(HistoryMode::review);
        review.is_some_and(MergeReview::busy)
    }

    pub(crate) fn update_review(&mut self, message: ReviewMessage) {
        let Some(index) = self.active_doc else {
            return;
        };
        if let ReviewMessage::Open(from) = message {
            self.open_review(index, from);
            return;
        }
        let Some(review) = review_in(&mut self.tabs, index) else {
            return;
        };
        match message {
            ReviewMessage::Open(_) => {}
            ReviewMessage::Show(state) => {
                if review.state != state {
                    self.show_state(index, state);
                }
            }
            ReviewMessage::Select(place) => {
                let state = review.state;
                let other = review.data != place.data;
                if other {
                    review.data = place.data;
                    review.document.clone_from(&place.document);
                }
                review.selected = Some(place);
                review.selects = true;
                if other || review.absent {
                    self.show_state(index, state);
                }
            }
            ReviewMessage::Merge => review.merging = review.can_merge(),
            ReviewMessage::Cancel => self.close_review(index),
            ReviewMessage::Measured(height) => review.height = height,
            ReviewMessage::Retry => {
                let from = review.from;
                self.close_review(index);
                self.open_review(index, from);
            }
        }
    }

    /// Esc closes a review, `false` while none shows.
    pub(crate) fn escape_review(&mut self) -> bool {
        let shown = self.shown_history().and_then(HistoryMode::review).is_some();
        if let Some(index) = self.active_doc.filter(|_| shown) {
            self.close_review(index);
        }
        shown
    }

    /// Opens the review of the merge of `from` into the open branch in the tab at `index`. The
    /// view keeps its point until the merge is worked out.
    fn open_review(&mut self, index: usize, from: BranchId) {
        // A tool open in the workspace would take the place of the review.
        for _ in 0..8 {
            if self.view_absent() || self.with_workspace(WorkspaceState::escape) != Some(true) {
                break;
            }
        }
        let document = self.document_name();
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        let data = tab.data;
        let Some(history) = tab.history.as_deref_mut() else {
            return;
        };
        let listed = history.branches.iter().any(|branch| branch.id == from);
        if history.review.is_some() || !listed || from == history.open {
            return;
        }
        let Ok(copy) = self
            .project
            .read_only_at(&self.reg, None, UserStateAt::Present)
        else {
            return;
        };
        let names = [history.open, from].map(|branch| history.branch_name(branch).to_owned());
        let mut review = MergeReview::new(from, names, data, document);
        review.log_len = self.project.log_len();
        review
            .worker
            .start(Step::Propose(Box::new(copy), from), &self.reg);
        history.passing = None;
        history.review = Some(Box::new(review));
        tab.menu = None;
        self.branch_dialog = None;
        self.gallery = None;
        self.tool_search = None;
    }

    /// Goes on with the review of the tab on screen at `index`, `false` where none is open.
    pub(super) fn go_on_reviewing(&mut self, index: usize) -> bool {
        let Some(review) = review_in(&mut self.tabs, index) else {
            return false;
        };
        let log_len = self.project.log_len();
        if review.log_len != log_len {
            review.log_len = log_len;
            review.changed = true;
            let branches = self.project.branches(&self.reg).unwrap_or_default();
            let with_id = |id| branches.iter().find(|branch| branch.id == id);
            let Some(from) = with_id(review.from) else {
                let [_, from] = &review.names;
                let closed =
                    format!("{from} was deleted, so its review closed. Nothing was merged.");
                self.close_review(index);
                self.show_notice(closed);
                return false;
            };
            if let Some(into) = with_id(self.project.current_branch()) {
                let names = [into, from].map(|branch| branch.name.clone());
                review.renamed |= review.names != names;
                review.names = names;
            }
        }
        match review.worker.poll(&self.reg) {
            Some(Outcome::Done(worked)) => {
                let shows = review.take(*worked);
                let state = review.state;
                if shows {
                    self.show_state(index, state);
                }
            }
            Some(Outcome::Failed(error)) => {
                log::error!("working out a merge failed: {error}");
                review.failed = true;
                review.merging = false;
            }
            Some(Outcome::Next(_)) | None => {}
        }
        if !self.start_step(index) {
            return false;
        }
        self.check_models(index);
        self.select_reviewed(index);
        true
    }

    /// Starts what the review of the tab at `index` has to work out next, `false` once it merged.
    fn start_step(&mut self, index: usize) -> bool {
        let Some(review) = review_in(&mut self.tabs, index) else {
            return false;
        };
        let Some(session) = review.session.take() else {
            return true;
        };
        let changed = std::mem::take(&mut review.changed);
        let moved = changed && !session.is_current(&self.project, &self.reg);
        if moved || std::mem::take(&mut review.renamed) {
            if let Ok(copy) = self
                .project
                .read_only_at(&self.reg, None, UserStateAt::Present)
            {
                review.refreshing = true;
                review.moved = moved;
                review.merging &= !moved;
                review.working_since = Instant::now();
                let step = Step::Refresh(session, Box::new(copy));
                review.worker.start(step, &self.reg);
                return true;
            }
        }
        if !std::mem::take(&mut review.merging) {
            review.session = Some(session);
            return true;
        }
        match session.accept(&mut self.project, &self.reg) {
            Ok(_) => {
                let [into, from] = &review.names;
                let merged = format!("Merged {from} into {into}. Undo it on the Projects page.");
                if let Some(history) = self.tabs[index].history.as_deref_mut() {
                    history.review = None;
                }
                self.project_view = Arc::new(
                    self.project
                        .create_view(&self.reg)
                        .expect("modules of an open project are registered"),
                );
                let home = self.tabs[index].home();
                self.close_history(index);
                // The merge may delete the document of the tab.
                self.close_vanished_tabs();
                let stays = |index: &usize| self.tabs[*index].home() == home;
                if let Some(index) = self.active_doc.filter(stays) {
                    self.enter_present(index);
                }
                if self.active_doc.is_some() {
                    self.show_notice(merged);
                } else {
                    self.show_page_notice(merged);
                }
                false
            }
            Err(error) => {
                review.session = Some(session);
                if error == AcceptMergeError::Moved {
                    review.changed = true;
                    return self.start_step(index);
                }
                review.notes = vec![error.to_string()];
                true
            }
        }
    }

    /// Goes on checking the models of the review of the tab at `index`, what the view shows first.
    fn check_models(&mut self, index: usize) {
        let Some(review) = review_in(&mut self.tabs, index) else {
            return;
        };
        let data = review.data;
        let Some(session) = &mut review.session else {
            return;
        };
        let before = session.checking();
        let done = session.check(&self.reg, &self.model_cache, Some(data));
        review.progress = session.checking();
        review.checks_on = !done && review.progress != before;
        if done || before.is_none() {
            let name = |data| workspace_kit::documents::source_name(session.result(), data);
            review.unbuilt = session.unbuilt().map(name).collect();
        }
        if done {
            if let Some(listed) = &mut review.listed {
                listed.review = session.review().clone();
            }
        }
    }
}
