//! The sheet on screen: paper with the views on it, seen from straight above and moved, zoomed
//! and picked with the gestures of the other views.

mod paint;

use crate::lines::Picture;
use crate::place::Misfit;
use computegraph::{node, ComputeGraph};
use drawing_module::{Area, Rail};
use iced::{mouse, Point, Rectangle, Size, Vector};
use model_io::balloons::Balloon;
use model_io::dimension::{nearest, Mark, Measured, Trust};
use model_io::page::{Pen, Text};
use model_io::parts_table::Table;
use model_io::sheet::CutMark;
use paint::SheetPrimitive;
use std::sync::Arc;
use uuid::Uuid;
use view_lines::Source;
use viewport::gesture::{Gesture, GestureKind, Pointer, PointerKind, Recognizer};
use viewport::{
    ErasedPrimitive, ProjectState, RenderNodePorts, SceneGraphBuilder, UpdateNodePorts,
    ViewportEvent,
};

/// The WGSL modules the sheet hands to wgpu, by label.
#[doc(hidden)]
#[must_use]
pub fn shaders() -> Vec<(&'static str, &'static str)> {
    vec![("sheet", paint::SHADER)]
}

#[doc(hidden)]
pub use paint::{pieces, LAYER_SIZE};

pub use drawing_module::tool::place::Place;

/// Pixels between a sheet framed whole and the edge of the free part of the view.
const FRAME_GAP: f32 = 16.0;
/// Pixels past a view, a dimension or a note that still hit it.
const REACH: f64 = 6.0;
/// The same for a finger on a dimension or a note.
const TOUCH_REACH: f64 = 14.0;
/// Pixels past a line that still pick it, for the mouse and for a finger.
const LINE_REACH: [f64; 2] = [8.0, 20.0];
/// Pixels of a millimeter of paper at the largest zoom.
const LARGEST: f64 = 400.0;
/// Millimeters of paper a drag has to move a view, half of what places are rounded to.
const MOVED: f64 = 0.005;
/// The smallest zoom, as a share of the one showing the whole sheet.
const SMALLEST: f64 = 0.25;
/// Size on paper of the frame of a view whose lines never landed.
pub const UNKNOWN: [f64; 2] = [40.0, 30.0];

/// A sheet with what its views show.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    pub id: Option<Uuid>,
    /// Width and height, zero while there is no sheet.
    pub size: [f64; 2],
    pub title: Option<Area>,
    /// The border and the title block.
    pub frame: Shown,
    /// What is written into it.
    pub texts: Vec<Text>,
    /// Bottom to top.
    pub views: Vec<PlacedView>,
    pub notes: Vec<PlacedNote>,
    pub lists: Vec<PlacedList>,
}

impl Sheet {
    /// The view the parts list `list` covers a part of.
    #[must_use]
    pub fn covered(&self, list: Uuid) -> Option<Uuid> {
        let list = self.lists.iter().find(|placed| placed.id == list)?;
        let covers = |area: &Area| list.table.areas.iter().any(|own| own.overlaps(area));
        let mut views = self.views.iter();
        views.find(|view| covers(&view.area())).map(|view| view.id)
    }
}

/// A dimension with what it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedDimension {
    pub id: Uuid,
    pub measured: Arc<Measured>,
    /// Where its number lies, from the middle of what it measures.
    pub at: Place,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlacedNote {
    pub id: Uuid,
    /// Where its first line starts.
    pub at: Place,
    /// Its lines, placed from there.
    pub lines: Vec<Text>,
}

/// A parts list as it lies on the sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedList {
    pub id: Uuid,
    /// The view it is of.
    pub view: Uuid,
    pub table: Table,
    /// Its lines.
    pub picture: Shown,
    /// How far a drag moved it that the drawing does not have yet.
    pub by: Place,
    /// Why it has no rows.
    pub why: Option<String>,
}

impl PlacedList {
    /// Its lower right corner.
    fn corner(&self) -> Place {
        let corner = self.table.corner().unwrap_or_default();
        [0, 1].map(|axis| corner[axis] + self.by[axis])
    }
}

