//! Snap triads and the joint axis drawn over the viewport.

use crate::dialogs::{axis_color, axis_index};
use crate::drag::across_motion;
use crate::joints::{kind_label, SnapField};
use crate::placed::PlacedAssembly;
use crate::{AssemblyWorkspace, Message, ViewCx};
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, Limits};

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{mouse, Color, Point, Rectangle, Renderer, Theme, Vector};
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::joint_handle::{self, JointHandle, JointHandles};
use modeling_workspace::viewport::part_drag::{AcrossMotion, PartMotion};
use modeling_workspace::viewport::state::ModelingViewportState;
use nalgebra::{Isometry3, Point3, Translation3, Vector3};
use uuid::Uuid;

/// Length of the hovered candidate's triad axes on screen.
const HOVER_TRIAD_PX: f32 = 40.0;
/// Length of a picked snap's triad axes on screen.
const PICKED_TRIAD_PX: f32 = 24.0;
/// Half the length of the joint axis line on screen.
const AXIS_PX: f32 = 70.0;
/// Radius of the turn arrow around the joint axis on screen.
const TURN_PX: f32 = 16.0;
/// Where the offset arrow of the joint dialog starts on screen, clear of the triads and the turn arrow.
pub const OFFSET_FROM_PX: f32 = PICKED_TRIAD_PX + 8.0;
/// Half the size of the plus past the offset arrow's tip on screen.
const PLUS_PX: f32 = 6.0;
/// Radius of the arc between the angle limits on screen.
const LIMIT_PX: f32 = 44.0;
/// Half the length of a limit's tick on screen.
const TICK_PX: f32 = 7.0;
/// How far the arc of a single angle limit reaches toward the free side.
const OPEN_LIMIT_DEG: f64 = 40.0;
/// How far a limit line of a Planar joint reaches past the part on a side without a limit on screen.
const OPEN_LIMIT_PX: f32 = 40.0;
/// Half the length of a Planar joint's arrows across its axis on screen.
const ACROSS_PX: f32 = 40.0;
/// Gap between a joint handle's turn arc and the arc of the limits outside it on screen.
const HANDLE_GAP_PX: f32 = 14.0;

/// Screen lines of the overlay, each with its color and width.
#[derive(Debug, Default)]
struct Lines(Vec<(Vec<Point>, Color, f32)>);

impl<M> canvas::Program<M> for Lines {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let origin = Vector::new(bounds.x, bounds.y);
        for halo in [true, false] {
            for (points, color, width) in &self.0 {
                let path = Path::new(|b| {
                    if let Some(first) = points.first() {
                        b.move_to(*first - origin);
                    }
                    for p in points.iter().skip(1) {
                        b.line_to(*p - origin);
                    }
                });
                let stroke = if halo {
                    Stroke::default()
                        .with_color(icara::theme::INVERSE_INK)
                        .with_width(width + 2.5)
                } else {
                    Stroke::default().with_color(*color).with_width(*width)
                };
                frame.stroke(&path, stroke);
            }
        }
        vec![frame.into_geometry()]
    }
}

/// Projects world points onto the screen of one view.
struct Projector<'a> {
    camera: &'a Camera,
    bounds: Rectangle,
}

