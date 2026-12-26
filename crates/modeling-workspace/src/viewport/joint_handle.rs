//! The handles of an assembly part that moves by a joint: a turn arc with a knob about the
//! joint axis and an arrow along it, for the motion the joint leaves.

use super::camera::Camera;
use super::manipulator::{segment_distance, view_direction, ARROW_HEAD_PX, ARROW_PX, CENTER_PX};
use super::part_drag::{PartDrag, PartMotion};
use super::sketch_picks::to_screen;
use super::state::ModelingViewportState;
use glam::Vec3;
use uuid::Uuid;

/// Radius of the turn arc on screen.
pub const TURN_PX: f32 = 50.0;
/// Radius of the knob at the end of the turn arc on screen.
pub const KNOB_PX: f32 = 7.0;
/// Where the slide arrow of a selected part starts on screen, just clear of the joint origin.
pub const SLIDE_FROM_PX: f32 = CENTER_PX * 1.5;
const TURN_SPAN: f32 = std::f32::consts::FRAC_PI_3 * 2.0;
const ARC_STEPS: u16 = 16;

/// The part showing its joint handles, set by the application.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointHandles {
    pub instance: Uuid,
    /// How the joint moves the part, handles show only for [`PartMotion::Joint`].
    pub motion: PartMotion,
    /// Screen distance from the joint origin at which the slide arrow starts.
    pub slide_from_px: f32,
}

/// A grabbable joint handle, each driving only its own motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JointHandle {
    Turn,
    Slide,
}

/// The turn arc, and its knob turned by `turned` radians.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnArc {
    pub arc: Vec<Vec3>,
    pub knob: Vec3,
}

#[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
fn axis(motion: &PartMotion) -> Option<(Vec3, Vec3, bool, bool)> {
    let PartMotion::Joint {
        axis,
        turns,
        slides,
        ..
    } = motion
    else {
        return None;
    };
    let origin = axis.translation.vector;
    let z = axis.rotation * nalgebra::Vector3::z();
    Some((
        Vec3::new(origin.x as f32, origin.y as f32, origin.z as f32),
        Vec3::new(z.x as f32, z.y as f32, z.z as f32).try_normalize()?,
        *turns,
        *slides,
    ))
}

impl JointHandles {
    /// The arc about the joint axis that hangs below it on screen, `None` for a joint that doesn't turn.
    #[must_use]
    pub fn turn_arc(
        &self,
        camera: &Camera,
        bounds: iced::Rectangle,
        scale: f32,
        turned: f32,
    ) -> Option<TurnArc> {
        let (origin, z, turns, _) = axis(&self.motion)?;
        if !turns {
            return None;
        }
        let across = |v: Vec3| (v - z * v.dot(z)).try_normalize();
        let middle = across(-camera.up())
            .or_else(|| across(-camera.front()))
            .unwrap_or_else(|| z.any_orthonormal_vector());
        let side = z.cross(middle);
        let radius = TURN_PX * scale * camera.world_per_pixel_at(origin, bounds.height);
        let at = |angle: f32| {
            let (sin, cos) = angle.sin_cos();
            origin + (middle * cos + side * sin) * radius
        };
        let arc = (0..=ARC_STEPS)
            .map(|k| at((f32::from(k) / f32::from(ARC_STEPS) - 0.5) * TURN_SPAN))
            .collect();
        Some(TurnArc {
            arc,
            knob: at(TURN_SPAN / 2.0 + turned),
        })
    }

    /// The arrow along the joint axis, ending in its head's base and tip, `None` for a joint that
    /// doesn't slide or an axis pointing at the viewer.
    #[must_use]
    pub fn slide_arrow(
        &self,
        camera: &Camera,
        bounds: iced::Rectangle,
        scale: f32,
    ) -> Option<[Vec3; 3]> {
        let (origin, z, _, slides) = axis(&self.motion)?;
        if !slides || z.dot(view_direction(camera, bounds, origin)).abs() >= 0.97 {
            return None;
        }
        let unit = scale * camera.world_per_pixel_at(origin, bounds.height);
        let base = self.slide_from_px + ARROW_PX - SLIDE_FROM_PX;
        Some([
            origin + z * self.slide_from_px * unit,
            origin + z * base * unit,
            origin + z * (base + ARROW_HEAD_PX) * unit,
        ])
    }

