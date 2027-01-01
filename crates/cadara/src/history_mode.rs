//! History: a document tab showing an earlier state of the project read only, picked on a
//! timeline of the document's changes under the model (`docs/specs/history.md`).
//!
//! The tab swaps in a copy of the project at the selected point with a workspace and a
//! viewport of its own, and keeps its own workspace and viewport, the draft and camera with
//! them, untouched until History ends.

mod branch_rows;
mod follow;
mod reading;
mod review;
mod timeline;

texts::area!(pub(crate) words, "history");

#[cfg(debug_driver)]
use crate::branch_dialog::DialogMessage;
use crate::layout::{Page, SizeClass};
use crate::{home, App, Message};
#[cfg(debug_driver)]
pub use branch_rows::ROWS_ID as BRANCH_ROWS;
pub use branch_rows::{Shape, BUTTON as BRANCH_BUTTON};
use follow::{Follow, Landing};
use icara::theme::{ACCENT_INK, DIMMED_INK, INK, TEXT_ROW, TEXT_SMALL};
use iced::time::Duration;
use iced::widget::{column, container, row, space, text};
use iced::Length::Fill;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{
    BranchId, Change, DataId, DocumentId, EntryDescription, EntryKind, History, LinePoint,
    LogEntry, LogKey, ModuleRegistry, PointKind, Project, ProjectView, Relation, UserStateAt,
};
#[cfg(debug_driver)]
pub use reading::Broken;
pub use reading::Manner;
use reading::{Read, Reading};
pub use review::{MergeReview, ReviewMessage, KEY as REVIEW_KEY};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::SystemTime;
use workspace::{ChangeName, ItemChange, NumbersSet};
use workspace_kit::kinds::{Show, WorkspaceState};
use workspace_kit::local_time::Local;
use workspace_kit::view_frame::FLOAT_MARGIN;

/// Which per user state an earlier point shows, open point 7 of the spec.
const USER_STATE: UserStateAt = UserStateAt::Present;
/// Inner padding of the timeline.
const PAD: f32 = 12.0;
/// Height of the timeline's top row.
const TOP_ROW: f32 = 46.0;
/// Gap between the parts of the top row.
const TOP_GAP: f32 = 10.0;
/// Most width of the document's name in the legend.
const LEGEND_NAME: f32 = 120.0;
/// Least width of the description beside the buttons of a Phone held sideways.
const WORDS_LEAST: f32 = 160.0;
/// Gap beside an arrow that steps.
const STEP_GAP: f32 = 6.0;
/// Most width the button that leaves History takes.
const LEAVE: f32 = 126.0;
/// Width the tag takes beside the view cube at least, else it goes below it.
const TAG_ROOM: f32 = 160.0;

/// Time without a change after which the line breaks: work paused.
const PAUSE: Duration = Duration::from_mins(30);
/// How long one frame looks up what changes did before it stops after the one at hand.
const WORDS_TIME: Duration = Duration::from_millis(4);
/// Marks on either side of the selected one whose words are looked up before it moves there.
const NEAR: usize = 8;

/// How long a drag rests on a point whose model is not kept before it builds.
pub const REST: Duration = Duration::from_millis(120);

/// A copy of the project at a point with its view and its log's length before it took over what
/// the last copy kept for the user.
type Copied = (Project, Arc<ProjectView>, usize);

/// History messages, see `App::update_history`.
#[derive(Debug, Clone, Copy)]
pub enum HistoryMessage {
    #[cfg(not(target_arch = "wasm32"))]
    Revert(LogKey),
    Open,
    Close,
    /// Steps to the next point, or the previous one while `false`.
    Step(bool),
    /// Goes to `Present`, or to the first change while `false`.
    End(bool),
    Timeline(timeline::Event),
    /// Goes to the point of this index, for the debug driver.
    #[cfg(debug_driver)]
    Point(usize),
    /// Keeps what is read of the history from landing, for the debug driver.
    #[cfg(debug_driver)]
    Hold(bool),
    /// Opens the gallery of the tools History allows, on Phone.
    Tools,
    /// Shows the line of this branch at its newest point.
    Branch(BranchId),
}

/// Leads the name of an item a change edited.
const EDITED: &str = "Edited ";

/// What a mark says its change did.
#[derive(Debug, Clone)]
struct Words {
    label: String,
    /// The label without the numbers the change set.
    short: String,
}

/// One point of the timeline.
#[derive(Debug, Clone)]
struct Point {
    /// The last entry of the log the point holds.
    key: LogKey,
    /// The branch it shows the project on, one the line's branch came from before its start.
    branch: BranchId,
    /// The branch whose row it sits on.
    row: usize,
    /// The document exists there.
    exists: bool,
    /// Position of that entry in log order.
    position: usize,
    kind: timeline::Kind,
    /// Those of the newest change at a separate `Present`.
    words: Words,
    /// The words name things as they are called now and lack the numbers the change set, until
    /// [`Names::look_up`] compared the project before and after it.
    pending: bool,
    /// When the change was made, `None` at a separate `Present`.
    time: Option<SystemTime>,
    /// At a separate `Present`, a change after the newest mark was made in another document.
    others_changed: bool,
}

/// Which row to keep on screen. Rotating a phone changes how many rows fit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ShownRow {
    data: Option<DataId>,
    rows: usize,
    covered: bool,
    selected: usize,
    in_view: usize,
}

/// A branch of the timeline with its marks among the points.
#[derive(Debug, Clone)]
pub struct Row {
    pub branch: BranchId,
    pub name: String,
    pub marks: timeline::Row,
}

/// What the timeline shows of the log.
struct Marks {
    list: project::BranchList,
    points: Vec<Point>,
    rows: Vec<Row>,
}

/// The view right after the change looked up last, which the next one starts from.
#[derive(Debug, Default)]
struct LastView(Option<((LogKey, BranchId), Arc<ProjectView>)>);

impl LastView {
    fn right_after(
        &mut self,
        project: &Project,
        reg: &ModuleRegistry,
        branch: BranchId,
        key: LogKey,
    ) -> Option<Arc<ProjectView>> {
        let at = (key, branch);
        if let Some((_, view)) = self.0.as_ref().filter(|(last, _)| *last == at) {
            return Some(Arc::clone(view));
        }
        let view = Arc::new(project.view_right_after(reg, branch, key).ok()?);
        self.0 = Some((at, Arc::clone(&view)));
        Some(view)
    }
}

/// What the tab showed before History.
struct Present {
    document: DocumentId,
    data: DataId,
    workspace: WorkspaceState,
    viewport: viewport::Viewport,
}

/// The earlier state a tab shows in History.
pub struct HistoryMode {
    /// The copy of the project at the selected point the tab's workspace reads and writes.
    pub project: Project,
    pub view: Arc<ProjectView>,
    /// The point the copy was taken at.
    taken: usize,
    /// Length of the copy's log before it took over what the last copy kept for the user.
    since: usize,
    /// The tab's own workspace and viewport while the copy's show.
    present: Option<Present>,
    /// The mark of the project's log the points were made from.
    log_mark: (u64, usize),
    /// What was read of that log. `None` until the first list is there: the present is the only
    /// point then, on the row of the open branch.
    read: Option<Arc<Read>>,
    /// The list being read. The next one starts once it is there, where the log grew meanwhile.
    reading: Option<Reading>,
    /// How many items the open branch has left to review, by the list. None once some were settled,
    /// until the next one counts them.
    left: usize,
    /// The branch the project has open.
    open: BranchId,
    /// Includes the names of deleted branches whose marks survive on another row.
    list: project::BranchList,
    /// Every live branch of the project.
    branches: Vec<project::Branch>,
    /// Row the arrows follow. Crossing a fork visits the parent's marks without losing the way back.
    route: usize,
    rows: Vec<Row>,
    points: Vec<Point>,
    dots: Vec<timeline::Dot>,
    /// The words looked up so far by the change's key and position: an entry that joins the log
    /// before a change can differ what it did.
    found: HashMap<(LogKey, usize), Words>,
    last_view: LastView,
    /// The branch to go to once the first list is read.
    wanted: Option<BranchId>,
    /// The mark the pointer rested on last.
    hovered: Option<usize>,
    selected: usize,
    /// Which point's model is on screen.
    follow: Follow<usize>,
    /// The copy at the selected point while a drag passes it, taken up once the pointer rests.
    passing: Option<(iced::time::Instant, Copied)>,
    /// The camera and view settings still to take over from the tab's own viewport.
    carry: bool,
    /// The view the shown document had when a review left it, whose camera its new view has yet to
    /// take over.
    back: Option<viewport::Viewport>,
    /// The picked branch has changes the open one lacks, for a merge to bring.
    unmerged: bool,
    /// The open review of a merge, whose states show in place of the selected point.
    review: Option<Box<MergeReview>>,
    /// Whether the assistants' batch looked at last leaves something to revert.
    #[cfg(not(target_arch = "wasm32"))]
    revertible: std::cell::Cell<Option<(LogKey, bool)>>,
    /// The side panels show, on Compact and Phone as the open drawer.
    pub panels: bool,
    scale: timeline::Scale,
}

impl std::fmt::Debug for HistoryMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HistoryMode")
            .field("selected", &self.selected)
            .field("on_screen", &self.follow.on_screen)
            .field("points", &self.points.len())
            .finish_non_exhaustive()
    }
}

impl HistoryMode {
    #[cfg(not(target_arch = "wasm32"))]
    fn assistant_change(&self) -> Option<LogKey> {
        let point = &self.points[self.selected];
        let entry = self.read.as_ref()?.entries.entry(point.position)?;
        (entry.user.is_some_and(crate::assistants::is_batch)
            && entry.branch == Some(self.open)
            && self.row().branch == self.open
            && matches!(entry.kind, EntryKind::Edit { undone: false, .. })
            && self.takes_back(entry.key))
        .then_some(entry.key)
    }

    /// Whether Revert of the batch at `key` changes anything, looked up once in the shown copy.
    #[cfg(not(target_arch = "wasm32"))]
    fn takes_back(&self, key: LogKey) -> bool {
        if self.taken != self.selected {
            return false;
        }
        if let Some((_, back)) = self.revertible.get().filter(|(known, _)| *known == key) {
            return back;
        }
        let reg = modules::registry();
        let back = crate::assistants::takes_back(&self.project, &reg, self.open, key);
        self.revertible.set(Some((key, back)));
        back
    }

    /// No list of the changes is there yet.
    const fn waits(&self) -> bool {
        self.read.is_none()
    }

