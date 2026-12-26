//! The drag handle on a draft's number: an arrow along an extrude depth, a
//! fillet or chamfer size or a shell thickness, or a knob on a revolve's arc,
//! and how dragging it changes the number.
//!
//! A selection handle drags the first number of a step the drag opens, a
//! pattern handle a value of the open pattern dialog.

use super::camera::Camera;
use super::manipulator::{
    along_axis, on_plane, segment_distance, view_direction, ARROW_HEAD_PX, ARROW_PX,
};
use super::outbox::ViewRequest;
use super::picking::{screen_ray, Ray};
use super::sketch_picks::to_screen;
use super::state::ModelingViewportState;
use super::turn_start::finger_on_axis;
use glam::{Quat, Vec3};
use model_mesh::rich_mesh::{point, RichMesh};
use modeling_module::number::{Number, Unit};
use modeling_module::operation::sketch_pattern::PatternValue;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::HandleAnchor;
use modeling_module::tool::sizes::Rounding;
use std::sync::Arc;
use uuid::Uuid;

/// Half the side of the knob on an arc handle and the radius of an edge knob, in logical pixels.
pub const KNOB_PX: f32 = 8.0;
/// Length of the arrow beside an edge knob, in logical pixels.
pub const KNOB_ARROW_PX: f32 = 30.0;
/// A selection handle hides once its arrow shows shorter than this share of its length.
const SHORTEST_SHOWN: f32 = 0.5;
/// The round length steps a drag snaps to, in millimeters.
const LENGTH_STEPS_MM: [f64; 13] = [
    0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0,
];
/// The round length steps a drag snaps to where inches are round, in inches.
const LENGTH_STEPS_IN: [f64; 13] = [
    0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0,
];
/// The shortest a length step spans along a handle dragged with a mouse, in logical pixels.
const MOUSE_STEP_PX: f64 = 4.0;
/// The shortest a length step spans along a handle dragged with a finger, in logical pixels.
const TOUCH_STEP_PX: f64 = 8.0;
/// A length step is at most this share of the distance dragged from the start value.
const STEP_PER_TRAVEL: f64 = 0.2;
/// A length step is at most this share of the value it snaps.
const STEP_PER_VALUE: f64 = 0.1;
/// The most instances one move of a count drag adds.
const COUNT_RISE_PER_MOVE: f64 = 10.0;
/// The longest region build of the active sketch after which a count drag still adds instances.
pub(super) const RESPONSIVE_REGIONS: web_time::Duration = web_time::Duration::from_millis(100);

/// The length steps of `rounding` from the finest on, in millimeters.
fn length_steps(rounding: Rounding) -> impl DoubleEndedIterator<Item = f64> {
    let steps = match rounding {
        Rounding::Millimeters => LENGTH_STEPS_MM,
        Rounding::Inches => LENGTH_STEPS_IN,
    };
    steps.into_iter().map(move |step| step * rounding.unit())
}

/// The snap step of a length dragged from `start` to `value` millimeters, coarser the farther it went and finer toward zero, never finer than `floor`.
#[must_use]
pub fn length_step(start: f64, value: f64, floor: f64, rounding: Rounding) -> f64 {
    length_steps(rounding)
        .rev()
        .filter(|step| *step >= floor)
        .find(|step| {
            let from = (start / step).round() * step;
            (value - from).abs() * STEP_PER_TRAVEL >= *step && value.abs() * STEP_PER_VALUE >= *step
        })
        .unwrap_or(floor)
}

/// The finest length step that spans at least the hand's reach on screen, at `px_per_mm` along the handle.
#[must_use]
pub fn length_floor(px_per_mm: f64, touch: bool, rounding: Rounding) -> f64 {
    let reach = if touch { TOUCH_STEP_PX } else { MOUSE_STEP_PX };
    length_steps(rounding)
        .find(|step| step * px_per_mm >= reach)
        .unwrap_or_else(|| rounding.size(100.0, 10.0))
}

/// The finest step a finger drags a length by slower than the view's scale, in millimeters.
const fn finger_step(rounding: Rounding) -> f64 {
    rounding.size(1.0, 0.05)
}

/// The snap step of an angle whose knob turns on a circle of `radius_px` on screen.
#[must_use]
pub fn angle_step(radius_px: f32) -> f64 {
    if radius_px < 150.0 {
        15.0
    } else if radius_px < 600.0 {
        5.0
    } else {
        1.0
    }
}

