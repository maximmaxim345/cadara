//! The Assembly's suggestion bar.

use crate::analysis::AnalysisMessage;
use crate::assembly::boundary::{PickerMessage, RowMessage};
use crate::assembly::panels::joint_icon;
use crate::assembly::{AssemblyWorkspace, Message, ViewCx};
use assembly_module::joint::Joint;
use icara::Icon;
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace::{Suggestion, SuggestionBar};

impl AssemblyWorkspace {
    /// The selection's name and the actions it suggests, no bar while a dialog, the Insert picker or Measure is open.
    pub(crate) fn suggestion_bar(&self, cx: &ViewCx<'_>) -> Option<SuggestionBar<Message>> {
        if !self.bar_shown(cx) {
            return None;
        }
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let assembly = Self::assembly(cx);
        let joint = self.selected_joint(cx).and_then(|id| assembly.joint(id));
        let parts = state.selected_parts.len();
        let (label, suggestions) = match (joint, Self::selected_instance(cx)) {
            (Some(joint), _) => (joint.name.clone(), joint_suggestions(joint)),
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
            busy: state.dragging || state.part_drag.is_some() || state.manipulator_drag.is_some(),
        })
    }

    pub(crate) fn bar_shown(&self, cx: &ViewCx<'_>) -> bool {
        Self::draft(cx).is_none()
            && self.picker.is_none()
            && !self.analysis.measuring()
            && !self.analysis.section_shown()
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

    /// Joint, Move and Ground for a free part, Unground for a grounded one, Edit joint for a jointed one.
    fn part_suggestions(&self, cx: &ViewCx<'_>, id: uuid::Uuid) -> Vec<Suggestion<Message>> {
        let assembly = Self::assembly(cx);
        let grounded = assembly.instance(id).is_some_and(|i| i.grounded);
        let hidden = Self::session(cx).hidden.contains(&id);
        let open = tile("Open", Icon::Part, Message::Row(RowMessage::Open(id)));
        let hide = if hidden {
            tile(
                "Show",
                Icon::Eye,
                Message::Row(RowMessage::ToggleHidden(id)),
            )
        } else {
            tile(
                "Hide",
                Icon::EyeHidden,
                Message::Row(RowMessage::ToggleHidden(id)),
            )
        };
        let ground = |label| {
            tile(
                label,
                Icon::Ground,
                Message::Row(RowMessage::ToggleGround(id)),
            )
        };
        if grounded {
            return vec![ground("Unground"), open, hide];
        }
        if self.built(cx).is_some() && self.move_blocker(cx, id).is_none() {
            let mut suggestions = Vec::new();
            if assembly.instances().len() >= 2 {
                suggestions.push(tile("Joint", Icon::Joint, Message::AddJoint));
            }
            suggestions.extend([
                tile("Move", Icon::Move, Message::Move),
                ground("Ground"),
                open,
                hide,
            ]);
            return suggestions;
        }
        let joint = self.holding_joint(cx, id).map(|joint| {
            tile(
                "Edit joint",
                Icon::Joint,
                Message::Row(RowMessage::EditJoint(joint)),
            )
        });
        joint.into_iter().chain([open, hide]).collect()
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

fn tile(label: &str, icon: Icon, message: Message) -> Suggestion<Message> {
    Suggestion {
        label: label.to_owned(),
        icon,
        message: Some(message),
    }
}
