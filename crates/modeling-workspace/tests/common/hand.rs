//! Sketches drawn by tool clicks and point drags moved like a hand on a touchpad, on an invented clock.

use iced::time::{Duration, Instant};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchConstraint};
use modeling_module::operation::sketch_solve::{solve_sketch, DragSolve};
use modeling_module::operation::Operation;
use modeling_module::session_data::SketchTool;
use modeling_workspace::viewport::point_drag::PointDrag;
use modeling_workspace::viewport::sketch_mode::{tool_click, Cursor, ToolState};
use uuid::Uuid;

/// Screen pixels per sketch millimeter.
pub const PX_PER_MM: f64 = 40.0 / 3.0;

/// Steps in pixels: coarse ones until `FINE_PX` before the target, then fine ones.
const COARSE_PX: f64 = 8.0;
const FINE_PX: f64 = 30.0;
const FINE_STEP_PX: f64 = 2.0;
/// The most a step strays off its path along each axis.
const WOBBLE_PX: f64 = 0.6;

/// Milliseconds a hand takes per coarse step, per fine step, per frame resting, and from the last move to the release.
const COARSE_MS: u64 = 140;
const FINE_MS: u64 = 330;
const REST_MS: u64 = 410;
const RELEASE_MS: u64 = 370;

pub fn cursor(at: Point2D) -> Cursor {
    Cursor {
        pos: at,
        px_per_world: PX_PER_MM,
    }
}

/// A sketch with each shape drawn by clicking its points with a fresh tool, in millimeters.
pub fn draw(shapes: &[(SketchTool, &[(f64, f64)])]) -> Sketch {
    draw_on(Sketch::default(), shapes)
}

/// `sketch` with each shape drawn on it like [`draw`] does.
pub fn draw_on(mut sketch: Sketch, shapes: &[(SketchTool, &[(f64, f64)])]) -> Sketch {
    for (tool, clicks) in shapes {
        let mut state = ToolState::default();
        for (x, y) in *clicks {
            for change in
                tool_click(*tool, &mut state, cursor(Point2D::new(*x, *y)), &sketch).changes
            {
                sketch.apply_change(change);
            }
        }
    }
    sketch
}

/// The sketch point a press at `(x, y)` grabs: the nearest within the 10 px point zone.
pub fn point_at(sketch: &Sketch, (x, y): (f64, f64)) -> Uuid {
    let at = Point2D::new(x, y);
    sketch
        .points
        .iter()
        .filter(|(_, p)| p.pos.distance(at) * PX_PER_MM <= 10.0)
        .min_by(|(_, p), (_, q)| p.pos.distance(at).total_cmp(&q.pos.distance(at)))
        .map(|(id, _)| *id)
        .expect("the sketch has a point there")
}

pub fn position(sketch: &Sketch, point: Uuid) -> Point2D {
    sketch.point_position(point).expect("the point is stored")
}

/// Whether solving `sketch` leaves every point where it is stored, so its constraints hold.
pub fn holds(sketch: &Sketch) -> bool {
    solve_sketch(sketch, None).positions.iter().all(|(id, p)| {
        sketch
            .point_position(*id)
            .is_none_or(|at| at.distance(*p) < 1e-4)
    })
}

/// A press on a sketch point and the moves after it.
pub struct Hand {
    pub drag: PointDrag,
    /// Pixels to the end of each walk and the snaps held after each of its moves.
    pub trail: Vec<(f64, Vec<SketchConstraint>)>,
    solved: Option<DragSolve>,
    cursor: Point2D,
    start: Instant,
    ms: u64,
    wobble: u64,
}

impl Hand {
    /// Presses on the point at `from`.
    pub fn press(sketch: &Sketch, from: (f64, f64)) -> Self {
        Self {
            drag: PointDrag::new(point_at(sketch, from)),
            trail: Vec::new(),
            solved: None,
            cursor: Point2D::new(from.0, from.1),
            start: Instant::now(),
            ms: 0,
            wobble: 7,
        }
    }

    pub fn now(&self) -> Instant {
        self.start + Duration::from_millis(self.ms)
    }