/// What dragging a handle changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleTarget {
    /// The number of the drafted step.
    Step(Uuid),
    /// The first number of a step the drag opens on the selection.
    Selection(SelectionTool),
    /// The distance of the sketch offset its dialog edits.
    SketchOffset(Uuid),
    /// A value of the open pattern dialog, of a sketch or of placed parts.
    Pattern(PatternValue),
    /// How far a step of an exploded view moves its parts along a line: X, Y and Z of the
    /// assembly for 0 to 2, else a line of the parts.
    Explode(u8),
}

/// The tool a selection handle opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionTool {
    /// The depth of an Extrude of the selected flat faces or sketch regions.
    Extrude,
    /// The size of a Fillet or Chamfer of the selected edges.
    Edge,
}

/// A number of the drafted step, or of a step the selection fills, that the view lets the user drag.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueHandle {
    pub target: HandleTarget,
    pub number: Number,
    /// Millimeters or degrees, as the number's field shows it.
    pub value: f64,
    pub shape: HandleShape,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HandleShape {
    /// An arrow from `zero + direction * value`, pointing away from `zero`.
    Arrow { zero: Vec3, direction: Vec3 },
    /// A knob at `from` turned `value` degrees about `axis` through `center`,
    /// or half of it on an arc running half each way when `both_ways`.
    Arc {
        center: Vec3,
        axis: Vec3,
        from: Vec3,
        both_ways: bool,
        /// The least and the most degrees a drag turns the value to.
        range: [f64; 2],
    },
    /// A knob at `zero + direction * value` with a short arrow along `direction`.
    Knob { zero: Vec3, direction: Vec3 },
    /// A knob at `from` turned `value * step` degrees about `axis` through `center`, with a short arrow along the turn.
    Steps {
        center: Vec3,
        axis: Vec3,
        from: Vec3,
        step: f32,
    },
    /// A knob on the path through these points, each with the value there, with a short arrow along the path.
    Path(Arc<[(f64, Vec3)]>),
}

/// A value produced by a drag, drained by the application.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueDragged {
    pub target: HandleTarget,
    pub number: Number,
    pub value: f64,
    /// The first value of its drag.
    pub first: bool,
    /// The value runs through zero to either sign, see [`ValueHandle::signed`].
    pub signed: bool,
}

/// The handle of the drafted `step` on `wanted` where the walk placed one, else on its [`Number::main_handle`].
///
/// The radii of a fillet and the sizes of a chamfer beyond the first have no other to stand in for them.
#[must_use]
pub fn value_handle(
    step: Uuid,
    operation: &ModelingOperation,
    mesh: &RichMesh,
    wanted: Option<Number>,
) -> Option<ValueHandle> {
    let preview = mesh.preview.as_ref()?;
    let wanted = wanted.filter(|number| Number::of(operation).contains(number));
    let placed = wanted.and_then(|number| {
        let (_, anchor) = preview.number_handles.iter().find(|(n, _)| *n == number)?;
        Some((number, anchor.clone()))
    });
    let (number, anchor) = match placed {
        Some(placed) => placed,
        None if wanted
            .is_some_and(|n| n.has_own_handle() && Number::main_handle(operation) != Some(n)) =>
        {
            return None;
        }
        None => (Number::main_handle(operation)?, preview.handle.clone()?),
    };
    let value = number.get(operation)?;
    let shape = match anchor {
        HandleAnchor::Arrow { origin, direction } => HandleShape::Arrow {
            zero: point(&origin),
            direction: point(&direction),
        },
        HandleAnchor::Arc {
            origin,
            axis,
            from,
            both_ways,
            range,
        } => HandleShape::Arc {
            center: point(&origin),
            axis: point(&axis),
            from: point(&from),
            both_ways,
            range,
        },
        HandleAnchor::Path(points) => {
            HandleShape::Path(points.iter().map(|(at, p)| (*at, point(p))).collect())
        }
    };
    Some(ValueHandle {
        target: HandleTarget::Step(step),
        number,
        value,
        shape,
    })
}

