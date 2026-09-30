//! The drag handle on a draft's number: an arrow along an extrude depth, a
//! fillet or chamfer size or a shell thickness, or a knob on a revolve's arc,
//! and how dragging it changes the number.

use super::camera::Camera;
use super::manipulator::{
    along_axis, on_plane, segment_distance, view_direction, ARROW_HEAD_PX, ARROW_PX, GRAB_PX,
};
use super::picking::{screen_ray, Ray};
use super::rich_mesh::{point, RichMesh};
use super::sketch_picks::to_screen;
use super::state::ModelingViewportState;
use glam::{Quat, Vec3};
use modeling_module::number::Number;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::ToolExtent;
use modeling_module::topo::name::{NameTag, TopoName, TopoRef};
use uuid::Uuid;

/// Half the side of the knob on an arc handle, in logical pixels.
pub const KNOB_PX: f32 = 6.0;
const LENGTH_STEP_MM: f64 = 1.0;
const ANGLE_STEP_DEG: f64 = 15.0;

/// A number of the drafted step that the view lets the user drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueHandle {
    pub step: Uuid,
    pub number: Number,
    /// Millimeters or degrees, as the number's field shows it.
    pub value: f64,
    pub shape: HandleShape,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HandleShape {
    /// An arrow from `zero + direction * value`, pointing away from `zero`.
    Arrow { zero: Vec3, direction: Vec3 },
    /// A knob at `from` turned `value` degrees about `axis` through `center`.
    Arc {
        center: Vec3,
        axis: Vec3,
        from: Vec3,
    },
}

/// A value produced by a drag, drained by the application.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueDragged {
    pub step: Uuid,
    pub number: Number,
    pub value: f64,
    /// The first value of its drag.
    pub first: bool,
}

/// The handle of the drafted `step` running `operation` on the model `mesh` previews.
#[must_use]
pub fn value_handle(
    step: Uuid,
    operation: &ModelingOperation,
    mesh: &RichMesh,
) -> Option<ValueHandle> {
    let extent = mesh.preview.as_ref().and_then(|p| p.extent);
    let number = *Number::of(operation).first()?;
    let value = number.get(operation)?;
    // A rounded or cut edge's face moves in from the edge in proportion to its size.
    let on_edge = |tag: NameTag, edges: &[TopoRef]| {
        let (triangles, parent) = largest_face(mesh, step, &tag)?;
        let edge = edges.iter().find(|e| Some(&e.name) == parent)?;
        let corner = point(&edge.fingerprint.centroid);
        let at = nearest_point(&triangles, corner)?;
        (value > 0.0).then(|| HandleShape::Arrow {
            zero: corner,
            direction: (at - corner) / value as f32,
        })
    };
    let shape = match (operation, extent) {
        (ModelingOperation::Extrude(_), Some(ToolExtent::Depth { origin, direction })) => {
            HandleShape::Arrow {
                zero: point(&origin),
                direction: point(&direction),
            }
        }
        (ModelingOperation::Revolve(_), Some(ToolExtent::Angle { origin, axis, from })) => {
            HandleShape::Arc {
                center: point(&origin),
                axis: point(&axis),
                from: point(&from),
            }
        }
        (
            ModelingOperation::Fillet(Fillet {
                target: FilletTarget::Edges(edges),
                ..
            }),
            _,
        ) => on_edge(NameTag::FilletFace, edges)?,
        (
            ModelingOperation::Chamfer(Chamfer {
                target: ChamferTarget::Edges(edges),
                ..
            }),
            _,
        ) => on_edge(NameTag::ChamferFace, edges)?,
        // An offset wall moves along its normal by the thickness.
        (ModelingOperation::Shell(_), _) => {
            let (triangles, _) = largest_face(mesh, step, &NameTag::ShellInnerFace)?;
            let (at, normal) = middle(&triangles)?;
            HandleShape::Arrow {
                zero: at - normal * value as f32,
                direction: normal,
            }
        }
        _ => return None,
    };
    Some(ValueHandle {
        step,
        number,
        value,
        shape,
    })
}