    /// Says that the changes are being read, where the list on screen lacks some.
    fn reading_text(&self) -> Option<&'static str> {
        if self.waits() {
            return Some(words::history_reading());
        }
        let slow = self.reading.as_ref().is_some_and(Reading::is_slow);
        slow.then(words::history_reading_new)
    }

    /// The branch the selected point's row shows.
    fn row(&self) -> &Row {
        &self.rows[self.points[self.selected].row]
    }

    /// Reuse descriptions for unchanged marks and their separate present points.
    fn reuse_words(&self, fresh: &mut [Point], rows: &[Row]) {
        for point in fresh.iter_mut() {
            if let Some(words) = self.found.get(&(point.key, point.position)) {
                point.words = words.clone();
                point.pending = false;
            }
        }
        for row in rows {
            if let [.., newest, present] = row.marks.line[..] {
                if fresh[present].kind == timeline::Kind::Present {
                    fresh[present].words = fresh[newest].words.clone();
                }
            }
        }
    }

    /// Merge always acts on the previewed row, including when a step crossed a fork.
    fn check_merge(&mut self, project: &Project, reg: &ModuleRegistry, row: usize) {
        let from = self.rows[row].branch;
        self.unmerged = from != self.open
            && project
                .unmerged_changes(reg, from)
                .is_ok_and(|keys| !keys.is_empty());
    }

    /// The points the arrows, Home and End follow, including the shared past.
    fn line(&self) -> &[usize] {
        &self.rows[self.route].marks.line
    }

    fn present(&self) -> usize {
        present_of(self.row())
    }

    /// `Present` sits right of the newest change, a point of its own.
    fn separate_present(&self) -> bool {
        self.points[self.present()].kind == timeline::Kind::Present
    }

    /// What a separate `Present` holds beyond the newest mark.
    fn later_changes(&self) -> &'static str {
        if self.points[self.present()].others_changed {
            words::history_others()
        } else {
            words::history_unmarked()
        }
    }

    /// The number of changes, `Present` not counted where it is a point of its own.
    fn changes(&self) -> usize {
        self.row().marks.line.len() - usize::from(self.separate_present())
    }

    /// Shared marks are a common prefix of the two lines.
    fn place(&self) -> usize {
        self.line()
            .iter()
            .position(|point| *point == self.selected)
            .expect("the route passes through the selected mark")
    }

    /// The point after the selected one on its line, or before it.
    fn beside(&self, next: bool) -> usize {
        let line = self.line();
        let at = self.place();
        if next {
            line[(at + 1).min(line.len() - 1)]
        } else {
            line[at.saturating_sub(1)]
        }
    }

    /// The change a separate `Present` takes its words from, else the point itself.
    fn change_at(&self, point: usize) -> usize {
        if self.points[point].kind != timeline::Kind::Present {
            return point;
        }
        let line = &self.rows[self.points[point].row].marks.line;
        let before = line.len().checked_sub(2);
        before.map_or(point, |before| line[before])
    }

    /// The branch shown while it is not the open one, on which the project stays.
    pub fn preview(&self) -> Option<&Row> {
        Some(self.row()).filter(|row| row.branch != self.open)
    }

    /// The document doesn't exist at the selected point, or in the shown state of a merge, so
    /// the view is empty.
    pub fn absent(&self) -> bool {
        self.shown_review()
            .map_or(!self.points[self.selected].exists, MergeReview::absent)
    }

    /// The review whose states show in place of the selected point.
    fn shown_review(&self) -> Option<&MergeReview> {
        self.review().filter(|review| review.shows())
    }

    /// The open review of a merge.
    pub fn review(&self) -> Option<&MergeReview> {
        self.review.as_deref()
    }

    /// The document and data of the tab, whichever the review shows.
    pub fn home(&self) -> Option<(DocumentId, DataId)> {
        let present = self.present.as_ref()?;
        Some((present.document, present.data))
    }

    /// Follows the data of the tab into another document.
    pub const fn set_home(&mut self, document: DocumentId) {
        if let Some(present) = &mut self.present {
            present.document = document;
        }
    }

    /// Shows `copy`, taken at `point` with its view and its log's length, once its model lands.
    fn take(&mut self, point: usize, (project, view, since): Copied) {
        self.follow.take(point, &view);
        self.passing = None;
        self.project = project;
        self.view = view;
        self.since = since;
        self.selected = point;
        self.taken = point;
    }

    /// Selects `point`, at which there is nothing to show.
    fn leave_view(&mut self, point: usize) {
        self.selected = point;
        self.passing = None;
        self.follow.stop();
    }

    /// The next change to look up the words of, one the timeline names or is about to, the
    /// selected one first.
    fn wanted(&self) -> Option<usize> {
        let near = self.selected.saturating_sub(NEAR)..=self.selected + NEAR;
        std::iter::once(self.selected)
            .chain(self.hovered)
            .chain(near)
            .chain(self.scale.named(&self.dots))
            .filter(|point| *point < self.points.len())
            .map(|point| self.change_at(point))
            .find(|point| self.points[*point].pending)
    }

    /// Takes the `words` looked up for the change at `at`, keeping those it has while `None`.
    fn put_words(&mut self, at: usize, words: Option<Words>) {
        let point = &self.points[at];
        let words = words.unwrap_or_else(|| point.words.clone());
        self.found
            .insert((point.key, point.position), words.clone());
        let takes = |point: &usize| self.change_at(*point) == at;
        let named: Vec<usize> = (0..self.points.len()).filter(takes).collect();
        for index in named {
            self.dots[index].name.clone_from(&words.label);
            self.dots[index].short.clone_from(&words.short);
            self.dots[index].pending = false;
            self.points[index].words = words.clone();
            self.points[index].pending = false;
        }
    }

    /// The label of `point`'s time, like "17 Dec, 10:38" or "Present".
    fn when(&self, point: usize) -> String {
        if point == present_of(&self.rows[self.points[point].row]) {
            return words::history_present().into();
        }
        self.points[point].time.map_or_else(
            || words::history_present().into(),
            |time| Local::of(time).label(),
        )
    }

    /// Whether the view shows or waits for another state than the project's present.
    fn in_past(&self) -> bool {
        self.review.is_some()
            || self.follow.on_screen != self.present()
            || self.selected != self.present()
            || self.preview().is_some()
    }

    /// What leaving History is called: at `Present` it leads nowhere back.
    pub fn leave_label(&self) -> &'static str {
        if self.in_past() {
            words::history_back()
        } else {
            words::history_close()
        }
    }

    /// The tag naming the point on screen, then the selected one while its model is not.
    fn tag(&self) -> String {
        if let Some(review) = self.shown_review() {
            return review.tag();
        }
        let when = |point: usize| {
            let row = &self.rows[self.points[point].row];
            if row.branch == self.open {
                self.when(point)
            } else {
                format!("{} · {}", row.name, self.when(point))
            }
        };
        if self.absent() {
            return words::history_read_only(when(self.selected));
        }
        let shown = words::history_read_only(when(self.follow.on_screen));
        if self.follow.on_screen == self.selected {
            return shown;
        }
        let selected = when(self.selected);
        if matches!(self.follow.landing, Landing::Missing(_)) {
            words::history_failed(shown, selected)
        } else {
            words::history_building(shown, selected)
        }
    }

    /// The date and time the file name of an export carries, that of the point the exported copy
    /// was taken at, none at `Present` (open point 13).
    fn stamp(&self) -> Option<String> {
        if let Some(review) = self.shown_review() {
            return review.stamp();
        }
        (self.taken != self.present())
            .then(|| self.points[self.taken].time)
            .flatten()
            .map(|time| Local::of(time).stamp())
    }
}

/// The newest point of the branch `row` shows.
fn present_of(row: &Row) -> usize {
    *row.marks.line.last().expect("every line has a present")
}

/// Says what changes did for a tab in History, by the names of its workspace and of those of the
/// parts it uses.
struct Names<'a> {
    /// The tab as it is now.
    workspace: &'a WorkspaceState,
    show: Show<'a>,
    app: &'a App,
    /// The workspaces of the other data whose changes it named.
    others: RefCell<HashMap<DataId, Option<WorkspaceState>>>,
    /// The branch list, which also names the deleted ones.
    list: project::BranchList,
}

impl<'a> Names<'a> {
    fn new(app: &'a App, index: usize) -> Option<Self> {
        let (workspace, show) = app.tab_workspace_now(index)?;
        Some(Self {
            workspace,
            show,
            app,
            others: RefCell::default(),
            list: show.project.branch_list(show.reg).ok()?.unwrap_or_default(),
        })
    }

    fn branch_name(&self, branch: BranchId) -> &str {
        self.list
            .name(branch)
            .unwrap_or_else(|| words::history_deleted())
    }