impl ValueHandle {
    /// Where the arrow starts or the knob sits at `value`.
    #[must_use]
    pub fn at(&self, value: f64) -> Vec3 {
        match self.shape {
            HandleShape::Path(ref points) => on_path(points, value).0,
            HandleShape::Arrow { zero, direction } | HandleShape::Knob { zero, direction } => {
                zero + direction * value as f32
            }
            HandleShape::Arc {
                center,
                axis,
                from,
                both_ways,
                ..
            } => {
                let degrees = if both_ways { value / 2.0 } else { value };
                turned(center, axis, from, degrees as f32)
            }
            HandleShape::Steps {
                center,
                axis,
                from,
                step,
            } => turned(center, axis, from, value as f32 * step),
        }
    }

    /// The way an arrow, a knob or a path runs at `value`, as long as one unit of the value, `None` for an arc.
    fn direction(&self, value: f64) -> Option<Vec3> {
        match &self.shape {
            HandleShape::Arrow { direction, .. } | HandleShape::Knob { direction, .. } => {
                Some(*direction)
            }
            HandleShape::Path(points) => Some(on_path(points, value).1),
            HandleShape::Arc { .. } | HandleShape::Steps { .. } => None,
        }
    }

    /// World polyline of the handle at `value`, `None` where the view gives it no length to drag.
    #[must_use]
    pub fn outline(
        &self,
        value: f64,
        camera: &Camera,
        bounds: iced::Rectangle,
    ) -> Option<Vec<Vec3>> {
        let at = self.at(value);
        let view = view_direction(camera, bounds, at);
        let edge_on = if matches!(self.target, HandleTarget::Selection(_)) {
            SHORTEST_SHOWN.mul_add(-SHORTEST_SHOWN, 1.0).sqrt()
        } else {
            0.97
        };
        match self.shape {
            HandleShape::Arrow { .. } | HandleShape::Knob { .. } | HandleShape::Path(_) => {
                let unit = self.direction(value)?.try_normalize()?;
                if unit.dot(view).abs() >= edge_on {
                    return None;
                }
                let (pointing, length) = match self.shape {
                    HandleShape::Knob { .. } | HandleShape::Path(_) => (unit, KNOB_ARROW_PX),
                    _ if value < 0.0 => (-unit, ARROW_PX),
                    _ => (unit, ARROW_PX),
                };
                let px = camera.world_per_pixel_at(at, bounds.height);
                Some(vec![
                    at,
                    at + pointing * length * px,
                    at + pointing * (length + ARROW_HEAD_PX) * px,
                ])
            }
            HandleShape::Arc {
                axis, both_ways, ..
            } => {
                if axis.try_normalize()?.dot(view).abs() <= 0.15 {
                    return None;
                }
                #[allow(
                    clippy::cast_possible_wrap,
                    clippy::cast_sign_loss,
                    reason = "a positive count of steps"
                )]
                let steps = (value.abs() / 5.0).ceil().max(2.0) as i32;
                let first = if both_ways { -steps } else { 0 };
                Some(
                    (first..=steps)
                        .map(|k| self.at(value * f64::from(k) / f64::from(steps)))
                        .collect(),
                )
            }
            HandleShape::Steps {
                center, axis, step, ..
            } => {
                let axis = axis.try_normalize()?;
                if axis.dot(view).abs() <= 0.15 {
                    return None;
                }
                let hub = center + axis * axis.dot(at - center);
                let pointing = (axis.cross(at - hub) * step.signum()).try_normalize()?;
                let px = camera.world_per_pixel_at(at, bounds.height);
                Some(vec![
                    at,
                    at + pointing * KNOB_ARROW_PX * px,
                    at + pointing * (KNOB_ARROW_PX + ARROW_HEAD_PX) * px,
                ])
            }
        }
    }

    /// The finest step the zoom allows along an arrow, or the angle step of an arc's size on screen.
    /// The angle of a Draft is a few degrees, so its knob always steps by one.
    #[must_use]
    pub fn floor(
        &self,
        camera: &Camera,
        bounds: iced::Rectangle,
        touch: bool,
        rounding: Rounding,
    ) -> f64 {
        let at = self.at(self.value);
        let px = camera.world_per_pixel_at(at, bounds.height);
        match (&self.shape, self.number.unit()) {
            (HandleShape::Arrow { .. } | HandleShape::Knob { .. }, Unit::Millimeter) => {
                self.travel(camera, bounds).map_or_else(
                    || finger_step(rounding),
                    |travel| {
                        let rate = if self.slowed(touch) {
                            travel.finger_rate(self.value, rounding)
                        } else {
                            travel.along
                        };
                        length_floor(rate, touch, rounding)
                    },
                )
            }
            (HandleShape::Path(_), Unit::Millimeter) => self.travel(camera, bounds).map_or_else(
                || finger_step(rounding),
                |travel| length_floor(travel.along, touch, rounding),
            ),
            (HandleShape::Arc { center, axis, .. }, _) if self.number != Number::DraftAngle => {
                let axis = axis.normalize_or_zero();
                let hub = *center + axis * axis.dot(at - *center);
                angle_step(at.distance(hub) / px)
            }
            _ => 1.0,
        }
    }

    /// Whether a drag takes a finger's [`Travel`] instead of following the pointer. The arrows of
    /// an exploded view follow it, as their parts move far from a distance of 0.
    const fn slowed(&self, touch: bool) -> bool {
        touch && !matches!(self.target, HandleTarget::Explode(_))
    }

    /// The point of the axis an arc or count knob turns about beside the knob, `None` for a length.
    fn hub(&self) -> Option<Vec3> {
        let (HandleShape::Arc {
            center, axis, from, ..
        }
        | HandleShape::Steps {
            center, axis, from, ..
        }) = self.shape
        else {
            return None;
        };
        let axis = axis.try_normalize()?;
        Some(center + axis * axis.dot(from - center))
    }

    /// How an arrow, a knob or a path runs on screen at its value, `None` for an arc or where the view gives it no length.
    fn travel(&self, camera: &Camera, bounds: iced::Rectangle) -> Option<Travel> {
        let direction = self.direction(self.value)?;
        let at = self.at(self.value);
        let px = camera.world_per_pixel_at(at, bounds.height);
        let delta = f64::from(ARROW_PX * px / direction.length().max(f32::EPSILON));
        let a = to_screen(camera, bounds, at)?;
        let b = to_screen(camera, bounds, at + direction * delta as f32)?;
        Some(Travel {
            along: f64::from(a.distance(b)) / delta,
            across: f64::from(direction.length() / px),
            way: (b - a).try_normalize()?,
        })
    }

    /// The step `value` snaps to when dragged from the handle's value with `floor`, see [`ValueHandle::floor`].
    #[must_use]
    pub fn step_at(&self, value: f64, floor: f64, rounding: Rounding) -> f64 {
        match self.number.unit() {
            Unit::Millimeter => length_step(self.value, value, floor, rounding),
            _ => floor,
        }
    }

    /// Whether the drag runs through zero to either sign, choosing the step's kind or mode.
    #[must_use]
    pub const fn signed(&self) -> bool {
        matches!(
            self.target,
            HandleTarget::Selection(_) | HandleTarget::Explode(_)
        ) || matches!(
            (&self.target, &self.shape),
            (HandleTarget::Step(_), HandleShape::Knob { .. })
        )
    }

    /// The number and its value the handle shows at `value`: a knob dragged against its arrow sizes a chamfer.
    #[must_use]
    pub fn shown(&self, value: f64) -> (Number, f64) {
        match self.shape {
            _ if !self.signed() => (self.number, value),
            HandleShape::Knob { .. } if value < 0.0 => (Number::Distance, -value),
            HandleShape::Knob { .. } => (Number::Radius, value),
            _ => (self.number, value),
        }
    }

    /// Where the arrow or the knob ends on screen at `value`, and the screen direction it points.
    #[must_use]
    pub fn tip_on_screen(
        &self,
        value: f64,
        camera: &Camera,
        bounds: iced::Rectangle,
    ) -> Option<(glam::Vec2, glam::Vec2)> {
        let line = self.outline(value, camera, bounds)?;
        let screen = line
            .iter()
            .map(|p| to_screen(camera, bounds, *p))
            .collect::<Option<Vec<_>>>()?;
        let tip = *screen.last()?;
        let direction = (tip - screen[screen.len().saturating_sub(2)])
            .try_normalize()
            // An arc turned by 0 has no length, so it points where a turn goes.
            .or_else(|| {
                let ahead = to_screen(camera, bounds, self.at(value + 1.0))?;
                (ahead - tip).try_normalize()
            })
            .unwrap_or_default();
        Some((tip, direction))
    }

    /// How far `cursor` lies from the handle's line on screen, infinite where it has none.
    fn line_distance(&self, camera: &Camera, bounds: iced::Rectangle, cursor: glam::Vec2) -> f32 {
        self.outline(self.value, camera, bounds)
            .and_then(|line| {
                line.iter()
                    .map(|p| to_screen(camera, bounds, *p))
                    .collect::<Option<Vec<_>>>()
            })
            .map_or(f32::INFINITY, |points| {
                points
                    .windows(2)
                    .map(|pair| segment_distance(cursor, pair[0], pair[1]))
                    .fold(f32::INFINITY, f32::min)
            })
    }

    /// Whether `cursor` lies within `grab_px` of the arrow or the knob.
    #[must_use]
    pub fn grabs(
        &self,
        camera: &Camera,
        bounds: iced::Rectangle,
        cursor: iced::Point,
        grab_px: f32,
    ) -> bool {
        let cursor = glam::Vec2::new(cursor.x, cursor.y);
        if self.outline(self.value, camera, bounds).is_none() {
            return false;
        }
        let on_knob = || {
            to_screen(camera, bounds, self.at(self.value))
                .is_some_and(|knob| knob.distance(cursor) <= KNOB_PX + grab_px)
        };
        let on_arrow = || self.line_distance(camera, bounds, cursor) <= grab_px;
        match self.shape {
            HandleShape::Arrow { .. } => on_arrow(),
            HandleShape::Arc { .. } => on_knob(),
            HandleShape::Knob { .. } | HandleShape::Steps { .. } | HandleShape::Path(_) => {
                on_knob() || on_arrow()
            }
        }
    }
}

