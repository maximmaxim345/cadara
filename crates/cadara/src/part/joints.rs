//! Joints between parts: default names, snap summaries and the messages of
//! a joint's dialog.

use crate::part::{Cx, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::selection::PickField;
use modeling_module::operation::joint::{Joint, JointKind, PartRef, Snap, SnapGeometry};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{JointGrounding, Step};
use modeling_module::session_data::{DraftOrigin, SessionChange};
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

const fn kind_label(kind: JointKind) -> &'static str {
    match kind {
        JointKind::Rigid => "Rigid",
        JointKind::Revolute => "Revolute",
        JointKind::Slider => "Slider",
    }
}

/// Joint messages, see `PartWorkspace::update_joints`.
#[derive(Debug, Clone)]
pub enum JointMessage {
    DismissJointIntro,
    SetJointKind(modeling_module::operation::joint::JointKind),
    ToggleJointFlip,
}

impl PartWorkspace {
    fn default_joint_name(cx: &ViewCx<'_>, kind: JointKind) -> String {
        Self::next_step_name(cx, kind_label(kind))
    }

    pub(crate) fn add_joint(&mut self, cx: &mut Cx<'_>) {
        let before = Self::new_step_position(&cx.read());
        self.add_draft_step(
            cx,
            ModelingOperation::Joint(Joint::default()),
            Uuid::new_v4(),
            Self::default_joint_name(&cx.read(), JointKind::Rigid),
            before,
            &crate::part::selection::Preselection::default(),
        );
    }

    pub(crate) fn part_name(cx: &ViewCx<'_>, part: PartRef) -> String {
        match part {
            PartRef::Own => Self::document_name(cx),
            PartRef::Insert(step) => Self::step(cx, step)
                .map_or_else(|| "Missing part".into(), |s| Self::step_title(cx, &s)),
        }
    }

    /// Whether the walk found the draft joint's parts tied to ground.
    fn draft_joint_grounding(cx: &ViewCx<'_>) -> Option<JointGrounding> {
        let step = Self::draft(cx)?.step.id;
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .joint_grounding
            .into_iter()
            .find(|g| g.step == step)
    }

    pub(crate) fn snap_summary(cx: &ViewCx<'_>, snap: &Snap) -> String {
        let at = match snap.at {
            SnapGeometry::FaceCenter(_) => "face center",
            SnapGeometry::CircleCenter(_) => "circle center",
            SnapGeometry::EdgeMidpoint(_) => "edge midpoint",
            SnapGeometry::CylinderAxis(_) => "cylinder axis",
            SnapGeometry::Vertex { .. } => "vertex",
            SnapGeometry::Origin { .. } => "origin",
        };
        format!("{}: {at}", Self::part_name(cx, snap.part))
    }

    /// The note shown when the first pick's part stays and the other part moves.
    pub(crate) fn joint_swap_note(cx: &ViewCx<'_>, joint: &Joint) -> Option<String> {
        let (moving, fixed) = (joint.moving.as_ref()?.part, joint.fixed.as_ref()?.part);
        let grounding = Self::draft_joint_grounding(cx)?;
        (moving != fixed && grounding.moving && !grounding.fixed).then(|| {
            format!(
                "{} is grounded, {} moves instead",
                Self::part_name(cx, moving),
                Self::part_name(cx, fixed)
            )
        })
    }

    /// Which pick the joint draft still needs, `None` when it has them.
    pub(crate) fn joint_blocker(cx: &ViewCx<'_>, joint: &Joint) -> Option<String> {
        let Some(moving) = &joint.moving else {
            return Some("Click a circle, face or edge on the moving part.".into());
        };
        let Some(fixed) = &joint.fixed else {
            return Some("Click a circle, face or edge to fix it to.".into());
        };
        if moving.part == fixed.part {
            return Some("Pick a snap on another part.".into());
        }
        let grounded = |part: PartRef| match part {
            PartRef::Own => true,
            PartRef::Insert(step) => Self::step(cx, step).is_some_and(
                |s| matches!(s.operation, ModelingOperation::Insert(insert) if insert.grounded),
            ),
        };
        (grounded(moving.part) && grounded(fixed.part)).then(|| "Both parts are grounded.".into())
    }