impl Projector<'_> {
    fn screen(&self, at: Point3<f64>) -> Option<Point> {
        self.camera.world_to_screen([at.x, at.y, at.z], self.bounds)
    }

    /// World length of `px` screen pixels at `at`.
    fn world_per(&self, at: Point3<f64>, px: f32) -> f64 {
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let at = glam::Vec3::new(at.x as f32, at.y as f32, at.z as f32);
        f64::from(px * self.camera.world_per_pixel_at(at, self.bounds.height))
    }

    fn triad(&self, frame: &Isometry3<f64>, px: f32, lines: &mut Lines) {
        let origin = Point3::from(frame.translation.vector);
        let length = self.world_per(origin, px);
        let Some(start) = self.screen(origin) else {
            return;
        };
        for (i, axis) in [Vector3::x(), Vector3::y(), Vector3::z()]
            .iter()
            .enumerate()
        {
            if let Some(end) = self.screen(origin + frame.rotation * axis * length) {
                let width = if i == 2 { 3.5 } else { 2.0 };
                lines.0.push((vec![start, end], axis_color(i), width));
            }
        }
    }

    /// The joint axis through `frame` along its Z, with arrows for the motion it leaves. With
    /// the `slide` arrow of the joint handles on it, the axis ends where that arrow starts and a
    /// plus marks the arrow's tip.
    fn joint_axis(
        &self,
        frame: &Isometry3<f64>,
        (turns, slides): (bool, bool),
        slide: Option<[glam::Vec3; 3]>,
        lines: &mut Lines,
    ) {
        let origin = Point3::from(frame.translation.vector);
        let along = frame.rotation * Vector3::z();
        let length = self.world_per(origin, AXIS_PX);
        let point = |p: glam::Vec3| self.screen(Point3::new(p.x.into(), p.y.into(), p.z.into()));
        let ahead = match slide {
            Some([start, ..]) => point(start),
            None => self.screen(origin + along * length),
        };
        let (Some(back), Some(ahead)) = (self.screen(origin - along * length), ahead) else {
            return;
        };
        let accent = icara::theme::ACCENT;
        lines.0.push((vec![back, ahead], accent, 2.0));
        if let Some((base, tip)) =
            slide.and_then(|[_, base, tip]| Some((point(base)?, point(tip)?)))
        {
            let d = tip - base;
            let unit = Vector::new(d.x, d.y) * (1.0 / d.x.hypot(d.y).max(f32::EPSILON));
            let center = tip + unit * (PLUS_PX * 2.0);
            for (dx, dy) in [(PLUS_PX, 0.0), (0.0, PLUS_PX)] {
                let half = Vector::new(dx, dy);
                lines
                    .0
                    .push((vec![center - half, center + half], accent, 2.0));
            }
        } else if slides {
            for (tip, from) in [(back, ahead), (ahead, back)] {
                lines.0.push((arrow_head(from, tip), accent, 2.0));
            }
        }
        if turns {
            let radius = self.world_per(origin, TURN_PX);
            let across = frame.rotation * Vector3::x() * radius;
            let beside = frame.rotation * Vector3::y() * radius;
            let arc: Vec<Point> = (0..=24)
                .filter_map(|i| {
                    let turn = f64::from(i) / 24.0 * std::f64::consts::PI * 1.5;
                    self.screen(origin + across * turn.cos() + beside * turn.sin())
                })
                .collect();
            if arc.len() > 2 {
                let head = arrow_head(arc[arc.len() - 3], arc[arc.len() - 1]);
                lines.0.push((arc, accent, 2.0));
                lines.0.push((head, accent, 2.0));
            }
        }
    }

    /// Double arrows from the origin of `frame` along the two directions `across` a joint's axis a
    /// part slides in.
    fn across_arrows(
        &self,
        frame: &Isometry3<f64>,
        across: Option<[Vector3<f64>; 2]>,
        lines: &mut Lines,
    ) {
        let at = Point3::from(frame.translation.vector);
        let length = self.world_per(at, ACROSS_PX);
        for direction in across.into_iter().flatten() {
            let (Some(back), Some(ahead)) = (
                self.screen(at - direction * length),
                self.screen(at + direction * length),
            ) else {
                continue;
            };
            let accent = icara::theme::ACCENT;
            lines.0.push((vec![back, ahead], accent, 2.0));
            for (tip, from) in [(back, ahead), (ahead, back)] {
                lines.0.push((arrow_head(from, tip), accent, 2.0));
            }
        }
    }

    /// A line in the plane across the joint axis at each limit of the offsets `motion` starts
    /// from, around `zero` where both are 0, those the part stands at in accent.
    fn across_limits(&self, zero: Point3<f64>, motion: &AcrossMotion, lines: &mut Lines) {
        let open = self.world_per(zero, OPEN_LIMIT_PX);
        // An end without a limit reaches past the part.
        let ends = [0, 1].map(|i| {
            let ([low, high], at) = (motion.ranges[i], motion.offsets[i]);
            let end = |limit: f64, past: f64| if limit.is_finite() { limit } else { past };
            [end(low, at.min(high) - open), end(high, at.max(low) + open)]
        });
        let at = |i: usize, value: f64, along: f64| {
            let shift = motion.directions[i] * value + motion.directions[1 - i] * along;
            self.screen(zero + shift)
        };
        for i in [0, 1] {
            for bound in motion.ranges[i].into_iter().filter(|b| b.is_finite()) {
                let line: Vec<Point> = (ends[1 - i].into_iter())
                    .filter_map(|along| at(i, bound, along))
                    .collect();
                if line.len() == 2 {
                    let color = reached(bound, motion.offsets[i]);
                    lines.0.push((line, color, 2.0));
                }
            }
        }
    }

    /// The axis `held` of the part a Ball joint about `center` holds still, the axis `moving` of
    /// the part it turns and the circle its tip stays in at the `most` degrees it tilts, in
    /// accent once it stands at `tilt_deg` there.
    fn tilt_limit(
        &self,
        center: Point3<f64>,
        [held, moving]: [Vector3<f64>; 2],
        most: Option<f64>,
        tilt_deg: f64,
        lines: &mut Lines,
    ) {
        let length = self.world_per(center, AXIS_PX);
        let mut line = |to: Vector3<f64>, color| {
            if let (Some(from), Some(to)) = (self.screen(center), self.screen(center + to * length))
            {
                lines.0.push((vec![from, to], color, 1.5));
            }
        };
        line(held, icara::theme::INK);
        line(moving, icara::theme::ACCENT);
        let Some(most) = most else {
            return;
        };
        let (sin, cos) = most.to_radians().sin_cos();
        let aside = [Vector3::x(), Vector3::y()]
            .map(|v| held.cross(&v))
            .into_iter()
            .max_by(|a, b| a.norm().total_cmp(&b.norm()))
            .map_or_else(Vector3::zeros, |v| v.normalize());
        let ahead = held.cross(&aside);
        let circle: Vec<Point> = (0..=48)
            .filter_map(|i| {
                let (y, x) = (f64::from(i) / 48.0 * std::f64::consts::TAU).sin_cos();
                let tip = held * cos + (aside * x + ahead * y) * sin;
                self.screen(center + tip * length)
            })
            .collect();
        if circle.len() > 1 {
            lines.0.push((circle, reached(most, tilt_deg), 2.0));
        }
    }

    /// The angle limits `radius_px` around the joint axis of `frame`, from its X about its Z, and the current `angle_deg`.
    fn angle_limits(
        &self,
        frame: &Isometry3<f64>,
        limits: Limits,
        angle_deg: f64,
        radius_px: f32,
        lines: &mut Lines,
    ) {
        let origin = Point3::from(frame.translation.vector);
        let radius = self.world_per(origin, radius_px);
        let tick = self.world_per(origin, TICK_PX);
        let (x, y) = (frame.rotation * Vector3::x(), frame.rotation * Vector3::y());
        let toward = |deg: f64| x * deg.to_radians().cos() + y * deg.to_radians().sin();
        let (from, to) = match (limits.min, limits.max) {
            (None, None) => return,
            (Some(min), Some(max)) => (min, max.min(min + 360.0)),
            (Some(min), None) => (min, min + OPEN_LIMIT_DEG),
            (None, Some(max)) => (max - OPEN_LIMIT_DEG, max),
        };
        let accent = icara::theme::ACCENT;
        let ink = icara::theme::INK;
        let arc: Vec<Point> = (0..=48)
            .filter_map(|i| {
                let deg = (to - from).mul_add(f64::from(i) / 48.0, from);
                self.screen(origin + toward(deg) * radius)
            })
            .collect();
        if arc.len() > 1 {
            lines.0.push((arc, ink, 1.5));
        }
        for bound in [limits.min, limits.max].into_iter().flatten() {
            let along = toward(bound);
            if let (Some(inner), Some(outer)) = (
                self.screen(origin + along * (radius - tick)),
                self.screen(origin + along * (radius + tick)),
            ) {
                lines
                    .0
                    .push((vec![inner, outer], reached(bound, angle_deg), 2.5));
            }
        }
        if let (Some(center), Some(tip)) = (
            self.screen(origin),
            self.screen(origin + toward(angle_deg) * radius),
        ) {
            lines.0.push((vec![center, tip], accent, 1.5));
        }
    }

    /// A bar across the axis of `frame` at each offset limit along its Z, the one at `offset` in accent.
    fn offset_limits(
        &self,
        frame: &Isometry3<f64>,
        limits: Limits,
        offset: f64,
        lines: &mut Lines,
    ) {
        let along = frame.rotation * Vector3::z();
        let at = |offset: f64| Point3::from(frame.translation.vector + along * offset);
        let ends: Vec<(Point, f64)> = [limits.min, limits.max]
            .into_iter()
            .flatten()
            .filter_map(|bound| Some((self.screen(at(bound))?, bound)))
            .collect();
        let (Some(start), Some(end)) = (self.screen(at(0.0)), self.screen(at(1.0))) else {
            return;
        };
        let d = end - start;
        let length = d.x.hypot(d.y);
        if length < f32::EPSILON {
            return;
        }
        let across = Vector::new(-d.y / length * TICK_PX, d.x / length * TICK_PX);
        if let [(first, _), (last, _)] = ends[..] {
            lines.0.push((vec![first, last], icara::theme::INK, 1.5));
        }
        for (end, bound) in ends {
            lines.0.push((
                vec![end - across, end + across],
                reached(bound, offset),
                2.5,
            ));
        }
    }
}

