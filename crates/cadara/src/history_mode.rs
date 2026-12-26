//! History: a document tab showing an earlier state of the project read only, picked on a
//! timeline of the document's changes under the model (`docs/specs/history.md`).
//!
//! The tab swaps in a copy of the project at the selected point with a workspace and a
//! viewport of its own, and keeps its own workspace and viewport, the draft and camera with
//! them, untouched until History ends.

mod local_time;
mod timeline;

use crate::layout::{Page, SizeClass};
use crate::{home, App, Message};
use icara::theme::{DIMMED_INK, INK, TEXT_BODY, TEXT_SMALL};
use iced::widget::{column, container, row, space, text};
use iced::Length::Fill;
pub use local_time::Local;
use model_cache::ModelCache;
use modeling_module::persistent_data::BuiltModel;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{
    Change, DataId, EntryDescription, EntryKind, History, LogKey, ModuleRegistry, Project,
    ProjectView, Relation, UserStateAt,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::SystemTime;
use workspace_kit::kinds::WorkspaceState;
use workspace_kit::view_frame::FLOAT_MARGIN;

/// Which per user state an earlier point shows, open point 7 of the spec.
const USER_STATE: UserStateAt = UserStateAt::Present;
/// Why History stays closed while a sketch is open, open point 17 of the spec.
const SKETCH_OPEN: &str = "Finish the sketch first";
/// Why History stays closed while the tab edits a part in place: the tab is the assembly's.
const IN_PLACE: &str = "Go back to the assembly first";
/// Inner padding of the timeline.
const PAD: f32 = 12.0;
/// Height of the timeline's top row.
const TOP_ROW: f32 = 40.0;
/// Height of the legend under the line.
const LEGEND: f32 = 18.0;
/// Width the buttons of the top row take on the right, `Tools` not counted.
const BUTTONS: f32 = 210.0;
/// Height the description adds under the buttons on Phone.
const PHONE_WORDS: f32 = 40.0;
/// Width the tag takes beside the view cube at least, else it goes below it.
const TAG_ROOM: f32 = 160.0;

/// How long a drag rests on a point whose model is not kept before it builds.
pub const REST: iced::time::Duration = iced::time::Duration::from_millis(120);

/// A copy of the project at a point with its view and its log's length before it took over what
/// the last copy kept for the user.
type Copied = (Project, Arc<ProjectView>, usize);

/// How far the view is in drawing the selected point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Landing {
    /// The point on screen is the selected one.
    Landed,
    /// A drag passes the selected point, whose copy waits in [`HistoryMode::passing`].
    Passing,
    /// The workspace has not taken up the selected point's copy yet.
    Taking,
    /// The workspace took up the copy with this viewport version.
    Drawing(u64),
    /// The build of the copy taken up with this viewport version was stopped or failed, so the
    /// model on screen stays.
    Missing(u64),
}

/// History messages, see `App::update_history`.
#[derive(Debug, Clone, Copy)]
pub enum HistoryMessage {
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
    /// Opens the gallery of the tools History allows, on Phone.
    Tools,
}

/// One point of the timeline.
#[derive(Debug, Clone)]
struct Point {
    /// The last entry of the log the point holds.
    key: LogKey,
    /// Position of that entry in log order.
    position: usize,
    kind: timeline::Kind,
    /// What the change did, at a separate `Present` the newest change's.
    label: String,
    /// When the change was made, `None` at a separate `Present`.
    time: Option<SystemTime>,
    /// At a separate `Present`, a change after the newest mark was made in another document.
    others_changed: bool,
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
    present: Option<(WorkspaceState, viewport::Viewport)>,
    /// Length of the project's log the points were made from.
    log_len: usize,
    points: Vec<Point>,
    dots: Vec<timeline::Dot>,
    selected: usize,
    /// The point whose model is on screen.
    on_screen: usize,
    /// The points taken up since that one, with the views of their copies: the model of one
    /// passed on the way can land and show before the selected one's.
    asked: Vec<(usize, Arc<ProjectView>)>,
    /// The copy at the selected point while a drag passes it, taken up once the pointer rests.
    passing: Option<(iced::time::Instant, Copied)>,
    landing: Landing,
    /// The camera and view settings still to take over from the tab's own viewport.
    carry: bool,
    /// The side panels show, on Compact and Phone as the open drawer.
    pub panels: bool,
    scale: timeline::Scale,
}