/// Screen pixels per unit of an arrow's or knob's value and the way it runs on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Travel {
    /// Along the handle as the view shows it.
    along: f64,
    /// Along the handle were it across the view.
    across: f64,
    way: glam::Vec2,
}

impl Travel {
    /// Screen pixels per millimeter a finger drags at `value`: at least the view's scale, and a
    /// step of a tenth of the value, at least [`finger_step`], spans [`TOUCH_STEP_PX`].
    fn finger_rate(self, value: f64, rounding: Rounding) -> f64 {
        let step = length_steps(rounding)
            .rev()
            .find(|step| *step <= value.abs() * STEP_PER_VALUE)
            .unwrap_or_default()
            .max(finger_step(rounding));
        self.along.max(self.across).max(TOUCH_STEP_PX / step)
    }

    /// The value a finger reaches dragging `px` along the handle from `start`.
    fn finger_value(self, start: f64, px: f64, rounding: Rounding) -> f64 {
        let pixels = px.abs().ceil().max(1.0);
        let each = px / pixels;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive count of pixels"
        )]
        (0..pixels as u32).fold(start, |value, _| {
            value + each / self.finger_rate(value, rounding)
        })
    }
}

/// A handle drag in progress.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueDrag {
    /// The handle as it was grabbed.
    pub handle: ValueHandle,
    press: Ray,
    pub value: f64,
    moved: bool,
    /// Degrees turned since the press, unsnapped and without wrapping.
    turned: f64,
    /// A finger that pressed near the axis of an arc or count knob has not left it yet.
    on_axis: bool,
    /// The step the zoom allowed when the drag started, see [`ValueHandle::floor`].
    floor: f64,
    rounding: Rounding,
    /// The step the value snapped to last, `None` while it moves without snapping.
    pub step: Option<f64>,
    /// A finger drags the handle.
    pub touch: bool,
    /// Where a finger pressed a length's arrow or knob that lags it and how the handle runs on screen.
    finger: Option<(iced::Point, Travel)>,
    /// How far from the knob on a path the press landed on screen.
    off_knob: Option<glam::Vec2>,
}