/// A number of a parts list in its circle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedBalloon {
    /// One of its own to hover and drag it by, which no file keeps.
    pub id: Uuid,
    pub list: Uuid,
    /// Placed from the middle of its view.
    pub balloon: Balloon,
}

impl PlacedBalloon {
    pub(crate) fn new(list: Uuid, balloon: Balloon) -> Self {
        // Numbers count from 1, so none has the id of the list.
        let id = Uuid::from_u128(list.as_u128() ^ u128::from(balloon.number));
        Self { id, list, balloon }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlacedView {
    pub id: Uuid,
    /// Where its middle lies.
    pub at: Place,
    /// Width and height of what it shows.
    pub size: [f64; 2],
    /// What holds a side view in line with the view it belongs to.
    pub rail: Option<Rail>,
    pub picture: Shown,
    /// The letter of a section and its scale when the title block names another, placed from its
    /// middle.
    pub label: Option<Text>,
    /// Where its sections cut it, each with the id of the section and placed from its middle.
    pub cuts: Vec<(Uuid, CutMark)>,
    pub dimensions: Vec<PlacedDimension>,
    /// The numbers of its parts list around it.
    pub balloons: Vec<PlacedBalloon>,
    /// Something in what it shows failed, or keeps it from showing its lines.
    pub failed: bool,
    /// Why the sheet does not show all of it, or shows it over the view it belongs to.
    pub misfit: Option<Misfit>,
    /// The exploded view it is to show is gone, so it shows the parts together.
    pub gone: bool,
}

impl PlacedView {
    /// Whether the sheet warns about it.
    #[must_use]
    pub const fn warns(&self) -> bool {
        self.misfit.is_some() || self.gone
    }

    /// What it takes of the sheet, its label too.
    #[must_use]
    pub fn area(&self) -> Area {
        let mut area = Area::around(self.at, self.size);
        if let Some(label) = &self.label {
            area.low[1] = self.at[1] + label.at[1];
        }
        area
    }
}

/// The picture of a view, equal only to itself.
#[derive(Debug, Clone, Default)]
pub struct Shown(pub Option<Arc<Picture>>);

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

/// Which part of the sheet shows, and how large.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    /// The place on the sheet in the middle of the view.
    pub middle: Place,
    /// Pixels of one millimeter of paper.
    pub zoom: f64,
}

/// What a gesture on the sheet asks of the workspace.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SheetRequest {
    /// The view, dimension or note was dropped with its place there.
    Moved(Uuid, Place),
    /// A double click on the view, dimension or note.
    Open(Uuid),
    /// A click for the open dialog, on that line of that view or on none.
    Clicked {
        line: Option<(Uuid, Source)>,
        at: Place,
    },
    /// A double click on the title block.
    OpenTitle,
    /// A tap with two fingers.
    Undo,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drag {
    /// The view, dimension or note.
    pub item: Uuid,
    /// Where the pointer took hold of it.
    from: Place,
    /// Its place then.
    start: Place,
    pub at: Place,
}

/// What a click gives the open dialog in place of selecting something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// A line of a view, or a place beside them.
    Pick,
    /// A part by one of its lines, which light up together as [`SheetState::marked`].
    Part,
    /// A place a section starts or ends its cut at.
    Cut,
    Place,
}

impl Tool {
    /// Whether a click takes the line under it.
    #[must_use]
    pub const fn takes_line(self) -> bool {
        matches!(self, Self::Pick | Self::Part)
    }
}