    /// Whether the joint draft failed to build, which its status block reports.
    pub(crate) fn joint_failed(cx: &ViewCx<'_>) -> bool {
        let Some(step) = Self::draft(cx).map(|d| d.step.id) else {
            return false;
        };
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.step_errors.iter().any(|e| e.step == step))
    }

    pub(crate) fn update_joints(&mut self, cx: &mut Cx<'_>, message: &JointMessage) {
        match message {
            JointMessage::SetJointKind(kind) => {
                let Some(draft) = Self::draft(&cx.read()) else {
                    return;
                };
                let ModelingOperation::Joint(joint) = &draft.step.operation else {
                    return;
                };
                // A new joint keeps its default name in step with its type.
                let rename = (matches!(draft.origin, DraftOrigin::New { .. })
                    && draft.step.name == Self::default_joint_name(&cx.read(), joint.kind))
                .then(|| Self::default_joint_name(&cx.read(), *kind));
                self.edit_draft(cx, |op| {
                    if let ModelingOperation::Joint(j) = op {
                        j.kind = *kind;
                    }
                });
                if let Some(name) = rename {
                    self.rename_draft.clone_from(&name);
                    Self::commit_session(cx, SessionChange::RenameDraft(name));
                }
            }
            JointMessage::ToggleJointFlip => self.edit_draft(cx, |op| {
                if let ModelingOperation::Joint(j) = op {
                    j.flip = !j.flip;
                }
            }),
            JointMessage::DismissJointIntro => {
                cx.shared.joint_intro_dismissed = true;
                let root = crate::ui::library::projects_root();
                if let Err(e) = crate::ui::library::dismiss_joint_intro(&root) {
                    cx.request(workspace::Request::FileError(format!(
                        "Saving the dismissed hint failed. {e}"
                    )));
                }
            }
        }
    }

    /// Why `later` must stay below `earlier`, when `later` is a joint on the part `earlier` inserts.
    pub(crate) fn joint_order_notice(
        cx: &ViewCx<'_>,
        later: &Step,
        earlier: &Step,
    ) -> Option<String> {
        let ModelingOperation::Joint(joint) = &later.operation else {
            return None;
        };
        [&joint.moving, &joint.fixed]
            .into_iter()
            .flatten()
            .any(|snap| snap.part == PartRef::Insert(earlier.id))
            .then(|| {
                format!(
                    "{} joins {}, so it stays below it.",
                    Self::step_title(cx, later),
                    Self::step_title(cx, earlier)
                )
            })
    }

    /// The joints that snap onto the part `insert` places.
    pub(crate) fn joints_using(cx: &ViewCx<'_>, insert: Uuid) -> Vec<Uuid> {
        Self::steps(cx)
            .iter()
            .filter(|s| match &s.operation {
                ModelingOperation::Joint(joint) => [&joint.moving, &joint.fixed]
                    .into_iter()
                    .flatten()
                    .any(|snap| snap.part == PartRef::Insert(insert)),
                _ => false,
            })
            .map(|s| s.id)
            .collect()
    }

    /// Moves picking to the fixed snap, then off so the preview shows the joined parts.
    pub(crate) fn advance_joint_field(&mut self, cx: &mut Cx<'_>, field: PickField) {
        let Some(ModelingOperation::Joint(joint)) =
            Self::draft(&cx.read()).map(|d| &d.step.operation)
        else {
            return;
        };
        match field {
            PickField::MovingSnap if joint.moving.is_some() && joint.fixed.is_none() => {
                self.activate_field(cx, PickField::FixedSnap);
            }
            PickField::MovingSnap | PickField::FixedSnap
                if joint.moving.is_some() && joint.fixed.is_some() =>
            {
                self.deactivate_field(cx);
            }
            _ => {}
        }
    }
}