    /// What `call` gives for the workspace of `data`, which `view` holds, shown in that view.
    fn with_workspace<R>(
        &self,
        data: DataId,
        view: &Arc<ProjectView>,
        call: impl FnOnce(&WorkspaceState, Show<'_>) -> Option<R>,
    ) -> Option<R> {
        if data == self.show.data {
            return call(self.workspace, Show { view, ..self.show });
        }
        let mut others = self.others.borrow_mut();
        let other = others.entry(data).or_insert_with(|| {
            crate::workspaces::kinds().workspace(view, &self.app.model_cache, data)
        });
        let other = other.as_ref()?;
        let show = Show {
            document: view.owner_of(data)?,
            data,
            view,
            shared: &**self.app.shared.get(&other.kind().module())?,
            ..self.show
        };
        call(other, show)
    }

    /// The timeline of the tab: for each branch it shows the marks at which its data exists,
    /// then `Present` where the branch's newest change has no mark. Their words are pending.
    fn marks(self, branches: &[project::Branch], read: &Read) -> Option<Marks> {
        let entries = &read.entries;
        let mut shown: Vec<_> = branches.iter().map(|branch| branch.id).collect();
        // Keep the open branch first even if another branch has the latest change.
        shown.sort_by_key(|branch| *branch != self.show.project.current_branch());
        let row_of: HashMap<BranchId, usize> = shown.iter().copied().zip(0..).collect();
        let lines: Vec<_> = shown
            .iter()
            .zip(0..)
            .map(|(branch, row)| {
                let line = read.lines.get(branch).cloned().unwrap_or_default();
                rows_along(line, row, &row_of)
            })
            .collect();
        let mut points: Vec<Point> = Vec::new();
        for (row, (branch, line)) in shown.iter().zip(&lines).enumerate() {
            let own = line.iter().filter(|(_, on)| *on == row);
            points.extend(own.filter_map(|(at, _)| self.point(read, *at, row)));
            let last = line.last().map(|(at, _)| at);
            let newest = entries
                .newest_on(*branch)
                .unwrap_or_else(|| entries.entries().len().saturating_sub(1));
            if last.is_none_or(|last| last.position != newest) {
                points.push(self.present(read, last, newest, *branch, row)?);
            }
        }
        points.sort_by_key(|point| (point.position, point.row));
        let mut own = vec![Vec::new(); shown.len()];
        let mut mark_at = HashMap::new();
        for (index, point) in points.iter().enumerate() {
            own[point.row].push(index);
            mark_at.insert((point.position, point.row), index);
        }
        let rows = shown
            .iter()
            .zip(lines)
            .zip(own)
            .enumerate()
            .map(|(row, ((branch, line), own))| {
                let came = line.iter().filter(|(_, on)| *on != row);
                let mut line: Vec<usize> = came
                    .filter_map(|(at, on)| mark_at.get(&(at.position, *on)).copied())
                    .collect();
                let from = line.last().copied();
                line.extend(own);
                Row {
                    branch: *branch,
                    name: self.branch_name(*branch).to_owned(),
                    marks: timeline::Row { line, from },
                }
            })
            .collect();
        Some(Marks {
            list: self.list,
            points,
            rows,
        })
    }

    fn point(&self, read: &Read, at: LinePoint, row: usize) -> Option<Point> {
        let entry = read.entries.entry(at.position)?;
        let kind = match at.kind {
            PointKind::Fork => timeline::Kind::Fork,
            PointKind::Merge(relation) => timeline::Kind::Merge {
                used: relation != Relation::Direct,
            },
            PointKind::Change(Relation::Direct) => timeline::Kind::Own,
            PointKind::Change(_) => timeline::Kind::Used,
        };
        Some(Point {
            key: entry.key,
            branch: at.branch,
            row,
            exists: true,
            position: at.position,
            kind,
            words: self.words(read, entry, kind, &[self.show.view], None),
            pending: true,
            time: Some(entry.time),
            others_changed: false,
        })
    }

    /// `Present` of `branch` right after the entry at `newest`, which has no mark, in the words of
    /// the `last` change.
    fn present(
        &self,
        read: &Read,
        last: Option<&LinePoint>,
        newest: usize,
        branch: BranchId,
        row: usize,
    ) -> Option<Point> {
        let entries = &read.entries;
        let words = last
            .and_then(|last| self.point(read, *last, row))
            .map_or_else(
                || Words {
                    label: words::history_empty().into(),
                    short: words::history_empty().into(),
                },
                |last| last.words,
            );
        let own = self.show.view.owner_of(self.show.data);
        let others_changed = entries.entries()[last.map_or(0, |last| last.position + 1)..]
            .iter()
            .filter(|entry| entry.branch == Some(branch) && entry.kind.changes_project())
            .flat_map(|entry| &entry.documents)
            .any(|document| Some(*document) != own);
        Some(Point {
            key: entries.entry(newest)?.key,
            branch,
            row,
            exists: entries.holds_on(newest, self.show.data, branch),
            position: newest,
            kind: timeline::Kind::Present,
            words,
            pending: false,
            time: None,
            others_changed,
        })
    }

    /// What the change of `point` in what was `read` did, by the names things had then and with the
    /// numbers it set.
    fn look_up(&self, read: &Read, point: &Point, last: &mut LastView) -> Option<Words> {
        let entries = &read.entries;
        let entry = entries.entry(point.position)?;
        let mut right_after =
            |key| last.right_after(self.show.project, self.show.reg, point.branch, key);
        let before = entries
            .previous_on_branch(point.position)
            .and_then(|before| right_after(entries.entry(before)?.key));
        let after = right_after(entry.key)?;
        let numbers = before
            .as_ref()
            .zip(changed_by(entries, entry))
            .filter(|(before, data)| [*before, &after].iter().all(|v| holds(v, *data)))
            .and_then(|(before, data)| {
                self.with_workspace(data, &after, |workspace, _| {
                    workspace.numbers_set(before, &after, data)
                })
            });
        let views: Vec<_> = std::iter::once(&after)
            .chain(&before)
            .chain([self.show.view])
            .collect();
        Some(self.words(read, entry, point.kind, &views, numbers))
    }

    /// What a start of a branch, a merge or an Undo or Redo of one did, `None` for other entries.
    fn branch_words(
        &self,
        read: &Read,
        entry: &EntryDescription,
        views: &[&Arc<ProjectView>],
    ) -> Option<Words> {
        let entries = &read.entries;
        let (merge, verb) = match entry.kind {
            EntryKind::Merge { .. } => (entry, ""),
            EntryKind::Undo { target } => (entries.entry(target?)?, "Undo "),
            EntryKind::Redo { target } => (entries.entry(target?)?, "Redo "),
            _ => return None,
        };
        let EntryKind::Merge { from, into, .. } = merge.kind else {
            return None;
        };
        let position = entries.position_of(merge.key)?;
        let starts = entries
            .fork_of(into)
            .is_some_and(|fork| fork.position == position);
        let (from, into_name) = (self.branch_name(from), self.branch_name(into));
        if starts {
            let label = format!("Started {into_name} from {from}");
            let short = label.clone();
            return Some(Words { label, short });
        }
        let short = if verb.is_empty() {
            format!("Merged {from} into {into_name}")
        } else {
            format!("{verb}merge of {from}")
        };
        let shown = read.marks_on(self.show.data, into);
        let brought: Vec<_> = shown
            .iter()
            .filter(|mark| entries.brought(position).contains(&mark.position))
            .collect();
        let label = match brought[..] {
            [] => short.clone(),
            [one] => {
                let kind = if one.relation == Relation::Direct {
                    timeline::Kind::Own
                } else {
                    timeline::Kind::Used
                };
                let edit = entries.entry(one.position)?;
                let what = self.words(read, edit, kind, views, None);
                format!("{short} · {}", what.label)
            }
            _ => format!("{short} · {} changes", brought.len()),
        };
        Some(Words { label, short })
    }

    /// What `entry` did, with the `numbers` it set. Things go by their name in the first of
    /// `views` that holds them.
    fn words(
        &self,
        read: &Read,
        entry: &EntryDescription,
        kind: timeline::Kind,
        views: &[&Arc<ProjectView>],
        numbers: Option<NumbersSet>,
    ) -> Words {
        let entries = &read.entries;
        if let Some(words) = self.branch_words(read, entry, views) {
            return words;
        }
        let lead = lead(entry, changed_by(entries, entry), kind, views);
        let mut what = describe(entries, entry, &|changes| {
            let data = changed_data(changes).unwrap_or(self.show.data);
            let at = views.iter().position(|view| holds(view, data))?;
            let others: Vec<&ProjectView> = views[at + 1..].iter().map(|view| &***view).collect();
            self.with_workspace(data, views[at], |workspace, show| {
                workspace.change_name(show, &others, changes)
            })
        });
        let label = match numbers {
            None => what.clone(),
            // The numbers say it was edited.
            Some(NumbersSet::Of(values)) => {
                format!("{} · {values}", what.strip_prefix(EDITED).unwrap_or(&what))
            }
            Some(NumbersSet::Parameter {
                name,
                renamed,
                values,
            }) => {
                what = match entry.kind {
                    EntryKind::Undo { .. } => format!("Undo {name}"),
                    EntryKind::Redo { .. } => format!("Redo {name}"),
                    _ if renamed => format!("Renamed to {name}"),
                    _ => what,
                };
                if renamed || changed_back(entry) {
                    format!("{what} · {values}")
                } else {
                    format!("{name} {values}")
                }
            }
        };
        Words {
            label: format!("{lead}{label}"),
            short: format!("{lead}{what}"),
        }
    }
}

fn holds(view: &ProjectView, data: DataId) -> bool {
    view.module_of(data).is_some()
}

/// What a change named `change` did, such as "Edited Extrude 1".
pub fn did(change: ChangeName) -> String {
    let ChangeName { name, item } = change;
    match item {
        Some(ItemChange::Added) => format!("Added {name}"),
        Some(ItemChange::Edited) => format!("{EDITED}{name}"),
        None => done(&name),
    }
}

/// What `entry` did as the tip of Undo names it.
fn describe(
    history: &History,
    entry: &EntryDescription,
    name: &dyn Fn(&[Change]) -> Option<ChangeName>,
) -> String {
    let position = history.position_of(entry.key);
    let named = |position: Option<usize>| position.and_then(|p| name(history.changes(p)));
    let reached = |target: Option<usize>| {
        named(target)
            .map(|what| what.name)
            .or_else(|| doing(&history.entry(target?)?.label))
    };
    match entry.kind {
        EntryKind::Undo { target } => reached(target).map(|name| format!("Undo {name}")),
        EntryKind::Redo { target } => reached(target).map(|name| format!("Redo {name}")),
        _ => named(position).map(did),
    }
    .map_or_else(
        || capitalized(&done(&entry.label)),
        |name| capitalized(&name),
    )
}

/// The name of the used part `changed` or `entry` changed that leads its label, nothing for a
/// change of the document's own.
fn lead(
    entry: &EntryDescription,
    changed: Option<DataId>,
    kind: timeline::Kind,
    views: &[&Arc<ProjectView>],
) -> String {
    if kind != timeline::Kind::Used {
        return String::new();
    }
    let documents = || {
        views
            .iter()
            .flat_map(|view| entry.documents.iter().map(|id| view.open_document(*id)))
    };
    changed
        .and_then(|data| views.iter().find_map(|view| inline_part_name(data, view)))
        .or_else(|| {
            let document = documents().find_map(|document| document)?;
            Some(document.name().into_owned())
        })
        .map_or_else(String::new, |name| format!("{name} · "))
}

/// The name of the inline part `data`, whose document is the assembly holding it.
fn inline_part_name(data: DataId, view: &ProjectView) -> Option<String> {
    let holder = view.open_document(view.owner_of(data)?)?.primary();
    let assembly = view.open_data_by_id::<assembly_module::AssemblyModule>(holder)?;
    let part = assembly.persistent.parts().iter().find(|p| p.data == data);
    part.map(|part| part.name.clone())
}

/// Whether `entry` took back or brought back what another one did.
const fn changed_back(entry: &EntryDescription) -> bool {
    matches!(entry.kind, EntryKind::Undo { .. } | EntryKind::Redo { .. })
}

/// The data whose changes `entry` made, took back or brought back.
fn changed_by(entries: &History, entry: &EntryDescription) -> Option<DataId> {
    let position = match entry.kind {
        EntryKind::Undo { target } | EntryKind::Redo { target } => target?,
        _ => entries.position_of(entry.key)?,
    };
    changed_data(entries.changes(position))
}

/// The data the first transaction of `changes` changes.
pub fn changed_data(changes: &[Change]) -> Option<DataId> {
    changes.iter().find_map(|change| match change {
        Change::Transaction { id, .. }
        | Change::Resolve { id: Some(id), .. }
        | Change::UserTransaction { id, .. } => Some(*id),
        _ => None,
    })
}

/// What the Undo tip words `name` as the change to take back, such as "renaming to Bracket",
/// or the project's history as a command, such as "Create Bracket", as a change done.
pub fn done(name: &str) -> String {
    const VERBS: [(&str, &str); 18] = [
        ("Create ", "Created "),
        ("Delete ", "Deleted "),
        ("Rename ", "Renamed "),
        ("Move ", "Moved "),
        ("renaming ", "Renamed "),
        ("deleting ", "Deleted "),
        ("moving ", "Moved "),
        ("unsuppressing ", "Unsuppressed "),
        ("suppressing ", "Suppressed "),
        ("inserting ", "Inserted "),
        ("ungrounding ", "Ungrounded "),
        ("grounding ", "Grounded "),
        ("turning and sliding ", "Turned and slid "),
        ("turning ", "Turned "),
        ("sliding ", "Slid "),
        ("editing ", "Edited "),
        ("setting ", "Set "),
        ("accept ", "Accepted "),
    ];
    VERBS
        .iter()
        .find_map(|(doing, did)| name.strip_prefix(doing).map(|rest| format!("{did}{rest}")))
        .unwrap_or_else(|| name.to_owned())
}

/// A change of the project's history worded as a command, such as "Delete Bracket", as the Undo tip
/// words the changes a workspace names, such as "deleting Bracket".
fn doing(label: &str) -> Option<String> {
    const VERBS: [(&str, &str); 5] = [
        ("Create ", "creating "),
        ("Delete ", "deleting "),
        ("Rename ", "renaming "),
        ("Move ", "moving "),
        ("Duplicate ", "duplicating "),
    ];
    VERBS
        .iter()
        .find_map(|(command, doing)| Some(format!("{doing}{}", label.strip_prefix(command)?)))
}

/// `label` starting with a capital letter, as a line of its own.
pub fn capitalized(label: &str) -> String {
    let mut chars = label.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The points of the `line` of the branch at `row` with the row each shows on: that of its own
/// branch, and a change of a branch without one on the row of the next branch of the line.
fn rows_along(
    line: Vec<LinePoint>,
    row: usize,
    row_of: &HashMap<BranchId, usize>,
) -> Vec<(LinePoint, usize)> {
    let mut on = row;
    let mut along: Vec<_> = line
        .into_iter()
        .rev()
        .map(|at| {
            on = row_of.get(&at.branch).copied().unwrap_or(on);
            (at, on)
        })
        .collect();
    along.reverse();
    along
}

/// The marks of the timeline as drawn.
fn dots(read: Option<&Read>, points: &[Point]) -> Vec<timeline::Dot> {
    let mut before: Option<(SystemTime, Local)> = None;
    let mut pauses = 0;
    points
        .iter()
        .map(|point| {
            let at = point.time.map(|time| (time, Local::of(time)));
            let mut new_day = false;
            if let Some((time, local)) = at {
                new_day = before.is_none_or(|(_, before)| !local.same_day(before));
                let quiet = before.is_some_and(|(before, _)| {
                    time.duration_since(before).is_ok_and(|gap| gap >= PAUSE)
                });
                pauses += u16::from(quiet);
                before = at;
            }
            timeline::Dot {
                kind: point.kind,
                name: point.words.label.clone(),
                short: point.words.short.clone(),
                pauses,
                at: at.map(|(_, local)| local),
                new_day,
                pending: point.pending,
                row: point.row,
                joins: read.and_then(|read| joins(read, points, point)),
            }
        })
        .collect()
}

/// The last of `points` on another row the merge at `point` took of its source.
fn joins(read: &Read, points: &[Point], point: &Point) -> Option<usize> {
    if !matches!(point.kind, timeline::Kind::Merge { .. }) {
        return None;
    }
    let EntryKind::Merge { from, .. } = read.entries.entry(point.position)?.kind else {
        return None;
    };
    let source = *read.joins.get(&point.position)?;
    points
        .iter()
        .rposition(|of| of.row != point.row && of.branch == from && of.position == source)
}

/// A copy of `project` at `point`, taking over what `from` kept for the user past its first
/// entries, with its view and its log's length before that.
fn copy_at(
    project: &Project,
    reg: &ModuleRegistry,
    point: &Point,
    from: Option<(&Project, usize)>,
) -> Option<Copied> {
    let copy = project
        .read_only_on(reg, point.branch, Some(point.key), USER_STATE)
        .ok()?;
    taken_over(copy, reg, from)
}

/// `copy` taking over what `from` kept for the user past its first entries, with its view and its
/// log's length before that.
fn taken_over(
    mut copy: Project,
    reg: &ModuleRegistry,
    from: Option<(&Project, usize)>,
) -> Option<Copied> {
    let since = copy.log_len();
    if let Some((from, since)) = from {
        copy.carry_view_state(from, since);
    }
    let view = Arc::new(copy.create_view(reg).ok()?);
    Some((copy, view, since))
}

/// A workspace that only reads `data` of `view`, with its viewport.
fn read_only(
    view: &Arc<ProjectView>,
    cache: &Arc<model_cache::ModelCache>,
    data: DataId,
) -> Option<(WorkspaceState, viewport::Viewport)> {
    let mut workspace = crate::workspaces::kinds().workspace(view, cache, data)?;
    workspace.set_read_only(Some(workspace::ReadOnly::HISTORY));
    let viewport = workspace.viewport(view);
    #[cfg(not(target_arch = "wasm32"))]
    viewport
        .state
        .set_spawner(workspace_kit::background::spawner());
    Some((workspace, viewport))
}

/// Takes the camera and the view settings of `from` over into `to`, `false` while `to` has no
/// plugin state yet.
fn carry_view(from: &viewport::Viewport, to: &viewport::Viewport) -> bool {
    let Some(present) = from.state.plugin_state::<ModelingViewportState>() else {
        return true;
    };
    to.state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.view.camera = present.view.camera.clone();
            s.view.orthographic = present.view.orthographic;
            s.view.appearance = present.view.appearance.clone();
            s.view.framed_zoom = present.view.framed_zoom;
            s.view.framed_camera.clone_from(&present.view.framed_camera);
            s.view.framed_size = present.view.framed_size;
            s.view.framed_free = present.view.framed_free;
            s.view.before_resize.clone_from(&present.view.before_resize);
            s.view.restored = None;
            s.view.had_body = true;
            s.inbox.fit_if_covered = None;
            s.inbox.view_size = present.inbox.view_size;
            s.inbox.header_height = present.inbox.header_height;
            s.inbox.column_height = present.inbox.column_height;
            s.inbox.touch_density = present.inbox.touch_density;
        })
        .is_some()
}