impl ValueDrag {
    #[must_use]
    pub fn new(
        handle: ValueHandle,
        camera: &Camera,
        bounds: iced::Rectangle,
        cursor: iced::Point,
        touch: bool,
        rounding: Rounding,
    ) -> Self {
        let floor = handle.floor(camera, bounds, touch, rounding);
        let on_path = matches!(handle.shape, HandleShape::Path(_));
        let finger = handle
            .travel(camera, bounds)
            .filter(|_| {
                handle.slowed(touch) && !on_path && handle.number.unit() == Unit::Millimeter
            })
            .map(|travel| (cursor, travel));
        let off_knob = to_screen(camera, bounds, handle.at(handle.value))
            .filter(|_| on_path)
            .map(|knob| glam::Vec2::new(cursor.x, cursor.y) - knob);
        let on_axis =
            touch && (handle.hub()).is_some_and(|hub| finger_on_axis(camera, bounds, hub, cursor));
        Self {
            press: screen_ray(camera, cursor, bounds),
            value: handle.value,
            moved: false,
            turned: 0.0,
            on_axis,
            floor,
            rounding,
            step: Some(handle.step_at(handle.value, floor, rounding)),
            touch,
            finger,
            off_knob,
            handle,
        }
    }

    /// The value for `cursor`, snapped unless `fine`, `None` where the view
    /// gives no answer or the number does not take the value.
    pub fn update(
        &mut self,
        camera: &Camera,
        bounds: iced::Rectangle,
        cursor: iced::Point,
        fine: bool,
        previous: Option<ValueDragged>,
    ) -> Option<ValueDragged> {
        let ray = screen_ray(camera, cursor, bounds);
        if self.on_axis {
            let hub = self.handle.hub()?;
            if finger_on_axis(camera, bounds, hub, cursor) {
                return None;
            }
            // The turn counts from where the finger leaves the axis.
            (self.on_axis, self.press) = (false, ray);
        }
        let start = self.handle.value;
        let raw = match self.handle.shape {
            HandleShape::Path(ref points) => {
                let knob = glam::Vec2::new(cursor.x, cursor.y) - self.off_knob?;
                nearest_on_path(points, camera, bounds, knob, self.value)?
            }
            HandleShape::Arrow { .. } | HandleShape::Knob { .. } if self.finger.is_some() => {
                let (press, travel) = self.finger?;
                let moved = glam::Vec2::new(cursor.x - press.x, cursor.y - press.y);
                travel.finger_value(start, f64::from(moved.dot(travel.way)), self.rounding)
            }
            HandleShape::Arrow { direction, .. } | HandleShape::Knob { direction, .. } => {
                let at = self.handle.at(start);
                let unit = direction.try_normalize()?;
                let moved = along_axis(&ray, at, unit)? - along_axis(&self.press, at, unit)?;
                start + f64::from(moved / direction.length())
            }
            HandleShape::Arc {
                center,
                axis,
                from,
                both_ways,
                ..
            } => {
                let turned = self.turn(&ray, center, axis, from)?;
                start + if both_ways { 2.0 * turned } else { turned }
            }
            HandleShape::Steps {
                center,
                axis,
                from,
                step,
            } => start + self.turn(&ray, center, axis, from)? / f64::from(step),
        };
        let floor = self.finger.map_or(self.floor, |(_, travel)| {
            length_floor(travel.finger_rate(raw, self.rounding), true, self.rounding)
        });
        // A count drags in whole instances only.
        let whole = self.handle.number.unit() == Unit::Count;
        let step = (!fine || whole).then(|| self.handle.step_at(raw, floor, self.rounding));
        let value = step.map_or(raw, |step| (raw / step).round() * step);
        let value = match self.handle.shape {
            HandleShape::Arc {
                range: [least, most],
                ..
            } => value.clamp(least, most),
            HandleShape::Path(ref points) => {
                let end = points.last()?.0;
                // The path rarely ends on a round step.
                if value > end || end - raw < step.unwrap_or(0.0) / 2.0 {
                    end
                } else {
                    value
                }
            }
            _ if whole => value.max(2.0),
            _ => value,
        };
        if !self.handle.signed() && !self.handle.number.accepts(value) {
            return None;
        }
        self.value = value;
        self.step = step;
        let first = !self.moved || previous.is_some_and(|p| p.first);
        self.moved = true;
        Some(ValueDragged {
            target: self.handle.target,
            number: self.handle.number,
            value,
            first,
            signed: self.handle.signed(),
        })
    }

