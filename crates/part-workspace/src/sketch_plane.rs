//! Choosing the plane of a sketch draft by picking in the view.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::selection::{PickField, PLANE_PLACEHOLDER};
use crate::sketch::SketchMessage;

use modeling_module::operation::pattern::AxisRef;
use modeling_module::operation::point::PointRef;
use modeling_module::operation::sketch::{Plane, PlaneFrame, SketchChange, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::SessionChange;
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode, PointPick};

/// Why the view is offering planes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanePick {
    /// A new sketch has no plane yet.
    First,
    /// The sketch keeps its plane until another one is picked.
    Change,
}

/// A sketch plane on a planar model face, its origin at the face centroid.
pub fn face_plane(reference: TopoRef) -> SketchPlane {
    let origin_hint = reference.fingerprint.centroid;
    SketchPlane::Face {
        reference: Box::new(reference),
        frame_hint: PlaneFrame::new(origin_hint, [1.0, 0.0, 0.0]),
    }
}

/// `plane` as a sketch takes it: on a face, its origin is the world origin projected onto the face.
pub fn for_sketch(plane: SketchPlane) -> SketchPlane {
    match plane {
        SketchPlane::Face {
            reference,
            frame_hint,
        } => SketchPlane::Face {
            reference,
            frame_hint: PlaneFrame {
                origin_hint: [0.0; 3],
                ..frame_hint
            },
        },
        other => other,
    }
}

