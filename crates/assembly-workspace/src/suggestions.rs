//! The Assembly's suggestion bar.

use crate::animation::AnimationMessage;
use crate::boundary::{PickerMessage, RowMessage};
use crate::panels::joint_icon;
use crate::{words, AssemblyWorkspace, Message, ViewCx};
use assembly_module::joint::Joint;
use assembly_module::motion_link::MotionLink;
use assembly_module::pattern::PlacedCopy;
use icara::Icon;
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace::{Suggestion, SuggestionBar};
use workspace_kit::analysis::AnalysisMessage;

impl AssemblyWorkspace {
    /// The selection's name and the actions it suggests, no bar while a dialog, the Insert picker, Measure or Export is open.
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
                selected: false,
                done: None,
                picks: Vec::new(),
                busy: false,
            });
        }
        if let Some(bar) = self.comment_bar() {
            return Some(bar);
        }
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let busy = state.view.dragging
            || state.tools.part_drag.is_some()
            || state.tools.manipulator_drag.is_some();
        if let Some(path) = Self::selected_inside(cx) {
            return Some(SuggestionBar {
                label: Self::inside_name(cx, &path),
                detail: Some(Self::inside_blocker(cx, &path)),
                suggestions: Self::inside_suggestions(cx, &path),
                selected: true,
                done: None,
                picks: Vec::new(),
                busy,
            });
        }
        let assembly = Self::assembly(cx);
        let row = self.selected_joint(cx);
        let joint = row.and_then(|id| assembly.joint(id));
        let link = row.and_then(|id| assembly.motion_link(id));
        let parts = state.view.selected_parts.len();
        let part = Self::selected_part(cx);
        let instance = part.filter(|id| assembly.instance(*id).is_some());
        let copy = self.selected_copy(cx);
        let pattern = self.selected_pattern(cx);
        let selected = row.is_some() || parts > 0 || copy.is_some() || pattern.is_some();
        let (label, suggestions) = match (joint, instance, copy, pattern) {
            (Some(joint), ..) => (joint.name.clone(), joint_suggestions(joint)),
            (None, None, ..) if link.is_some() => {
                link.map_or_default(|link| (link.name.clone(), link_suggestions(link)))
            }
            (None, Some(id), ..) => (Self::instance_name(cx, id), self.part_suggestions(cx, id)),
            (None, None, Some(copy), _) => (
                Self::instance_name(cx, copy.id),
                self.copy_suggestions(cx, &copy),
            ),
            (None, None, None, Some(id)) => {
                (Self::pattern_name(cx, id), self.pattern_suggestions(cx, id))
            }
            (None, None, None, None) if parts > 1 => {
                let selected = &state.view.selected_parts;
                let joinable = selected.iter().any(|id| assembly.instance(*id).is_some());
                (format!("{parts} parts"), parts_suggestions(parts, joinable))
            }
            (None, None, None, None) => {
                ("Nothing selected".to_owned(), Self::empty_suggestions(cx))
            }
        };
        Some(SuggestionBar {
            label,
            detail: None,
            suggestions,
            selected,
            done: None,
            picks: Vec::new(),
            busy,
        })
    }

    pub(crate) fn bar_shown(&self, cx: &ViewCx<'_>) -> bool {
        Self::draft(cx).is_none()
            && self.picker.is_none()
            && self.export.is_none()
            && !self.analysis.measuring()
            && !self.analysis.section_shown()
            && !self.analysis.interfering()
            && !self.comment_sheet_shown(cx)
    }

    pub(crate) fn empty_suggestions(cx: &ViewCx<'_>) -> Vec<Suggestion<Message>> {
        let mut suggestions = vec![insert(), tile("New part", Icon::NewPart, Message::NewPart)];
        if Self::assembly(cx).instances().len() >= 2 {
            suggestions.push(tile("Joint", Icon::Joint, Message::AddJoint));
        }
        suggestions
    }

    /// Joint, Move or Edit joint, Pattern, Fill holes or Edit pattern, Edit in place, Open, Hide or Show, and Ground or
    /// Unground, each in its own slot whatever the part's state, so a second press never lands on another action.
    /// Insert comes before them for the part it just placed.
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
        let open = tile(
            words::assembly_open(),
            Icon::Part,
            Message::Row(RowMessage::Open(id)),
        );
        let in_place = Self::in_place_blocker(cx, &[id]).map_or_else(
            || {
                tile(
                    words::assembly_edit_in_place(),
                    Icon::Sketch,
                    Message::Row(RowMessage::EditInPlace(vec![id])),
                )
            },
            |reason| Suggestion {
                reason: Some(reason),
                ..greyed(words::assembly_edit_in_place(), Icon::Sketch)
            },
        );
        let hide = hide_tile(hidden, "Hide", "Show", RowMessage::ToggleHidden(id));
        let pattern = Self::pattern_of(cx, id).map_or_else(
            || match self.free_holes(id) {
                0 => tile("Pattern", Icon::Pattern, Message::AddPattern),
                1 => tile("Fill 1 hole", Icon::Hole, Message::FillHoles),
                n => tile(&format!("Fill {n} holes"), Icon::Hole, Message::FillHoles),
            },
            |pattern| {
                tile(
                    "Edit pattern",
                    Icon::Pattern,
                    Message::Row(RowMessage::EditPattern(pattern)),
                )
            },
        );
        // The last ones are the tiles a short row moves behind More.
        let mut suggestions = vec![joint, moves, pattern, in_place, open, hide, ground];
        if self.inserted == Some(id) {
            suggestions.insert(0, insert());
        }
        suggestions
    }

    /// Joint, Move with what holds the copy, Edit pattern, Leave out unless it is the pattern's last
    /// copy, Take out, Open and Hide or Show.
    fn copy_suggestions(&self, cx: &ViewCx<'_>, copy: &PlacedCopy) -> Vec<Suggestion<Message>> {
        let hidden = Self::session(cx).hidden.contains(&copy.id);
        let mut tiles = vec![
            tile("Joint", Icon::Joint, Message::AddJoint),
            Suggestion {
                reason: self.move_blocker(cx, copy.id),
                ..greyed("Move", Icon::Move)
            },
            tile(
                "Edit pattern",
                Icon::Pattern,
                Message::Row(RowMessage::EditPattern(copy.pattern)),
            ),
        ];
        if self.can_leave_out(cx, copy.id) {
            tiles.push(tile(
                "Leave out",
                Icon::Delete,
                Message::Row(RowMessage::LeaveOut(copy.id)),
            ));
        }
        tiles.extend([
            tile(
                "Take out",
                Icon::NewPart,
                Message::Row(RowMessage::TakeOut(copy.id)),
            ),
            tile(
                words::assembly_open(),
                Icon::Part,
                Message::Row(RowMessage::Open(copy.of)),
            ),
            hide_tile(hidden, "Hide", "Show", RowMessage::ToggleHidden(copy.id)),
        ]);
        tiles
    }

    /// Edit pattern, Hide or Show copies and Delete.
    fn pattern_suggestions(&self, cx: &ViewCx<'_>, id: uuid::Uuid) -> Vec<Suggestion<Message>> {
        vec![
            tile(
                "Edit pattern",
                Icon::Pattern,
                Message::Row(RowMessage::EditPattern(id)),
            ),
            hide_tile(
                self.copies_hidden(cx, id),
                "Hide copies",
                "Show copies",
                RowMessage::ToggleCopies(id),
            ),
            tile(
                "Delete",
                Icon::Delete,
                Message::Row(RowMessage::DeletePattern(id)),
            ),
        ]
    }
}