    /// Degrees the cursor on `ray` turned about `axis` through `center` since the press, unwrapped across drags past a half turn.
    fn turn(&mut self, ray: &Ray, center: Vec3, axis: Vec3, from: Vec3) -> Option<f64> {
        let axis = axis.try_normalize()?;
        let hub = center + axis * axis.dot(from - center);
        let from = on_plane(&self.press, hub, axis)? - hub;
        let to = on_plane(ray, hub, axis)? - hub;
        let wrapped = f64::from(axis.dot(from.cross(to)).atan2(from.dot(to))).to_degrees();
        self.turned += (wrapped - self.turned + 180.0).rem_euclid(360.0) - 180.0;
        Some(self.turned)
    }
}

/// The point of a path at `value` and how it runs there, as long as one unit of the value. Past an end it stays there.
fn on_path(points: &[(f64, Vec3)], value: f64) -> (Vec3, Vec3) {
    let Some(pairs) = points.len().checked_sub(2) else {
        return (points.first().map_or(Vec3::ZERO, |(_, p)| *p), Vec3::ZERO);
    };
    let next = points.partition_point(|(at, _)| *at < value);
    let [(a, from), (b, to)] = [0, 1].map(|i| points[next.saturating_sub(1).min(pairs) + i]);
    let span = (b - a).max(f64::EPSILON);
    let share = ((value - a) / span).clamp(0.0, 1.0);
    (from.lerp(to, share as f32), (to - from) / span as f32)
}