impl std::fmt::Debug for HistoryMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HistoryMode")
            .field("selected", &self.selected)
            .field("on_screen", &self.on_screen)
            .field("points", &self.points.len())
            .finish_non_exhaustive()
    }
}

impl HistoryMode {
    const fn present(&self) -> usize {
        self.points.len() - 1
    }

    /// `Present` sits right of the newest change, a point of its own.
    fn separate_present(&self) -> bool {
        self.points
            .last()
            .is_some_and(|point| point.kind == timeline::Kind::Present)
    }

    /// What a separate `Present` holds beyond the newest mark.
    fn later_changes(&self) -> &'static str {
        if self.points[self.present()].others_changed {
            "Includes later changes of other documents"
        } else {
            "Includes later changes without a mark here"
        }
    }

    /// The number of changes, `Present` not counted where it is a point of its own.
    fn changes(&self) -> usize {
        self.points.len() - usize::from(self.separate_present())
    }

    /// Shows `copy`, taken at `point` with its view and its log's length, once its model lands.
    fn take(&mut self, point: usize, (project, view, since): Copied) {
        self.asked.push((point, Arc::clone(&view)));
        self.passing = None;
        self.project = project;
        self.view = view;
        self.since = since;
        self.selected = point;
        self.taken = point;
        self.landing = Landing::Taking;
    }

    /// Notes which point the drawn model belongs to, one of `data` in `cache`.
    fn note_drawn(&mut self, model: &Arc<BuiltModel>, cache: &ModelCache, data: DataId) {
        let drawn = self
            .asked
            .iter()
            .rposition(|(_, view)| cache.is_shown(model, view, data));
        if let Some(drawn) = drawn {
            self.on_screen = self.asked[drawn].0;
            self.asked.drain(..drawn);
        }
    }

    /// The label of `point`'s time, like "17 Dec, 10:38" or "Present".
    fn when(&self, point: usize) -> String {
        if point == self.present() {
            return "Present".into();
        }
        self.points[point]
            .time
            .map_or_else(|| "Present".into(), |time| Local::of(time).label())
    }

    /// The tag naming the point on screen, then the selected one while its model is not.
    fn tag(&self) -> String {
        let shown = format!("Read only · {}", self.when(self.on_screen));
        if self.on_screen == self.selected {
            return shown;
        }
        let selected = self.when(self.selected);
        if matches!(self.landing, Landing::Missing(_)) {
            format!("{shown} · {selected} did not build")
        } else {
            format!("{shown} · Building {selected}")
        }
    }

    /// The date and time the file name of an export carries, that of the point the exported copy
    /// was taken at, none at `Present` (open point 13).
    fn stamp(&self) -> Option<String> {
        (self.taken != self.present())
            .then(|| self.points[self.taken].time)
            .flatten()
            .map(|time| Local::of(time).stamp())
    }
}

/// The points of the timeline of `data`: its marks at which it exists, then `Present` where the
/// project's newest change has no mark. `name` names the changes of one entry to the data they change, as the
/// tip of Undo in that data's own tab does.
fn points(
    project: &Project,
    reg: &ModuleRegistry,
    data: DataId,
    name: &dyn Fn(DataId, &[Change]) -> Option<String>,
) -> Option<Vec<Point>> {
    let history = project.history(reg).ok()?;
    let view = project.create_view(reg).ok()?;
    let mut points: Vec<Point> = history
        .marks(data)
        .into_iter()
        .filter(|mark| history.holds(mark.position, data))
        .filter_map(|mark| {
            let entry = history.entry(mark.position)?;
            let kind = if mark.relation == Relation::Direct {
                timeline::Kind::Own
            } else {
                timeline::Kind::Used
            };
            Some(Point {
                key: entry.key,
                position: mark.position,
                kind,
                label: describe(&history, entry, kind, &view, &|changes| {
                    name(changed_data(changes).unwrap_or(data), changes)
                }),
                time: Some(entry.time),
                others_changed: false,
            })
        })
        .collect();
    let entries = history.entries();
    let newest = entries.iter().rposition(changes_project);
    let last = points.last()?.clone();
    if let Some(newest) = newest.filter(|newest| *newest != last.position) {
        let own = view.owner_of(data);
        let others_changed = entries[last.position + 1..]
            .iter()
            .filter(|entry| changes_project(entry))
            .flat_map(|entry| &entry.documents)
            .any(|document| Some(*document) != own);
        points.push(Point {
            key: entries[newest].key,
            position: newest,
            kind: timeline::Kind::Present,
            label: last.label,
            time: None,
            others_changed,
        });
    }
    Some(points)
}