    /// The next wobble along one axis, between minus and plus `WOBBLE_PX`.
    fn stray(&mut self) -> f64 {
        self.wobble ^= self.wobble << 13;
        self.wobble ^= self.wobble >> 7;
        self.wobble ^= self.wobble << 17;
        #[allow(clippy::cast_precision_loss)]
        let unit = (self.wobble >> 11) as f64 / (1u64 << 53) as f64;
        unit.mul_add(2.0, -1.0) * WOBBLE_PX / PX_PER_MM
    }

    /// Moves the cursor to `to` after `ms` milliseconds.
    pub fn move_to(&mut self, sketch: &Sketch, to: Point2D, ms: u64) {
        self.ms += ms;
        self.cursor = to;
        let now = self.now();
        self.solved = self
            .drag
            .update(sketch, cursor(to), now)
            .or(self.solved.take());
    }

    /// Walks to `to` in coarse steps and fine ones near it, each straying when `wobble` except the last.
    pub fn walk(&mut self, sketch: &Sketch, to: (f64, f64), wobble: bool) {
        let from = self.cursor;
        let to = Point2D::new(to.0, to.1);
        let length = from.distance(to) * PX_PER_MM;
        let mut along = 0.0;
        while along < length - 1e-6 {
            let fine = length - along <= FINE_PX;
            along = (along + if fine { FINE_STEP_PX } else { COARSE_PX }).min(length);
            let t = along / length;
            let mut at = Point2D::new(
                t.mul_add(to.x - from.x, from.x),
                t.mul_add(to.y - from.y, from.y),
            );
            if wobble && along < length - 1e-6 {
                at = Point2D::new(at.x + self.stray(), at.y + self.stray());
            }
            let ms = if length - along <= FINE_PX + 2.0 * FINE_STEP_PX {
                FINE_MS
            } else {
                COARSE_MS
            };
            self.move_to(sketch, at, ms);
            let held = self.drag.held.iter().map(|(_, c)| c.clone()).collect();
            self.trail.push((at.distance(to) * PX_PER_MM, held));
        }
    }

    /// The farthest from the end of a walk, in pixels, at which the drag held `snap`.
    pub fn first_held_px(&self, snap: &SketchConstraint) -> Option<f64> {
        self.trail
            .iter()
            .filter(|(_, held)| held.contains(snap))
            .map(|(px, _)| *px)
            .reduce(f64::max)
    }

    /// Rests for `frames` frames, every second one 0.3 px right of where the rest began.
    pub fn rest(&mut self, sketch: &Sketch, frames: usize) {
        let at = self.cursor;
        for frame in 0..frames {
            let dx = if frame % 2 == 1 { 0.3 / PX_PER_MM } else { 0.0 };
            self.move_to(sketch, Point2D::new(at.x + dx, at.y), REST_MS);
        }
    }

    /// Lifts after the cursor slips 2 px right and 1 px down, as a touchpad click does, returning the sketch the release stores.
    pub fn release(mut self, sketch: &Sketch) -> (Sketch, PointDrag) {
        let slipped = Point2D::new(
            self.cursor.x + 2.0 / PX_PER_MM,
            self.cursor.y - 1.0 / PX_PER_MM,
        );
        self.move_to(sketch, slipped, REST_MS);
        self.ms += RELEASE_MS;
        let solved = self.solved.clone().expect("the drag solves");
        let mut after = sketch.clone();
        for change in
            self.drag
                .release_changes(sketch, &solved.positions, &solved.radii, self.now())
        {
            after.apply_change(change);
        }
        (after, self.drag)
    }

    /// Presses on `from`, walks to `to` with wobble and rests two frames there.
    pub fn drag(sketch: &Sketch, from: (f64, f64), to: (f64, f64)) -> Self {
        let mut hand = Self::press(sketch, from);
        hand.walk(sketch, to, true);
        hand.rest(sketch, 2);
        hand
    }
}

/// `sketch` after a drag of the point at `from` to `to` and its release.
pub fn dragged(sketch: &Sketch, from: (f64, f64), to: (f64, f64)) -> Sketch {
    Hand::drag(sketch, from, to).release(sketch).0
}