/// The value where a path comes nearest to `at` on screen. Of the places about as near, where the path crosses or closes on itself in the view, the one nearest to `value`.
fn nearest_on_path(
    points: &[(f64, Vec3)],
    camera: &Camera,
    bounds: iced::Rectangle,
    at: glam::Vec2,
    value: f64,
) -> Option<f64> {
    let ray = screen_ray(camera, iced::Point::new(at.x, at.y), bounds);
    let on_screen: Vec<Option<glam::Vec2>> = points
        .iter()
        .map(|(_, p)| to_screen(camera, bounds, *p))
        .collect();
    // Per stretch its distance on screen and the value there, `None` behind the camera.
    let stretches: Vec<Option<(f32, f64)>> = points
        .windows(2)
        .zip(on_screen.windows(2))
        .map(|(pair, screen)| {
            let [(a, from), (b, to)] = [pair[0], pair[1]];
            let distance = segment_distance(at, screen[0]?, screen[1]?);
            let along = (to - from)
                .try_normalize()
                .and_then(|unit| along_axis(&ray, from, unit))
                .unwrap_or(0.0);
            let share = f64::from(along / from.distance(to).max(f32::EPSILON)).clamp(0.0, 1.0);
            Some((distance, (b - a).mul_add(share, a)))
        })
        .collect();
    let distance = |i: usize| stretches[i].map_or(f32::INFINITY, |(distance, _)| distance);
    let near: Vec<(f32, f64)> = (0..stretches.len())
        .filter(|&i| {
            (i == 0 || distance(i) <= distance(i - 1))
                && (i + 1 == stretches.len() || distance(i) <= distance(i + 1))
        })
        .filter_map(|i| stretches[i])
        .collect();
    let least = near.iter().map(|(d, _)| *d).reduce(f32::min)?;
    near.into_iter()
        .filter(|(distance, _)| *distance <= least + KNOB_PX)
        .map(|(_, at)| at)
        .min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs()))
}

/// `from` turned `degrees` about `axis` through `center`.
fn turned(center: Vec3, axis: Vec3, from: Vec3, degrees: f32) -> Vec3 {
    let turn = Quat::from_axis_angle(axis.normalize(), degrees.to_radians());
    center + turn * (from - center)
}

/// The arrow on the copy of the top curve of the offset the open pattern dialog edits in `sketch`.
#[must_use]
pub fn offset_handle(
    draft: &modeling_module::session_data::PatternDraft,
    sketch: &modeling_module::operation::sketch::Sketch,
    frame: &modeling_module::operation::sketch::ResolvedFrame,
) -> Option<ValueHandle> {
    let modeling_module::operation::sketch_pattern::PatternKind::Offset { distance, .. } =
        draft.pattern.kind
    else {
        return None;
    };
    let (from, to) = sketch.offset_span(draft.id)?;
    let lift = |p| {
        let p = frame.lift(p);
        Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32)
    };
    let (zero, copy) = (lift(from), lift(to));
    Some(ValueHandle {
        target: HandleTarget::SketchOffset(draft.id),
        number: Number::Spacing,
        value: distance,
        shape: HandleShape::Arrow {
            zero,
            direction: (copy - zero) / distance as f32,
        },
    })
}