fn insert() -> Suggestion<Message> {
    tile(
        "Insert",
        Icon::Insert,
        Message::Picker(PickerMessage::Open(None)),
    )
}

/// Joint between the origins of two selected parts and Measure between them, and Pattern of any
/// number of them. Two copies are not `joinable`.
fn parts_suggestions(parts: usize, joinable: bool) -> Vec<Suggestion<Message>> {
    let mut tiles = Vec::new();
    if parts == 2 {
        if joinable {
            tiles.push(tile("Joint", Icon::Joint, Message::AddJoint));
        }
        tiles.push(tile(
            "Measure",
            Icon::Measure,
            Message::Analysis(AnalysisMessage::ToggleMeasure),
        ));
    }
    tiles.push(tile("Pattern", Icon::Pattern, Message::AddPattern));
    tiles
}

/// The tile hiding what shows, or showing it again while `hidden`.
pub fn hide_tile(hidden: bool, hide: &str, show: &str, message: RowMessage) -> Suggestion<Message> {
    let (label, icon) = if hidden {
        (show, Icon::Eye)
    } else {
        (hide, Icon::EyeHidden)
    };
    tile(label, icon, Message::Row(message))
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

pub fn tile(label: &str, icon: Icon, message: Message) -> Suggestion<Message> {
    Suggestion {
        label: label.to_owned(),
        icon,
        message: Some(message),
        reason: None,
    }
}
