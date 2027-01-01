//! The review of a merge in a tab in History, or of the items left in the open branch
//! (`docs/specs/branches.md` sections 5 to 7).
//!
//! The open branch before the merge, the source and the result show as read only copies in the
//! place of the selected point, and the dialog lists what there is to look at. What replays the
//! project runs in a [`Worker`], which has the session meanwhile, so the dialog draws what was
//! [`Listed`] last with the choices pressed since filled in. A merge writes nothing before `Merge`.

#[cfg(debug_driver)]
mod debug;
mod dialog;
mod left;
mod show;
mod work;

pub use dialog::counted;

texts::area!(words, "merge");

use super::follow::{Follow, Landing};
use super::HistoryMode;
use crate::tabs::Tab;
use crate::App;
use iced::time::Instant;
use merge_review::{About, Field, Progress, Session};
use model_cache::ModelCache;
use project::{AcceptMergeError, BranchId, DataId, ProjectView, ReviewItem, UserStateAt};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use work::{Choice, Listed, Outcome, Step, Worked, Worker};
use workspace_kit::kinds::WorkspaceState;

/// Names the dialog of the review.
pub const KEY: &str = "merge-review";

/// Messages of the review, see `App::update_review`.
#[derive(Debug, Clone)]
pub enum ReviewMessage {
    /// Reviews the merge of this branch into the open one.
    Open(BranchId),
    /// Reviews the items left in the open branch.
    OpenLeft,
    Show(State),
    Select(Place),
    /// Presses an input of an item, which takes the choice back where it is the chosen one.
    Choose(Box<(ReviewItem, Value)>),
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
    /// The source of the merge, `None` for the items left in the open branch.
    from: Option<BranchId>,
    /// The names of the open branch and the source, empty without one.
    names: [String; 2],
    worker: Worker,
    /// `None` while the worker has it.
    session: Option<Box<Session>>,
    /// `None` until the merge is worked out.
    listed: Option<Listed>,
    /// The choices not in the result yet, in the order they were pressed.
    choices: VecDeque<Choice>,
    /// The worker has the first of them.
    choosing: bool,
    /// The worker works the merge out again.
    refreshing: bool,
    /// The project changed, so the open branch may have.
    changed: bool,
    /// One of the two branches has another name than the listed texts say.
    renamed: bool,
    /// The open branch changed, which the review says once it is worked out again.
    moved: bool,
    failed: bool,
    /// `Merge` was pressed and waits for the choices before it.
    merging: bool,
    working_since: Instant,
    refused: Option<(ReviewItem, String)>,
    /// The item settled last, of those left, with what tells of it.
    settled: Option<(ReviewItem, String)>,
    /// What changed without a press: the open branch, and the choices given back.
    notes: Vec<String>,
    progress: Option<Progress>,
    /// The check of the models goes on without waiting for a build.
    checks_on: bool,
    /// The names of what did not build, so its problems may be missing.
    unbuilt: Vec<String>,
    /// Length of the project's log when it was looked at last.
    log_mark: (u64, usize),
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
    /// The label of `Merge`.
    action: String,
}

impl MergeReview {
    fn new(from: Option<BranchId>, names: [String; 2], data: DataId, document: String) -> Self {
        let mut review = Self {
            from,
            names,
            worker: Worker::default(),
            session: None,
            listed: None,
            choices: VecDeque::new(),
            choosing: false,
            refreshing: false,
            changed: false,
            renamed: false,
            moved: false,
            failed: false,
            merging: false,
            working_since: Instant::now(),
            refused: None,
            settled: None,
            notes: Vec::new(),
            progress: None,
            checks_on: false,
            unbuilt: Vec::new(),
            log_mark: (0, 0),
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
            action: String::new(),
        };
        review.name_action();
        review
    }

    fn fields(&self) -> impl Iterator<Item = (&merge_review::Item, &Field)> {
        let review = self.listed.iter().map(|listed| &listed.review);
        review
            .flat_map(merge_review::Review::items)
            .filter_map(|item| match &item.about {
                About::Field(field) => Some((item, &**field)),
                _ => None,
            })
    }

