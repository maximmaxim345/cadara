//! The sheet on screen: paper with the views on it, seen from straight above and moved, zoomed
//! and picked with the gestures of the other views.

mod paint;

use crate::lines::Picture;
use computegraph::{node, ComputeGraph};
use iced::{mouse, Point, Rectangle, Size, Vector};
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

/// Millimeters of paper between the left edge of a sheet, where it is bound, and its border.
pub const BINDING: f64 = 20.0;
/// Millimeters of paper between the other edges of a sheet and its border.
pub const BORDER: f64 = 10.0;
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
    /// Something in what it shows failed, or keeps it from showing its lines.
    pub failed: bool,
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
        let place = self.under(at);
        let reach = REACH / self.looking().zoom;
        let covers = |view: &&PlacedView| {
            (0..2).all(|axis| (place[axis] - view.at[axis]).abs() <= view.size[axis] / 2.0 + reach)
        };
        self.sheet.views.iter().rev().find(covers).map(|v| v.id)
    }

    fn pan(&mut self, by: Vector) {
        let mut eye = self.looking();
        let by = [-by.x, by.y].map(|by| f64::from(by) / eye.zoom);
        for ((middle, size), by) in eye.middle.iter_mut().zip(self.sheet.size).zip(by) {
            // The middle leaves the paper no further than it was, so the sheet can't get lost.
            *middle = (*middle + by).clamp(middle.min(0.0), middle.max(size));
        }
        self.eye = Some(eye);
    }

    fn zoom(&mut self, at: Point, factor: f64) {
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
                None => self.eye = None,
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