/// The state of the sheet on screen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SheetState {
    pub sheet: Sheet,
    pub selected: Option<Uuid>,
    pub hovered: Option<Uuid>,
    pub drag: Option<Drag>,
    pub tool: Option<Tool>,
    /// The line a click of [`Tool::Pick`] or [`Tool::Part`] would take, with its view.
    pub hovered_line: Option<(Uuid, Source)>,
    /// Lines to point out, from the middle of that view.
    pub marked: Option<(Uuid, Vec<Vec<Place>>)>,
    /// Where the mouse rests on the sheet.
    pub cursor: Option<Place>,
    /// Nothing on the sheet moves, only the eye.
    pub fixed: bool,
    /// The only view, dimension or note that moves, while its dialog is open.
    pub only: Option<Uuid>,
    /// `None` shows the whole sheet in [`Self::free`].
    pub eye: Option<Eye>,
    /// The user moved or zoomed the sheet since the open dialog showed.
    pub by_hand: bool,
    /// The eye before [`Self::uncover`] moved the sheet for the open dialog, and the one it left.
    uncovered: Option<(Option<Eye>, Eye)>,
    /// What the panels leave free of the view, from its top left corner.
    pub free: Rectangle,
    pub requests: Vec<SheetRequest>,
    size: Size,
    pointer: Recognizer,
    /// Where the mouse rests on the view, `None` while something covers it there.
    free_at: Option<Point>,
    /// Where a drag that took no view got to, which moves the sheet.
    panned: Option<Point>,
}

impl SheetState {
    /// The eye as it looks now.
    #[must_use]
    pub fn looking(&self) -> Eye {
        self.eye.unwrap_or_else(|| self.whole())
    }

    /// The eye that shows the whole sheet in the free part of the view.
    fn whole(&self) -> Eye {
        let free = self.free.shrink(FRAME_GAP);
        let [width, height] = self.sheet.size;
        if width <= 0.0 || free.width <= 1.0 || free.height <= 1.0 {
            return Eye {
                middle: [0.0; 2],
                zoom: 1.0,
            };
        }
        let zoom = (f64::from(free.width) / width).min(f64::from(free.height) / height);
        let off = free.center() - Rectangle::with_size(self.size).center();
        Eye {
            middle: [
                width / 2.0 - f64::from(off.x) / zoom,
                height / 2.0 + f64::from(off.y) / zoom,
            ],
            zoom,
        }
    }

    /// Shows the whole sheet, as the user asked.
    pub const fn fit(&mut self) {
        self.eye = None;
        self.by_hand = true;
    }

    /// The place on the sheet under `at` of the view.
    fn under(&self, at: Point) -> Place {
        let eye = self.looking();
        let off = at - Rectangle::with_size(self.size).center();
        [
            eye.middle[0] + f64::from(off.x) / eye.zoom,
            eye.middle[1] - f64::from(off.y) / eye.zoom,
        ]
    }

    /// Width and height of the view in pixels.
    #[must_use]
    pub const fn view_size(&self) -> Size {
        self.size
    }

    /// Where `place` shows, from the top left corner of the view.
    #[must_use]
    pub fn on_screen(&self, place: Place) -> Point {
        let eye = self.looking();
        #[expect(clippy::cast_possible_truncation, reason = "pixels")]
        let off = Vector::new(
            ((place[0] - eye.middle[0]) * eye.zoom) as f32,
            ((eye.middle[1] - place[1]) * eye.zoom) as f32,
        );
        Rectangle::with_size(self.size).center() + off
    }

    /// Width and height on screen of the frame around `view`.
    #[must_use]
    pub fn frame_of(&self, view: &PlacedView) -> Size {
        #[expect(clippy::cast_possible_truncation, reason = "pixels")]
        let sides = view.size.map(|side| (side * self.looking().zoom) as f32);
        let [width, height] = sides.map(|side| 2.0f32.mul_add(paint::FRAME_GAP, side));
        Size::new(width, height)
    }

    /// Where the middle of `view` lies now, its sides moving along with a dragged view.
    #[must_use]
    pub fn place_of(&self, view: &PlacedView) -> Place {
        let Some(drag) = self.drag else {
            return view.at;
        };
        if drag.item == view.id {
            return drag.at;
        }
        let parent = view.rail.and_then(|rail| self.placed(rail.of));
        match view.rail.zip(parent) {
            Some((rail, parent)) => rail.place(self.place_of(parent), self.sheet.size),
            None => view.at,
        }
    }