/// The color of a limit mark at `bound`: accent once the joint sits at it.
fn reached(bound: f64, value: f64) -> iced::Color {
    if (bound - value).abs() < 1e-9 {
        icara::theme::ACCENT
    } else {
        icara::theme::INK
    }
}

/// The two strokes of an arrowhead at `tip`, pointing away from `from`.
fn arrow_head(from: Point, tip: Point) -> Vec<Point> {
    let d = tip - from;
    let length = d.x.hypot(d.y).max(f32::EPSILON);
    let (ux, uy) = (d.x / length, d.y / length);
    let (back, side) = (8.0, 4.8);
    let base = Point::new(ux.mul_add(-back, tip.x), uy.mul_add(-back, tip.y));
    vec![
        Point::new(uy.mul_add(-side, base.x), ux.mul_add(side, base.y)),
        tip,
        Point::new(uy.mul_add(side, base.x), ux.mul_add(-side, base.y)),
    ]
}

/// The motions of a joint whose limits show.
#[derive(Clone, Copy)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "a joint leaves any of its motions apart from the others"
)]
struct Shown {
    turns: bool,
    slides: bool,
    across: bool,
    tilts: bool,
}

impl AssemblyWorkspace {
    /// The hovered snap's triad, the joint's snaps and axis, and the hovered joint row's snaps.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn snap_overlay<'a>(&self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let model = state.view.model.as_ref()?.0.clone();
        let projector = Projector {
            camera: &state.view.camera,
            bounds: cx.viewport.bounds(),
        };
        let mut lines = Lines::default();
        let slide_arrow = |shows: &dyn Fn(&JointHandles) -> bool| {
            let handles = state.inbox.joint_handles.filter(|h| shows(h))?;
            handles.slide_arrow(&state.view.camera, projector.bounds, state.handle_scale())
        };
        if self.field.is_some() {
            if let Some(frame) = state
                .view
                .hovered_snap_pick
                .as_ref()
                .and_then(|pick| pick.frame(&model))
            {
                projector.triad(&frame, HOVER_TRIAD_PX, &mut lines);
            }
        }
        let joint = Self::draft_joint(cx).cloned().or_else(|| {
            self.hovered_joint
                .and_then(|id| Self::assembly(cx).joint(id).cloned())
        });
        if let Some(joint) = &joint {
            for field in [SnapField::First, SnapField::Second] {
                if let Some(frame) = field.snap(joint).and_then(|snap| snap.frame(&model)) {
                    projector.triad(&frame, PICKED_TRIAD_PX, &mut lines);
                }
            }
            let second = joint.second.as_deref().and_then(|snap| snap.frame(&model));
            // The joint stays where the parts really stand, away from parts shown apart.
            let apart = self.built(cx).is_some_and(|built| {
                [joint.first.as_deref(), joint.second.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(|snap| built.is_apart(snap.instance))
            });
            if let (Some(_), Some(second), false) = (&joint.first, second, apart) {
                let frame = self
                    .built(cx)
                    .and_then(|built| built.joint_axis(joint.id))
                    .unwrap_or_else(|| {
                        second
                            * nalgebra::Translation3::from(Vector3::from(joint.offset))
                            * joint.axis_frame()
                    });
                let turns = joint.kind.turns() || joint.angle_deg != 0.0;
                let mut slide = slide_arrow(
                    &|h| matches!(h.motion, PartMotion::Joint { joint: j, .. } if j == joint.id),
                );
                // The arrow of a Ball's offset stays on the joint axis, which its part tilts off.
                if let Some(ball) = self.built(cx).and_then(|b| b.joint_ball(joint.id)) {
                    let slide = slide.take();
                    projector.joint_axis(&ball.slide_axis(), (false, false), slide, &mut lines);
                }
                projector.joint_axis(&frame, (turns, joint.kind.slides()), slide, &mut lines);
                let across = joint.kind.slides_across();
                let directions = self.built(cx).and_then(|b| b.joint_across(joint.id));
                projector.across_arrows(&frame, directions.filter(|_| across), &mut lines);
                let motion = Shown {
                    turns: joint.kind.turns(),
                    slides: joint.kind.slides(),
                    across,
                    tilts: joint.kind.swings(),
                };
                if let Some(edited) = self.edited(cx) {
                    let placed = (&edited, joint.id);
                    self.joint_limits(cx, &projector, placed, joint, motion, LIMIT_PX, &mut lines);
                }
            }
        }
        self.dragged_axis(cx, &projector, joint.as_ref(), &mut lines);
        (!lines.0.is_empty()).then(|| {
            canvas::Canvas::new(lines)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into()
        })
    }
}

