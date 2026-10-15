//! Choosing the plane of a sketch draft by picking in the view.

use crate::part::params::DraftMessage;
use crate::part::sketch::SketchMessage;
use crate::{App, Message};
use modeling_module::operation::sketch::{PlaneFrame, SketchChange, SketchPlane};
use modeling_module::operation::ModelingChange;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::SessionChange;
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};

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
        frame_hint: PlaneFrame {
            origin_hint,
            x_hint: [1.0, 0.0, 0.0],
        },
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

impl App {
    /// Offers origin planes, datums, and planar faces for the drafted sketch.
    pub(crate) fn start_plane_pick(&mut self, pick: PlanePick) {
        self.finish_dimension_edit();
        self.doc.part.plane_pick = Some(pick);
        self.commit(|data, cb| {
            data.apply_session(SessionChange::LeaveSketch, cb);
            data.apply_session(SessionChange::SetDraftPreview(false), cb);
        });
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Plane;
                s.sketch_selection.clear();
                s.selected.clear();
                s.selected_part = None;
            });
    }

    /// Applies a plane clicked in the view.
    pub(crate) fn apply_plane_pick(&mut self) {
        let Some(candidate) = self
            .doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.plane_picked.take())
            .flatten()
        else {
            return;
        };
        let plane = match candidate {
            PlaneCandidate::World(plane) => SketchPlane::World(plane),
            PlaneCandidate::Datum(id) => SketchPlane::Datum(id),
            PlaneCandidate::Face(face) => face_plane(face.reference()),
        };
        if self.doc.part.plane_pick.is_none()
            && self.doc.part.active_field == Some(crate::part::selection::PickField::MirrorPlane)
        {
            self.update_params(&DraftMessage::SetPatternMirror(plane));
            return;
        }
        if self.doc.part.plane_pick.is_none()
            && self.doc.part.active_field == Some(crate::part::selection::PickField::ImagePlane)
        {
            self.set_image_plane(plane);
            return;
        }
        self.choose_sketch_plane(plane);
    }

    /// Places the drafted sketch on `plane` and continues sketching on it.
    pub(crate) fn choose_sketch_plane(&mut self, plane: SketchPlane) {
        let (Some(pick), Some(draft)) = (self.doc.part.plane_pick, self.draft()) else {
            return;
        };
        let step_id = draft.step.id;
        let plane = for_sketch(plane);
        self.commit(|data, cb| {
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
        self.sync_offset_input();
        self.resume_sketching();
    }

    /// Ends plane picking, cancelling a new sketch and keeping an edited sketch's old plane.
    pub(crate) fn leave_plane_pick(&mut self) {
        match self.doc.part.plane_pick {
            Some(PlanePick::First) => self.cancel_draft(),
            Some(PlanePick::Change) => self.resume_sketching(),
            None => {}
        }
    }

    /// Leaves plane picking without touching the draft.
    pub(crate) fn drop_plane_pick(&mut self) {
        if self.doc.part.plane_pick.take().is_some() {
            self.doc
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.pick_mode = PickMode::Normal;
                    s.plane_hover = None;
                    s.hovered = None;
                });
        }
    }

    fn resume_sketching(&mut self) {
        let Some(step_id) = self.draft().map(|d| d.step.id) else {
            return;
        };
        self.drop_plane_pick();
        self.end_preview_hold();
        self.commit(|data, cb| {
            data.apply_session(SessionChange::SetDraftPreview(true), cb);
            data.apply_session(SessionChange::EnterSketch(step_id), cb);
        });
    }

    /// What a pickable plane is called in tips and the dialog.
    pub(crate) fn plane_candidate_label(&self, candidate: &PlaneCandidate) -> String {
        let step_name = |id| {
            self.steps()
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
    pub(crate) fn sketch_plane_label(&self, plane: &SketchPlane) -> String {
        match plane {
            SketchPlane::World(plane) | SketchPlane::Offset { base: plane, .. } => {
                self.plane_candidate_label(&PlaneCandidate::World(*plane))
            }
            SketchPlane::Datum(id) => self.plane_candidate_label(&PlaneCandidate::Datum(*id)),
            SketchPlane::Face { reference, .. } => self
                .steps()
                .into_iter()
                .find(|s| s.id == reference.name.step)
                .map_or_else(|| "Face".into(), |s| format!("Face of {}", s.name)),
        }
    }

    /// The Plane field of the sketch dialog. Pressing it picks another plane.
    pub(crate) fn plane_chip(&self, plane: &SketchPlane) -> iced::Element<'_, Message> {
        let summary = match self.doc.part.plane_pick {
            Some(_) => None,
            None => Some(self.sketch_plane_label(plane)),
        };
        icara::selection_field("Plane", summary, "Pick a plane or flat face")
            .active(self.doc.part.plane_pick.is_some())
            .on_activate(Message::Sketch(SketchMessage::ChangeSketchPlane))
            .on_clear(Message::Sketch(SketchMessage::ChangeSketchPlane))
            .into()
    }

    /// The name of the plane under the cursor, following it while planes are offered.
    pub(crate) fn plane_tip(&self) -> Option<iced::Element<'_, Message>> {
        if self.doc.part.plane_pick.is_none()
            && !self.doc.part.section.as_ref().is_some_and(|s| s.picking)
            && !matches!(
                self.doc.part.active_field,
                Some(
                    crate::part::selection::PickField::MirrorPlane
                        | crate::part::selection::PickField::ImagePlane
                )
            )
        {
            return None;
        }
        let state = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?;
        let candidate = state.plane_hover.as_ref()?;
        let at = state.cursor_position;
        Some(
            iced::widget::container(icara::tip(self.plane_candidate_label(candidate)))
                .padding(iced::Padding {
                    top: at.y + 18.0,
                    left: at.x + 14.0,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }
}