    /// The value chosen for `field`, with the presses the result does not show yet.
    fn chosen<'a>(&'a self, field: &'a Field) -> Option<&'a Value> {
        let pressed = self.choices.iter().rev();
        let mut pressed = pressed.filter(|(item, _)| item.is_same_as(&field.item));
        pressed
            .next()
            .map_or(field.chosen.as_ref(), |(_, value)| value.as_ref())
    }

    /// How many items wait for a choice.
    fn left(&self) -> usize {
        let fields = self.fields();
        fields
            .filter(|(_, field)| self.chosen(field).is_none())
            .count()
    }

    fn has_choices(&self) -> bool {
        self.fields().any(|(_, field)| self.chosen(field).is_some())
    }

    fn name_action(&mut self) {
        self.action = words::merge_accept(self.left());
    }

    /// The field of `item` with its object, like "Depth of Extrude 1".
    fn field_name(&self, item: &ReviewItem) -> Option<String> {
        let mut fields = self.fields();
        let (listed, field) = fields.find(|(_, field)| field.item.is_same_as(item))?;
        Some(listed.name.as_ref().map_or_else(
            || field.label.clone(),
            |name| words::merge_field(&field.label, name),
        ))
    }

    /// Whether `Merge` takes a press.
    const fn can_merge(&self) -> bool {
        self.listed.is_some() && !self.failed && !self.refreshing && !self.of_left()
    }