/// Phone held sideways: the description and the buttons share one row above a line without dates.
fn sideways(page: Page) -> bool {
    page.class == SizeClass::Phone && page.landscape
}

/// Phone held upright: the arrows stand at the ends of the line, where the top row lacks width.
fn arrows_beside_line(page: Page) -> bool {
    page.class == SizeClass::Phone && !page.landscape
}

/// Inner padding of the timeline on `page`.
fn padding(page: Page) -> iced::Padding {
    if sideways(page) {
        iced::Padding::from([4.0, PAD])
    } else {
        PAD.into()
    }
}

/// Height of the whole timeline on `page`.
pub fn height(page: Page) -> f32 {
    collapsed_height(page) + page.branches.line_height(page) + branch_rows::buttons_height(page)
}

/// Height of the timeline on `page` collapsed to its top row, beside or above a sheet, with the
/// line of a preview.
pub fn collapsed_height(page: Page) -> f32 {
    padding(page).y() + TOP_ROW + page.branches.preview_height(page)
}

/// Left edge and width of the timeline on `page`.
pub fn span(page: Page) -> (f32, f32) {
    if page.small() {
        return (0.0, page.window.width);
    }
    let gap = workspace_kit::view_frame::SUGGESTION_BAR_GAP;
    let left = if page.panels {
        workspace_kit::view_frame::COLUMN_MARGIN + crate::SIDE_PANEL_WIDTH + gap
    } else {
        gap
    };
    (left, (page.window.width - left - gap).max(0.0))
}

/// Width of the line inside the timeline on `page`, between the arrows where they stand beside it.
fn line_width(page: Page) -> f32 {
    let beside = if arrows_beside_line(page) {
        PAD + icara::ICON_PILL_WIDTH + STEP_GAP
    } else {
        PAD
    };
    let names = page.branches.names_width(page);
    (2.0f32.mul_add(-beside, span(page).1) - names).max(1.0)
}

/// `‹`, or `›` for the `next` change.
fn step_button(history: &HistoryMode, next: bool) -> iced::Element<'_, Message> {
    let (glyph, tip, enabled) = if next {
        let enabled = history.selected != present_of(&history.rows[history.route]);
        (icara::Icon::Forward, words::history_next(), enabled)
    } else {
        (
            icara::Icon::Back,
            words::history_previous(),
            history.place() > 0,
        )
    };
    let step = Message::History(HistoryMessage::Step(next));
    icara::tooltip(
        icara::icon_pill_button(glyph, enabled.then_some(step)).name(tip),
        tip,
    )
}

/// Room for the longer hint under the latest change.
const PURPOSE: f32 = 380.0;

/// The button that leaves History.
fn leave_button(history: &HistoryMode) -> icara::Button<'_, Message> {
    // As wide at `Present`, so the arrows beside it stay under the pointer.
    icara::steady_pill_button(
        history.leave_label(),
        &[words::history_back(), words::history_close()],
        Some(Message::History(HistoryMessage::Close)),
    )
}

impl App {
    /// The earlier state the tab on screen shows, `None` in the present.
    pub(crate) fn shown_history(&self) -> Option<&HistoryMode> {
        (self.active_tab == home::ActiveTab::Document)
            .then(|| self.tab()?.history.as_deref())
            .flatten()
    }

    /// The project view the tab on screen shows: the copy at its point in History.
    pub(crate) fn shown_view(&self) -> &Arc<ProjectView> {
        self.tab()
            .and_then(|tab| tab.history.as_deref())
            .map_or(&self.project_view, |history| &history.view)
    }