/// The triangles of the largest face `step` made with `tag`, and the face's first parent.
fn largest_face<'a>(
    mesh: &'a RichMesh,
    step: Uuid,
    tag: &NameTag,
) -> Option<(Vec<[Vec3; 3]>, Option<&'a TopoName>)> {
    let area = |t: &[Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).length();
    mesh.faces
        .iter()
        .filter(|f| f.name.step == step && f.name.tag == *tag)
        .map(|f| {
            let triangles: Vec<[Vec3; 3]> = mesh.mesh.indices[f.start..f.start + f.count]
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| t.map(|i| mesh.mesh.vertices[i as usize].pos))
                .collect();
            (triangles, f.name.parents.first())
        })
        .max_by(|(a, _), (b, _)| {
            let total = |ts: &[[Vec3; 3]]| ts.iter().map(area).sum::<f32>();
            total(a).total_cmp(&total(b))
        })
}

fn center(t: &[Vec3; 3]) -> Vec3 {
    (t[0] + t[1] + t[2]) / 3.0
}

fn normal(t: &[Vec3; 3]) -> Option<Vec3> {
    (t[1] - t[0]).cross(t[2] - t[0]).try_normalize()
}

/// The triangle center nearest the middle of `triangles`, and the outward normal there.
fn middle(triangles: &[[Vec3; 3]]) -> Option<(Vec3, Vec3)> {
    #[allow(clippy::cast_precision_loss, reason = "a face has few triangles")]
    let mean = triangles.iter().map(center).sum::<Vec3>() / triangles.len().max(1) as f32;
    let nearest = triangles.iter().min_by(|a, b| {
        center(a)
            .distance(mean)
            .total_cmp(&center(b).distance(mean))
    })?;
    Some((center(nearest), normal(nearest)?))
}

/// The point of `triangles` nearest `p`.
fn nearest_point(triangles: &[[Vec3; 3]], p: Vec3) -> Option<Vec3> {
    let on_segment = |a: Vec3, b: Vec3| {
        let along = (p - a).dot(b - a) / (b - a).length_squared().max(f32::EPSILON);
        a + (b - a) * along.clamp(0.0, 1.0)
    };
    triangles
        .iter()
        .filter_map(|t| {
            let n = normal(t)?;
            let foot = p - n * n.dot(p - t[0]);
            let inside = (0..3).all(|i| {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                (b - a).cross(foot - a).dot(n) >= 0.0
            });
            if inside {
                return Some(foot);
            }
            (0..3)
                .map(|i| on_segment(t[i], t[(i + 1) % 3]))
                .min_by(|a, b| a.distance(p).total_cmp(&b.distance(p)))
        })
        .min_by(|a, b| a.distance(p).total_cmp(&b.distance(p)))
}