    /// It is of a merge, not of the items left.
    pub(super) const fn merges(&self) -> bool {
        !self.of_left()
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
            _ if self.of_left() => into.clone(),
            State::Before => words::merge_before(into),
            State::Source => from.clone(),
            State::Result => words::merge_preview().into(),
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
                    _ if missing => words::merge_build_failed(shown),
                    _ if !landed => words::merge_building(shown),
                    Some(object) => match self.state {
                        _ if self.of_left() => words::merge_missing(object, shown),
                        State::Before => words::merge_missing_before(object, &self.names[0]),
                        State::Source => words::merge_missing(object, shown),
                        State::Result => words::merge_missing_result(object),
                    },
                    None => shown,
                }
            }
            Some(before) if missing => words::merge_next_failed(before, shown),
            Some(before) => words::merge_building_next(before, shown),
            None if missing => words::merge_build_failed(shown),
            None => words::merge_building(shown),
        }
    }

    /// Why the view is empty.
    pub(super) fn absent_text(&self) -> String {
        let [into, from] = &self.names;
        match self.state {
            _ if self.of_left() => words::merge_absent(&self.document, into),
            State::Before => words::merge_absent_before(&self.document, into),
            State::Source => words::merge_absent(&self.document, from),
            State::Result => words::merge_absent_result(&self.document),
        }
    }

    /// What tells the file of an export of the shown state from others.
    pub(super) fn stamp(&self) -> Option<String> {
        match self.state {
            _ if self.of_left() => None,
            State::Before => None,
            State::Source => {
                let safe = |c: char| if c.is_alphanumeric() { c } else { '-' };
                Some(self.names[1].chars().map(safe).collect())
            }
            State::Result => Some(texts::untranslated("merge preview").into()),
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
        let Worked {
            session,
            listed,
            dropped,
            refused,
        } = worked;
        let first = self.listed.is_none();
        let refreshed = std::mem::take(&mut self.refreshing);
        let Some(session) = session else {
            self.take_left(listed);
            return true;
        };
        let mut chosen = std::mem::take(&mut self.choosing);
        if chosen {
            self.choices.pop_front();
        }
        if std::mem::take(&mut self.moved) {
            let [into, _] = &self.names;
            self.notes = vec![words::merge_changed(into)];
        }
        let given_back = self.list(listed, &dropped);
        chosen &= refused.is_none();
        self.merging &= refused.is_none() && !given_back;
        self.refused = refused.or_else(|| self.refused.take());
        self.session = Some(session);
        self.checks_on = true;
        first || refreshed || (chosen && self.state == State::Result)
    }

    /// Lists `listed` and notes each choice given back: those of `dropped` and those pressed since
    /// for an item it lacks. Gives back whether there are any.
    fn list(&mut self, listed: Listed, dropped: &[ReviewItem]) -> bool {
        let mut given_back: Vec<_> = dropped.iter().map(|item| self.field_name(item)).collect();
        let waiting = std::mem::take(&mut self.choices).into_iter();
        let waiting: Vec<_> = waiting
            .map(|choice| (self.field_name(&choice.0), choice))
            .collect();
        self.listed = Some(listed);
        for (name, choice) in waiting {
            if self.field_name(&choice.0).is_some() {
                self.choices.push_back(choice);
            } else if choice.1.is_some() {
                given_back.push(name);
            }
        }
        for name in given_back.iter().flatten() {
            let note = words::merge_dropped(name);
            if !self.notes.contains(&note) {
                self.notes.push(note);
            }
        }
        !given_back.is_empty()
    }

    /// Presses `value` for `item`, or takes the choice back where it is the chosen one.
    fn press(&mut self, item: ReviewItem, value: Value) {
        let mut fields = self.fields();
        let Some((_, field)) = fields.find(|(_, field)| field.item.is_same_as(&item)) else {
            return;
        };
        let value = (self.chosen(field) != Some(&value)).then_some(value);
        drop(fields);
        // The worker already has the first one.
        let kept = self
            .choices
            .drain(usize::from(self.choosing).min(self.choices.len())..);
        let mut waiting: Vec<Choice> = kept.filter(|(i, _)| !i.is_same_as(&item)).collect();
        waiting.push((item, value));
        self.choices.extend(waiting);
        self.refused = None;
        self.notes.clear();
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
            words::merge_up_to_date(&source.name, open)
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
            self.open_review(index, Some(from));
            return;
        }
        if matches!(message, ReviewMessage::OpenLeft) {
            self.open_review(index, None);
            return;
        }
        let Some(review) = review_in(&mut self.tabs, index) else {
            return;
        };
        match message {
            ReviewMessage::Open(_) | ReviewMessage::OpenLeft => {}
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
            ReviewMessage::Choose(choice) => {
                let (item, value) = *choice;
                if review.of_left() {
                    self.settle_left(index, item, value);
                    return;
                }
                review.press(item, value);
                review.name_action();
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

    /// Esc closes a review without choices, and says how to discard them where there are some.
    /// `false` while no review shows.
    pub(crate) fn escape_review(&mut self) -> bool {
        let Some(review) = self.shown_history().and_then(HistoryMode::review) else {
            return false;
        };
        if review.has_choices() && !review.of_left() {
            self.show_notice(words::merge_discard().into());
        } else if let Some(index) = self.active_doc {
            self.close_review(index);
        }
        true
    }

    /// Opens the review of the merge of `from` into the open branch in the tab at `index`, or of
    /// the items left in it while `None`. The view keeps its point until they are worked out.
    fn open_review(&mut self, index: usize, from: Option<BranchId>) {
        // A tool open in the workspace would take the place of the review.
        for _ in 0..8 {
            if self.view_absent() || self.with_workspace(WorkspaceState::escape) != Some(true) {
                break;
            }
        }
        let document = self.document_name();
        let log_mark = self.log_mark();
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        let data = tab.data;
        let Some(history) = tab.history.as_deref_mut() else {
            return;
        };
        let can_merge = |from: BranchId| {
            from != history.open && history.branches.iter().any(|branch| branch.id == from)
        };
        if history.review.is_some() || !from.is_none_or(can_merge) {
            return;
        }
        let Ok(copy) = self
            .project
            .read_only_at(&self.reg, None, UserStateAt::Present)
        else {
            return;
        };
        let name = |branch| history.branch_name(branch).to_owned();
        let names = [name(history.open), from.map_or_default(name)];
        let mut review = MergeReview::new(from, names, data, document);
        review.log_mark = log_mark;
        let copy = Box::new(copy);
        let step = match from {
            Some(from) => Step::Propose(copy, from),
            None => Step::Left(copy),
        };
        review.worker.start(step, &self.reg);
        history.passing = None;
        history.review = Some(Box::new(review));
        tab.menu = None;
        self.branch_dialog = None;
        self.gallery = None;
        self.tool_search = None;
    }

    /// Goes on with the review of the tab on screen at `index`, `false` where none is open.
    pub(super) fn go_on_reviewing(&mut self, index: usize) -> bool {
        let log_mark = self.log_mark();
        let Some(review) = review_in(&mut self.tabs, index) else {
            return false;
        };
        if review.log_mark != log_mark {
            review.log_mark = log_mark;
            review.changed = true;
            let branches = self.project.branches(&self.reg).unwrap_or_default();
            let with_id = |id| branches.iter().find(|branch| branch.id == id);
            let from = review.from.map(with_id);
            if from == Some(None) {
                let [into, from] = &review.names;
                let closed = words::merge_deleted(from, into);
                self.close_review(index);
                self.show_notice(closed);
                return false;
            }
            if let Some(into) = with_id(self.project.current_branch()) {
                let from = from.flatten().map(|branch| branch.name.clone());
                let names = [into.name.clone(), from.unwrap_or_default()];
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
        if let Some(review) = review_in(&mut self.tabs, index) {
            review.name_action();
        }
        true
    }

    /// Starts what the review of the tab at `index` has to work out next, `false` once it merged.
    fn start_step(&mut self, index: usize) -> bool {
        let Some(review) = review_in(&mut self.tabs, index) else {
            return false;
        };
        if review.of_left() {
            self.list_left(index);
            return true;
        }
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
        if let Some(choice) = review.choices.front().cloned() {
            review.choosing = true;
            review.working_since = Instant::now();
            let step = Step::Choose(session, Box::new(choice));
            review.worker.start(step, &self.reg);
            return true;
        }
        if !std::mem::take(&mut review.merging) {
            review.session = Some(session);
            return true;
        }
        let tab = self.undoes_choices(index, session.result());
        let accepted = session.accept(&mut self.project, &self.reg, tab);
        let own = self.tabs[index].home().1 == tab;
        let Some(review) = review_in(&mut self.tabs, index) else {
            return false;
        };
        match accepted {
            Ok(_) => {
                let [into, from] = &review.names;
                let mut merged = words::merge_merged(from, into, review.left());
                if !own {
                    for told in review.undone_elsewhere(session.result(), tab) {
                        merged = format!("{merged} {told}");
                    }
                }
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
                    self.report_error_on(merged, crate::project_io::ErrorOn::Notice);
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

    /// The data whose Undo takes back what the merge reviewed in the tab at `index` chooses for a
    /// material: that of the tab, or where the merge deletes its document, that of the nearest tab
    /// or else of the first document that stays.
    fn undoes_choices(&self, index: usize, result: &ProjectView) -> DataId {
        let shown = &self.tabs[index];
        let tabs = self.tabs.iter().enumerate();
        let mut tabs: Vec<_> = tabs.filter(|(_, tab)| tab.path == shown.path).collect();
        tabs.sort_by_key(|(at, _)| at.abs_diff(index));
        let mut documents: Vec<_> = result
            .documents()
            .map(|document| (document.name().into_owned(), document.primary()))
            .collect();
        documents.sort();
        let tabs = tabs.into_iter().map(|(_, tab)| tab.home().1);
        let documents = documents.into_iter().map(|(_, data)| data);
        let mut stays = tabs
            .chain(documents)
            .filter(|data| result.owner_of(*data).is_some());
        stays.next().unwrap_or_else(|| shown.home().1)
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