impl PartWorkspace {
    /// Offers origin planes, datums, and planar faces for the drafted sketch.
    pub(crate) fn start_plane_pick(&mut self, cx: &mut Cx<'_>, pick: PlanePick) {
        if !self.finish_dimension_edit(cx) {
            return;
        }
        self.plane_pick = Some(pick);
        let current = Self::draft(&cx.read())
            .filter(|_| pick == PlanePick::Change)
            .and_then(|d| match &d.item.operation {
                ModelingOperation::Sketch(sketch) => Some(sketch.plane.base().clone()),
                _ => None,
            });
        Self::commit(cx, |data, cb| {
            data.apply_session(SessionChange::LeaveSketch, cb);
            data.apply_session(SessionChange::SetDraftPreview(false), cb);
        });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Plane;
                s.tools.sketch_selection.clear();
                s.view.selected = Shared::default();
                s.view.selected_datums.clear();
                // The plane the sketch keeps shows until another one is picked.
                s.inbox.held_plane = match &current {
                    Some(SketchPlane::World(plane)) => Some(PlaneCandidate::World(*plane)),
                    Some(SketchPlane::Datum(id)) => Some(PlaneCandidate::Datum(*id)),
                    _ => None,
                };
                if let Some(SketchPlane::Face { reference, .. }) = &current {
                    s.view.selected.insert(crate::selection::to_pick(
                        reference,
                        modeling_module::topo::name::SubshapeKind::Face,
                    ));
                }
            });
    }

    /// Applies a plane clicked in the view.
    pub(crate) fn apply_plane_pick(&mut self, cx: &mut Cx<'_>) {
        let origin_planes = self.origin_planes && self.plane_pick.is_none();
        let Some(candidate) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let picked = s
                    .outbox
                    .take(|request| match request {
                        ViewRequest::PlanePicked(plane) => Some(plane.clone()),
                        _ => None,
                    })
                    .pop();
                if s.outbox.withdraw(|r| matches!(r, ViewRequest::PlaneMissed)) && origin_planes {
                    s.inbox.held_plane = None;
                }
                picked
            })
            .flatten()
        else {
            return;
        };
        if origin_planes {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.held_plane =
                        (s.inbox.held_plane.as_ref() != Some(&candidate)).then_some(candidate);
                });
            return;
        }
        let draft = Self::draft(&cx.read()).map(|d| d.item.id);
        let plane = match candidate {
            // A previewed draft shows its own datum and faces, which cannot be its inputs.
            PlaneCandidate::Datum(id) if Some(id) == draft => return,
            PlaneCandidate::Face(face) if Some(face.name.step) == draft => return,
            PlaneCandidate::World(plane) => SketchPlane::World(plane),
            PlaneCandidate::Datum(id) => SketchPlane::Datum(id),
            PlaneCandidate::Face(face) => {
                let face = face.reference();
                face_plane(self.place_pick(&cx.read(), &face).unwrap_or(face))
            }
        };
        if let Some(field) = self.active_field.filter(|f| {
            self.plane_pick.is_none() && (f.mode_is_plane() || *f == PickField::AlignTo)
        }) {
            self.set_plane_field(cx, field, plane);
            return;
        }
        self.choose_sketch_plane(cx, plane);
    }

    /// The built datum whose Design tree row is selected while no dialog is open.
    pub(crate) fn selected_datum(&self, cx: &ViewCx<'_>) -> Option<uuid::Uuid> {
        let id = self
            .selected_row(cx)
            .filter(|_| Self::draft(cx).is_none())?;
        Self::model_in_view(cx)
            .datum_frames
            .iter()
            .any(|(datum, _)| *datum == id)
            .then_some(id)
    }

    /// The built datum axis whose Design tree row is selected while no dialog is open.
    pub(crate) fn selected_datum_axis(&self, cx: &ViewCx<'_>) -> Option<uuid::Uuid> {
        let id = self
            .selected_row(cx)
            .filter(|_| Self::draft(cx).is_none())?;
        let model = Self::model_in_view(cx);
        let found = model.datum_axes.iter().any(|(datum, _)| *datum == id);
        found.then_some(id)
    }

    /// Whether a click on the Design tree row of `step` picks its datum as the plane, axis or point being picked.
    pub(crate) fn picks_datum_row(&self, cx: &ViewCx<'_>, step: uuid::Uuid) -> bool {
        let field = self.active_field.filter(|_| self.plane_pick.is_none());
        let axes = field.is_some_and(PickField::mode_is_axis);
        let points = field.is_some_and(PickField::mode_is_points);
        let planes =
            self.plane_pick.is_some() || axes || field.is_some_and(PickField::takes_plane_row);
        if !(planes || points) || Self::draft(cx).is_none_or(|d| d.item.id == step) {
            return false;
        }
        let model = Self::model_in_view(cx);
        (planes && model.datum_frames.iter().any(|(datum, _)| *datum == step))
            || (axes && model.datum_axes.iter().any(|(datum, _)| *datum == step))
            || (points && model.datum_points.iter().any(|(datum, _)| *datum == step))
    }

    /// Picks the datum of a Design tree row as the plane, axis or point being picked.
    pub(crate) fn pick_datum_row(&mut self, cx: &mut Cx<'_>, datum: uuid::Uuid) {
        let plane = SketchPlane::Datum(datum);
        if self.plane_pick.is_some() {
            self.choose_sketch_plane(cx, plane);
            return;
        }
        let field = self.active_field.unwrap_or(PickField::Plane);
        if field.mode_is_axis() {
            let model = Self::model_in_view(&cx.read());
            let axis = model.datum_axes.iter().any(|(id, _)| *id == datum);
            let reference = if axis {
                AxisRef::DatumAxis(datum)
            } else {
                AxisRef::Datum(datum)
            };
            self.set_axis_field(cx, field, reference);
        } else if field.mode_is_points() {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    let point = PointRef::Datum(datum);
                    s.view.picked_points.push(PointPick::Model { point });
                });
            self.sync_field(cx);
        } else {
            self.set_plane_field(cx, field, plane);
        }
    }

    /// Whether the plane, axis or points being picked hold the datum `step`.
    pub(crate) fn holds_datum_row(&self, cx: &ViewCx<'_>, step: uuid::Uuid) -> bool {
        let held = |field: PickField| {
            let operation = &Self::draft(cx)?.item.operation;
            if field.mode_is_axis() {
                let axis = &crate::selection::axis_in(field, operation)?.reference;
                return Some(
                    matches!(axis, AxisRef::Datum(id) | AxisRef::DatumAxis(id) if *id == step),
                );
            }
            match operation {
                ModelingOperation::Datum(datum) if field.mode_is_points() => {
                    Some(datum.kind.points().contains(&PointRef::Datum(step)))
                }
                _ => None,
            }
        };
        let field = self.active_field.filter(|_| self.plane_pick.is_none());
        field.and_then(held).unwrap_or_else(|| {
            cx.viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .is_some_and(|s| s.inbox.held_plane == Some(PlaneCandidate::Datum(step)))
        })
    }

    /// Offers the origin planes in the view of a part with no steps while nothing else picks.
    pub(crate) fn sync_origin_planes(&mut self, cx: &ViewCx<'_>) {
        let offer = Self::steps(cx).is_empty()
            && Self::draft(cx).is_none()
            && self.plane_pick.is_none()
            && self.active_field.is_none()
            && !self.analysis.measuring()
            && !self.side_dialog_open()
            && self.flat_pattern.is_none();
        // Esc drops the selection with the view back in its plain mode, while the part still asks for a plane.
        let lost = offer
            && cx
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .is_some_and(|s| s.inbox.pick_mode == PickMode::Normal);
        if offer == self.origin_planes && !lost {
            return;
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                match (offer, s.inbox.pick_mode) {
                    (true, PickMode::Normal) => s.inbox.pick_mode = PickMode::Plane,
                    (true, _) => return,
                    // A sketch plane picker or a Plane field keeps the mode and the plane it holds.
                    (false, PickMode::Plane)
                        if self.plane_pick.is_none() && self.active_field.is_none() =>
                    {
                        s.inbox.pick_mode = PickMode::Normal;
                        s.inbox.held_plane = None;
                        s.view.plane_hover = None;
                    }
                    (false, _) => {}
                }
                self.origin_planes = offer;
            });
    }

    /// Places the drafted sketch on `plane` and continues sketching on it.
    pub(crate) fn choose_sketch_plane(&mut self, cx: &mut Cx<'_>, plane: SketchPlane) {
        let (Some(pick), Some(draft)) = (self.plane_pick, Self::draft(&cx.read())) else {
            return;
        };
        let step_id = draft.item.id;
        let plane = match &draft.item.operation {
            ModelingOperation::Sketch(sketch) => sketch.plane.with_base(&for_sketch(plane)),
            _ => for_sketch(plane),
        };
        cx.request(workspace::Request::HideDialogPopover);
        Self::commit(cx, |data, cb| {
            if pick == PlanePick::Change {
                data.apply_session(SessionChange::CheckpointDraft, cb);
            }
            data.apply_session(
                SessionChange::EditDraft(ModelingTransaction::Edit {
                    step_id,
                    change: ModelingChange::Sketch(SketchChange::SetPlane(plane)),
                }),
                cb,
            );
        });
        self.sync_offset_input(&cx.read());
        self.resume_sketching(cx);
    }

    /// Ends plane picking, cancelling a new sketch and keeping an edited sketch's old plane.
    pub(crate) fn leave_plane_pick(&mut self, cx: &mut Cx<'_>) {
        match self.plane_pick {
            Some(PlanePick::First) => self.cancel_keeping(cx),
            Some(PlanePick::Change) => self.resume_sketching(cx),
            None => {}
        }
    }

    /// Leaves plane picking without touching the draft.
    pub(crate) fn drop_plane_pick(&mut self, cx: &ViewCx<'_>) {
        if self.plane_pick.take().is_some() {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.pick_mode = PickMode::Normal;
                    s.view.plane_hover = None;
                    s.inbox.held_plane = None;
                    s.view.selected = Shared::default();
                    s.view.hovered = None;
                });
        }
    }

    fn resume_sketching(&mut self, cx: &mut Cx<'_>) {
        let Some(step_id) = Self::draft(&cx.read()).map(|d| d.item.id) else {
            return;
        };
        self.drop_plane_pick(&cx.read());
        Self::end_preview_hold(cx);
        Self::commit(cx, |data, cb| {
            data.apply_session(SessionChange::SetDraftPreview(true), cb);
            data.apply_session(SessionChange::EnterSketch(step_id), cb);
        });
    }

    /// What a pickable plane is called in tips and the dialog.
    pub(crate) fn plane_candidate_label(cx: &ViewCx<'_>, candidate: &PlaneCandidate) -> String {
        let step_name = |id| {
            Self::steps(cx)
                .into_iter()
                .find(|s| s.id == id)
                .map_or_else(|| "a step".into(), |s| s.name)
        };
        match candidate {
            PlaneCandidate::World(plane) => format!("{plane:?} plane"),
            PlaneCandidate::Datum(id) => step_name(*id),
            PlaneCandidate::Face(face) => format!("Face of {}", step_name(face.name.step)),
        }
    }

    /// What the drafted sketch sits on, for the dialog chip.
    pub(crate) fn sketch_plane_label(cx: &ViewCx<'_>, plane: &SketchPlane) -> String {
        match plane {
            SketchPlane::World(plane) => {
                Self::plane_candidate_label(cx, &PlaneCandidate::World(*plane))
            }
            SketchPlane::Offset { base, .. } => Self::sketch_plane_label(cx, base),
            SketchPlane::Datum(id) => Self::plane_candidate_label(cx, &PlaneCandidate::Datum(*id)),
            SketchPlane::Face { reference, .. } => Self::steps(cx)
                .into_iter()
                .find(|s| s.id == reference.name.step)
                .map_or_else(|| "Face".into(), |s| format!("Face of {}", s.name)),
        }
    }

    /// The Plane field of the sketch dialog. Pressing it picks another plane.
    pub(crate) fn plane_chip<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        plane: &SketchPlane,
    ) -> iced::Element<'a, Message> {
        let summary = match self.plane_pick {
            Some(_) => None,
            None => Some(Self::sketch_plane_label(cx, plane)),
        };
        icara::selection_field("Plane", summary, PLANE_PLACEHOLDER)
            .active(self.plane_pick.is_some())
            .on_activate(Message::Sketch(SketchMessage::ChangeSketchPlane))
            .on_clear(Message::Sketch(SketchMessage::ChangeSketchPlane))
            .into()
    }

    /// The XY, XZ and YZ buttons under a Plane field, the held one pressed, each sending `set` with its plane.
    pub(crate) fn origin_plane_buttons<'a>(
        current: Option<&SketchPlane>,
        set: fn(SketchPlane) -> crate::params::DraftMessage,
    ) -> iced::Element<'a, Message> {
        let button = |label, plane| {
            icara::segment_button(
                label,
                matches!(
                    current.map(SketchPlane::base),
                    Some(SketchPlane::World(p)) if *p == plane
                ),
                Some(Message::Draft(set(SketchPlane::World(plane)))),
            )
        };
        icara::caption(
            "Origin plane",
            iced::widget::row![
                button("XY", Plane::XY),
                button("XZ", Plane::XZ),
                button("YZ", Plane::YZ),
            ],
        )
    }

    /// The name of the plane, axis or snap a click takes, following the cursor while they are offered.
    pub(crate) fn pick_tip<'a>(&'a self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let label = if self.plane_pick.is_some()
            || self.analysis.section_picking()
            || self.active_field.is_some_and(PickField::mode_is_plane)
        {
            Self::plane_candidate_label(cx, state.view.plane_hover.as_ref()?)
        } else if self.active_field.is_some_and(PickField::mode_is_axis) {
            Self::axis_label(cx, &state.view.axis_hover.as_ref()?.reference())
        } else if self.active_field.is_some_and(PickField::picks_snaps) {
            match (&state.view.hovered_snap, &state.view.plane_hover) {
                (Some((point, _)), _) => point.kind.label().into(),
                (None, plane) => Self::plane_candidate_label(cx, plane.as_ref()?),
            }
        } else if self.active_field.is_some_and(PickField::mode_is_points) {
            Self::point_label(cx, &state.view.point_hover.as_ref()?.pick.reference()?)
        } else {
            return None;
        };
        let at = state.view.cursor_position;
        let height = icara::theme::TEXT_SMALL.mul_add(1.3, 6.0);
        let width = icara::text_width(&label, icara::theme::TEXT_SMALL) + 14.0;
        let bar = workspace_kit::view_frame::suggestion_bar_cover(
            cx.viewport,
            &Self::dialog_layout(cx),
            Some(cx.shared.dialog_height),
        );
        let view = cx.viewport.bounds();
        let bar_top = bar.y * view.height;
        let (bar_left, bar_right) = (bar.x * view.width, (bar.x + bar.width) * view.width);
        let over_bar = at.y + 18.0 + height > bar_top
            && at.x + 14.0 < bar_right
            && at.x + 14.0 + width > bar_left;
        Some(
            iced::widget::container(icara::tip(label))
                .padding(iced::Padding {
                    top: if over_bar {
                        (at.y - 8.0 - height).max(0.0)
                    } else {
                        at.y + 18.0
                    },
                    left: at.x + 14.0,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }
}