    /// Why the title menu's `History` takes no press, `None` while it does.
    pub(crate) fn history_blocked(&self) -> Option<&'static str> {
        if self.tab()?.host.is_some() {
            return Some(words::history_in_place());
        }
        let (workspace, show) = self.shown_workspace()?;
        workspace
            .history(show)
            .finish
            .is_some()
            .then(words::history_sketch)
    }

    /// The date and time an export from the tab on screen adds to its file name.
    pub(crate) fn export_stamp(&self) -> Option<String> {
        self.shown_history().and_then(HistoryMode::stamp)
    }

    /// Whether the side panels show in the tab on screen. A tab in History shows and hides its
    /// own, apart from those the tabs in the present share.
    pub(crate) fn panels_shown(&self) -> bool {
        self.shown_history()
            .map_or(self.panels_shown, |history| history.panels)
    }

    pub(crate) fn show_panels(&mut self, shown: bool) {
        let history = (self.active_tab == home::ActiveTab::Document)
            .then(|| self.tab_mut()?.history.as_deref_mut())
            .flatten();
        match history {
            Some(history) => history.panels = shown,
            None => self.panels_shown = shown,
        }
    }

    /// Closes the drawer after the view under it became another one, so that one shows.
    pub(crate) fn close_drawer_over_another(&mut self) {
        if self.page().small() {
            self.show_panels(false);
            // A tab in History has a drawer of its own, the present must not find this one open.
            self.panels_shown = false;
        }
    }

    pub(crate) fn update_history(&mut self, message: HistoryMessage) {
        let Some(index) = self.active_doc else {
            return;
        };
        let history = self.tabs[index].history.as_deref();
        if message_needs_history(&message) && history.is_none() {
            return;
        }
        // The timeline is gone while a review shows, and closing goes through the review.
        let reviewing = history.is_some_and(|history| history.review.is_some());
        if reviewing && !matches!(message, HistoryMessage::Tools) {
            return;
        }
        match message {
            #[cfg(not(target_arch = "wasm32"))]
            HistoryMessage::Revert(key) => {
                if history.and_then(HistoryMode::assistant_change) != Some(key) {
                    return;
                }
                if self.revert_assistant(key).is_ok() {
                    self.leave_history(index);
                } else {
                    self.report_file_error(
                        crate::assistants::words::assistants_conflict().to_owned(),
                    );
                }
            }
            HistoryMessage::Open => self.open_history(index),
            HistoryMessage::Close => self.leave_history(index),
            HistoryMessage::Step(next) => {
                if let Some(history) = &self.tabs[index].history {
                    let point = history.beside(next);
                    self.select_point(index, point);
                }
            }
            HistoryMessage::End(present) => {
                let point = self.tabs[index].history.as_ref().map_or(0, |history| {
                    if present {
                        present_of(&history.rows[history.route])
                    } else {
                        history.line()[0]
                    }
                });
                self.select_point(index, point);
            }
            HistoryMessage::Timeline(timeline::Event::Drag(point)) => {
                self.pick_mark(index, point, true);
            }
            HistoryMessage::Timeline(timeline::Event::Rest) => self.take_passed(index),
            HistoryMessage::Timeline(timeline::Event::Hover(point)) => {
                if let Some(history) = &mut self.tabs[index].history {
                    history.hovered = Some(point);
                }
            }
            #[cfg(debug_driver)]
            HistoryMessage::Point(point) => self.pick_mark(index, point, false),
            #[cfg(debug_driver)]
            HistoryMessage::Hold(held) => self.history_manner.held = held,
            HistoryMessage::Timeline(timeline::Event::Scaled(scale)) => {
                if let Some(history) = &mut self.tabs[index].history {
                    history.scale = scale;
                }
            }
            HistoryMessage::Branch(picked) => self.go_to_branch(index, picked),
            HistoryMessage::Tools => {
                self.gallery = Some(crate::layout::Gallery::Toolbar);
                self.tool_search = self.gallery_tool_search();
            }
        }
    }

    /// Goes to the newest point of `branch`, once the list with it is there.
    fn go_to_branch(&mut self, index: usize, branch: BranchId) {
        let Some(history) = self.tabs[index].history.as_deref_mut() else {
            return;
        };
        if let Some(row) = history.rows.iter().find(|row| row.branch == branch) {
            let present = present_of(row);
            // The user may have scrolled even the selected branch out of view.
            self.shown_row = None;
            self.pick_mark(index, present, false);
        } else {
            history.wanted = history.waits().then_some(branch);
        }
    }

    /// Returns the tab on screen at `index` to the present.
    fn leave_history(&mut self, index: usize) {
        self.close_history(index);
        self.enter_present(index);
    }

    /// Shows the present of the project in the tab at `index` again, which left History.
    fn enter_present(&mut self, index: usize) {
        self.with_workspace(WorkspaceState::enter);
        let view = self.project_view.clone();
        self.tabs[index].viewport.update(view);
    }

    /// Looks up the words the timeline of the tab at `index` wants for a moment.
    fn look_up_words(&mut self, index: usize) {
        let wants = |history: &mut Box<HistoryMode>| history.wanted().is_some();
        let Some(mut history) = self.tabs[index].history.take_if(wants) else {
            return;
        };
        let until = iced::time::Instant::now() + WORDS_TIME;
        if let Some(names) = Names::new(self, index) {
            let history = &mut *history;
            while let Some(at) = history.wanted() {
                let words = history.read.as_ref().and_then(|read| {
                    names.look_up(read, &history.points[at], &mut history.last_view)
                });
                history.put_words(at, words);
                if iced::time::Instant::now() >= until {
                    break;
                }
            }
        }
        self.tabs[index].history = Some(history);
    }

    /// Whether the timeline of the tab on screen wants words that are not looked up yet.
    pub(crate) fn lacks_words(&self) -> bool {
        self.shown_history()
            .is_some_and(|history| history.review.is_none() && history.wanted().is_some())
    }

    /// Puts the tab at `index` into History at `Present`.
    fn open_history(&mut self, index: usize) {
        if self.tabs[index].history.is_some() {
            return;
        }
        if let Some(reason) = self.history_blocked() {
            self.show_notice(reason.into());
            return;
        }
        let data = self.tabs[index].data;
        let open = self.project.current_branch();
        let branches = self.project.branches(&self.reg).unwrap_or_default();
        let Some(reading) = self.start_reading(data, branches.clone()) else {
            self.show_notice(words::history_unreadable().into());
            return;
        };
        let Some(Names { list, .. }) = Names::new(self, index) else {
            return;
        };
        let copy = self.project.read_only_at(&self.reg, None, USER_STATE);
        let copy = copy.ok().and_then(|copy| taken_over(copy, &self.reg, None));
        let Some((project, view, since)) = copy else {
            return;
        };
        let Some((workspace, viewport)) = read_only(&view, &self.model_cache, data) else {
            return;
        };
        let Some((row, present)) = self.present_alone(&list) else {
            return;
        };
        let scale = timeline::Scale {
            width: line_width(self.page()),
            ..timeline::Scale::default()
        };
        self.keep_export(index, true);
        let log_mark = self.log_mark();
        let tab = &mut self.tabs[index];
        tab.menu = None;
        tab.workspace.side_panels_hidden();
        tab.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::release_pointer);
        let before = Present {
            document: tab.document,
            data: tab.data,
            workspace: std::mem::replace(&mut tab.workspace, workspace),
            viewport: std::mem::replace(&mut tab.viewport, viewport),
        };
        tab.history = Some(Box::new(HistoryMode {
            project,
            view,
            taken: 0,
            since,
            present: Some(before),
            log_mark,
            read: None,
            reading: Some(reading),
            left: 0,
            open,
            branches,
            list,
            route: 0,
            rows: vec![row],
            dots: dots(None, std::slice::from_ref(&present)),
            points: vec![present],
            found: HashMap::new(),
            last_view: LastView::default(),
            wanted: None,
            hovered: None,
            selected: 0,
            follow: Follow::new(0),
            passing: None,
            carry: true,
            back: None,
            unmerged: false,
            review: None,
            #[cfg(not(target_arch = "wasm32"))]
            revertible: std::cell::Cell::default(),
            panels: false,
            scale,
        }));
        if self.page().small() {
            self.panels_shown = false;
        }
        self.gallery = None;
        self.tool_search = None;
        self.with_workspace(WorkspaceState::enter);
        self.land_list(index, self.history_manner.open);
    }

    /// Returns the tab at `index` to the present, its own workspace and viewport as History
    /// found them.
    pub(crate) fn close_history(&mut self, index: usize) {
        if self
            .tabs
            .get(index)
            .is_some_and(|tab| tab.history.is_some())
        {
            self.keep_export(index, true);
        }
        let Some(mut history) = self.tabs.get_mut(index).and_then(|tab| tab.history.take()) else {
            return;
        };
        let active = self.active_doc == Some(index);
        let tab = &mut self.tabs[index];
        tab.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::release_pointer);
        if let Some(review) = &history.review {
            let notice = if review.merges() {
                words::history_merge_closed()
            } else {
                words::history_review_closed()
            };
            tab.notice = Some(notice.to_owned());
        }
        if let Some(present) = history.present.take() {
            tab.document = present.document;
            tab.data = present.data;
            tab.workspace = present.workspace;
            tab.viewport = present.viewport;
        }
        tab.menu = None;
        let path = tab.path.clone();
        let browsed = |tab: &crate::tabs::Tab| tab.path == path && tab.history.is_some();
        if !self.tabs.iter().any(browsed) {
            if let Some(cache) = self.model_cache_of(&path) {
                cache.release_copies();
            }
        }
        if active {
            self.gallery = None;
            self.tool_search = None;
        }
    }

    /// Runs `call` with the tab on screen showing its own workspace and viewport and the project
    /// as it is now, as if not in History, then puts History back as it was.
    pub(crate) fn in_present<R>(&mut self, call: impl FnOnce(&mut Self) -> R) -> R {
        let index = self.active_doc;
        let Some(mut history) = index
            .and_then(|index| self.tabs.get_mut(index))
            .and_then(|tab| tab.history.take())
        else {
            return call(self);
        };
        let index = index.expect("a tab in History was found by its index");
        let swap = |tab: &mut crate::tabs::Tab, history: &mut HistoryMode| {
            if let Some(present) = history.present.as_mut() {
                std::mem::swap(&mut tab.document, &mut present.document);
                std::mem::swap(&mut tab.data, &mut present.data);
                std::mem::swap(&mut tab.workspace, &mut present.workspace);
                std::mem::swap(&mut tab.viewport, &mut present.viewport);
            }
        };
        swap(&mut self.tabs[index], &mut history);
        let result = call(self);
        swap(&mut self.tabs[index], &mut history);
        self.tabs[index].history = Some(history);
        result
    }

    /// Shows `point` in the tab at `index`, keeping the model on screen until its own lands.
    fn select_point(&mut self, index: usize, point: usize) {
        if let Some((point, copy)) = self.go_to_point(index, point) {
            self.take_copy(index, point, copy);
        } else {
            self.take_passed(index);
        }
    }

    /// Picking a row or a mark changes the path through the forks, even when the mark
    /// already shows. The arrows go through `select_point` and stay on the same path.
    fn pick_mark(&mut self, index: usize, point: usize, dragging: bool) {
        let copy = self.go_to_point(index, point);
        if let Some(history) = &mut self.tabs[index].history {
            let at = copy.as_ref().map_or(history.selected, |(at, _)| *at);
            history.route = history.points[at].row;
        }
        let Some((point, copy)) = copy else {
            if !dragging {
                self.take_passed(index);
            }
            return;
        };
        let data = self.tabs[index].data;
        if !dragging || self.model_cache.shown_landed(&copy.1, data) {
            self.take_copy(index, point, copy);
        } else if let Some(history) = &mut self.tabs[index].history {
            history.selected = point;
            history.follow.landing = Landing::Taking;
            history.passing = Some((iced::time::Instant::now(), copy));
        }
    }

    /// Scrolls the timeline of the tab at `index` to `point` and copies the project there, `None`
    /// when the point is selected already.
    fn go_to_point(&mut self, index: usize, point: usize) -> Option<(usize, Copied)> {
        let width = line_width(self.page());
        let history = self.tabs[index].history.as_deref_mut()?;
        let point = point.min(history.points.len() - 1);
        history.scale.width = width;
        history.scale = history.scale.reveal(point, &history.dots);
        if point == history.selected {
            return None;
        }
        if let Some(reading) = &mut history.reading {
            reading.at_present = false;
        }
        let target = &history.points[point];
        let copy = if target.exists {
            Some(copy_at(
                &self.project,
                &self.reg,
                target,
                Some((&history.project, history.since)),
            )?)
        } else {
            None
        };
        if target.row != history.points[history.selected].row {
            history.check_merge(&self.project, &self.reg, target.row);
        }
        if copy.is_none() {
            history.leave_view(point);
        }
        copy.map(|copy| (point, copy))
    }

    /// Takes up the selected point in the tab at `index` when a drag left it waiting.
    fn take_passed(&mut self, index: usize) {
        let Some(history) = self.tabs[index].history.as_deref_mut() else {
            return;
        };
        if let Some((_, copy)) = history.passing.take() {
            let point = history.selected;
            self.take_copy(index, point, copy);
        }
    }

    fn take_copy(&mut self, index: usize, point: usize, copy: Copied) {
        if let Some(history) = &mut self.tabs[index].history {
            history.take(point, copy);
            self.with_workspace(WorkspaceState::point_changed);
        }
    }

    /// Whether the tab on screen waits for a drag along the timeline to rest.
    pub(crate) fn passes_point(&self) -> bool {
        self.shown_history()
            .is_some_and(|history| history.passing.is_some())
    }

    /// Follows the tab on screen in History: takes the camera over once its view exists,
    /// notes when the selected point's model shows and adds the changes made meanwhile.
    pub(crate) fn poll_history(&mut self) {
        let Some(index) = self.active_doc else {
            return;
        };
        if self.tabs[index].history.is_none() {
            return;
        }
        let reviewing = self.go_on_reviewing(index);
        // Its merge can close the tab.
        if self.active_doc != Some(index) {
            return;
        }
        if !reviewing {
            let behind = self.tabs[index].history.as_deref().is_some_and(|history| {
                history.reading.is_some() || history.log_mark != self.log_mark()
            });
            if behind {
                self.show_lines(index, false);
            }
            // The list can be one no timeline shows, which leaves History.
            if self.tabs[index].history.is_none() {
                return;
            }
            self.look_up_words(index);
        }
        let width = line_width(self.page());
        if let Some(history) = self.tabs[index].history.as_deref_mut() {
            if (history.scale.width - width).abs() >= 1.0 {
                history.scale.width = width;
                history.scale = history.scale.reveal(history.selected, &history.dots);
            }
        }
        let rested = |history: &HistoryMode| {
            let passing = history.passing.as_ref();
            passing.is_some_and(|(since, _)| since.elapsed() >= self.drag_rest)
        };
        if self.tabs[index].history.as_deref().is_some_and(rested) {
            self.take_passed(index);
        }
        let tab = &mut self.tabs[index];
        let Some(history) = tab.history.as_deref_mut() else {
            return;
        };
        if history.carry {
            if let Some(present) = &history.present {
                history.carry = !carry_view(&present.viewport, &tab.viewport);
            }
        }
        if let Some(back) = &history.back {
            if carry_view(back, &tab.viewport) {
                history.back = None;
            }
        }
        // Opening and stepping through History never frame the view, another document a review
        // shows may.
        let own = history.present.as_ref().map(|present| present.data) == Some(tab.data);
        let may_frame = own
            && tab
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .is_some_and(|s| !s.view.had_body && !s.inbox.body_from_history);
        if may_frame {
            tab.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.body_from_history = true;
                });
        }
        let cache = &self.model_cache;
        if let Some(review) = history.review.as_mut().filter(|review| review.shows()) {
            review.follow(&history.view, &tab.viewport, cache, tab.data);
        } else if history.passing.is_some() {
            history.follow.note_drawn(&tab.viewport, cache, tab.data);
        } else {
            let (selected, view) = (history.selected, &history.view);
            history
                .follow
                .go_on(selected, view, &tab.viewport, cache, tab.data);
        }
    }

    /// The row of the open branch with nothing but the present, for a timeline whose changes are
    /// not read yet.
    fn present_alone(&self, list: &project::BranchList) -> Option<(Row, Point)> {
        let open = self.project.current_branch();
        let present = Point {
            key: self.project.log().iter().map(LogEntry::key).max()?,
            branch: open,
            row: 0,
            exists: true,
            position: self.project.log_len() - 1,
            kind: timeline::Kind::Present,
            words: Words {
                label: words::history_present().into(),
                short: words::history_present().into(),
            },
            pending: false,
            time: None,
            others_changed: false,
        };
        let row = Row {
            branch: open,
            name: list
                .name(open)
                .unwrap_or_else(|| words::history_deleted())
                .into(),
            marks: timeline::Row {
                line: vec![0],
                from: None,
            },
        };
        Some((row, present))
    }

    /// Shows the present as it is now in the tab at `index`, whose changes are not read yet.
    fn show_present_alone(&mut self, index: usize) {
        let list = self.project.branch_list(&self.reg).ok().flatten();
        let alone = self.present_alone(&list.unwrap_or_default());
        let of = self.list_of();
        let Some(history) = self.tabs[index].history.as_deref_mut() else {
            return;
        };
        let copy = self.project.read_only_at(&self.reg, None, USER_STATE);
        let from = Some((&history.project, history.since));
        let copy = copy.ok().and_then(|copy| taken_over(copy, &self.reg, from));
        let Some((copy, (row, present))) = copy.zip(alone) else {
            return;
        };
        (history.log_mark, history.open) = of;
        history.rows = vec![row];
        history.points = vec![present];
        self.take_copy(index, 0, copy);
    }

    /// Starts to read what the timeline of `data` shows of the project as it is now.
    /// `None` where the project can't be copied.
    fn start_reading(&self, data: DataId, branches: Vec<project::Branch>) -> Option<Reading> {
        #[cfg(debug_driver)]
        if self.history_manner.broken == Some(Broken::Start) {
            return None;
        }
        let copy = self.project.read_only_at(&self.reg, None, USER_STATE);
        Some(Reading::start(
            copy.ok()?,
            &self.reg,
            self.list_of(),
            data,
            branches,
            self.history_manner,
        ))
    }

    /// What a list of the project as it is now is of.
    const fn list_of(&self) -> reading::Of {
        (self.log_mark(), self.project.current_branch())
    }

    /// Goes on to the timeline of the log as it is now in the tab at `index`. The list on screen
    /// stays whole until the next one is read, and one being read is finished and shows before the
    /// next starts, or changes that keep coming would leave no time for any. After settling an item
    /// at the open branch's present, follow that present: a new choice can move it past the fork,
    /// off the route we took to get there.
    fn show_lines(&mut self, index: usize, at_present: bool) {
        let of = self.list_of();
        let Some(history) = self.tabs[index].history.as_deref_mut() else {
            return;
        };
        history.reading.take_if(|reading| !reading.is_part_of(of));
        if let Some(reading) = &mut history.reading {
            reading.at_present |= at_present;
            if history.waits() && history.log_mark != of.0 {
                self.show_present_alone(index);
            }
            self.land_list(index, Duration::ZERO);
        } else if (history.log_mark, history.open) != of {
            self.read_on(index, at_present, None);
        } else if let Some(read) = history.read.clone() {
            let branches = history.branches.clone();
            self.take_list(index, read, branches, of, at_present);
        }
    }

    /// Reads the log as it is now for the tab at `index`, after `earlier` where that lacks some of
    /// it.
    fn read_on(&mut self, index: usize, at_present: bool, earlier: Option<&Reading>) {
        let home = self.tabs[index].history.as_deref();
        let home = home.and_then(HistoryMode::home);
        let data = home.map_or(self.tabs[index].data, |(_, data)| data);
        let branches = self.project.branches(&self.reg).unwrap_or_default();
        let Some(mut reading) = self.start_reading(data, branches) else {
            self.leave_unreadable(index);
            return;
        };
        reading.at_present = at_present;
        if let Some(earlier) = earlier {
            reading.go_on_from(earlier);
        }
        if let Some(history) = self.tabs[index].history.as_deref_mut() {
            history.reading = Some(reading);
            if history.waits() {
                self.show_present_alone(index);
            }
        }
        self.land_list(index, self.history_manner.at_change());
    }

    /// Goes on with the list being read for the tab at `index`, waiting at most `time` for it.
    fn land_list(&mut self, index: usize, time: Duration) {
        #[cfg(debug_driver)]
        if self.history_manner.held {
            return;
        }
        let Some(history) = self.tabs[index].history.as_deref_mut() else {
            return;
        };
        let waited = history.waits();
        let Some(outcome) = history
            .reading
            .as_mut()
            .and_then(|reading| reading.land(time))
        else {
            return;
        };
        #[cfg(debug_driver)]
        let broken = self.history_manner.broken.is_some();
        #[cfg(debug_driver)]
        let outcome = outcome.and_then(|read| (!broken).then_some(read).ok_or(reading::Unreadable));
        let mut reading = history.reading.take().expect("it just landed");
        if let Ok(read) = outcome {
            let branches = std::mem::take(&mut reading.branches);
            self.take_list(
                index,
                Arc::new(read),
                branches,
                reading.of,
                reading.at_present,
            );
            let history = self.tabs[index].history.as_deref_mut();
            if let Some(branch) = history.and_then(|history| history.wanted.take()) {
                self.go_to_branch(index, branch);
            }
        } else {
            self.leave_unreadable(index);
            return;
        }
        // The list can be one no timeline shows.
        let waits = |history: &HistoryMode| history.waits();
        if self.tabs[index].history.as_deref().is_some_and(waits) {
            self.leave_unreadable(index);
        } else if reading.of != self.list_of() {
            self.read_on(index, reading.at_present || waited, Some(&reading));
        }
    }

    /// Leaves History in the tab at `index`, whose changes can't be read. A list from before would
    /// pass for the newest.
    fn leave_unreadable(&mut self, index: usize) {
        self.leave_history(index);
        self.show_notice(words::history_unreadable().into());
    }

    /// Whether the timeline of the tab on screen waits for its list.
    pub(crate) fn reads_history(&self) -> bool {
        self.shown_history()
            .is_some_and(|history| history.review.is_none() && history.reading.is_some())
    }

    /// Shows what was `read` of the project at the state `of`, when it had `branches`, in the
    /// timeline of the tab at `index`, keeping the route where it still exists.
    fn take_list(
        &mut self,
        index: usize,
        read: Arc<Read>,
        branches: Vec<project::Branch>,
        of: reading::Of,
        at_present: bool,
    ) {
        let (log_mark, open) = of;
        let fresh = Names::new(self, index).and_then(|names| names.marks(&branches, &read));
        let width = line_width(self.page());
        let Some(history) = self.tabs[index].history.as_deref_mut() else {
            return;
        };
        history.log_mark = log_mark;
        history.left = read.left;
        let waited = history.waits();
        let Some(Marks {
            list,
            points: mut fresh,
            rows,
        }) = fresh
        else {
            return;
        };
        history.reuse_words(&mut fresh, &rows);
        let Some(first) = rows.first().filter(|row| row.branch == open) else {
            return;
        };
        let branch = history.rows[history.route].branch;
        let route = rows.iter().position(|row| row.branch == branch);
        let deleted = route.is_none();
        let route = route.unwrap_or(0);
        let line = &rows[route].marks.line;
        let find = |old: &Point| {
            if waited {
                return present_of(first);
            }
            let same = |point: &Point| point.key == old.key && point.branch == old.branch;
            // A change of a deleted branch can show on several rows.
            let picked = line.iter().rfind(|point| same(&fresh[**point])).copied();
            let found = picked.or_else(|| fresh.iter().rposition(same));
            found.unwrap_or_else(|| {
                let before = line.iter().rfind(|point| fresh[**point].key <= old.key);
                before.or_else(|| line.first()).copied().unwrap_or(0)
            })
        };
        let was = history.points[history.selected].clone();
        let selected = if at_present || deleted || waited {
            present_of(first)
        } else {
            find(&was)
        };
        let on_screen = find(&history.points[history.follow.on_screen]);
        // The same change moves along the log when another window's earlier changes join it.
        // What waited for the list showed the same present.
        let moved = !waited
            && (fresh[selected].position != was.position || fresh[selected].branch != was.branch);
        for (point, _) in &mut history.follow.asked {
            *point = find(&history.points[*point]);
        }
        history.taken = find(&history.points[history.taken]);
        history.selected = selected;
        history.follow.on_screen = on_screen;
        history.dots = dots(Some(&read), &fresh);
        history.scale.width = width;
        history.scale = history.scale.clamped(&history.dots);
        if moved || waited {
            history.scale = history.scale.reveal(selected, &history.dots);
        }
        history.points = fresh;
        history.route = if line.contains(&selected) {
            route
        } else {
            history.points[selected].row
        };
        history.rows = rows;
        history.open = open;
        history.check_merge(&self.project, &self.reg, history.points[selected].row);
        history.branches = branches;
        history.list = list;
        history.read = Some(read);
        history.last_view = LastView::default();
        history.hovered = None;
        if !history.points[selected].exists {
            history.leave_view(selected);
        } else if moved || !was.exists || history.passing.is_some() {
            let Some(copy) = copy_at(
                &self.project,
                &self.reg,
                &history.points[selected],
                Some((&history.project, history.since)),
            ) else {
                return;
            };
            self.take_copy(index, selected, copy);
        }
    }

    /// The timeline whole, on Compact and Phone with the floating buttons on its top edge.
    pub(crate) fn timeline<'a>(
        &'a self,
        page: Page,
        floating: Option<iced::Element<'a, Message>>,
    ) -> Option<iced::Element<'a, Message>> {
        let history = self.shown_history()?;
        let room = 2.0f32.mul_add(-PAD, span(page).1);
        let steps = !arrows_beside_line(page);
        // Preserve the canvas and its drag when crossing onto or off another branch.
        let preview = column![].push(branch_rows::preview_line(page, history));
        let body = column![Self::top_row(history, page, room, steps, true)]
            .push(preview)
            .push(Self::line_row(page, history))
            .push(self.bottom_row(page, history));
        let (left, width) = span(page);
        if page.small() {
            let sheet = icara::shield(
                container(body)
                    .padding(padding(page))
                    .width(Fill)
                    .style(icara::floating::bottom_sheet_style),
            );
            return Some(
                column![space().height(Fill)]
                    .push(floating.map(|floating| container(floating).padding(FLOAT_MARGIN)))
                    .push(sheet)
                    .into(),
            );
        }
        let panel = icara::shield(
            container(body)
                .padding(padding(page))
                .width(width)
                .style(icara::theme::panel_style),
        );
        Some(
            container(panel)
                .align_bottom(Fill)
                .padding(iced::Padding {
                    left,
                    bottom: workspace_kit::view_frame::SUGGESTION_BAR_GAP,
                    ..iced::Padding::ZERO
                })
                .into(),
        )
    }

    /// The timeline's top row alone with the arrows, above a bottom sheet or beside a side sheet `sheet` px wide.
    pub(crate) fn collapsed_timeline(
        &self,
        page: Page,
        sheet: f32,
    ) -> Option<iced::Element<'_, Message>> {
        let history = self.shown_history()?;
        let room = 2.0f32.mul_add(-PAD, page.window.width) - sheet;
        let top = column![Self::top_row(history, page, room, true, false)]
            .push(branch_rows::preview_line(page, history));
        Some(icara::shield(
            container(top)
                .padding(padding(page))
                .width(Fill)
                .style(icara::theme::panel_style),
        ))
    }

    /// What the selected change did with its time and number and the buttons, in a
    /// row `room` px wide. The arrows are left out where they stand beside the line.
    /// On Phone held sideways the `whole` timeline has the branch buttons here.
    fn top_row(
        history: &HistoryMode,
        page: Page,
        room: f32,
        steps: bool,
        whole: bool,
    ) -> iced::Element<'_, Message> {
        let point = &history.points[history.selected];
        let mut place = vec![history.when(history.selected)];
        if history.selected != history.present() {
            if steps && arrows_beside_line(page) {
                // Collapsed there is no width for both, and the tag in the view says the time.
                place.clear();
            }
            place.push(words::history_position(
                history.place() + 1,
                history.changes(),
            ));
        } else if history.separate_present() && history.changes() > 0 {
            place.push(history.later_changes().into());
        }
        if sideways(page) {
            place.extend(branch_rows::preview_text(history));
        }
        let steps_room = if steps {
            2.0f32.mul_add(icara::ICON_PILL_WIDTH, STEP_GAP) + TOP_GAP
        } else {
            0.0
        };
        let room = (room - LEAVE - TOP_GAP - steps_room).max(40.0);
        let buttons = (sideways(page) && whole).then(|| {
            let (buttons, width) = branch_rows::branch_buttons(history, f32::INFINITY);
            let width = width.min(room - WORDS_LEAST).max(0.0);
            (container(buttons).max_width(width), width + TOP_GAP)
        });
        let room = room - buttons.as_ref().map_or(0.0, |(_, width)| *width);
        let label = history.preview().map_or_else(
            || point.words.label.clone(),
            |row| format!("{} · {}", row.name, point.words.label),
        );
        // While there is no list yet, its place says that it is read.
        let new = history.reading_text().filter(|_| !history.waits());
        place.extend(new.map(Into::into));
        // At the present what the row names is on screen, so this says what History is for instead.
        // The end of another branch is not what closing History leads to.
        let present = history.selected == history.present() && history.preview().is_none();
        let hints = !sideways(page) || history.waits();
        let place = if whole && hints && present {
            place[0] = if history.place() == 0 && !history.waits() {
                words::history_first()
            } else if room < PURPOSE {
                words::history_hint()
            } else {
                words::history_hint_wide()
            }
            .into();
            place.join(" ")
        } else {
            place.join(" · ")
        };
        let words = column![
            icara::ellipsized(label, TEXT_ROW, room),
            container(icara::ellipsized(place, TEXT_SMALL, room)).style(|_| container::Style {
                text_color: Some(DIMMED_INK),
                ..container::Style::default()
            }),
        ]
        .width(Fill);
        let steps = steps.then(|| {
            row![step_button(history, false), step_button(history, true)].spacing(STEP_GAP)
        });
        row![words]
            .push(buttons.map(|(buttons, _)| buttons))
            .push(steps)
            .push(leave_button(history))
            .spacing(TOP_GAP)
            .align_y(iced::Alignment::Center)
            .height(TOP_ROW)
            .into()
    }

    /// The line with its marks, or the rows of every branch with their names, between the arrows
    /// where they stand beside it.
    fn line_row<'a>(page: Page, history: &'a HistoryMode) -> iced::Element<'a, Message> {
        let marks: Vec<_> = history.rows.iter().map(|row| &row.marks).collect();
        let line = timeline::Line {
            dots: &history.dots,
            rows: marks,
            selected: history.selected,
            scale: history.scale,
            scrolls: page.branches.scrolls(page),
            dates: !sideways(page),
            today: Local::now(),
        };
        let line_y = line.line_y();
        let arrow = |next| {
            let height = icara::density::TOUCH_TARGET;
            container(step_button(history, next)).padding(iced::Padding {
                top: timeline::LINE_Y - height / 2.0,
                ..iced::Padding::ZERO
            })
        };
        let arrows = arrows_beside_line(page).then(|| (arrow(false), arrow(true)));
        let labels = line.labels(true);
        let dates = line.labels(false);
        let line = line.view(|event| Message::History(HistoryMessage::Timeline(event)));
        let names = page.branches.names_width(page);
        let line = if names > 0.0 {
            row![branch_rows::names(history, names, line_y), line].into()
        } else {
            line
        };
        let line: iced::Element<'_, Message> = if history.waits() {
            let text = text(words::history_reading()).size(TEXT_SMALL);
            container(text.color(DIMMED_INK)).center(Fill).into()
        } else if page.branches.scrolls(page) {
            let align = |content: iced::Element<'a, Message>| row![space().width(names), content];
            let rows = container(branch_rows::scrolled(line)).height(Fill);
            column![]
                .push(labels.map(align))
                .push(rows)
                .push(dates.map(align))
                .into()
        } else {
            line
        };
        let line = container(line)
            .width(Fill)
            .height(page.branches.line_height(page));
        match arrows {
            Some((back, on)) => row![back, line, on].spacing(STEP_GAP).into(),
            None => line.into(),
        }
    }

    /// The tag naming the point on screen at the top left of the view.
    pub(crate) fn history_tag(
        &self,
        page: Page,
        dialog: Option<workspace::DialogPlace>,
    ) -> Option<iced::Element<'_, Message>> {
        let history = self.shown_history()?;
        // Blue like the selected mark while an earlier state shows.
        let clock = if history.in_past() { ACCENT_INK } else { INK };
        let tag = icara::shield(
            container(
                row![
                    icara::icon(icara::Icon::Recent, 14.0, clock),
                    text(history.tag()).size(TEXT_SMALL),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            )
            .padding([4, 10])
            .style(icara::theme::panel_style),
        );
        let at = if page.small() {
            let below_chip = matches!(dialog, Some(workspace::DialogPlace::Chip { .. }));
            iced::Point::new(
                FLOAT_MARGIN,
                page.top()
                    + if below_chip {
                        icara::floating::FLOATING_HEIGHT + 8.0
                    } else {
                        0.0
                    },
            )
        } else {
            match (dialog, page.layout().dialog) {
                (Some(workspace::DialogPlace::Float { at, width }), _) => {
                    iced::Point::new(at.x + width + 12.0, at.y + 4.0)
                }
                (_, workspace::DialogPlace::Float { at, .. }) => iced::Point::new(at.x, at.y + 4.0),
                _ => iced::Point::new(FLOAT_MARGIN, page.top()),
            }
        };
        let layout = page.layout();
        let beside = layout.cube + FLOAT_MARGIN;
        let fits = page.small() || page.window.width - at.x - beside >= TAG_ROOM;
        let (top, right) = if fits {
            // Two dates take two lines rather than cover the view cube.
            (at.y, beside)
        } else {
            let below = workspace_kit::view_frame::below_cube(&layout);
            (below + 8.0, FLOAT_MARGIN)
        };
        Some(
            container(tag)
                .padding(iced::Padding {
                    top,
                    left: at.x,
                    right,
                    ..iced::Padding::ZERO
                })
                .into(),
        )
    }

    /// The arrow keys, Home and End step through the tab on screen in History.
    pub(crate) fn history_key(&self, key: &iced::keyboard::Key) -> Option<Message> {
        use iced::keyboard::key::Named;
        self.shown_history()
            .filter(|history| history.review.is_none())?;
        let message = match key.as_ref() {
            iced::keyboard::Key::Named(Named::ArrowLeft) => HistoryMessage::Step(false),
            iced::keyboard::Key::Named(Named::ArrowRight) => HistoryMessage::Step(true),
            iced::keyboard::Key::Named(Named::Home) => HistoryMessage::End(false),
            iced::keyboard::Key::Named(Named::End) => HistoryMessage::End(true),
            _ => return None,
        };
        Some(Message::History(message))
    }
}