    fn placed(&self, id: Uuid) -> Option<&PlacedView> {
        self.sheet.views.iter().find(|view| view.id == id)
    }

    /// `at`, or where a drag of `id` got to.
    fn dragged(&self, id: Uuid, at: Place) -> Place {
        self.drag
            .filter(|drag| drag.item == id)
            .map_or(at, |d| d.at)
    }

    /// The dimensions of the sheet as they stand on it now.
    pub fn marks(&self) -> impl Iterator<Item = (&PlacedDimension, Mark)> {
        self.sheet.views.iter().flat_map(move |view| {
            let middle = self.place_of(view);
            view.dimensions.iter().map(move |dimension| {
                let at = self.dragged(dimension.id, dimension.at);
                (dimension, dimension.measured.mark(at).moved(middle))
            })
        })
    }

    /// Where the sections of the sheet cut its views, each with the id of the section, as they
    /// stand on it now.
    pub fn cuts(&self) -> impl Iterator<Item = (Uuid, CutMark)> + '_ {
        self.sheet.views.iter().flat_map(move |view| {
            let middle = self.place_of(view);
            (view.cuts.iter()).map(move |(section, mark)| (*section, mark.clone().moved(middle)))
        })
    }

    /// The notes of the sheet with their lines as they stand on it now.
    pub fn notes(&self) -> impl Iterator<Item = (&PlacedNote, Vec<Text>)> {
        self.sheet.notes.iter().map(|note| {
            let from = self.dragged(note.id, note.at);
            let lines = note.lines.iter().cloned();
            (note, lines.map(|line| line.moved(from)).collect())
        })
    }

    /// The numbers around the views, each with where the middle of its view lies now.
    pub fn balloons(&self) -> impl Iterator<Item = (PlacedBalloon, Place)> + '_ {
        self.sheet.views.iter().flat_map(move |view| {
            let middle = self.place_of(view);
            view.balloons.iter().map(move |placed| {
                let mut placed = *placed;
                placed.balloon.at = self.dragged(placed.id, placed.balloon.at);
                (placed, middle)
            })
        })
    }

    /// The parts lists of the sheet, each with how far a drag moved it.
    pub fn lists(&self) -> impl Iterator<Item = (&PlacedList, Place)> {
        self.sheet.lists.iter().map(|list| {
            let corner = list.corner();
            let at = self.dragged(list.id, corner);
            (
                list,
                [0, 1].map(|axis| at[axis] - corner[axis] + list.by[axis]),
            )
        })
    }

    /// The parts list `id`, or the one whose number that is.
    #[must_use]
    pub fn list_of(&self, id: Uuid) -> Option<Uuid> {
        let mut balloons = self.sheet.views.iter().flat_map(|view| &view.balloons);
        let of = balloons.find(|placed| placed.id == id);
        let of = of.map_or(id, |placed| placed.list);
        let mut lists = self.sheet.lists.iter();
        lists.find(|list| list.id == of).map(|list| list.id)
    }

    /// The color of the dimension, note, number or line of a section `id`, whose number can be trusted that
    /// far.
    #[must_use]
    pub fn ink(&self, id: Uuid, trust: Trust) -> iced::Color {
        match trust {
            Trust::Lost(_) => icara::theme::DANGER,
            Trust::Repaired | Trust::PartTurned => icara::theme::WARNING_INK,
            Trust::Sure if [self.selected, self.hovered].contains(&Some(id)) => {
                icara::theme::ACCENT_INK
            }
            Trust::Sure => iced::Color::BLACK,
        }
    }

    /// The place of the view, dimension or note `id` and where on the sheet that counts from,
    /// `None` when it is not on the sheet.
    fn anchored(&self, id: Uuid) -> Option<[Place; 2]> {
        if let Some(view) = self.placed(id) {
            return Some([view.at, [0.0; 2]]);
        }
        if let Some(note) = self.sheet.notes.iter().find(|note| note.id == id) {
            return Some([note.at, [0.0; 2]]);
        }
        if let Some(list) = self.sheet.lists.iter().find(|list| list.id == id) {
            return Some([list.corner(), [0.0; 2]]);
        }
        self.sheet.views.iter().find_map(|view| {
            if let Some(placed) = view.balloons.iter().find(|placed| placed.id == id) {
                return Some([placed.balloon.at, view.at]);
            }
            let dimension = view.dimensions.iter().find(|d| d.id == id)?;
            let anchor = dimension.measured.anchor;
            Some([
                dimension.at,
                [0, 1].map(|axis| view.at[axis] + anchor[axis]),
            ])
        })
    }

    /// Whether `id` is a view, a dimension, a note, a parts list or one of its numbers on the sheet.
    #[must_use]
    pub fn holds(&self, id: Uuid) -> bool {
        self.anchored(id).is_some()
    }

    /// The nearest dimension, note, number or parts list at `at` of the view, else the topmost view.
    fn hit(&self, at: Point, pointer: PointerKind) -> Option<Uuid> {
        let place = self.under(at);
        let reach = match pointer {
            PointerKind::Touch => TOUCH_REACH,
            PointerKind::Mouse => REACH,
        };
        let marks = (self.marks()).map(|(dimension, mark)| (dimension.id, mark.distance(place)));
        let notes = self.notes().flat_map(|(note, lines)| {
            let far = move |line: Text| (note.id, line.distance(place));
            lines.into_iter().map(far)
        });
        let balloons = self.balloons().map(|(placed, middle)| {
            let from = [0, 1].map(|axis| place[axis] - middle[axis]);
            (placed.id, placed.balloon.distance(from))
        });
        let under = Area::around(place, [0.0; 2]);
        let on = move |area: &Area, by: Place| {
            let moved = |at: Place| [0, 1].map(|axis| at[axis] + by[axis]);
            let area = Area {
                low: moved(area.low),
                high: moved(area.high),
            };
            area.holds(&under)
        };
        let lists = self.lists().filter_map(|(list, by)| {
            let mut areas = list.table.areas.iter();
            areas.any(|area| on(area, by)).then_some((list.id, 0.0))
        });
        marks
            .chain(notes)
            .chain(balloons)
            .chain(lists)
            .filter(|(_, far)| *far <= reach / self.looking().zoom)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
            .or_else(|| self.hit_view(at))
    }

    /// The nearest line at `at` of the view with its view, a visible one before a hidden one.
    fn line_at(&self, at: Point, pointer: PointerKind) -> Option<(Uuid, Source)> {
        let place = self.under(at);
        let [mouse, finger] = LINE_REACH;
        let reach = match pointer {
            PointerKind::Touch => finger,
            PointerKind::Mouse => mouse,
        } / self.looking().zoom;
        let near = |view: &PlacedView| {
            let middle = self.place_of(view);
            let from = [0, 1].map(|axis| place[axis] - middle[axis]);
            let strokes = view.picture.0.iter().flat_map(|picture| &picture.strokes);
            let lines = strokes.filter_map(move |stroke| {
                let line = stroke.from?;
                let on = nearest(&stroke.ends.map(|end| end.map(f64::from)), from);
                let far = (on[0] - from[0]).hypot(on[1] - from[1]);
                (far <= reach).then_some(((stroke.pen == Pen::Hidden, far), line))
            });
            lines
                .min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
                .map(|(rank, line)| (rank, (view.id, line)))
        };
        (self.sheet.views.iter().filter_map(near))
            .min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, line)| line)
    }

    /// The topmost view at `at` of the view.
    fn hit_view(&self, at: Point) -> Option<Uuid> {
        let under = Area::around(self.under(at), [0.0; 2]);
        let reach = REACH / self.looking().zoom;
        let covers = |view: &&PlacedView| view.area().grown(reach).holds(&under);
        self.sheet.views.iter().rev().find(covers).map(|v| v.id)
    }

    fn on_title(&self, at: Point) -> bool {
        let under = Area::around(self.under(at), [0.0; 2]);
        self.sheet.title.is_some_and(|title| title.holds(&under))
    }

    /// Moves the sheet by as little as brings `area` of it into `free` when `cover` lies over it.
    /// Along an axis where it is larger than `free` it covers `free` instead.
    pub fn uncover(&mut self, area: &Area, cover: Rectangle, free: Rectangle) {
        let (low, high) = (self.on_screen(area.low), self.on_screen(area.high));
        let shown = Rectangle::new(
            Point::new(low.x, high.y),
            Size::new(high.x - low.x, low.y - high.y),
        );
        if !shown.intersects(&cover) {
            return;
        }
        let shown = shown.expand(FRAME_GAP);
        let shift = |low: f32, size: f32, free_low: f32, free_size: f32| {
            let before = free_low - low;
            let after = before + free_size - size;
            0.0_f32.clamp(before.min(after), before.max(after))
        };
        let mut eye = self.looking();
        let x = shift(shown.x, shown.width, free.x, free.width);
        let y = shift(shown.y, shown.height, free.y, free.height);
        eye.middle[0] -= f64::from(x) / eye.zoom;
        eye.middle[1] += f64::from(y) / eye.zoom;
        let before = self.uncovered.filter(|(_, left)| self.eye == Some(*left));
        self.uncovered = Some((before.map_or(self.eye, |(found, _)| found), eye));
        self.eye = Some(eye);
    }

    /// Moves the sheet back to where it lay before [`Self::uncover`], unless it was moved since.
    pub fn cover_again(&mut self) {
        if let Some((found, left)) = self.uncovered.take() {
            if self.eye == Some(left) {
                self.eye = found;
            }
        }
    }

    fn pan(&mut self, by: Vector) {
        self.by_hand = true;
        let mut eye = self.looking();
        let by = [-by.x, by.y].map(|by| f64::from(by) / eye.zoom);
        for ((middle, size), by) in eye.middle.iter_mut().zip(self.sheet.size).zip(by) {
            // The middle leaves the paper no further than it was, so the sheet can't get lost.
            *middle = (*middle + by).clamp(middle.min(0.0), middle.max(size));
        }
        self.eye = Some(eye);
    }

    fn zoom(&mut self, at: Point, factor: f64) {
        self.by_hand = true;
        let place = self.under(at);
        let smallest = self.whole().zoom * SMALLEST;
        let mut eye = self.looking();
        let zoom = (eye.zoom / factor).clamp(smallest, LARGEST.max(smallest));
        for (middle, place) in eye.middle.iter_mut().zip(place) {
            *middle = place + (*middle - place) * eye.zoom / zoom;
        }
        eye.zoom = zoom;
        self.eye = Some(eye);
    }

    /// The view, dimension or note a drag from `from` moves: any one for the mouse, only the
    /// selected one for a finger, since views cover most of a sheet on a phone.
    fn grabbed(&self, from: Point, pointer: PointerKind) -> Option<Drag> {
        if self.fixed {
            return None;
        }
        let item = self.hit(from, pointer)?;
        let refused = pointer == PointerKind::Touch && self.selected != Some(item);
        // The numbers of a list move with its dialog open.
        let own = |only: Uuid| only == item || self.list_of(item) == Some(only);
        if refused || self.only.is_some_and(|only| !own(only)) {
            return None;
        }
        let [start, _] = self.anchored(item)?;
        Some(Drag {
            item,
            from: self.under(from),
            start,
            at: start,
        })
    }

    fn drag_to(&mut self, at: Point) {
        let place = self.under(at);
        let size = self.sheet.size;
        let Some(mut drag) = self.drag else {
            return;
        };
        let base = self.anchored(drag.item).map_or([0.0; 2], |[_, base]| base);
        drag.at = [0, 1].map(|axis| {
            let at = drag.start[axis] + place[axis] - drag.from[axis];
            (at + base[axis]).clamp(0.0, size[axis]) - base[axis]
        });
        let rail = self.placed(drag.item).and_then(|view| view.rail);
        if let Some((rail, parent)) = rail.and_then(|rail| Some((rail, self.placed(rail.of)?))) {
            let gap = rail.gap_at(parent.at, drag.at);
            drag.at = Rail { gap, ..rail }.place(parent.at, size);
        }
        self.drag = Some(drag);
    }

    fn gesture(&mut self, gesture: Gesture, corner: Vector) {
        let at = gesture.position - corner;
        let pointer = gesture.pointer;
        match (gesture.kind, self.tool) {
            (GestureKind::Hover, tool) if pointer == PointerKind::Mouse => {
                self.cursor = Some(self.under(at));
                self.hovered = tool.is_none().then(|| self.hit(at, pointer)).flatten();
                self.hovered_line = tool
                    .is_some_and(Tool::takes_line)
                    .then(|| self.line_at(at, pointer))
                    .flatten();
                return;
            }
            (
                GestureKind::Tap | GestureKind::LongPress | GestureKind::DoubleTap { .. },
                Some(tool),
            ) => {
                let line = tool.takes_line().then(|| self.line_at(at, pointer));
                self.requests.push(SheetRequest::Clicked {
                    line: line.flatten(),
                    at: self.under(at),
                });
                if pointer == PointerKind::Touch {
                    self.cursor = None;
                    self.hovered_line = None;
                }
                return;
            }
            _ => {}
        }
        match gesture.kind {
            GestureKind::Tap | GestureKind::LongPress => self.selected = self.hit(at, pointer),
            GestureKind::DoubleTap { .. } => match self.hit(at, pointer) {
                Some(item) => {
                    self.selected = Some(item);
                    self.requests.push(SheetRequest::Open(item));
                }
                None if self.on_title(at) => self.requests.push(SheetRequest::OpenTitle),
                None => self.fit(),
            },
            GestureKind::DragStart { from } => {
                self.drag = self.grabbed(from - corner, pointer);
                if let Some(drag) = self.drag {
                    self.selected = Some(drag.item);
                    self.drag_to(at);
                } else {
                    self.pan(gesture.position - from);
                    self.panned = Some(gesture.position);
                }
            }
            GestureKind::Drag => {
                if self.drag.is_some() {
                    self.drag_to(at);
                } else if let Some(last) = self.panned.replace(gesture.position) {
                    self.pan(gesture.position - last);
                } else {
                    // Esc put the view back, and the rest of its drag moves nothing.
                    self.panned = None;
                }
            }
            GestureKind::DragEnd => {
                self.panned = None;
                self.drop_dragged();
            }
            GestureKind::Orbit { delta, .. } | GestureKind::Pan { delta } => self.pan(delta),
            GestureKind::Zoom { factor } => self.zoom(at, f64::from(factor)),
            GestureKind::Cancel | GestureKind::DragCancel => {
                self.drag = None;
                self.panned = None;
            }
            GestureKind::TwoFingerTap => self.requests.push(SheetRequest::Undo),
            GestureKind::Hover | GestureKind::Roll { .. } => {}
        }
    }

    /// Leaves what was dragged where it is.
    fn drop_dragged(&mut self) {
        let views = self.sheet.views.iter();
        let places: Vec<_> = views.map(|view| self.place_of(view)).collect();
        let Some(drag) = self.drag.take().filter(|drag| self.holds(drag.item)) else {
            return;
        };
        // A side view held at the edge of the paper keeps the gap it is to have.
        if (0..2).all(|i| (drag.at[i] - drag.start[i]).abs() <= MOVED) {
            return;
        }
        for (view, at) in self.sheet.views.iter_mut().zip(places) {
            view.at = at;
            let dimension = view.dimensions.iter_mut().find(|d| d.id == drag.item);
            if let Some(dimension) = dimension {
                dimension.at = drag.at;
            }
            let balloon = view.balloons.iter_mut().find(|b| b.id == drag.item);
            if let Some(placed) = balloon {
                placed.balloon.at = drag.at;
            }
        }
        let lists = &mut self.sheet.lists;
        if let Some(list) = lists.iter_mut().find(|list| list.id == drag.item) {
            list.by = [0, 1].map(|axis| list.by[axis] + drag.at[axis] - drag.start[axis]);
        }
        let notes = &mut self.sheet.notes;
        if let Some(note) = notes.iter_mut().find(|note| note.id == drag.item) {
            note.at = drag.at;
        }
        self.requests.push(SheetRequest::Moved(drag.item, drag.at));
    }

    /// How the sheet reads the pointer.
    pub const fn pointer(&mut self) -> Pointer<'_> {
        Pointer {
            recognizer: &mut self.pointer,
            free_at: self.free_at,
        }
    }

    /// Whether a press waits for its long press, which needs frames to time it.
    #[must_use]
    pub fn waiting(&self) -> bool {
        self.pointer.waiting()
    }

    /// Drops the presses of a tab that leaves the screen.
    pub fn release_pointer(&mut self) {
        self.pointer.reset();
        self.panned = None;
        self.drag = None;
        self.hovered = None;
        self.hovered_line = None;
        self.cursor = None;
    }
}

