//! Joints between parts: default names, snap summaries and the messages of
//! a joint's dialog.

use crate::selection::PickField;
use crate::{App, Message};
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

impl App {
    /// `<Type> N`, numbered after the joints of that type already in the document.
    fn default_joint_name(&self, kind: JointKind) -> String {
        let count = self
            .steps()
            .iter()
            .filter(|s| matches!(&s.operation, ModelingOperation::Joint(j) if j.kind == kind))
            .count();
        format!("{} {}", kind_label(kind), count + 1)
    }

    pub(crate) fn add_joint(&mut self) {
        let before = self.new_step_position();
        self.add_draft_step(
            ModelingOperation::Joint(Joint::default()),
            Uuid::new_v4(),
            self.default_joint_name(JointKind::Rigid),
            before,
            &crate::draft::Preselection::default(),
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
        self.viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .joint_grounding
            .into_iter()
            .find(|g| g.step == step)
    }

    pub(crate) fn snap_summary(&self, snap: &Snap) -> String {
        let at = match snap.at {
            SnapGeometry::FaceCenter(_) => "face",
            SnapGeometry::CircleCenter(_) => "circle",
            SnapGeometry::EdgeMidpoint(_) | SnapGeometry::EdgeEnd { .. } => "edge",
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

    /// Why the joint draft cannot be accepted, `None` when it can.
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
        if self
            .draft_joint_grounding()
            .is_some_and(|g| g.moving && g.fixed)
        {
            return Some("Both parts are grounded.".into());
        }
        let step = self.draft()?.step.id;
        self.viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .step_errors
            .into_iter()
            .find(|e| e.step == step)
            .map(|e| e.message)
    }

    pub(crate) fn update_joints(&mut self, message: &Message) {
        match message {
            Message::SetJointKind(kind) => {
                let Some(draft) = self.draft() else {
                    return;
                };
                let ModelingOperation::Joint(joint) = &draft.step.operation else {
                    return;
                };
                // A new joint keeps its default name in step with its type.
                if matches!(draft.origin, DraftOrigin::New { .. })
                    && draft.step.name == self.default_joint_name(joint.kind)
                {
                    let name = self.default_joint_name(*kind);
                    self.rename_draft.clone_from(&name);
                    self.commit_session(SessionChange::RenameDraft(name));
                }
                self.edit_draft(|op| {
                    if let ModelingOperation::Joint(j) = op {
                        j.kind = *kind;
                    }
                });
            }
            Message::ToggleJointFlip => self.edit_draft(|op| {
                if let ModelingOperation::Joint(j) = op {
                    j.flip = !j.flip;
                }
            }),
            Message::DismissJointIntro => {
                self.joint_intro_dismissed = true;
                let root = crate::ui::library::projects_root();
                if let Err(e) = crate::ui::library::dismiss_joint_intro(&root) {
                    self.report_file_error(format!("Saving the dismissed hint failed. {e}"));
                }
            }
            _ => {}
        }
    }

    /// Why the step at `index` can't move one row, since a joint stays below its inserts.
    pub(crate) fn joint_order_notice(
        &self,
        steps: &[Step],
        index: usize,
        up: bool,
    ) -> Option<String> {
        let (above, below) = if up {
            (steps.get(index.checked_sub(1)?)?, steps.get(index)?)
        } else {
            (steps.get(index)?, steps.get(index + 1)?)
        };
        let ModelingOperation::Joint(joint) = &below.operation else {
            return None;
        };
        [&joint.moving, &joint.fixed]
            .into_iter()
            .flatten()
            .any(|snap| snap.part == PartRef::Insert(above.id))
            .then(|| {
                format!(
                    "{} joins {}, so it stays below it.",
                    self.step_title(below),
                    self.step_title(above)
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

    /// The question before deleting an insert, naming the joints deleted with it.
    pub(crate) fn delete_step_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let insert = self.step(self.confirm_delete_step?)?;
        let joints: Vec<String> = self
            .joints_using(insert.id)
            .into_iter()
            .filter_map(|id| Some(self.step_title(&self.step(id)?)))
            .collect();
        let names = match joints.as_slice() {
            [] => return None,
            [one] => format!("{one} uses"),
            [rest @ .., last] => format!("{} and {last} use", rest.join(", ")),
        };
        let body = iced::widget::column![
            iced::widget::text(format!("Delete {}? {names} it.", self.step_title(&insert)))
                .size(13),
            iced::widget::row![
                icara::pill_button("Cancel", Some(Message::CancelDeleteStep)),
                icara::pill_button("Delete", Some(Message::ConfirmDeleteStep)),
            ]
            .spacing(8),
        ]
        .spacing(12);
        Some(
            iced::widget::container(icara::shield(icara::dialog("Delete", body).width(420)))
                .center(iced::Length::Fill)
                .into(),
        )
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