#[cfg(all(target_arch = "wasm32", feature = "web-harness"))]
impl App {
    pub(crate) fn selected_change(&self) -> Option<String> {
        let history = self.shown_history()?;
        Some(history.points[history.selected].words.label.clone())
    }
}

/// Whether `message` only means something while the tab is in History.
const fn message_needs_history(message: &HistoryMessage) -> bool {
    #[cfg(debug_driver)]
    if matches!(message, HistoryMessage::Hold(_)) {
        return false;
    }
    !matches!(message, HistoryMessage::Open)
}

#[cfg(debug_driver)]
impl App {
    /// The History message of the debug driver's `msg NAME`.
    pub(crate) fn debug_history_message(&self, head: &str, arg: &str) -> Option<Message> {
        let message = match head {
            "history" => HistoryMessage::Open,
            "present" => HistoryMessage::Close,
            #[cfg(not(target_arch = "wasm32"))]
            "historyrevert" => HistoryMessage::Revert(self.shown_history()?.assistant_change()?),
            "historyprev" => HistoryMessage::Step(false),
            "historynext" => HistoryMessage::Step(true),
            "historytools" => HistoryMessage::Tools,
            "historypoint" if arg == "present" => HistoryMessage::End(true),
            "historypoint" => {
                let point = arg.parse::<usize>().ok()?.checked_sub(1)?;
                HistoryMessage::Point(point)
            }
            "historydrag" => {
                let point = arg.parse::<usize>().ok()?.checked_sub(1)?;
                HistoryMessage::Timeline(timeline::Event::Drag(point))
            }
            "branchpick" => HistoryMessage::Branch(self.debug_branch(arg)?),
            "branchmenu" => {
                let page = self.page();
                let buttons = page.window.height - padding(page).bottom;
                let at = iced::Point::new(span(page).0 + PAD, buttons);
                return Some(Message::OpenMenu(crate::tabs::ShellMenu::Branches, at));
            }
            "branchfromhere" => return Some(Message::BranchDialog(DialogMessage::New)),
            "switchproject" => {
                let branch = self.shown_history()?.preview()?.branch;
                return Some(Message::BranchDialog(DialogMessage::Switch(branch)));
            }
            "branchrename" => {
                let branch = self.debug_branch(arg)?;
                return Some(Message::BranchDialog(DialogMessage::Rename(branch)));
            }
            "branchdelete" => {
                let branch = self.debug_branch(arg)?;
                return Some(Message::BranchDialog(DialogMessage::Delete(branch)));
            }
            "branchname" => {
                let name = arg.replace('_', " ");
                return Some(Message::BranchDialog(DialogMessage::Name(name)));
            }
            "branchaccept" => return Some(Message::BranchDialog(DialogMessage::Accept)),
            "branchcancel" => return Some(Message::BranchDialog(DialogMessage::Cancel)),
            "reviewmerge" => {
                let branch = self.shown_history()?.preview()?.branch;
                return Some(Message::Review(ReviewMessage::Open(branch)));
            }
            "reviewleft" if self.shown_history()?.left > 0 => {
                return Some(Message::Review(ReviewMessage::OpenLeft));
            }
            "reviewstate" | "reviewitem" | "reviewchoose" | "mergeaccept" | "mergecancel" => {
                let review = self.shown_history()?.review()?;
                return review.debug_message(head, arg).map(Message::Review);
            }
            "historyhold" => HistoryMessage::Hold(arg == "on"),
            "historyrest" => HistoryMessage::Timeline(timeline::Event::Rest),
            "historyzoom" => {
                let history = self.shown_history()?;
                let factor = arg.parse::<f32>().ok()?;
                let dots = &history.dots;
                let scale = history.scale;
                let at = scale.x(history.selected, dots);
                HistoryMessage::Timeline(timeline::Event::Scaled(scale.zoom_at(factor, at, dots)))
            }
            _ => return None,
        };
        Some(Message::History(message))
    }

