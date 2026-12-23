//! The sheet on screen: paper with the views on it, seen from straight above and moved, zoomed
//! and picked with the gestures of the other views.

mod paint;

use crate::lines::Picture;
use computegraph::{node, ComputeGraph};
use drawing_module::Area;
use iced::{mouse, Point, Rectangle, Size, Vector};
use model_io::page::Text;
use paint::SheetPrimitive;
use std::sync::Arc;
use uuid::Uuid;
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
pub use paint::pieces;

/// Millimeters of paper, X to the right and Y up.
pub type Place = [f64; 2];

/// Pixels between a sheet framed whole and the edge of the free part of the view.
const FRAME_GAP: f32 = 16.0;
/// Pixels past a view that still hit it.
const REACH: f64 = 6.0;
/// Pixels of a millimeter of paper at the largest zoom.
const LARGEST: f64 = 400.0;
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
    /// Its scale when the title block names another, placed from its middle.
    pub label: Option<Text>,
    /// Something in what it shows failed, or keeps it from showing its lines.
    pub failed: bool,
}

impl PlacedView {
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

/// The line a side view moves along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rail {
    /// The view it belongs to.
    pub of: Uuid,
    /// The axis of the sheet, X or Y, and the way along it, 1 or -1.
    pub axis: usize,
    pub way: f64,
    /// Where on the axis it touches the view it belongs to.
    pub least: f64,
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
    /// The view was dropped with its middle there.
    Moved(Uuid, Place),
    /// A double click on the view.
    Open(Uuid),
    /// A double click on the title block.
    OpenTitle,
    /// A tap with two fingers.
    Undo,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drag {
    pub view: Uuid,
    /// Where the pointer took hold of it.
    from: Place,
    /// Where the middle of the view was then.
    start: Place,
    pub at: Place,
}

/// The state of the sheet on screen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SheetState {
    pub sheet: Sheet,
    pub selected: Option<Uuid>,
    pub hovered: Option<Uuid>,
    pub drag: Option<Drag>,
    /// Nothing on the sheet moves, only the eye.
    pub fixed: bool,
    /// The only view that moves, while its dialog is open.
    pub only: Option<Uuid>,
    /// `None` shows the whole sheet in [`Self::free`].
    pub eye: Option<Eye>,
    /// The user moved or zoomed the sheet since the open dialog showed.
    pub by_hand: bool,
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

    /// Where the middle of `view` lies now, its sides moving along with a dragged view.
    #[must_use]
    pub fn place_of(&self, view: &PlacedView) -> Place {
        let Some(drag) = self.drag else {
            return view.at;
        };
        let mut next = Some(view);
        while let Some(at) = next {
            if at.id == drag.view {
                return [0, 1].map(|axis| view.at[axis] + drag.at[axis] - drag.start[axis]);
            }
            next = at.rail.and_then(|rail| self.placed(rail.of));
        }
        view.at
    }

    fn placed(&self, id: Uuid) -> Option<&PlacedView> {
        self.sheet.views.iter().find(|view| view.id == id)
    }

    /// The topmost view at `at` of the view.
    fn hit(&self, at: Point) -> Option<Uuid> {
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
        self.eye = Some(eye);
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

    /// The view a drag from `from` moves: any one for the mouse, only the selected one for a
    /// finger, since views cover most of a sheet on a phone.
    fn grabbed(&self, from: Point, pointer: PointerKind) -> Option<Drag> {
        if self.fixed {
            return None;
        }
        let view = self.hit(from)?;
        let refused = pointer == PointerKind::Touch && self.selected != Some(view);
        if refused || self.only.is_some_and(|only| only != view) {
            return None;
        }
        let start = self.placed(view)?.at;
        Some(Drag {
            view,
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
        drag.at = [0, 1]
            .map(|axis| (drag.start[axis] + place[axis] - drag.from[axis]).clamp(0.0, size[axis]));
        if let Some(rail) = self.placed(drag.view).and_then(|view| view.rail) {
            let away = ((drag.at[rail.axis] - rail.least) * rail.way).max(0.0);
            drag.at = drag.start;
            drag.at[rail.axis] = rail.way.mul_add(away, rail.least);
        }
        self.drag = Some(drag);
    }

    fn gesture(&mut self, gesture: Gesture, corner: Vector) {
        let at = gesture.position - corner;
        match gesture.kind {
            GestureKind::Hover if gesture.pointer == PointerKind::Mouse => {
                self.hovered = self.hit(at);
            }
            GestureKind::Tap | GestureKind::LongPress => self.selected = self.hit(at),
            GestureKind::DoubleTap => match self.hit(at) {
                Some(view) => {
                    self.selected = Some(view);
                    self.requests.push(SheetRequest::Open(view));
                }
                None if self.on_title(at) => self.requests.push(SheetRequest::OpenTitle),
                None => self.fit(),
            },
            GestureKind::DragStart { from } => {
                self.drag = self.grabbed(from - corner, gesture.pointer);
                if let Some(drag) = self.drag {
                    self.selected = Some(drag.view);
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
                let places: Vec<_> = (self.sheet.views.iter())
                    .map(|v| self.place_of(v))
                    .collect();
                if let Some(drag) = self.drag.take() {
                    if self.placed(drag.view).is_some() {
                        for (view, at) in self.sheet.views.iter_mut().zip(places) {
                            view.at = at;
                        }
                        self.requests.push(SheetRequest::Moved(drag.view, drag.at));
                    }
                }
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
    }
}

/// Draws the sheet the workspace puts into its [`SheetState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetPlugin;

#[derive(Clone, Debug)]
pub struct SheetPluginOutput;

#[node(SheetPlugin -> (scene, output))]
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