impl AssemblyWorkspace {
    /// The axis the live part drag turns and slides about, with its limits unless those of the
    /// `shown` joint are the same.
    fn dragged_axis(
        &self,
        cx: &ViewCx<'_>,
        projector: &Projector<'_>,
        shown: Option<&Joint>,
        lines: &mut Lines,
    ) {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        let dragged = (state.tools.part_drag.as_ref())
            .and_then(|drag| Some((drag, self.moving_part(cx, &drag.path)?)));
        let Some((drag, moving)) = dragged else {
            return;
        };
        let around = &moving.around;
        let of = |known| self.joint_at(cx, &moving.way, &around.built, known);
        let (Freedom::Joint { joint: id, .. } | Freedom::Linkage { joint: id, .. }) =
            around.built.freedom(moving.part)
        else {
            return;
        };
        let kind = of(id).and_then(|at| Some(at.joint()?.kind));
        let Some((kind, axis)) = kind.zip(around.joint_axis(id)) else {
            return;
        };
        let (turns, slides) = match around.built.freedom(moving.part) {
            Freedom::Joint { turns, slides, .. } => (turns, slides),
            _ => (kind.turns(), kind.slides()),
        };
        let across = around.joint_across(id).filter(|_| kind.slides_across());
        projector.across_arrows(&axis, across, lines);
        let handles = (state.inbox.joint_handles).filter(|h| drag.path == [h.instance]);
        let slide = handles.and_then(|handles| {
            handles.slide_arrow(&state.view.camera, projector.bounds, state.handle_scale())
        });
        projector.joint_axis(&axis, (turns, slides), slide, lines);
        let Some(at) = of(id).filter(|_| shown.is_none_or(|j| j.id != id)) else {
            return;
        };
        if let Some(joint) = at.joint() {
            let across = drag.slides_across() || kind.slides_across() && drag.handle.is_none();
            let motion = Shown {
                turns: turns && drag.handle != Some(JointHandle::Slide) && !across,
                slides: slides && drag.handle != Some(JointHandle::Turn),
                across,
                tilts: kind.swings() && drag.handle.is_none(),
            };
            let radius = (joint_handle::TURN_PX + HANDLE_GAP_PX) * state.handle_scale();
            let placed = (&at.placed, at.known);
            self.joint_limits(cx, projector, placed, &joint, motion, radius, lines);
        }
    }