/// Starts a handle drag when the press lands within `grab_px` of the handle.
pub(super) fn grab_value_handle(
    state: &mut ModelingViewportState,
    bounds: iced::Rectangle,
    grab_px: f32,
    touch: bool,
) -> bool {
    let Some(handle) = state.tools.value_handle.clone() else {
        return false;
    };
    let cursor = state.view.cursor_position;
    if !handle.grabs(&state.view.camera, bounds, cursor, grab_px) {
        return false;
    }
    state.tools.value_drag = Some(ValueDrag::new(
        handle,
        &state.view.camera,
        bounds,
        cursor,
        touch,
        state.inbox.rounding,
    ));
    // The press belongs to the handle, so its release neither picks nor pans.
    state.view.press_position = None;
    state.view.dragging = false;
    true
}

/// Starts a drag on the pattern handle nearest the press, when one lies within `grab_px` of it.
pub(super) fn grab_pattern_handle(
    state: &mut ModelingViewportState,
    bounds: iced::Rectangle,
    grab_px: f32,
    touch: bool,
) -> bool {
    let cursor = state.view.cursor_position;
    let Some(handle) = pattern_handle_at(state, bounds, cursor, grab_px) else {
        return false;
    };
    state.tools.value_drag = Some(ValueDrag::new(
        handle,
        &state.view.camera,
        bounds,
        cursor,
        touch,
        state.inbox.rounding,
    ));
    // A finger grabs from farther away than it hovers.
    state.clear_model_hover();
    state.view.press_position = None;
    state.view.dragging = false;
    true
}

/// The pattern handle within `grab_px` of `cursor` whose knob or tip lies nearest it. The arrows
/// of an exploded view start at one point, so the line nearest it counts for them.
pub(super) fn pattern_handle_at(
    state: &ModelingViewportState,
    bounds: iced::Rectangle,
    cursor: iced::Point,
    grab_px: f32,
) -> Option<ValueHandle> {
    let at = glam::Vec2::new(cursor.x, cursor.y);
    state
        .tools
        .pattern_handles
        .iter()
        .filter(|h| h.grabs(&state.view.camera, bounds, cursor, grab_px))
        .min_by(|a, b| {
            let distance = |h: &ValueHandle| {
                if matches!(h.target, HandleTarget::Explode(_)) {
                    return h.line_distance(&state.view.camera, bounds, at);
                }
                to_screen(&state.view.camera, bounds, h.at(h.value))
                    .map_or(f32::MAX, |p| p.distance(at))
            };
            distance(a).total_cmp(&distance(b))
        })
        .cloned()
}

/// A dragged pattern count raised at most [`COUNT_RISE_PER_MOVE`] past the dialog's count, and not at all once the regions build slowly.
fn responsive_count(state: &ModelingViewportState, dragged: ValueDragged) -> Option<ValueDragged> {
    let HandleTarget::Pattern(_) = dragged.target else {
        return Some(dragged);
    };
    let Some(shown) = state
        .tools
        .pattern_handles
        .iter()
        .find(|h| h.target == dragged.target && h.number == Number::Count)
        .map(|h| h.value)
    else {
        return Some(dragged);
    };
    if dragged.value <= shown {
        return Some(dragged);
    }
    (!state.tools.regions_slow).then(|| ValueDragged {
        value: dragged.value.min(shown + COUNT_RISE_PER_MOVE),
        ..dragged
    })
}

/// Moves the dragged handle to `position`, or updates whether it is hovered.
/// Returns whether the handle took the move.
pub(super) fn drag_value_handle(
    state: &mut ModelingViewportState,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> bool {
    if let Some(mut drag) = state.tools.value_drag.take() {
        let fine = state.view.modifiers.shift();
        let previous = state.outbox.iter().find_map(|request| match request {
            ViewRequest::ValueDragged(dragged) => Some(*dragged),
            _ => None,
        });
        if let Some(dragged) = drag
            .update(&state.view.camera, bounds, position, fine, previous)
            .and_then(|dragged| responsive_count(state, dragged))
        {
            state.outbox.replace(ViewRequest::ValueDragged(dragged));
        }
        state.tools.value_handle_hover = true;
        state.tools.value_drag = Some(drag);
        return true;
    }
    state.tools.value_handle_hover = state
        .tools
        .value_handle
        .as_ref()
        .is_some_and(|h| h.grabs(&state.view.camera, bounds, position, state.grab_px(false)));
    state.tools.pattern_handle_hover =
        pattern_handle_at(state, bounds, position, state.grab_px(false)).map(|h| h.target);
    false
}