impl ValueHandle {
    /// Where the arrow starts or the knob sits at `value`.
    #[must_use]
    pub fn at(&self, value: f64) -> Vec3 {
        match self.shape {
            HandleShape::Arrow { zero, direction } => zero + direction * value as f32,
            HandleShape::Arc { center, axis, from } => {
                let turn = Quat::from_axis_angle(axis.normalize(), (value as f32).to_radians());
                center + turn * (from - center)
            }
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
        match self.shape {
            HandleShape::Arrow { direction, .. } => {
                let unit = direction.try_normalize()?;
                if unit.dot(view).abs() >= 0.97 {
                    return None;
                }
                let pointing = if value < 0.0 { -unit } else { unit };
                let px = camera.world_per_pixel_at(at, bounds.height);
                Some(vec![
                    at,
                    at + pointing * ARROW_PX * px,
                    at + pointing * (ARROW_PX + ARROW_HEAD_PX) * px,
                ])
            }
            HandleShape::Arc { axis, .. } => {
                if axis.try_normalize()?.dot(view).abs() <= 0.15 {
                    return None;
                }
                #[allow(clippy::cast_sign_loss, reason = "a positive count of steps")]
                let steps = (value.abs() / 5.0).ceil().max(2.0) as u32;
                Some(
                    (0..=steps)
                        .map(|k| self.at(value * f64::from(k) / f64::from(steps)))
                        .collect(),
                )
            }
        }
    }

    /// Whether `cursor` grabs the arrow or the knob.
    #[must_use]
    pub fn grabs(&self, camera: &Camera, bounds: iced::Rectangle, cursor: iced::Point) -> bool {
        let cursor = glam::Vec2::new(cursor.x, cursor.y);
        let Some(line) = self.outline(self.value, camera, bounds) else {
            return false;
        };
        match self.shape {
            HandleShape::Arrow { .. } => line
                .iter()
                .map(|p| to_screen(camera, bounds, *p))
                .collect::<Option<Vec<_>>>()
                .is_some_and(|points| {
                    points
                        .windows(2)
                        .any(|pair| segment_distance(cursor, pair[0], pair[1]) <= GRAB_PX)
                }),
            HandleShape::Arc { .. } => to_screen(camera, bounds, self.at(self.value))
                .is_some_and(|knob| knob.distance(cursor) <= KNOB_PX + GRAB_PX),
        }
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
}

impl ValueDrag {
    #[must_use]
    pub fn new(
        handle: ValueHandle,
        camera: &Camera,
        bounds: iced::Rectangle,
        cursor: iced::Point,
    ) -> Self {
        Self {
            handle,
            press: screen_ray(camera, cursor, bounds),
            value: handle.value,
            moved: false,
            turned: 0.0,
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
        let start = self.handle.value;
        let value = match self.handle.shape {
            HandleShape::Arrow { direction, .. } => {
                let at = self.handle.at(start);
                let unit = direction.try_normalize()?;
                let moved = along_axis(&ray, at, unit)? - along_axis(&self.press, at, unit)?;
                snapped(
                    start + f64::from(moved / direction.length()),
                    LENGTH_STEP_MM,
                    fine,
                )
            }
            HandleShape::Arc { center, axis, from } => {
                let axis = axis.try_normalize()?;
                let hub = center + axis * axis.dot(from - center);
                let from = on_plane(&self.press, hub, axis)? - hub;
                let to = on_plane(&ray, hub, axis)? - hub;
                let wrapped = f64::from(axis.dot(from.cross(to)).atan2(from.dot(to))).to_degrees();
                self.turned += (wrapped - self.turned + 180.0).rem_euclid(360.0) - 180.0;
                snapped(start + self.turned, ANGLE_STEP_DEG, fine)
            }
        };
        if !self.handle.number.accepts(value) {
            return None;
        }
        self.value = value;
        let first = !self.moved || previous.is_some_and(|p| p.first);
        self.moved = true;
        Some(ValueDragged {
            step: self.handle.step,
            number: self.handle.number,
            value,
            first,
        })
    }
}

fn snapped(value: f64, step: f64, fine: bool) -> f64 {
    if fine {
        value
    } else {
        (value / step).round() * step
    }
}

/// Starts a handle drag when the press hits the handle.
pub(super) fn grab_value_handle(
    state: &mut ModelingViewportState,
    bounds: iced::Rectangle,
) -> bool {
    let Some(handle) = state.value_handle else {
        return false;
    };
    let cursor = state.cursor_position;
    if !handle.grabs(&state.camera, bounds, cursor) {
        return false;
    }
    state.value_drag = Some(ValueDrag::new(handle, &state.camera, bounds, cursor));
    // The press belongs to the handle, so its release neither picks nor pans.
    state.press_position = None;
    state.dragging = false;
    true
}

/// Moves the dragged handle to `position`, or updates whether it is hovered.
/// Returns whether the handle took the move.
pub(super) fn drag_value_handle(
    state: &mut ModelingViewportState,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> bool {
    if let Some(mut drag) = state.value_drag.take() {
        let fine = state.modifiers.shift();
        if let Some(dragged) =
            drag.update(&state.camera, bounds, position, fine, state.value_dragged)
        {
            state.value_dragged = Some(dragged);
        }
        state.value_handle_hover = true;
        state.value_drag = Some(drag);
        return true;
    }
    state.value_handle_hover = !state.l_button_pressed
        && !state.r_button_pressed
        && state
            .value_handle
            .is_some_and(|h| h.grabs(&state.camera, bounds, position));
    false
}
