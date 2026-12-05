//! Snap triads and the joint axis drawn over the viewport.

use crate::assembly::dialogs::axis_color;
use crate::assembly::joints::{kind_label, SnapField};
use crate::assembly::{AssemblyWorkspace, Message, ViewCx};
use assembly_module::freedom::Freedom;

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{mouse, Color, Point, Rectangle, Renderer, Theme, Vector};
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::joint_handle::JointHandles;
use modeling_workspace::viewport::part_drag::PartMotion;
use modeling_workspace::viewport::state::ModelingViewportState;
use nalgebra::{Isometry3, Point3, Vector3};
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

impl AssemblyWorkspace {
    /// The hovered snap's triad, the joint's snaps and axis, and the hovered joint row's snaps.
    pub(crate) fn snap_overlay<'a>(&self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let model = state.model.as_ref()?.0.clone();
        let projector = Projector {
            camera: &state.camera,
            bounds: cx.viewport.bounds(),
        };
        let mut lines = Lines::default();
        let slide_arrow = |shows: &dyn Fn(&JointHandles) -> bool| {
            let handles = state.joint_handles.filter(|h| shows(h))?;
            handles.slide_arrow(&state.camera, projector.bounds, state.handle_scale())
        };
        if self.field.is_some() {
            if let Some(frame) = state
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
        if let Some(joint) = joint {
            for field in [SnapField::First, SnapField::Second] {
                if let Some(frame) = field.snap(&joint).and_then(|snap| snap.frame(&model)) {
                    projector.triad(&frame, PICKED_TRIAD_PX, &mut lines);
                }
            }
            let second = joint.second.as_deref().and_then(|snap| snap.frame(&model));
            if let (Some(_), Some(second)) = (&joint.first, second) {
                let frame = self
                    .built(cx)
                    .and_then(|built| built.joint_axis(joint.id))
                    .unwrap_or_else(|| {
                        second
                            * nalgebra::Translation3::from(Vector3::from(joint.offset))
                            * joint.axis.from_z()
                    });
                let turns = joint.kind.turns() || joint.angle_deg != 0.0;
                let slide = slide_arrow(
                    &|h| matches!(h.motion, PartMotion::Joint { joint: j, .. } if j == joint.id),
                );
                projector.joint_axis(&frame, (turns, joint.kind.slides()), slide, &mut lines);
            }
        }
        if let (Some(drag), Some(built)) = (&state.part_drag, self.built(cx)) {
            if let Freedom::Joint {
                axis,
                turns,
                slides,
                ..
            } = built.freedom(drag.instance)
            {
                let slide = slide_arrow(&|h| h.instance == drag.instance);
                projector.joint_axis(&axis, (turns, slides), slide, &mut lines);
            }
        }
        (!lines.0.is_empty()).then(|| {
            canvas::Canvas::new(lines)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into()
        })
    }
}

/// How far right of and below the hovered snap its name sits on screen.
const SNAP_LABEL_PX: (f32, f32) = (14.0, 18.0);

impl AssemblyWorkspace {
    /// The name of the snap a click picks, beside it, so snaps a few pixels apart never look alike.
    pub(crate) fn snap_label<'a>(&self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        self.field?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let (point, _) = state.hovered_snap?;
        let at = state.camera.world_to_screen(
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
    /// The selected part while it shows a lock mark, and what holds it. A part a joint turns or
    /// slides, or whose group a drag moves, shows none.
    pub(crate) fn held_selection(&self, cx: &ViewCx<'_>) -> Option<(Uuid, String)> {
        let id = Self::selected_instance(cx)?;
        let built = self.built(cx)?;
        let moves = match built.freedom(id) {
            Freedom::Joint { .. } => true,
            Freedom::Free { root } => root != id,
            Freedom::Held => false,
        };
        if Self::session(cx).hidden.contains(&id) || !self.parts_take_presses(cx) || moves {
            return None;
        }
        Some((id, self.move_blocker(cx, id)?))
    }

    /// The lock mark on the selected part while nothing lets it move, its tip naming what holds it.
    pub(crate) fn lock_mark<'a>(&self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let (id, reason) = self.held_selection(cx)?;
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
            .camera
            .world_to_screen([center.x, center.y, center.z], cx.viewport.bounds())?;
        let side = LOCK_PX * state.handle_scale();
        Some(
            iced::widget::container(icara::tooltip(
                icara::icon_mark(icara::Icon::Lock, side),
                reason,
            ))
            .padding(iced::Padding {
                top: (at.y - side / 2.0).max(0.0),
                left: (at.x - side / 2.0).max(0.0),
                right: 0.0,
                bottom: 0.0,
            })
            .into(),
        )
    }
}