/// Whether `entry` changes what every user sees of the project. An Undo or a Redo that had nothing
/// left to reach, which earlier versions wrote, does not.
const fn changes_project(entry: &EntryDescription) -> bool {
    matches!(
        entry.kind,
        EntryKind::Edit { .. }
            | EntryKind::Undo { target: Some(_) }
            | EntryKind::Redo { target: Some(_) }
            | EntryKind::Merge { .. }
    )
}

/// What `entry` did as the tip of Undo names it, a change of a used part led by its name.
fn describe(
    history: &History,
    entry: &EntryDescription,
    kind: timeline::Kind,
    view: &ProjectView,
    name: &dyn Fn(&[Change]) -> Option<String>,
) -> String {
    let position = history.position_of(entry.key);
    let named = |position: Option<usize>| position.and_then(|p| name(history.changes(p)));
    let what = match entry.kind {
        EntryKind::Undo { target } => named(target).map(|name| format!("Undo {name}")),
        EntryKind::Redo { target } => named(target).map(|name| format!("Redo {name}")),
        _ => named(position).map(|name| done(&name)),
    }
    .map_or_else(
        || capitalized(&done(&entry.label)),
        |name| capitalized(&name),
    );
    if kind != timeline::Kind::Used {
        return what;
    }
    let name = entry
        .documents
        .iter()
        .find_map(|document| view.open_document(*document))
        .map(|document| document.name().into_owned());
    match name {
        Some(name) => format!("{name} · {what}"),
        None => what,
    }
}

/// The data the first transaction of `changes` changes.
fn changed_data(changes: &[Change]) -> Option<DataId> {
    changes.iter().find_map(|change| match change {
        Change::Transaction { id, .. } | Change::UserTransaction { id, .. } => Some(*id),
        _ => None,
    })
}

/// What the Undo tip words `name` as the change to take back, such as "renaming to Bracket",
/// or the project's history as a command, such as "Create Bracket", as a change done.
fn done(name: &str) -> String {
    const VERBS: [(&str, &str); 16] = [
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
    ];
    VERBS
        .iter()
        .find_map(|(doing, did)| name.strip_prefix(doing).map(|rest| format!("{did}{rest}")))
        .unwrap_or_else(|| name.to_owned())
}

/// `label` starting with a capital letter, as a line of its own.
fn capitalized(label: &str) -> String {
    let mut chars = label.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The marks of the timeline as drawn.
fn dots(points: &[Point]) -> Vec<timeline::Dot> {
    let mut before: Option<Local> = None;
    points
        .iter()
        .map(|point| {
            let local = point.time.map(Local::of);
            let new_day = local.is_some_and(|local| before.is_none_or(|b| !local.same_day(b)));
            if local.is_some() {
                before = local;
            }
            let tip = local.map_or_else(
                || format!("Present · {}", point.label),
                |local| format!("{} · {}", point.label, local.label()),
            );
            timeline::Dot {
                kind: point.kind,
                date: local.map_or_else(String::new, Local::date),
                clock: local.map_or_else(String::new, Local::clock),
                new_day,
                tip,
            }
        })
        .collect()
}

/// A copy of `project` right after `key`, taking over what `from` kept for the user past its
/// first entries, with its view and its log's length before that.
fn copy_at(
    project: &Project,
    reg: &ModuleRegistry,
    key: LogKey,
    from: Option<(&Project, usize)>,
) -> Option<Copied> {
    let mut copy = project.read_only_at(reg, Some(key), USER_STATE).ok()?;
    let since = copy.log_len();
    if let Some((from, since)) = from {
        copy.carry_view_state(from, since);
    }
    let view = Arc::new(copy.create_view(reg).ok()?);
    Some((copy, view, since))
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
            s.inbox.view_size = present.inbox.view_size;
            s.inbox.header_height = present.inbox.header_height;
            s.inbox.column_height = present.inbox.column_height;
            s.inbox.touch_density = present.inbox.touch_density;
        })
        .is_some()
}

