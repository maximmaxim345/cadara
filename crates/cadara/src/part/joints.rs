//! Joints between parts: default names, snap summaries and the messages of
//! a joint's dialog.

use crate::part::selection::PickField;
use crate::App;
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

/// Joint messages, see `App::update_joints`.
#[derive(Debug, Clone)]
pub enum JointMessage {
    DismissJointIntro,
    SetJointKind(modeling_module::operation::joint::JointKind),
    ToggleJointFlip,
}

impl App {
    fn default_joint_name(&self, kind: JointKind) -> String {
        self.next_step_name(kind_label(kind))
    }

    pub(crate) fn add_joint(&mut self) {
        let before = self.new_step_position();
        self.add_draft_step(
            ModelingOperation::Joint(Joint::default()),
            Uuid::new_v4(),
            self.default_joint_name(JointKind::Rigid),
            before,
            &crate::part::draft::Preselection::default(),
        );
    }

    pub(crate) fn part_name(&self, part: PartRef) -> String {
        match part {
            PartRef::Own => self.document_name(),
            PartRef::Insert(step) => self
                .step(step)
                .map_or_else(|| "Missing part".into(), |s| self.step_title(&s)),
        }
    }

    /// Whether the walk found the draft joint's parts tied to ground.
    fn draft_joint_grounding(&self) -> Option<JointGrounding> {
        let step = self.draft()?.step.id;
        self.doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .joint_grounding
            .into_iter()
            .find(|g| g.step == step)
    }

    pub(crate) fn snap_summary(&self, snap: &Snap) -> String {
        let at = match snap.at {
            SnapGeometry::FaceCenter(_) => "face center",
            SnapGeometry::CircleCenter(_) => "circle center",
            SnapGeometry::EdgeMidpoint(_) => "edge midpoint",
            SnapGeometry::CylinderAxis(_) => "cylinder axis",
            SnapGeometry::Vertex { .. } => "vertex",
            SnapGeometry::Origin { .. } => "origin",
        };
        format!("{}: {at}", self.part_name(snap.part))
    }

    /// The note shown when the first pick's part stays and the other part moves.
    pub(crate) fn joint_swap_note(&self, joint: &Joint) -> Option<String> {
        let (moving, fixed) = (joint.moving.as_ref()?.part, joint.fixed.as_ref()?.part);
        let grounding = self.draft_joint_grounding()?;
        (moving != fixed && grounding.moving && !grounding.fixed).then(|| {
            format!(
                "{} is grounded, {} moves instead",
                self.part_name(moving),
                self.part_name(fixed)
            )
        })
    }

    /// Which pick the joint draft still needs, `None` when it has them.
    pub(crate) fn joint_blocker(&self, joint: &Joint) -> Option<String> {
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
            PartRef::Insert(step) => self.step(step).is_some_and(
                |s| matches!(s.operation, ModelingOperation::Insert(insert) if insert.grounded),
            ),
        };
        (grounded(moving.part) && grounded(fixed.part)).then(|| "Both parts are grounded.".into())
    }

    /// Whether the joint draft failed to build, which its status block reports.
    pub(crate) fn joint_failed(&self) -> bool {
        let Some(step) = self.draft().map(|d| d.step.id) else {
            return false;
        };
        self.doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.step_errors.iter().any(|e| e.step == step))
    }

    pub(crate) fn update_joints(&mut self, message: &JointMessage) {
        match message {
            JointMessage::SetJointKind(kind) => {
                let Some(draft) = self.draft() else {
                    return;
                };
                let ModelingOperation::Joint(joint) = &draft.step.operation else {
                    return;
                };
                // A new joint keeps its default name in step with its type.
                let rename = (matches!(draft.origin, DraftOrigin::New { .. })
                    && draft.step.name == self.default_joint_name(joint.kind))
                .then(|| self.default_joint_name(*kind));
                self.edit_draft(|op| {
                    if let ModelingOperation::Joint(j) = op {
                        j.kind = *kind;
                    }
                });
                if let Some(name) = rename {
                    self.doc.part.rename_draft.clone_from(&name);
                    self.commit_session(SessionChange::RenameDraft(name));
                }
            }
            JointMessage::ToggleJointFlip => self.edit_draft(|op| {
                if let ModelingOperation::Joint(j) = op {
                    j.flip = !j.flip;
                }
            }),
            JointMessage::DismissJointIntro => {
                self.part_session.joint_intro_dismissed = true;
                let root = crate::ui::library::projects_root();
                if let Err(e) = crate::ui::library::dismiss_joint_intro(&root) {
                    self.report_file_error(format!("Saving the dismissed hint failed. {e}"));
                }
            }
        }
    }

    /// Why `later` must stay below `earlier`, when `later` is a joint on the part `earlier` inserts.
    pub(crate) fn joint_order_notice(&self, later: &Step, earlier: &Step) -> Option<String> {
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
                    self.step_title(later),
                    self.step_title(earlier)
                )
            })
    }

    /// The joints that snap onto the part `insert` places.
    pub(crate) fn joints_using(&self, insert: Uuid) -> Vec<Uuid> {
        self.steps()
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
    pub(crate) fn advance_joint_field(&mut self, field: PickField) {
        let Some(ModelingOperation::Joint(joint)) = self.draft().map(|d| &d.step.operation) else {
            return;
        };
        match field {
            PickField::MovingSnap if joint.moving.is_some() && joint.fixed.is_none() => {
                self.activate_field(PickField::FixedSnap);
            }
            PickField::MovingSnap | PickField::FixedSnap
                if joint.moving.is_some() && joint.fixed.is_some() =>
            {
                self.deactivate_field();
            }
            _ => {}
        }
    }
}
