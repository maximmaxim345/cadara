//! The Assembly's suggestion bar.

use crate::animation::AnimationMessage;
use crate::boundary::{PickerMessage, RowMessage};
use crate::panels::joint_icon;
use crate::{AssemblyWorkspace, Message, ViewCx};
use assembly_module::joint::Joint;
use assembly_module::motion_link::MotionLink;
use icara::Icon;
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace::{Suggestion, SuggestionBar};
use workspace_kit::analysis::AnalysisMessage;

impl AssemblyWorkspace {
    /// The selection's name and the actions it suggests, no bar while a dialog, the Insert picker or Measure is open.
    pub(crate) fn suggestion_bar(&self, cx: &ViewCx<'_>) -> Option<SuggestionBar<Message>> {
        if !self.bar_shown(cx) {
            return None;
        }
        if let Some(animation) = self.animation.as_ref().filter(|a| !a.draft()) {
            return Some(SuggestionBar {
                label: animation.label().to_owned(),
                detail: None,
                suggestions: vec![tile(
                    "Stop",
                    Icon::Close,
                    Message::Animation(AnimationMessage::Stop),
                )],
                done: None,
                picks: Vec::new(),
                busy: false,
            });
        }
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let assembly = Self::assembly(cx);
        let row = self.selected_joint(cx);
        let joint = row.and_then(|id| assembly.joint(id));
        let link = row.and_then(|id| assembly.motion_link(id));
        let parts = state.view.selected_parts.len();
        let (label, suggestions) = match (joint, Self::selected_instance(cx)) {
            (Some(joint), _) => (joint.name.clone(), joint_suggestions(joint)),
            (None, None) if link.is_some() => {
                link.map_or_default(|link| (link.name.clone(), link_suggestions(link)))
            }
            (None, Some(id)) => (Self::instance_name(cx, id), self.part_suggestions(cx, id)),
            (None, None) if parts > 1 => (format!("{parts} parts"), parts_suggestions(parts)),
            (None, None) => ("Nothing selected".to_owned(), Self::empty_suggestions(cx)),
        };
        Some(SuggestionBar {
            label,
            detail: None,
            suggestions,
            done: None,
            picks: Vec::new(),
            busy: state.view.dragging
                || state.tools.part_drag.is_some()
                || state.tools.manipulator_drag.is_some(),
        })
    }

    pub(crate) fn bar_shown(&self, cx: &ViewCx<'_>) -> bool {
        Self::draft(cx).is_none()
            && self.picker.is_none()
            && !self.analysis.measuring()
            && !self.analysis.section_shown()
            && !self.analysis.interfering()
    }

    fn empty_suggestions(cx: &ViewCx<'_>) -> Vec<Suggestion<Message>> {
        let mut suggestions = vec![
            tile(
                "Insert",
                Icon::Insert,
                Message::Picker(PickerMessage::Open(None)),
            ),
            tile("New part", Icon::NewPart, Message::NewPart),
        ];
        if Self::assembly(cx).instances().len() >= 2 {
            suggestions.push(tile("Joint", Icon::Joint, Message::AddJoint));
        }
        suggestions
    }

    /// Joint, Move or Edit joint, Ground or Unground, Open, Hide or Show, and Edit in place, each in its own
    /// slot whatever the part's state, so a second press never lands on another action.
    fn part_suggestions(&self, cx: &ViewCx<'_>, id: uuid::Uuid) -> Vec<Suggestion<Message>> {
        let assembly = Self::assembly(cx);
        let grounded = assembly.instance(id).is_some_and(|i| i.grounded);
        let hidden = Self::session(cx).hidden.contains(&id);
        let joint = if assembly.instances().len() >= 2 {
            tile("Joint", Icon::Joint, Message::AddJoint)
        } else {
            greyed("Joint", Icon::Joint)
        };
        let free = self.built(cx).is_some() && self.move_blocker(cx, id).is_none();
        let placing = (!free && !grounded)
            .then(|| self.holding_joint(cx, id))
            .flatten();
        let moves = match placing {
            Some(joint) => tile(
                "Edit joint",
                assembly
                    .joint(joint)
                    .map_or(Icon::Joint, |j| joint_icon(j.kind)),
                Message::Row(RowMessage::EditJoint(joint)),
            ),
            None if free => tile("Move", Icon::Move, Message::Move),
            None => greyed("Move", Icon::Move),
        };
        let ground = tile(
            if grounded { "Unground" } else { "Ground" },
            Icon::Ground,
            Message::Row(RowMessage::ToggleGround(id)),
        );
        let open = tile("Open", Icon::Part, Message::Row(RowMessage::Open(id)));
        let in_place = Self::in_place_blocker(cx, id).map_or_else(
            || {
                tile(
                    "Edit in place",
                    Icon::Sketch,
                    Message::Row(RowMessage::EditInPlace(id)),
                )
            },
            |reason| Suggestion {
                reason: Some(reason),
                ..greyed("Edit in place", Icon::Sketch)
            },
        );
        let (label, icon) = if hidden {
            ("Show", Icon::Eye)
        } else {
            ("Hide", Icon::EyeHidden)
        };
        let hide = tile(label, icon, Message::Row(RowMessage::ToggleHidden(id)));
        // Edit in place goes last, so it is the tile a short row moves behind More.
        vec![joint, moves, ground, open, hide, in_place]
    }
}

/// Joint between the origins of two selected parts and Measure between them.
fn parts_suggestions(parts: usize) -> Vec<Suggestion<Message>> {
    if parts != 2 {
        return Vec::new();
    }
    vec![
        tile("Joint", Icon::Joint, Message::AddJoint),
        tile(
            "Measure",
            Icon::Measure,
            Message::Analysis(AnalysisMessage::ToggleMeasure),
        ),
    ]
}

/// What the joint row's menu offers: Edit and Delete.
fn joint_suggestions(joint: &Joint) -> Vec<Suggestion<Message>> {
    vec![
        tile(
            "Edit",
            joint_icon(joint.kind),
            Message::Row(RowMessage::EditJoint(joint.id)),
        ),
        tile(
            "Delete",
            Icon::Delete,
            Message::Row(RowMessage::DeleteJoint(joint.id)),
        ),
    ]
}

/// What the motion link row's menu offers: Edit and Delete.
fn link_suggestions(link: &MotionLink) -> Vec<Suggestion<Message>> {
    vec![
        tile(
            "Edit",
            Icon::MotionLink,
            Message::Row(RowMessage::EditLink(link.id)),
        ),
        tile(
            "Delete",
            Icon::Delete,
            Message::Row(RowMessage::DeleteLink(link.id)),
        ),
    ]
}

/// A tile keeping the place of an action the selection can't take now.
fn greyed(label: &str, icon: Icon) -> Suggestion<Message> {
    Suggestion {
        label: label.to_owned(),
        icon,
        message: None,
        reason: None,
    }
}

fn tile(label: &str, icon: Icon, message: Message) -> Suggestion<Message> {
    Suggestion {
        label: label.to_owned(),
        icon,
        message: Some(message),
        reason: None,
    }
}