    /// The limits of `joint` of `placed` for the motion `shown`, drawn where the part it holds
    /// still sets them, at the angle, offsets and tilt it or its live drag has, the arc
    /// `radius_px` round. The build that moves it calls it `known`.
    #[allow(clippy::too_many_arguments)]
    fn joint_limits(
        &self,
        cx: &ViewCx<'_>,
        projector: &Projector<'_>,
        (placed, known): (&PlacedAssembly<'_>, Uuid),
        joint: &Joint,
        shown: Shown,
        radius_px: f32,
        lines: &mut Lines,
    ) {
        let built = &placed.built;
        let (angle_deg, offset, across, swing) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|state| {
                let drag = state.tools.part_drag.as_ref()?;
                matches!(drag.motion, PartMotion::Joint { joint: j, .. } if j == known).then(|| {
                    crate::drag::rolled(joint, drag).map_or(
                        (drag.angle_deg, drag.offset, drag.across, joint.swing),
                        |turn| (turn.angle_deg, drag.offset, drag.across, turn.swing),
                    )
                })
            })
            .or_else(|| {
                self.linkage_value(known)
                    .map(|own| (own.angle_deg, own.offset, own.across, own.swing))
            })
            .unwrap_or_else(|| {
                let offset = joint.offset[axis_index(joint.axis)];
                (joint.angle_deg, offset, joint.across(), joint.swing)
            });
        let joint = &Joint {
            swing,
            ..joint.clone()
        };
        let moved = built.joint_moves.iter().find(|(id, _)| *id == joint.id);
        let second_moves = moved
            .and_then(|(_, moved)| *moved)
            .zip(joint.second.as_deref())
            .map(|(moved, second)| moved == second.instance);
        let seated = built.seated.contains(&joint.id);
        let Some(frame) =
            second_moves.and_then(|second| joint.motion_frame(&built.model, second, seated))
        else {
            return;
        };
        let frame = placed.placement * frame;
        if shown.turns {
            let slid = if joint.kind.swings() { 0.0 } else { offset };
            let at = frame * Translation3::new(0.0, 0.0, slid);
            projector.angle_limits(&at, joint.limits.angle, angle_deg, radius_px, lines);
        }
        if shown.slides {
            projector.offset_limits(&frame, joint.limits.offset, offset, lines);
        }
        if let Some(directions) = placed.joint_across(joint.id).filter(|_| shown.across) {
            let motion = AcrossMotion {
                offsets: across,
                ..across_motion(joint, directions)
            };
            let plane = Point3::from(
                (frame * Translation3::new(0.0, 0.0, offset))
                    .translation
                    .vector,
            );
            // The frame of a joint that moves its first part goes through the snap it moved.
            let zero = if second_moves == Some(true) {
                plane
            } else {
                let stored = joint.across();
                plane - directions[0] * stored[0] - directions[1] * stored[1]
            };
            projector.across_limits(zero, &motion, lines);
        }
        let ball = placed.joint_ball(joint.id).filter(|_| shown.tilts);
        if let Some((ball, axis)) = ball.zip(placed.joint_axis(joint.id)) {
            let second = ball.frame.rotation * Vector3::z();
            let first = axis.rotation * Vector3::z();
            let axes = if ball.reversed {
                [-first, second]
            } else {
                [second, first]
            };
            let center = Point3::from(ball.frame.translation.vector);
            let most = joint.limits.tilt;
            projector.tilt_limit(center, axes, most, swing.tilt_deg, lines);
        }
    }
}