    /// The branch the timeline can show named `name`, `_` standing for a space.
    fn debug_branch(&self, name: &str) -> Option<BranchId> {
        let name = name.replace('_', " ");
        let branches = self.shown_history()?.branches();
        let named = |branch: &&project::Branch| branch.name.eq_ignore_ascii_case(&name);
        branches.iter().find(named).map(|branch| branch.id)
    }

    /// How many marks of the tab on screen in History still lack their words.
    pub(crate) fn history_marks_pending(&self) -> usize {
        self.shown_history().map_or(0, |history| {
            history.points.iter().filter(|point| point.pending).count()
        })
    }

    /// The tip of each mark of the timeline on screen.
    pub(crate) fn debug_history_tips(&self) -> Vec<String> {
        self.shown_history().map_or_else(Vec::new, |history| {
            history.dots.iter().map(timeline::Dot::tip).collect()
        })
    }

    /// The `dump` lines of the tab on screen in History.
    pub(crate) fn debug_history_dump(&self) -> Vec<String> {
        let Some(history) = self.shown_history() else {
            return Vec::new();
        };
        let name = |point: usize| {
            if point == history.present() {
                "present".to_owned()
            } else {
                let line = &history.rows[history.points[point].row].marks.line;
                let place = line.iter().position(|index| *index == point);
                format!(
                    "change {} of {}",
                    place.unwrap_or(point) + 1,
                    history.changes()
                )
            }
        };
        let names = self.active_doc.and_then(|index| Names::new(self, index));
        let mut last = LastView::default();
        let mut label = |point: usize| {
            let point = &history.points[history.change_at(point)];
            let words = names
                .as_ref()
                .zip(history.read.as_ref())
                .filter(|_| point.pending)
                .and_then(|(names, read)| names.look_up(read, point, &mut last));
            words.unwrap_or_else(|| point.words.clone()).label
        };
        let selected = &history.points[history.selected];
        if let Some(review) = history.review() {
            return review.debug_dump(&history.tag(), self.absent_text());
        }
        let mut lines = vec![format!(
            "debug dump history: selected {} \"{}\" {} position {} tag \"{}\"",
            name(history.selected),
            label(history.selected),
            history.when(history.selected),
            selected.position,
            history.tag(),
        )];
        let on_screen = history.follow.on_screen;
        if on_screen != history.selected {
            let shown = &history.points[on_screen];
            lines.push(format!(
                "debug dump history: on screen {} \"{}\" {} position {}",
                name(on_screen),
                label(on_screen),
                history.when(on_screen),
                shown.position,
            ));
        }
        let present = &history.points[history.present()];
        lines.push(format!(
            "debug dump history: present position {} separate {} zoom {:.2} offset {:.1}",
            present.position,
            history.separate_present(),
            history.scale.zoom,
            history.scale.offset,
        ));
        if history.separate_present() {
            lines.push(format!(
                "debug dump history: present {}",
                history.later_changes()
            ));
        }
        lines.extend(history.points.iter().enumerate().map(|(index, point)| {
            format!(
                "debug dump history mark {}: {:?} position {} \"{}\"",
                index + 1,
                point.kind,
                point.position,
                label(index),
            )
        }));
        if let Some(text) = history.reading_text() {
            lines.push(format!("debug dump history: {text}"));
        }
        if history.left > 0 {
            let left = review::counted(history.left);
            lines.push(format!("debug dump history: {left} left to review"));
        }
        if history.branches.len() > 1 {
            lines.push(format!(
                "debug dump history: branch {}, the project on {}, arrows follow {}",
                history.row().name,
                history.branch_name(history.open),
                history.rows[history.route].name,
            ));
        }
        if let Some(text) = self.absent_text() {
            lines.push(format!("debug dump history: {text}"));
        }
        let kept = self.model_cache.copies().held();
        lines.push(format!(
            "debug dump history: keeps {} models of points visited, about {} kB",
            kept.count,
            kept.bytes / 1024,
        ));
        lines
    }
}