/// Height of the whole timeline on `page`.
pub fn height(page: Page) -> f32 {
    let legend = if page.class == SizeClass::Phone {
        0.0
    } else {
        LEGEND
    };
    2.0f32.mul_add(PAD, top_row_height(page) + timeline::HEIGHT + legend)
}

/// Height of the timeline's top row on `page`.
fn top_row_height(page: Page) -> f32 {
    if page.class == SizeClass::Phone {
        TOP_ROW + PHONE_WORDS
    } else {
        TOP_ROW
    }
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

/// Width of the line inside the timeline on `page`.
fn line_width(page: Page) -> f32 {
    2.0f32.mul_add(-PAD, span(page).1).max(1.0)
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
            return Some(IN_PLACE);
        }
        let (workspace, show) = self.shown_workspace()?;
        workspace
            .history(show)
            .finish
            .is_some()
            .then_some(SKETCH_OPEN)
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
        if message_needs_history(&message) && self.tabs[index].history.is_none() {
            return;
        }
        match message {
            HistoryMessage::Open => self.open_history(index),
            HistoryMessage::Close => {
                self.close_history(index);
                self.with_workspace(WorkspaceState::enter);
                let view = self.project_view.clone();
                self.tabs[index].viewport.update(view);
            }
            HistoryMessage::Step(next) => {
                if let Some(history) = &self.tabs[index].history {
                    let point = if next {
                        (history.selected + 1).min(history.present())
                    } else {
                        history.selected.saturating_sub(1)
                    };
                    self.select_point(index, point);
                }
            }
            HistoryMessage::End(present) => {
                let point = self.tabs[index].history.as_ref().map_or(0, |history| {
                    if present {
                        history.present()
                    } else {
                        0
                    }
                });
                self.select_point(index, point);
            }
            HistoryMessage::Timeline(timeline::Event::Drag(point)) => {
                self.drag_to_point(index, point);
            }
            HistoryMessage::Timeline(timeline::Event::Rest) => self.take_passed(index),
            #[cfg(debug_driver)]
            HistoryMessage::Point(point) => self.select_point(index, point),
            HistoryMessage::Timeline(timeline::Event::Scaled(scale)) => {
                if let Some(history) = &mut self.tabs[index].history {
                    history.scale = scale;
                }
            }
            HistoryMessage::Tools => {
                self.gallery = Some(crate::layout::Gallery::Toolbar);
                self.tool_search = self.gallery_tool_search();
            }
        }
    }

    /// The points of the timeline of `data` in the tab at `index`, named by its workspace.
    fn points_of(&self, index: usize, data: DataId) -> Option<Vec<Point>> {
        let (workspace, show) = self.tab_workspace_now(index)?;
        let others = std::cell::RefCell::new(HashMap::new());
        points(&self.project, &self.reg, data, &|changed, changes| {
            if changed == data {
                return workspace.change_name(show, changes);
            }
            let mut others = others.borrow_mut();
            let other = others.entry(changed).or_insert_with(|| {
                crate::workspaces::kinds().workspace(&self.project_view, &self.model_cache, changed)
            });
            let other = other.as_ref()?;
            let shown = workspace_kit::kinds::Show {
                document: self.project_view.owner_of(changed)?,
                data: changed,
                shared: &**self.shared.get(&other.kind().module())?,
                ..show
            };
            other.change_name(shown, changes)
        })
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
        let Some(points) = self.points_of(index, data) else {
            return;
        };
        let selected = points.len() - 1;
        let Some((project, view, since)) =
            copy_at(&self.project, &self.reg, points[selected].key, None)
        else {
            return;
        };
        let Some(workspace) = crate::workspaces::kinds().workspace(&view, &self.model_cache, data)
        else {
            return;
        };
        let workspace = workspace.into_read_only();
        let viewport = workspace.viewport(&view);
        #[cfg(not(target_arch = "wasm32"))]
        viewport
            .state
            .set_spawner(workspace_kit::background::spawner());
        let scale = timeline::Scale {
            width: line_width(self.page()),
            ..timeline::Scale::default()
        }
        .reveal(selected, points.len());
        self.keep_export(index, true);
        let tab = &mut self.tabs[index];
        tab.menu = None;
        tab.workspace.side_panels_hidden();
        tab.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::release_pointer);
        let present = (
            std::mem::replace(&mut tab.workspace, workspace),
            std::mem::replace(&mut tab.viewport, viewport),
        );
        tab.history = Some(Box::new(HistoryMode {
            project,
            view,
            taken: selected,
            since,
            present: Some(present),
            log_len: self.project.log_len(),
            dots: dots(&points),
            points,
            selected,
            on_screen: selected,
            asked: Vec::new(),
            passing: None,
            landing: Landing::Landed,
            carry: true,
            panels: false,
            scale,
        }));
        if self.page().small() {
            self.panels_shown = false;
        }
        self.gallery = None;
        self.tool_search = None;
        self.with_workspace(WorkspaceState::enter);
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
        if let Some((workspace, viewport)) = history.present.take() {
            tab.workspace = workspace;
            tab.viewport = viewport;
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
            if let Some((workspace, viewport)) = history.present.as_mut() {
                std::mem::swap(&mut tab.workspace, workspace);
                std::mem::swap(&mut tab.viewport, viewport);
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

    /// Selects `point` while a drag goes on: its model shows at once when it is kept, else it
    /// builds only once the pointer rests there.
    fn drag_to_point(&mut self, index: usize, point: usize) {
        let Some((point, copy)) = self.go_to_point(index, point) else {
            return;
        };
        let data = self.tabs[index].data;
        if self.model_cache.shown_landed(&copy.1, data) {
            self.take_copy(index, point, copy);
        } else if let Some(history) = &mut self.tabs[index].history {
            history.selected = point;
            history.landing = Landing::Passing;
            history.passing = Some((iced::time::Instant::now(), copy));
        }
    }

    /// Scrolls the timeline of the tab at `index` to `point` and copies the project there, `None`
    /// when the point is selected already.
    fn go_to_point(&mut self, index: usize, point: usize) -> Option<(usize, Copied)> {
        let width = line_width(self.page());
        let history = self.tabs[index].history.as_deref_mut()?;
        let point = point.min(history.present());
        history.scale.width = width;
        history.scale = history.scale.reveal(point, history.points.len());
        if point == history.selected {
            return None;
        }
        let copy = copy_at(
            &self.project,
            &self.reg,
            history.points[point].key,
            Some((&history.project, history.since)),
        )?;
        Some((point, copy))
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
        if self.tabs[index]
            .history
            .as_ref()
            .is_some_and(|history| history.log_len != self.project.log_len())
        {
            self.add_new_points(index);
        }
        let rested = |history: &HistoryMode| {
            let passing = history.passing.as_ref();
            passing.is_some_and(|(since, _)| since.elapsed() >= self.drag_rest)
        };
        if self.tabs[index].history.as_deref().is_some_and(rested) {
            self.take_passed(index);
        }
        let building = self.model_cache.building(self.tabs[index].data);
        let tab = &mut self.tabs[index];
        let Some(history) = tab.history.as_deref_mut() else {
            return;
        };
        if history.carry {
            if let Some((_, present)) = &history.present {
                history.carry = !carry_view(present, &tab.viewport);
            }
        }
        // Opening and stepping through History never frame the view.
        let may_frame = tab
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
        let drawn = tab
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.view.model.clone());
        if let Some(drawn) = drawn
            .as_ref()
            .filter(|_| history.landing != Landing::Landed)
        {
            history.note_drawn(&drawn.0, &self.model_cache, tab.data);
        }
        match history.landing {
            Landing::Taking => {
                history.landing = Landing::Drawing(tab.viewport.project_view_version);
            }
            Landing::Drawing(version) | Landing::Missing(version) => {
                let state = &tab.viewport.state;
                history.landing =
                    if state.computed_version() < version || state.pending() || building {
                        Landing::Drawing(version)
                    } else if drawn.is_some_and(|drawn| drawn.1) {
                        history.on_screen = history.selected;
                        history.asked.clear();
                        Landing::Landed
                    } else if self.model_cache.shown_landed(&history.view, tab.data) {
                        // The next frame draws it.
                        Landing::Drawing(version)
                    } else {
                        Landing::Missing(version)
                    };
            }
            Landing::Landed | Landing::Passing => {}
        }
    }

    /// Adds the marks of changes made in other tabs, keeping the selection on its point.
    fn add_new_points(&mut self, index: usize) {
        let data = self.tabs[index].data;
        let log_len = self.project.log_len();
        let fresh = self.points_of(index, data);
        let Some(history) = self.tabs[index].history.as_deref_mut() else {
            return;
        };
        history.log_len = log_len;
        let Some(fresh) = fresh else {
            return;
        };
        let find = |key: LogKey| {
            fresh
                .iter()
                .rposition(|point| point.key <= key)
                .unwrap_or(0)
        };
        let selected = find(history.points[history.selected].key);
        let on_screen = find(history.points[history.on_screen].key);
        // The same change moves along the log when another window's earlier changes join it.
        let moved = fresh[selected].position != history.points[history.selected].position;
        for (point, _) in &mut history.asked {
            *point = find(history.points[*point].key);
        }
        history.taken = find(history.points[history.taken].key);
        history.selected = selected;
        history.on_screen = on_screen;
        history.dots = dots(&fresh);
        history.scale = history.scale.clamped(fresh.len());
        history.points = fresh;
        if moved || history.passing.is_some() {
            let Some(copy) = copy_at(
                &self.project,
                &self.reg,
                history.points[selected].key,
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
        let line = timeline::Line {
            dots: &history.dots,
            selected: history.selected,
            scale: history.scale,
        }
        .view(|event| Message::History(HistoryMessage::Timeline(event)));
        let legend = (page.class != SizeClass::Phone).then(|| self.legend(history));
        let body = column![Self::top_row(page, history), line]
            .push(legend)
            .spacing(0);
        let (left, width) = span(page);
        if page.small() {
            let sheet = icara::shield(
                container(body)
                    .padding(PAD)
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
                .padding(PAD)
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

    /// The timeline's top row alone, above a bottom sheet.
    pub(crate) fn collapsed_timeline(&self, page: Page) -> Option<iced::Element<'_, Message>> {
        let history = self.shown_history()?;
        Some(icara::shield(
            container(Self::top_row(page, history))
                .padding(PAD)
                .width(Fill)
                .style(icara::theme::panel_style),
        ))
    }

    /// What the selected change did, "Read only" with its time and number, and the buttons.
    fn top_row(page: Page, history: &HistoryMode) -> iced::Element<'_, Message> {
        let point = &history.points[history.selected];
        let phone = page.class == SizeClass::Phone;
        let at_present = history.selected == history.present();
        let mut place = vec!["Read only".to_owned()];
        if at_present {
            place.push("Present".into());
            if history.separate_present() {
                place.push(history.later_changes().into());
            }
        } else {
            place.push(history.when(history.selected));
            place.push(format!(
                "Change {} of {}",
                history.selected + 1,
                history.changes()
            ));
        }
        // On Phone the description takes the width under the buttons.
        let room = 2.0f32.mul_add(-PAD, span(page).1) - if phone { 0.0 } else { BUTTONS };
        let words = column![
            icara::ellipsized(point.label.clone(), TEXT_BODY, room.max(40.0)),
            icara::ellipsized(place.join(" · "), TEXT_SMALL, room.max(40.0)),
        ]
        .spacing(2)
        .width(Fill);
        let step = |glyph, tip: &'static str, enabled: bool, next: bool| {
            icara::tooltip(
                icara::icon_pill_button(
                    glyph,
                    enabled.then_some(Message::History(HistoryMessage::Step(next))),
                )
                .name(tip),
                tip,
            )
        };
        let tools = phone
            .then(|| icara::pill_button("Tools", Some(Message::History(HistoryMessage::Tools))));
        let buttons = row![]
            .push(tools)
            .push(step(
                icara::Icon::Back,
                "Previous change",
                history.selected > 0,
                false,
            ))
            .push(step(icara::Icon::Forward, "Next change", !at_present, true))
            .push(icara::pill_button(
                "Back to present",
                Some(Message::History(HistoryMessage::Close)),
            ))
            .spacing(6)
            .align_y(iced::Alignment::Center);
        if phone {
            return column![container(buttons).align_right(Fill), words]
                .spacing(6)
                .height(top_row_height(page))
                .into();
        }
        row![words, buttons]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .height(top_row_height(page))
            .into()
    }

    /// The marks named: a black dot with the document's name, a grey one "Used parts".
    fn legend<'a>(&'a self, history: &'a HistoryMode) -> iced::Element<'a, Message> {
        let used = history
            .points
            .iter()
            .any(|point| point.kind == timeline::Kind::Used);
        let entry = |glyph: &'static str, label: String, color| {
            row![
                text(glyph).size(TEXT_SMALL).color(color),
                text(label).size(TEXT_SMALL).color(DIMMED_INK),
            ]
            .spacing(4)
        };
        row![entry("●", self.document_name(), INK)]
            .push(used.then(|| entry("○", "Used parts".into(), DIMMED_INK)))
            .spacing(16)
            .height(LEGEND)
            .align_y(iced::Alignment::End)
            .into()
    }

    /// The tag naming the point on screen at the top left of the view.
    pub(crate) fn history_tag(
        &self,
        page: Page,
        dialog: Option<workspace::DialogPlace>,
    ) -> Option<iced::Element<'_, Message>> {
        let history = self.shown_history()?;
        let tag = icara::shield(
            container(text(history.tag()).size(TEXT_SMALL))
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
        self.shown_history()?;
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

/// Whether `message` only means something while the tab is in History.
const fn message_needs_history(message: &HistoryMessage) -> bool {
    !matches!(message, HistoryMessage::Open)
}

#[cfg(debug_driver)]
impl App {
    /// The History message of the debug driver's `msg NAME`.
    pub(crate) fn debug_history_message(&self, head: &str, arg: &str) -> Option<Message> {
        let message = match head {
            "history" => HistoryMessage::Open,
            "present" => HistoryMessage::Close,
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
            "historyrest" => HistoryMessage::Timeline(timeline::Event::Rest),
            "historyzoom" => {
                let history = self.shown_history()?;
                let factor = arg.parse::<f32>().ok()?;
                let count = history.points.len();
                let scale = history.scale;
                let at = scale.x(history.selected, count);
                HistoryMessage::Timeline(timeline::Event::Scaled(scale.zoom_at(factor, at, count)))
            }
            _ => return None,
        };
        Some(Message::History(message))
    }

    /// The tip of each mark of the timeline on screen.
    pub(crate) fn debug_history_tips(&self) -> Vec<String> {
        self.shown_history().map_or_else(Vec::new, |history| {
            history.dots.iter().map(|dot| dot.tip.clone()).collect()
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
                format!("change {} of {}", point + 1, history.changes())
            }
        };
        let selected = &history.points[history.selected];
        let mut lines = vec![format!(
            "debug dump history: selected {} \"{}\" {} position {} tag \"{}\"",
            name(history.selected),
            selected.label,
            history.when(history.selected),
            selected.position,
            history.tag(),
        )];
        if history.on_screen != history.selected {
            let shown = &history.points[history.on_screen];
            lines.push(format!(
                "debug dump history: on screen {} \"{}\" {} position {}",
                name(history.on_screen),
                shown.label,
                history.when(history.on_screen),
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
                point.label,
            )
        }));
        let kept = self.model_cache.copies().held();
        lines.push(format!(
            "debug dump history: keeps {} models of points visited, about {} kB",
            kept.count,
            kept.bytes / 1024,
        ));
        lines
    }
}
