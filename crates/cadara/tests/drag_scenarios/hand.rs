//! A hand on a touchpad dragging with the Select tool: separate frames, a pixel of wobble and the time each step takes.

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;
use modeling_module::operation::sketch::SketchConstraint;

/// Window pixels per sketch millimeter the scenarios were written at.
pub const PX_PER_MM: f64 = 40.0 / 3.0;

/// Steps in pixels: coarse ones until `FINE_PX` before the end of a walk, then fine ones.
const COARSE_PX: f32 = 8.0;
const FINE_PX: f32 = 30.0;
const FINE_STEP_PX: f32 = 2.0;
/// The most a step strays off its path along each axis, at a wobble of 1.
const WOBBLE_PX: f32 = 0.6;

/// Milliseconds before a coarse step, a fine step, a frame resting and the release.
const COARSE_MS: u64 = 140;
const FINE_MS: u64 = 330;
const REST_MS: u64 = 410;
const RELEASE_MS: u64 = 370;

/// A drag of the sketch point at `from` toward `to`, both in millimeters.
pub struct Hand<'a> {
    part: &'a mut WorkspaceHarness,
    pub from: Point,
    pub to: Point,
    pub cursor: Point,
    /// Pixels from the cursor to `to` after each move, with the snaps the drag held there.
    pub trail: Vec<(f32, Vec<SketchConstraint>)>,
    wobble: u64,
}

impl<'a> Hand<'a> {
    pub fn new(part: &'a mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) -> Self {
        let (from, to) = (
            part.sketch_on_screen(from.0, from.1),
            part.sketch_on_screen(to.0, to.1),
        );
        Self {
            part,
            from,
            to,
            cursor: from,
            trail: Vec::new(),
            wobble: 7,
        }
    }

    /// The harness the hand drags in, for what happens while the button is down.
    pub fn part(&mut self) -> &mut WorkspaceHarness {
        self.part
    }

    /// Presses on `from` after resting there.
    pub fn press(&mut self) {
        self.part.move_to(self.from);
        self.part.wait(RELEASE_MS);
        self.part.press();
    }

    /// The next wobble along one axis, between minus and plus `WOBBLE_PX`.
    fn stray(&mut self) -> f32 {
        self.wobble ^= self.wobble << 13;
        self.wobble ^= self.wobble >> 7;
        self.wobble ^= self.wobble << 17;
        #[allow(clippy::cast_precision_loss)]
        let unit = (self.wobble >> 40) as f32 / (1u64 << 24) as f32;
        unit.mul_add(2.0, -1.0) * WOBBLE_PX
    }

    /// The snaps the drag holds now.
    pub fn held(&self) -> Vec<SketchConstraint> {
        let state = self.part.view_state();
        state
            .tools
            .point_drag
            .as_ref()
            .filter(|_| state.view.dragging)
            .map(|drag| drag.held.iter().map(|(_, c)| c.clone()).collect())
            .unwrap_or_default()
    }

    /// Moves the cursor to `at` after `ms` milliseconds, returning the snaps held there.
    pub fn step(&mut self, at: Point, ms: u64) -> Vec<SketchConstraint> {
        self.part.wait(ms);
        self.part.move_to(at);
        self.cursor = at;
        let held = self.held();
        self.trail.push((at.distance(self.to), held.clone()));
        held
    }

    /// Walks from `a` to `b` in coarse steps and fine ones near `b`, each but the last straying by `noise`.
    pub fn walk(&mut self, a: Point, b: Point, noise: f32) {
        let length = a.distance(b);
        if length < 1e-6 {
            return;
        }
        let mut along = 0.0;
        while along < length - 1e-6 {
            let left = length - along;
            along = (along
                + if left <= FINE_PX {
                    FINE_STEP_PX
                } else {
                    COARSE_PX
                })
            .min(length);
            let t = along / length;
            let mut at = Point::new(t.mul_add(b.x - a.x, a.x), t.mul_add(b.y - a.y, a.y));
            if along < length - 1e-6 {
                at.x += self.stray() * noise;
                at.y += self.stray() * noise;
            }
            let ms = if length - along <= 2.0f32.mul_add(FINE_STEP_PX, FINE_PX) {
                FINE_MS
            } else {
                COARSE_MS
            };
            self.step(at, ms);
        }
    }

    /// Rests for `frames` frames, every second one 0.3 px right of where the rest began, returning the snaps held at the end.
    pub fn dwell(&mut self, frames: usize) -> Vec<SketchConstraint> {
        let at = self.cursor;
        let mut held = Vec::new();
        for frame in 0..frames {
            let dx = if frame % 2 == 1 { 0.3 } else { 0.0 };
            held = self.step(Point::new(at.x + dx, at.y), REST_MS);
        }
        self.cursor = at;
        held
    }

    /// Lifts after the cursor slips 2 px right and 1 px down, as a touchpad click does.
    pub fn release(&mut self) {
        let slipped = Point::new(self.cursor.x + 2.0, self.cursor.y + 1.0);
        self.part.wait(REST_MS);
        self.part.move_to(slipped);
        self.part.wait(RELEASE_MS);
        self.part.release();
    }

    /// Presses, walks to `to` with a pixel of wobble, rests two frames there and releases.
    pub fn run(mut self) -> Self {
        self.press();
        self.walk(self.from, self.to, 1.0);
        self.dwell(2);
        self.release();
        self
    }

    /// The farthest from `to`, in pixels, at which the drag held a snap `is` names.
    pub fn first_held_px(&self, is: impl Fn(&SketchConstraint) -> bool) -> Option<f32> {
        self.trail
            .iter()
            .filter(|(_, held)| held.iter().any(&is))
            .map(|(px, _)| *px)
            .reduce(f32::max)
    }

    /// The window point `px` pixels from `to` back toward `from`, negative past `to`.
    pub fn before_end(&self, px: f32) -> Point {
        let length = self.from.distance(self.to);
        let (ux, uy) = (
            (self.to.x - self.from.x) / length,
            (self.to.y - self.from.y) / length,
        );
        Point::new(px.mul_add(-ux, self.to.x), px.mul_add(-uy, self.to.y))
    }

    /// Releases after `ms` milliseconds without slipping, as a flick does.
    pub fn flick_release(&mut self, ms: u64) {
        self.part.wait(ms);
        self.part.release();
    }
}

/// Drags the point at `from` to `to` and releases it like [`Hand::run`].
pub fn drag<'a>(part: &'a mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) -> Hand<'a> {
    Hand::new(part, from, to).run()
}