/// The RGBA pixels of all of `sheet` in a picture of `width` times `height`, drawn as on screen
/// and clear around the paper.
#[must_use]
pub fn whole_sheet(sheet: Sheet, width: u32, height: u32) -> Vec<u8> {
    fitted(sheet, width, height).pixels(width, height)
}

/// What [`whole_sheet`] draws, for a graphics card.
#[must_use]
pub fn whole_sheet_primitive(sheet: Sheet, width: u32, height: u32) -> Box<dyn ErasedPrimitive> {
    Box::new(fitted(sheet, width, height))
}

fn fitted(sheet: Sheet, width: u32, height: u32) -> SheetPrimitive {
    #[expect(clippy::cast_precision_loss, reason = "a small picture")]
    let size = Size::new(width as f32, height as f32);
    let state = SheetState {
        sheet,
        // A pixel stays clear for the edge of the paper.
        free: Rectangle::with_size(size).expand(FRAME_GAP - 1.0),
        size,
        ..SheetState::default()
    };
    SheetPrimitive::of(&state)
}

/// Draws the sheet the workspace puts into its [`SheetState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetPlugin;

#[derive(Clone, Debug)]
pub struct SheetPluginOutput;

#[node(SheetPlugin -> (!scene, !output))]
fn run(&self, _project: &ProjectState) -> (viewport::SceneGraph, SheetPluginOutput) {
    let mut graph = ComputeGraph::new();
    let init = graph
        .add_node(InitNode, "init".to_string())
        .expect("the graph is empty");
    let update = graph
        .add_node(UpdateNode, "update".to_string())
        .expect("no other node has the name");
    let render = graph
        .add_node(RenderNode, "render".to_string())
        .expect("no other node has the name");
    let scene = SceneGraphBuilder {
        graph,
        initial_state: init.output(),
        render_node: RenderNodePorts {
            state_in: render.input_state(),
            primitive_out: render.output(),
        },
        update_node: UpdateNodePorts {
            event_in: update.input_event(),
            state_in: update.input_state(),
            state_out: update.output(),
        },
    }
    .into();
    (scene, SheetPluginOutput)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct InitNode;

#[node(InitNode)]
fn run(&self) -> SheetState {
    SheetState::default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct UpdateNode;

#[node(UpdateNode)]
fn run(&self, event: &ViewportEvent, state: &SheetState) -> SheetState {
    let mut state = state.clone();
    state.size = event.bounds.size();
    let over = event.cursor.position_over(event.bounds);
    let moved = matches!(
        event.event,
        iced::Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
    );
    // A panel that went away under a resting mouse leaves it over the sheet.
    state.free_at = if moved { over } else { state.free_at.or(over) };
    let corner = Vector::new(event.bounds.x, event.bounds.y);
    for gesture in state.pointer.feed(&event.event, event.cursor, event.now) {
        state.gesture(gesture, corner);
    }
    state
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RenderNode;

#[node(RenderNode -> !)]
fn run(&self, state: &SheetState) -> Box<dyn ErasedPrimitive> {
    Box::new(SheetPrimitive::of(state))
}