    /// The handle within `grab_px` of `cursor`, the nearer one when both are, and the world point it grabs.
    #[must_use]
    pub fn handle_at(
        &self,
        camera: &Camera,
        bounds: iced::Rectangle,
        cursor: iced::Point,
        grab_px: f32,
        scale: f32,
    ) -> Option<(JointHandle, Vec3)> {
        let cursor = glam::Vec2::new(cursor.x, cursor.y);
        let screen = |p: Vec3| to_screen(camera, bounds, p);
        let nearest = |line: &[Vec3]| -> Option<(f32, Vec3)> {
            let points: Vec<glam::Vec2> = line.iter().map(|p| screen(*p)).collect::<Option<_>>()?;
            points
                .windows(2)
                .zip(line.windows(2))
                .map(|(flat, world)| {
                    let ab = flat[1] - flat[0];
                    let along = if ab.length_squared() < 1e-9 {
                        0.0
                    } else {
                        ((cursor - flat[0]).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
                    };
                    (
                        segment_distance(cursor, flat[0], flat[1]),
                        world[0].lerp(world[1], along),
                    )
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        };
        let turn = self.turn_arc(camera, bounds, scale, 0.0).and_then(|turn| {
            let knob = screen(turn.knob)
                .map(|at| KNOB_PX.mul_add(-scale, at.distance(cursor)).max(0.0))
                .map(|distance| (distance, turn.knob));
            [nearest(&turn.arc), knob]
                .into_iter()
                .flatten()
                .min_by(|a, b| a.0.total_cmp(&b.0))
        });
        let slide = self
            .slide_arrow(camera, bounds, scale)
            .and_then(|line| nearest(&line))
            .and_then(|(distance, _)| Some((distance, axis(&self.motion)?.0)));
        [
            turn.map(|(d, at)| (d, JointHandle::Turn, at)),
            slide.map(|(d, at)| (d, JointHandle::Slide, at)),
        ]
        .into_iter()
        .flatten()
        .filter(|(distance, ..)| *distance <= grab_px)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, handle, at)| (handle, at))
    }
}

/// Which way a part moves while the motion link in work runs, set by the application. It takes no
/// clicks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WayArrow {
    /// The middle of the part, for a turn on its axis.
    pub at: Vec3,
    /// The way the part slides, or the axis it turns about against the clock.
    pub along: Vec3,
    pub turns: bool,
    /// Radius of the arc or half the length of the arrow in the model, as far as it fits the screen.
    pub reach: f32,
    /// Where the other part's arrow passes nearest, which the head of a turn stays clear of.
    pub clear_of: Option<Vec3>,
}

/// The least and the largest reach of a [`WayArrow`] on screen.
const WAY_PX: [f32; 2] = [28.0, 80.0];
/// Far enough round that without another arrow the head lies at the near side, where it points
/// sideways.
const WAY_SPAN: f32 = std::f32::consts::FRAC_PI_6 * 9.0;
/// Length of the head, long enough to tell its tip from its other corners.
const WAY_HEAD_PX: f32 = 18.0;

impl WayArrow {
    /// The point of the line this arrow slides along nearest to `at`, its middle for a turn.
    #[must_use]
    pub fn nearest_to(&self, at: Vec3) -> Vec3 {
        if self.turns {
            self.at
        } else {
            self.at + self.along * (at - self.at).dot(self.along)
        }
    }

    /// The line of the arrow, from its tail to the base of its head, and the head's tip. `None`
    /// for a slide that points at the viewer.
    #[must_use]
    pub fn line(&self, camera: &Camera, bounds: iced::Rectangle) -> Option<(Vec<Vec3>, Vec3)> {
        let along = self.along.try_normalize()?;
        let pixel = camera.world_per_pixel_at(self.at, bounds.height);
        let reach = self.reach.clamp(WAY_PX[0] * pixel, WAY_PX[1] * pixel);
        let head = WAY_HEAD_PX * pixel;
        if !self.turns {
            if along.dot(view_direction(camera, bounds, self.at)).abs() >= 0.97 {
                return None;
            }
            let base = self.at + along * (reach - head);
            return Some((vec![self.at - along * reach, base], base + along * head));
        }
        let across = |v: Vec3| (v - along * v.dot(along)).try_normalize();
        // Halfway into the head the arc runs straight on, so the head follows its bend.
        let bend = WAY_SPAN / 2.0 + head / reach / 2.0;
        let away = self.clear_of.and_then(|other| across(self.at - other));
        let middle = away
            .map(|away| away * bend.cos() - along.cross(away) * bend.sin())
            .or_else(|| across(camera.up()))
            .or_else(|| across(camera.front()))
            .unwrap_or_else(|| along.any_orthonormal_vector());
        let side = along.cross(middle);
        let at = |angle: f32| {
            let (sin, cos) = angle.sin_cos();
            self.at + (middle * cos + side * sin) * reach
        };
        let line: Vec<Vec3> = (0..=2 * ARC_STEPS)
            .map(|k| at((f32::from(k) / f32::from(2 * ARC_STEPS) - 0.5) * WAY_SPAN))
            .collect();
        let onward = side * bend.cos() - middle * bend.sin();
        let tip = at(WAY_SPAN / 2.0) + onward * head;
        Some((line, tip))
    }
}

/// Starts a part drag of the handle within grab reach of the press, leaving the part only that handle's motion.
pub(super) fn grab_joint_handle(
    state: &mut ModelingViewportState,
    bounds: iced::Rectangle,
    touch: bool,
) -> bool {
    let Some(handles) = state.inbox.joint_handles else {
        return false;
    };
    let cursor = state.view.cursor_position;
    let scale = state.handle_scale();
    let Some((handle, grab)) = handles.handle_at(
        &state.view.camera,
        bounds,
        cursor,
        state.grab_px(touch),
        scale,
    ) else {
        return false;
    };
    let mut drag = PartDrag::new(
        vec![handles.instance],
        handles.motion,
        grab,
        &state.view.camera,
        bounds,
        cursor,
        touch,
    );
    drag.handle = Some(handle);
    state.tools.part_drag = Some(drag);
    // The press belongs to the handle, so its release neither picks nor pans.
    state.view.press_position = None;
    state.view.dragging = false;
    true
}

/// Notes the joint handle under `position` for its highlight.
pub(super) fn hover_joint_handle(
    state: &mut ModelingViewportState,
    position: iced::Point,
    bounds: iced::Rectangle,
) {
    state.tools.joint_handle_hover = state.inbox.joint_handles.and_then(|handles| {
        let grab = state.grab_px(false);
        handles
            .handle_at(
                &state.view.camera,
                bounds,
                position,
                grab,
                state.handle_scale(),
            )
            .map(|(handle, _)| handle)
    });
}