/// How far right of and below the hovered snap its name sits on screen.
const SNAP_LABEL_PX: (f32, f32) = (14.0, 18.0);

impl AssemblyWorkspace {
    /// The name of the snap a click picks, beside it, so snaps a few pixels apart never look alike.
    pub(crate) fn snap_label<'a>(&self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        self.field?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let (point, _) = state.view.hovered_snap?;
        let at = state.view.camera.world_to_screen(
            [point.at.x.into(), point.at.y.into(), point.at.z.into()],
            cx.viewport.bounds(),
        )?;
        Some(
            iced::widget::container(icara::tip(kind_label(point.kind)))
                .padding(iced::Padding {
                    top: at.y + SNAP_LABEL_PX.1,
                    left: at.x + SNAP_LABEL_PX.0,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }
}

/// Side of the lock mark on a held part.
const LOCK_PX: f32 = 32.0;

impl AssemblyWorkspace {
    /// The part under a drag that pans, else the selected one, while it shows a lock mark, and what
    /// holds it. A part a joint turns or slides, or whose group a drag moves, shows none, nor does
    /// one whose model builds.
    pub(crate) fn held_part(&self, cx: &ViewCx<'_>) -> Option<(Uuid, String)> {
        let id = Self::held_press(cx).or_else(|| Self::selected_part(cx))?;
        let built = self.built(cx)?;
        let moves = match built.freedom(id) {
            Freedom::Joint { .. } | Freedom::Linkage { .. } => true,
            Freedom::Free { root } => root != id,
            Freedom::Held => false,
        };
        if Self::session(cx).hidden.contains(&id) || !self.parts_take_presses(cx) || moves {
            return None;
        }
        let reason = self.move_blocker(cx, id)?;
        (reason != crate::export::BUILDING).then_some((id, reason))
    }

    /// The part that can't move under the press of a drag that pans.
    fn held_press(cx: &ViewCx<'_>) -> Option<Uuid> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        state.tools.held_press
    }

    /// The lock mark on [`Self::held_part`], its tip naming what holds it, except while a drag pans.
    pub(crate) fn lock_mark<'a>(&self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let (_, reason) = self.held_part(cx)?;
        let at = self.lock_mark_at(cx)?;
        let mark = icara::icon_mark(icara::Icon::Lock, at.width);
        let mark = if Self::held_press(cx).is_some() {
            mark
        } else {
            icara::tooltip(mark, reason)
        };
        Some(
            iced::widget::container(mark)
                .padding(iced::Padding {
                    top: at.y,
                    left: at.x,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }

    /// Where the lock mark shows in the window.
    pub(crate) fn lock_mark_at(&self, cx: &ViewCx<'_>) -> Option<Rectangle> {
        let (id, _) = self.held_part(cx)?;
        let built = self.built(cx)?;
        let center = built
            .model
            .occurrences
            .iter()
            .find(|o| o.id == id)
            .map(|o| o.placement * Point3::from(self.part_middle(cx, id)))
            .or_else(|| {
                let placed = Self::assembly(cx).instance(id)?.placement.translation;
                Some(Point3::from(placed))
            })?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let at = state
            .view
            .camera
            .world_to_screen([center.x, center.y, center.z], cx.viewport.bounds())?;
        let side = LOCK_PX * state.handle_scale();
        let corner = Point::new((at.x - side / 2.0).max(0.0), (at.y - side / 2.0).max(0.0));
        Some(Rectangle::new(corner, iced::Size::new(side, side)))
    }
}
