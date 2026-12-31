//! The Parts and Joints panels and the menus of every panel's rows: one row per instance and per
//! joint, a motion link under each of its joints, their menus, inline rename, grounding, hiding and
//! deleting.

use crate::animation::{self, AnimationMessage};
use crate::boundary::{Message, RowMessage};
use crate::joints::SnapField;
use crate::{words, AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;
use workspace_kit::documents::{and_list, delete_part_question, emptied_sentence};
use workspace_kit::kinds::Kind;
use workspace_kit::look_up::LookUp;
use workspace_kit::pick_list::PickListMessage;
use workspace_kit::units::with_unit;

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use assembly_module::build::{BuiltAssembly, JointError, SourceError};
use assembly_module::explosion::ExplosionChange;
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointChange, JointKind};
use assembly_module::motion_link::{MotionLink, MotionLinkChange};
use assembly_module::number::{Number, Numbered};
use assembly_module::pattern::InstancePatternChange;
use assembly_module::session::{DraftItem, DraftOrigin};
use assembly_module::tool::pattern::PatternField;
use icara::menu_item;
use iced::keyboard::{key::Named, Key};
use modeling_module::expression::Values;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
use std::collections::HashSet;
use uuid::Uuid;

/// Note of rows placing or listing one of the assembly's own parts.
const IN_THIS_ASSEMBLY: &str = "in this assembly";

/// Widget id of the inline rename field, focused when a rename starts.
const RENAME_FIELD: &str = "assembly-rename";

/// What a row menu or an inline rename is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowTarget {
    Instance(Uuid),
    Joint(Uuid),
    Pattern(Uuid),
    /// A copy a pattern places.
    Copy(Uuid),
    MotionLink(Uuid),
    /// A part or assembly inside a placed one, as the instances from this assembly down to it.
    Inside(Vec<Uuid>),
    /// An inline part of the assembly that no instance places.
    Part(project::DataId),
    Explosion(Uuid),
    /// A step of the open Explode dialog.
    Step(Uuid),
}

pub const fn joint_icon(kind: JointKind) -> icara::Icon {
    match kind {
        JointKind::Rigid => icara::Icon::Rigid,
        JointKind::Revolute => icara::Icon::Revolute,
        JointKind::Slider => icara::Icon::Slider,
        JointKind::Cylindrical => icara::Icon::Cylindrical,
        JointKind::Planar => icara::Icon::Planar,
        JointKind::Ball => icara::Icon::Ball,
    }
}

impl AssemblyWorkspace {
    pub(crate) fn several_selected(cx: &ViewCx<'_>) -> bool {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.view.selected_parts.len() > 1)
    }

    /// The one instance selected as a whole part in the view or in its row.
    pub(crate) fn selected_instance(cx: &ViewCx<'_>) -> Option<Uuid> {
        Self::selected_part(cx).filter(|id| Self::assembly(cx).instance(*id).is_some())
    }

    /// The one instance or copy selected as a whole part in the view or in its row.
    pub(crate) fn selected_part(cx: &ViewCx<'_>) -> Option<Uuid> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        match state.view.selected_parts[..] {
            [part] => Some(part),
            [] => state
                .view
                .selected
                .iter()
                .find(|p| p.name.tag == modeling_module::topo::name::NameTag::Inserted)
                .map(|p| p.name.step),
            _ => None,
        }
    }

    /// The one instance selected as a whole, which Delete removes, not that of a selected face.
    pub(crate) fn deletable_instance(cx: &ViewCx<'_>) -> Option<Uuid> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        Self::selected_instance(cx)
            .filter(|_| Self::draft(cx).is_none() && state.view.selected_parts.len() == 1)
    }

    /// What the Delete key and the gallery's `Delete` do to the selection: a joint, a motion link, a
    /// part, a pattern all of whose copies are selected, or copies to leave out.
    pub(crate) fn selection_delete(&self, cx: &ViewCx<'_>) -> Option<RowMessage> {
        self.selected_joint(cx)
            .map(|id| {
                if Self::assembly(cx).motion_link(id).is_some() {
                    RowMessage::DeleteLink(id)
                } else {
                    RowMessage::DeleteJoint(id)
                }
            })
            .or_else(|| Self::deletable_instance(cx).map(RowMessage::Delete))
            .or_else(|| self.emptied_pattern(cx).map(RowMessage::DeletePattern))
            .or_else(|| {
                self.only_copies_selected(cx)
                    .then_some(RowMessage::LeaveOutSelected)
            })
    }

    /// The joint or motion link whose row a press selected, until a press outside the rows other
    /// than one that closes the drawer, a view selection or its deletion.
    pub(crate) fn selected_joint(&self, cx: &ViewCx<'_>) -> Option<Uuid> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let view_selects = !state.view.selected_parts.is_empty()
            || !state.view.selected_inside.is_empty()
            || !state.view.selected.is_empty();
        self.selected_joint.filter(|id| {
            let assembly = Self::assembly(cx);
            let listed = assembly.joint(*id).is_some() || assembly.motion_link(*id).is_some();
            !view_selects && Self::draft(cx).is_none() && listed
        })
    }

    /// Selects the placement, joint or parameter `object` names, or nothing, `false` when the
    /// assembly has none.
    pub(crate) fn select_named(
        &mut self,
        cx: &ViewCx<'_>,
        object: Option<&serde_json::Value>,
    ) -> bool {
        let assembly = Self::assembly(cx);
        let named = |key| object.and_then(|object| object.get(key)?.as_str());
        let id = |key| named(key).and_then(|id| Uuid::parse_str(id).ok());
        let parameter = named("parameter");
        // Copies of patterns are only in the built model.
        let copied = |id: &Uuid| {
            Self::shown_model(cx).is_some_and(|m| m.occurrences.iter().any(|o| o.id == *id))
        };
        let instance = id("instance").filter(|id| assembly.instance(*id).is_some() || copied(id));
        let joint = id("joint").filter(|id| assembly.joint(*id).is_some());
        self.params.selected = parameter
            .filter(|name| assembly.parameters().iter().any(|row| row.name == *name))
            .map(str::to_owned);
        self.params.shown_uses.clear();
        self.selected_joint = joint;
        Self::select_instance(cx, instance);
        if let Some(pattern) = id("pattern") {
            self.select_copies(cx, pattern);
            return assembly.pattern(pattern).is_some();
        }
        if let Some(explosion) = id("explosion") {
            return assembly.explosion(explosion).is_some();
        }
        if let Some(part) = named("part") {
            let mut parts = assembly.parts().iter();
            return parts.any(|inline| inline.data.uuid().to_string() == part);
        }
        let asked = ["instance", "joint", "parameter"];
        !asked.into_iter().any(|key| named(key).is_some())
            || instance.is_some()
            || joint.is_some()
            || self.params.selected.is_some()
    }

    /// What to say about the placement `object` names, which was just selected or could not be:
    /// what keeps the view from selecting it, or that it does not show.
    pub(crate) fn selection_notice(
        cx: &ViewCx<'_>,
        object: Option<&serde_json::Value>,
    ) -> Option<String> {
        let instance = object?.get("instance")?.as_str()?;
        let instance = Uuid::parse_str(instance).ok()?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        if state.inbox.pick_mode != PickMode::Normal {
            return Some(if Self::draft(cx).is_some() {
                words::assembly_dialog_first().into()
            } else {
                words::assembly_tool_first().into()
            });
        }
        let hidden = Self::session(cx).hidden.contains(&instance);
        hidden.then(|| words::assembly_selected_hidden(Self::instance_name(cx, instance)))
    }

    /// Selects `instance` as a whole part, or nothing.
    pub(crate) fn select_instance(cx: &ViewCx<'_>, instance: Option<Uuid>) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.pick_mode == PickMode::Normal {
                    s.view.selected = Shared::default();
                    s.view.select_placed(instance.into_iter().collect());
                }
            });
    }

    /// Why the instance, its overrides or a joint on it failed to build, one line each.
    /// A part without a body has not failed until a joint needs it.
    pub(crate) fn instance_error(&self, cx: &ViewCx<'_>, instance: &Instance) -> Option<String> {
        let id = instance.id;
        let built = self.built(cx)?;
        let overridden = self.override_failure(cx, instance);
        let joints: Vec<_> = (built.joint_errors.iter())
            .filter_map(|(j, e)| {
                let joints = Self::assembly(cx).joints().iter();
                let joint = joints.into_iter().find(|joint| joint.id == *j)?;
                joint.uses(id).then_some((joint, e))
            })
            .collect();
        let empty = (built.instance_errors.iter())
            .any(|(i, e)| *i == id && *e == SourceError::Empty)
            && !joints.is_empty();
        let no_body = (empty && overridden.is_none()).then(|| SourceError::Empty.to_string());
        // The part's own line says why the joint misses it.
        let of_joints = (joints.into_iter())
            .filter(|(_, e)| !empty || **e != JointError::MissingPart)
            .map(|(joint, e)| {
                let why = self.joint_error_text(cx, joint, e);
                format!("{} failed: {why}", joint.name)
            });
        let typed = built
            .input_errors
            .iter()
            .filter(|(i, _)| *i == id)
            .map(|(_, e)| e.to_string());
        let lines: Vec<String> = overridden
            .into_iter()
            .chain(no_body)
            .chain(self.failure_lines(cx, id))
            .chain(typed)
            .chain(of_joints)
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    fn joint_error(&self, cx: &ViewCx<'_>, id: Uuid) -> Option<String> {
        let built = self.built(cx)?;
        built
            .joint_errors
            .iter()
            .find(|(j, _)| *j == id)
            .and_then(|(_, e)| {
                let joints = Self::joints(cx);
                let joint = joints.iter().find(|joint| joint.id == id)?;
                Some(self.joint_error_text(cx, joint, e))
            })
            .or_else(|| {
                built
                    .input_errors
                    .iter()
                    .find(|(j, _)| *j == id)
                    .map(|(_, e)| e.to_string())
            })
    }

    /// What `error` says, naming the parts as the view does.
    pub(crate) fn joint_text(cx: &ViewCx<'_>, error: &JointError) -> String {
        match error {
            JointError::Followed { part, pattern } => format!(
                "This joint would move {}, which {pattern} follows.",
                Self::instance_name(cx, *part)
            ),
            JointError::CopyHeld { copy, other } => format!(
                "{} holds still and {} is grounded, so the joint can't move either.",
                Self::instance_name(cx, *copy),
                Self::instance_name(cx, *other)
            ),
            error => error.to_string(),
        }
    }

    /// Which snaps of the joint were found by their position and which of its expressions it
    /// can't follow, one line each.
    pub(crate) fn joint_warning(&self, cx: &ViewCx<'_>, joint: &Joint) -> Option<String> {
        let built = self.built(cx)?;
        let snaps = (built.joint_warnings.iter())
            .filter(|(id, _)| *id == joint.id)
            .map(|(_, snap)| SnapField::at(*snap).found_by_position());
        let held = (Number::JOINT.into_iter())
            .filter_map(|number| Self::held_expression(cx, &built, joint, number));
        let lines: Vec<String> = snaps.chain(held).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// What keeps `number` of `joint` from the value of its expression, `None` where nothing does
    /// or the joint closes a loop and so follows the others anyway.
    fn held_expression(
        cx: &ViewCx<'_>,
        built: &BuiltAssembly,
        joint: &Joint,
        number: Number,
    ) -> Option<String> {
        let units = Self::units(cx);
        let values = Values::new(Self::assembly(cx).parameters());
        let expression = joint.expressions.get(number)?;
        let value = expression.evaluate_with(number.unit(), &values).ok()?;
        if built.joint_moves.contains(&(joint.id, None)) {
            return None;
        }
        let text = |value| with_unit(units, number.unit(), value);
        let held = (built.held_numbers().iter())
            .find(|held| held.joint == joint.id && held.number == number);
        let held = if let Some(held) = held {
            format!("at {} by the other joints", text(held.at))
        } else {
            let own = joint.resolved(&values).0.value(number)?;
            if (value - own).abs() < 1e-9 {
                return None;
            }
            let side = if value > own { "maximum" } else { "minimum" };
            format!("at the {side}, {}", text(own))
        };
        Some(format!(
            "{} is {}, held {held}.",
            joint.label(number),
            text(value)
        ))
    }

    pub(crate) fn name_cell(
        &self,
        target: &RowTarget,
        name: String,
        note: Option<String>,
    ) -> icara::NameCell<'_, Message> {
        match &self.renaming {
            Some((renaming, text)) if renaming == target => {
                icara::NameCell::Editor(icara::commit_outside(
                    icara::name_field(
                        icara::inline_text(
                            RENAME_FIELD,
                            text,
                            |text| Message::Row(RowMessage::RenameInput(text)),
                            Message::Row(RowMessage::CommitRename),
                        ),
                        text,
                    ),
                    Message::Row(RowMessage::CommitRename),
                    Message::Escape,
                ))
            }
            _ => note.map_or(icara::NameCell::Label(name.clone()), |note| {
                icara::NameCell::Noted(name, note)
            }),
        }
    }

    /// What the Parts row of `instance` notes beside its name: where its part comes from and what the instance sets.
    fn row_note(&self, cx: &ViewCx<'_>, instance: &Instance) -> String {
        let from = if Self::is_inline(cx, instance.source) {
            IN_THIS_ASSEMBLY.to_string()
        } else {
            format!("from {}", Self::source_name(cx, instance.source))
        };
        if let Some(note) = self.positions_note(cx, instance) {
            // Before the source, which the end of a narrow row may cut off.
            return format!("{note}, {from}");
        }
        match Self::overrides_note(cx, instance) {
            Some(note) => format!("{from}, {note}"),
            None => from,
        }
    }

    /// Whether the Parts row of `instance` shows the pencil: its part keeps an open draft, made
    /// while it is edited in place at any of its placements or in its own tab.
    pub(crate) fn keeps_draft(cx: &ViewCx<'_>, instance: &Instance) -> bool {
        cx.shared.kinds.has_draft(cx.view, instance.source)
    }

    /// The `count` of open comments on `source` in its own tab, which a press on it opens. `None`
    /// without any.
    fn comments_mark<'a>(
        cx: &ViewCx<'_>,
        source: project::DataId,
        count: usize,
    ) -> Option<iced::Element<'a, Message>> {
        workspace_kit::comments::count_mark(
            count,
            &Self::source_name(cx, source),
            Message::Row(RowMessage::OpenComments(source)),
        )
    }

    /// What a Parts row shows after its name: the comments on its part, a pencil while the part
    /// keeps an open draft, grounded or free, and the eye.
    fn row_marks<'a>(
        &self,
        cx: &ViewCx<'_>,
        instance: &Instance,
        hidden: bool,
        comments: usize,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{row, text};
        let id = instance.id;
        let eye = icara::eye_toggle(hidden, Some(Message::Row(RowMessage::ToggleHidden(id))));
        let mark: Option<iced::Element<'_, Message>> = if instance.grounded {
            let icon = icara::icon(icara::Icon::Ground, 14.0, icara::theme::INK);
            Some(icara::focus::said("grounded", icon))
        } else if self.move_blocker(cx, id).is_none() {
            let free = text("free").size(icara::theme::TEXT_SMALL);
            Some(free.color(icara::theme::DISABLED_INK).into())
        } else {
            None
        };
        let kept = Self::keeps_draft(cx, instance)
            .then(|| icara::icon(icara::Icon::Draft, 14.0, icara::theme::INK))
            .map(|icon| icara::focus::said("open draft", icon));
        row![]
            .push(Self::comments_mark(cx, instance.source, comments))
            .push(kept)
            .push(mark)
            .push(eye)
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into()
    }

    /// Which parts the imports of this assembly left out, since they lie in files of their own.
    fn missing_note<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{container, text};
        let files: Vec<String> = Self::assembly(cx)
            .files()
            .iter()
            .flat_map(|file| file.missing_files.iter().cloned())
            .collect();
        (!files.is_empty()).then(|| {
            let files = workspace_kit::documents::and_list(&files);
            let note = format!("Left out, since they lie in other files: {files}");
            container(
                text(note)
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DIMMED_INK)
                    .wrapping(text::Wrapping::WordOrGlyph),
            )
            .padding([2, 6])
            .into()
        })
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn parts_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        use iced::widget::{column, container, text};
        let hidden = &Self::session(cx).hidden;
        let exporting = self.export.is_some();
        let selected: HashSet<Uuid> = self.export.as_ref().map_or_else(
            || {
                let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
                state.map_or_default(|s| s.view.selected_parts.iter().copied().collect())
            },
            |dialog| dialog.picked_parts(&self.listed(cx)).into_iter().collect(),
        );
        let mut rows = column![];
        let instances = Self::instances(cx);
        let patterns = Self::patterns(cx);
        let places = Self::pattern_places(&patterns, &instances);
        let pattern_rows = |after: Option<Uuid>| {
            places
                .iter()
                .filter(move |(part, _)| *part == after)
                .filter_map(|(_, id)| patterns.iter().find(|p| p.id == *id))
                .flat_map(|p| self.pattern_rows(cx, p, &instances, &selected))
        };
        let beside_gutter = |row| {
            container(row).padding(iced::Padding {
                left: icara::timeline::GUTTER,
                ..iced::Padding::ZERO
            })
        };
        if instances.is_empty() && Self::assembly(cx).parts().is_empty() {
            let none = text("No parts yet")
                .size(icara::theme::TEXT_ROW)
                .color(icara::theme::DISABLED_INK);
            rows = rows.push(beside_gutter(container(none).padding([6, 6]).into()));
        }
        let comments = annotations::open_counts(cx.view);
        for instance in &instances {
            let id = instance.id;
            let target = RowTarget::Instance(id);
            let keyed = target.clone();
            let kind = cx
                .view
                .module_of(instance.source)
                .and_then(|m| cx.shared.kinds.of(m));
            let inline = Self::is_inline(cx, instance.source);
            let glyph = Kind::placeholder(kind);
            let note = self.row_note(cx, instance);
            let name = self.name_cell(&target, Self::instance_name(cx, id), Some(note));
            let commented = comments.get(&instance.source).copied().unwrap_or_default();
            let trailing = self.row_marks(cx, instance, hidden.contains(&id), commented);
            let error = self.instance_error(cx, instance);
            let row = icara::tree_row(
                if inline {
                    icara::RowIcon::Icon(glyph)
                } else {
                    icara::RowIcon::Linked(glyph)
                },
                name,
            )
            .trailing(trailing)
            .error(error.is_some())
            .selected(
                selected.contains(&id) || (!exporting && self.params.shown_uses.contains(&id)),
            )
            .picks(self.analysis.measuring())
            .on_press(Message::Row(RowMessage::Select(id)))
            .toggles(exporting)
            .on_double_click(Message::Row(RowMessage::Open(id)))
            .on_key(move |key| row_key(&keyed, key))
            .on_right_press(move |at| Message::OpenMenu(target.clone(), at));
            let tip = error.or_else(|| self.placed_material_tip(cx, &[id], instance.source));
            rows = rows.extend(self.row_with_inside(cx, id, 0.0, with_tip(row, tip)));
            rows = rows.extend(pattern_rows(Some(id)));
        }
        rows = rows.extend(pattern_rows(None));
        for row in self.unplaced_part_rows(cx) {
            rows = rows.push(beside_gutter(row));
        }
        let mut below = column![];
        below = below.push(icara::link_button(
            "+ Insert",
            cx.writing(
                (Self::draft(cx).is_none() && self.export.is_none())
                    .then_some(Message::Picker(super::boundary::PickerMessage::Open(None))),
            ),
        ));
        let alone = Self::assembly(cx).instances().len() == 1;
        if alone && Self::draft(cx).is_none() && cx.read_only.is_none() {
            below = below.push(
                container(
                    text("Insert a second part to join them")
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding([2, 6]),
            );
        }
        below = below.extend(Self::missing_note(cx));
        rows = rows.push(beside_gutter(below.into()));
        let body = icara::scrollable(rows);
        icara::collapsible_panel(
            "Parts",
            cx.shared.parts_collapsed,
            Message::TogglePartsPanel,
            None,
            body,
        )
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
    }

    /// Greyed rows of the inline parts no instance places, each offering Place.
    fn unplaced_part_rows<'a>(&'a self, cx: &ViewCx<'a>) -> Vec<iced::Element<'a, Message>> {
        let mut rows = Vec::new();
        let free = Self::draft(cx).is_none() && self.export.is_none();
        let instances = Self::instances(cx);
        for part in Self::assembly(cx).parts() {
            if instances.iter().any(|i| i.source == part.data) {
                continue;
            }
            let data = part.data;
            let target = RowTarget::Part(data);
            let keyed = target.clone();
            rows.push(
                icara::tree_row(
                    icara::RowIcon::Icon(icara::Icon::Part),
                    self.name_cell(
                        &target,
                        part.name.clone(),
                        Some(IN_THIS_ASSEMBLY.to_string()),
                    ),
                )
                .state(icara::RowState::RolledBack)
                .says(Some("not placed"))
                .trailing(iced::Element::from(icara::link_button(
                    "Place",
                    cx.writing(free.then_some(Message::Row(RowMessage::Place(data)))),
                )))
                .on_double_click(Message::Row(RowMessage::OpenPart(data)))
                .on_key(move |key| row_key(&keyed, key))
                .on_right_press(move |at| Message::OpenMenu(target.clone(), at))
                .into(),
            );
        }
        rows
    }

    pub(crate) fn joints_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        use iced::widget::{column, container, mouse_area, text};
        let mut rows = column![];
        let joints = Self::joints(cx);
        let links = Self::motion_links(cx);
        let drafted = Self::draft_joint(cx).map(|j| j.id);
        // A new link stays below all until it is accepted, so no row moves under the next pick.
        let made = Self::draft(cx)
            .filter(|draft| matches!(draft.draft.origin, DraftOrigin::New(())))
            .and_then(|_| Self::draft_link(cx))
            .map(|link| link.id);
        let new = |link: &MotionLink| made == Some(link.id);
        let selected = self.selected_joint(cx);
        if joints.is_empty() {
            rows = rows.push(
                container(
                    text("No joints yet")
                        .size(icara::theme::TEXT_ROW)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding([6, 6]),
            );
        }
        for joint in joints {
            let id = joint.id;
            let target = RowTarget::Joint(id);
            let error = self.joint_error(cx, id);
            let warning = self.joint_warning(cx, &joint);
            let name = self.name_cell(&target, joint.name.clone(), None);
            let keyed = target.clone();
            let row = icara::tree_row(icara::RowIcon::Icon(joint_icon(joint.kind)), name)
                .error(error.is_some())
                .warning(error.is_none() && warning.is_some())
                .state(if drafted == Some(id) {
                    icara::RowState::Draft
                } else {
                    icara::RowState::Normal
                })
                .selected(selected == Some(id) || self.params.shown_uses.contains(&id))
                .on_press(Message::Row(RowMessage::SelectJoint(id)))
                .on_double_click(Message::Row(RowMessage::EditJoint(id)))
                .on_key(move |key| row_key(&keyed, key))
                .on_right_press(move |at| Message::OpenMenu(target.clone(), at));
            rows = rows.push(
                mouse_area(with_tip(
                    row,
                    error.or(warning).or_else(|| self.motion_note(cx, &joint)),
                ))
                .on_enter(Message::Row(RowMessage::HoverJoint(Some(id))))
                .on_exit(Message::Row(RowMessage::HoverJoint(None))),
            );
            for link in links.iter().filter(|link| link.uses(id) && !new(link)) {
                rows = rows.push(self.link_row(cx, link, Some(id)));
            }
        }
        let listed = |link: &MotionLink| {
            let mut sides = link.motion.sides.iter().flatten();
            !new(link) && sides.any(|side| Self::assembly(cx).joint(side.joint).is_some())
        };
        // Someone else may have deleted the joints of an edited one.
        for link in links.iter().filter(|link| !listed(link)) {
            rows = rows.push(self.link_row(cx, link, None));
        }
        let rows: iced::Element<'_, Message> = if selected.is_some() {
            icara::press_outside(rows, |at| Message::Row(RowMessage::PressOutsideJoints(at)))
        } else {
            rows.into()
        };
        let body = icara::scrollable(container(rows).padding(iced::Padding {
            left: icara::timeline::GUTTER,
            ..iced::Padding::ZERO
        }));
        icara::collapsible_panel(
            "Joints",
            cx.shared.joints_collapsed,
            Message::ToggleJointsPanel,
            None,
            body,
        )
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
    }

    /// Entries of a row's menu, `in_view` in the order of a part's menu in the view, which starts
    /// with those that lead to the part.
    #[expect(clippy::too_many_lines, reason = "one arm per kind of row")]
    pub(crate) fn menu_items(
        &self,
        cx: &ViewCx<'_>,
        target: &RowTarget,
        in_view: bool,
    ) -> Vec<icara::MenuItem<Message>> {
        let free = Self::draft(cx).is_none();
        let when = |message| free.then_some(Message::Row(message));
        let rename = || menu_item("Rename", when(RowMessage::StartRename(target.clone())));
        match *target {
            RowTarget::Inside(ref path) => Self::inside_menu(cx, path, in_view),
            RowTarget::Instance(id) => {
                let grounded = Self::assembly(cx).instance(id).is_some_and(|i| i.grounded);
                let inline = Self::assembly(cx)
                    .instance(id)
                    .is_some_and(|i| Self::is_inline(cx, i.source));
                let edit = Self::edit_item(cx, &[id]);
                let open = Self::open_item(id);
                let (first, last) = if in_view {
                    (vec![edit, open], Vec::new())
                } else {
                    (Vec::new(), vec![open, edit])
                };
                let mut items = first;
                if in_view {
                    // Its row has the eye for this.
                    let hidden = Self::session(cx).hidden.contains(&id);
                    items.push(menu_item(
                        if hidden { "Show" } else { "Hide" },
                        Some(Message::Row(RowMessage::ToggleHidden(id))),
                    ));
                }
                items.extend([
                    rename(),
                    self.move_blocker(cx, id).map_or_else(
                        || menu_item("Move", when(RowMessage::Move(id))).shortcut("M"),
                        |reason| menu_item("Move", None).detail(reason),
                    ),
                    Self::parameters_blocker(cx, id).map_or_else(
                        || menu_item("Parameters", when(RowMessage::Parameters(id))),
                        |reason| menu_item("Parameters", None).detail(reason),
                    ),
                ]);
                items.extend(self.position_items(cx, id));
                items.push(
                    menu_item(
                        if grounded { "Unground" } else { "Ground" },
                        when(RowMessage::ToggleGround(id)),
                    )
                    .shortcut("G"),
                );
                items.extend(last);
                if inline {
                    items.push(menu_item(
                        "Move to own document",
                        when(RowMessage::OwnDocument(id)),
                    ));
                }
                items.push(menu_item("Delete", when(RowMessage::Delete(id))).shortcut("Del"));
                items
            }
            RowTarget::Pattern(id) => self.pattern_menu(cx, id),
            RowTarget::Copy(id) => self.copy_menu(cx, id, in_view),
            RowTarget::Joint(id) => {
                let mut items = vec![menu_item("Edit", when(RowMessage::EditJoint(id)))];
                if animation::OFFERED {
                    items.push(self.animate_blocker(cx, id).map_or_else(
                        || {
                            menu_item(
                                "Animate joint",
                                free.then_some(Message::Animation(AnimationMessage::Joint(id))),
                            )
                        },
                        |reason| menu_item("Animate joint", None).detail(reason),
                    ));
                    items.push(if self.model_animates(cx) {
                        menu_item(
                            "Animate model",
                            free.then_some(Message::Animation(AnimationMessage::Model)),
                        )
                    } else {
                        menu_item("Animate model", None).detail("No joint can move")
                    });
                }
                if !Self::assembly(cx).solves_together() {
                    // It stores where the parts stand, so it waits until that is known.
                    let waits = if self.animation.is_some() {
                        Some("Stop the animation first")
                    } else {
                        (!self.cache.shown_landed(cx.view, self.data))
                            .then_some("The model is building")
                    };
                    items.push(waits.map_or_else(
                        || {
                            menu_item("Solve joints together", when(RowMessage::SolveTogether))
                                .detail("A loop of joints then keeps its limits too")
                        },
                        |reason| menu_item("Solve joints together", None).detail(reason),
                    ));
                }
                items.push(Self::tool(cx).link_refusal_of(id).map_or_else(
                    || {
                        menu_item(
                            "Motion link",
                            free.then_some(Message::AddMotionLink(Some(id))),
                        )
                    },
                    |reason| menu_item("Motion link", None).detail(reason.note()),
                ));
                items.push(rename());
                items.push(menu_item("Delete", when(RowMessage::DeleteJoint(id))).shortcut("Del"));
                items
            }
            RowTarget::MotionLink(id) => {
                let mut items = vec![menu_item("Edit", when(RowMessage::EditLink(id)))];
                let changed = (Self::assembly(cx).motion_link(id))
                    .and_then(|link| self.changed_teeth(cx, link));
                if changed.is_some() {
                    items.push(menu_item(
                        "Update to the new teeth",
                        when(RowMessage::UpdateLink(id)),
                    ));
                }
                items.push(rename());
                items.push(menu_item("Delete", when(RowMessage::DeleteLink(id))).shortcut("Del"));
                items
            }
            RowTarget::Part(data) => vec![
                menu_item("Open", Some(Message::Row(RowMessage::OpenPart(data)))),
                rename(),
                menu_item("Place", when(RowMessage::Place(data))),
                menu_item(
                    "Move to own document",
                    when(RowMessage::PartOwnDocument(data)),
                ),
                menu_item("Delete", when(RowMessage::DeletePart(data))),
            ],
            RowTarget::Explosion(id) => Self::explosion_menu(id, free),
            RowTarget::Step(id) => Self::step_menu(cx, id),
        }
    }

    pub(crate) fn menu_layer<'a>(&'a self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let (target, position) = self.menu.as_ref()?;
        let items = cx.guard_menu(self.menu_items(cx, target, false), Self::reads);
        let window = cx.viewport.bounds();
        let height = icara::menu::menu_height(&items);
        let position = iced::Point::new(
            position
                .x
                .clamp(0.0, (window.width - icara::menu::MENU_WIDTH).max(0.0)),
            position.y.clamp(0.0, (window.height - height).max(0.0)),
        );
        Some(icara::context_menu(
            position,
            &items,
            None,
            |_| Message::Poll,
            Message::CloseMenu,
        ))
    }

    /// Asks to delete `name`, the instance or pattern `id`, naming what goes with it.
    fn delete_question(&self, cx: &ViewCx<'_>, id: Uuid, name: &str) -> String {
        let removal = self.removal(cx, id);
        let assembly = Self::assembly(cx);
        let joints = |ids: &[Uuid]| {
            let joints = ids.iter().filter_map(|id| assembly.joint(*id));
            joints.map(|j| j.name.clone()).collect::<Vec<_>>()
        };
        let links = removal.links.iter();
        let links = links.filter_map(|id| assembly.motion_link(*id));
        let links: Vec<String> = links.map(|link| link.name.clone()).collect();
        let linked = (!links.is_empty()).then(|| format!("So will {}.", and_list(&links)));
        let emptied = removal.emptied.iter();
        let emptied: Vec<String> = emptied.map(|id| Self::pattern_name(cx, *id)).collect();
        let sentences: Vec<String> = joined_sentence(&joints(&removal.joints), "it")
            .into_iter()
            .chain(joined_sentence(&joints(&removal.on_copies), "its copies"))
            .chain(linked)
            .chain(self.going_sentences(cx, &removal.patterns))
            .chain(emptied_sentence(&emptied))
            .collect();
        format!("Delete {name}? {}", sentences.join(" "))
    }

    /// The confirm before an instance goes with the joints and patterns on it, a pattern with those copying it, or an inline part with its instances.
    pub(crate) fn delete_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let question = match *self.confirm_delete.as_ref()? {
            RowTarget::Instance(id) => self.delete_question(cx, id, &Self::instance_name(cx, id)),
            RowTarget::Pattern(id) => self.delete_question(cx, id, &Self::pattern_name(cx, id)),
            RowTarget::Part(part) => {
                delete_part_question(cx.view, cx.data, part, self.built(cx).as_deref())
            }
            RowTarget::Joint(_)
            | RowTarget::Copy(_)
            | RowTarget::MotionLink(_)
            | RowTarget::Inside(_)
            | RowTarget::Explosion(_)
            | RowTarget::Step(_) => return None,
        };
        let body = iced::widget::text(question).size(icara::theme::TEXT_BODY);
        let footer = icara::dialog_footer(
            ("Cancel", Some(Message::Row(RowMessage::CancelDelete))),
            ("Delete", Some(Message::Row(RowMessage::ConfirmDelete))),
        );
        Some(iced::widget::opaque(
            iced::widget::container(icara::dialog::modal(
                icara::footed_panel("Delete", body, footer)
                    .style(icara::theme::panel_style)
                    .width(420),
            ))
            .center(iced::Length::Fill),
        ))
    }

    /// A press on the row of the instance or copy `id`: picks it into Measure, the Parts field of
    /// a pattern or the open step of the Explode dialog while that is open, else selects it.
    fn select_row(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if self.pattern_field == Some(PatternField::Parts) {
            Self::click_part_row(cx, Some(id));
        } else if Self::draft_explosion(&cx.read()).is_some() {
            self.toggle_step_parts(cx, &[id]);
        } else if self.analysis.measuring() {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.toggle_measured_part(id);
                });
        } else {
            self.selected_joint = None;
            self.hovered_joint = None;
            self.clear_parameter_selection();
            Self::select_instance(&cx.read(), Some(id));
        }
    }

    /// Opens the part or assembly `source` in its own tab.
    fn open_source(cx: &mut Cx<'_>, source: project::DataId) {
        if let Some(document) = cx.view.owner_of(source) {
            cx.request(workspace::Request::OpenTab {
                document,
                data: source,
                select: None,
            });
        }
    }

    /// Row actions of the parts, joints and exploded views.
    #[expect(clippy::too_many_lines, reason = "one arm per row action")]
    pub(crate) fn update_rows(
        &mut self,
        cx: &mut Cx<'_>,
        message: RowMessage,
    ) -> iced::Task<Message> {
        // The pointer leaves a Joints row on its way into the row's menu.
        if !matches!(message, RowMessage::HoverJoint(_)) {
            self.menu = None;
            workspace_kit::pick_list::update(cx.viewport, &PickListMessage::Close);
        }
        let editable = Self::draft(&cx.read()).is_none();
        match message {
            RowMessage::Select(id) => {
                if let Some(task) = self.comment_on_row(cx, id) {
                    return task;
                }
                self.select_row(cx, id);
            }
            RowMessage::ToggleExplosion(id)
            | RowMessage::EditExplosion(id)
            | RowMessage::DuplicateExplosion(id)
            | RowMessage::DeleteExplosion(id) => self.update_explosion_row(cx, id, &message),
            RowMessage::SelectInside(path) => self.select_inside(cx, path),
            RowMessage::ToggleInside(path) => {
                if !self.open_inside.remove(&path) {
                    self.open_inside.insert(path);
                }
            }
            RowMessage::OpenInside(path) => Self::open_placed(cx, &path, None),
            RowMessage::OpenAround(path) => Self::open_around(cx, &path),
            RowMessage::Open(id) => {
                if let Some(source) = Self::assembly(&cx.read()).instance(id).map(|i| i.source) {
                    Self::open_source(cx, source);
                }
            }
            RowMessage::EditInPlace(way) if editable => Self::edit_in_place(cx, way),
            RowMessage::Move(id) if editable => self.move_instance(cx, id),
            RowMessage::Parameters(id) if editable => self.edit_parameters(cx, id),
            RowMessage::ToggleFlexible(id) if editable => self.toggle_flexible(cx, id),
            RowMessage::Positions(id) if editable => self.edit_positions(cx, id),
            RowMessage::ToggleGround(id) if editable => self.toggle_ground(cx, id),
            RowMessage::ToggleHidden(id) => Self::toggle_hidden(cx, id),
            RowMessage::ToggleHiddenInside(path) => Self::toggle_hidden_inside(cx, path),
            RowMessage::Delete(id) if editable => {
                if self.removal(&cx.read(), id).is_alone() {
                    self.commit_delete(cx, vec![AssemblyTransaction::RemoveInstance(id)]);
                } else {
                    self.confirm_delete = Some(RowTarget::Instance(id));
                    cx.request(workspace::Request::ShowView);
                }
            }
            RowMessage::OwnDocument(id) if editable => {
                if let Some(source) = Self::assembly(&cx.read()).instance(id).map(|i| i.source) {
                    Self::move_to_own_document(cx, source);
                }
            }
            RowMessage::ConfirmDelete => match self.confirm_delete.take() {
                Some(RowTarget::Instance(id) | RowTarget::Pattern(id)) => {
                    let removal = self.removal(&cx.read(), id);
                    let edits = Self::assembly(&cx.read()).remove(&removal);
                    self.commit_delete(cx, edits);
                }

                Some(RowTarget::Part(part)) => self.delete_part(cx, part),
                Some(
                    RowTarget::Joint(_)
                    | RowTarget::Copy(_)
                    | RowTarget::MotionLink(_)
                    | RowTarget::Inside(_)
                    | RowTarget::Explosion(_)
                    | RowTarget::Step(_),
                )
                | None => {}
            },
            RowMessage::Place(part) if editable => self.insert(cx, part),
            RowMessage::OpenPart(part) => Self::open_source(cx, part),
            RowMessage::OpenComments(data) => cx.request(workspace::Request::OpenComments(data)),
            RowMessage::PartOwnDocument(part) if editable => Self::move_to_own_document(cx, part),
            RowMessage::DeletePart(part) if editable => {
                self.confirm_delete = Some(RowTarget::Part(part));
                cx.request(workspace::Request::ShowView);
            }
            RowMessage::CancelDelete => self.confirm_delete = None,
            RowMessage::EditJoint(id) => self.edit_joint(cx, id),
            RowMessage::SelectJoint(id) if Self::draft_link(&cx.read()).is_some() => {
                if Self::assembly(&cx.read()).joint(id).is_some() {
                    self.pick_link_joint(cx, id);
                }
            }
            RowMessage::SelectJoint(id) => {
                self.hovered_joint = Some(id);
                self.selected_joint = Some(id);
                self.clear_parameter_selection();
                Self::select_instance(&cx.read(), None);
            }
            RowMessage::PressOutsideJoints(at) => {
                if !cx.layout.beside_drawer(at) {
                    self.selected_joint = None;
                }
            }
            RowMessage::DeleteJoint(id) if editable => {
                if self.selected_joint == Some(id) {
                    self.selected_joint = None;
                }
                self.commit_delete(cx, vec![AssemblyTransaction::RemoveJoint(id)]);
            }
            RowMessage::EditLink(id) => self.edit_link(cx, id),
            RowMessage::UpdateLink(id) if editable => self.update_link(cx, id),
            RowMessage::DeleteLink(id) if editable => {
                if self.selected_joint == Some(id) {
                    self.selected_joint = None;
                }
                self.commit_delete(cx, vec![AssemblyTransaction::RemoveMotionLink(id)]);
            }
            RowMessage::SolveTogether if editable => {
                let Some(built) = self.standing(cx) else {
                    return iced::Task::none();
                };
                let changes = built.solve_together(Self::assembly(&cx.read()));
                Self::commit(cx, |data, cb| {
                    for change in changes {
                        data.apply_persistent(change, cb);
                    }
                });
            }
            RowMessage::HoverJoint(id) => self.hovered_joint = id,
            RowMessage::StartRename(target) if editable => {
                // A hold opens the other row's menu without finishing the current name.
                self.commit_rename(cx);
                let text = match &target {
                    RowTarget::Instance(id) | RowTarget::Copy(id) => {
                        Self::instance_name(&cx.read(), *id)
                    }
                    RowTarget::Inside(path) => Self::placed_name(&cx.read(), path),
                    RowTarget::Pattern(id) => Self::pattern_name(&cx.read(), *id),
                    RowTarget::Joint(id) => Self::assembly(&cx.read())
                        .joint(*id)
                        .map_or_default(|j| j.name.clone()),
                    RowTarget::MotionLink(id) => Self::assembly(&cx.read())
                        .motion_link(*id)
                        .map_or_default(|link| link.name.clone()),
                    RowTarget::Part(part) => Self::source_name(&cx.read(), *part),
                    RowTarget::Explosion(id) => Self::assembly(&cx.read())
                        .explosion(*id)
                        .map_or_default(|e| e.name.clone()),
                    RowTarget::Step(_) => return iced::Task::none(),
                };
                if matches!(target, RowTarget::Explosion(_)) {
                    cx.shared.look_ups.open(LookUp::Views);
                }
                if matches!(target, RowTarget::Instance(_)) {
                    // The menu of a part in the view opens over folded and closed panels too.
                    cx.shared.parts_collapsed = false;
                    cx.request(workspace::Request::ShowPanels);
                }
                self.renaming = Some((target, text));
                return icara::system_keyboard::focus(RENAME_FIELD)
                    .chain(iced::widget::operation::select_all(RENAME_FIELD));
            }
            RowMessage::RenameInput(text) => {
                if let Some((_, renaming)) = &mut self.renaming {
                    *renaming = text;
                }
            }
            RowMessage::CommitRename => self.commit_rename(cx),
            RowMessage::SelectPattern(_)
            | RowMessage::TogglePattern(_)
            | RowMessage::ToggleCopies(_)
            | RowMessage::EditPattern(_)
            | RowMessage::DeletePattern(_)
            | RowMessage::LeaveOut(_)
            | RowMessage::LeaveOutSelected
            | RowMessage::TakeOut(_)
            | RowMessage::BreakUp(_) => self.update_pattern_row(cx, &message),
            RowMessage::Move(_)
            | RowMessage::EditInPlace(_)
            | RowMessage::Parameters(_)
            | RowMessage::ToggleFlexible(_)
            | RowMessage::Positions(_)
            | RowMessage::ToggleGround(_)
            | RowMessage::Delete(_)
            | RowMessage::OwnDocument(_)
            | RowMessage::Place(_)
            | RowMessage::PartOwnDocument(_)
            | RowMessage::DeletePart(_)
            | RowMessage::DeleteJoint(_)
            | RowMessage::DeleteLink(_)
            | RowMessage::UpdateLink(_)
            | RowMessage::SolveTogether
            | RowMessage::StartRename(_) => {}
        }
        iced::Task::none()
    }

    /// Commits the inline rename. Empty and unchanged names revert.
    fn commit_rename(&mut self, cx: &mut Cx<'_>) {
        let Some((target, text)) = self.renaming.take() else {
            return;
        };
        let name = text.trim().to_string();
        if name.is_empty() {
            return;
        }
        let tx = match target {
            RowTarget::Instance(id) if Self::sole_inline(&cx.read(), id).is_some() => {
                Self::rename_sole_inline(cx, id, name);
                return;
            }
            RowTarget::Instance(id) if Self::instance_name(&cx.read(), id) != name => {
                AssemblyTransaction::EditInstance {
                    id,
                    change: InstanceChange::Rename(name),
                }
            }
            RowTarget::Joint(id)
                if Self::assembly(&cx.read())
                    .joint(id)
                    .is_some_and(|j| j.name != name) =>
            {
                AssemblyTransaction::EditJoint {
                    id,
                    change: JointChange::Rename(name),
                }
            }
            RowTarget::Pattern(id) if Self::pattern_name(&cx.read(), id) != name => {
                AssemblyTransaction::EditPattern {
                    id,
                    change: InstancePatternChange::Rename(name),
                }
            }
            RowTarget::MotionLink(id)
                if (Self::assembly(&cx.read()).motion_link(id)).is_some_and(|l| l.name != name) =>
            {
                AssemblyTransaction::EditMotionLink {
                    id,
                    change: MotionLinkChange::Rename(name),
                }
            }
            RowTarget::Part(data) if Self::source_name(&cx.read(), data) != name => {
                AssemblyTransaction::RenameInlinePart { data, name }
            }
            RowTarget::Explosion(id)
                if Self::assembly(&cx.read())
                    .explosion(id)
                    .is_some_and(|e| e.name != name) =>
            {
                AssemblyTransaction::EditExplosion {
                    id,
                    change: ExplosionChange::Rename(name),
                }
            }
            _ => return,
        };
        Self::commit_tx(cx, tx);
    }

    /// The assembly's own part that `id` alone places.
    fn sole_inline(cx: &ViewCx<'_>, id: Uuid) -> Option<project::DataId> {
        let instances = Self::assembly(cx).instances();
        let source = instances.iter().find(|i| i.id == id)?.source;
        let alone = instances.iter().filter(|i| i.source == source).count() == 1;
        (alone && Self::is_inline(cx, source)).then_some(source)
    }

    /// Names the part `id` alone places `name`, so its tab and the Insert dialog say the same.
    fn rename_sole_inline(cx: &mut Cx<'_>, id: Uuid, name: String) {
        let read = cx.read();
        let Some(data) = Self::sole_inline(&read, id) else {
            return;
        };
        let Some(instance) = Self::assembly(&read).instance(id) else {
            return;
        };
        if Self::instance_name(&read, id) == name {
            return;
        }
        // A name of its own would hide the part's, but without one an instance placed second
        // shows its number behind it.
        let own = if instance.number > 1 {
            name.clone()
        } else {
            String::new()
        };
        let mut txs = Vec::new();
        if Self::source_name(&read, data) != name {
            txs.push(AssemblyTransaction::RenameInlinePart { data, name });
        }
        if instance.name != own {
            txs.push(AssemblyTransaction::EditInstance {
                id,
                change: InstanceChange::Rename(own),
            });
        }
        if !txs.is_empty() {
            Self::commit(cx, |data, cb| {
                for tx in txs {
                    data.apply_persistent(tx, cb);
                }
            });
        }
    }

    /// Grounds or ungrounds `id` as one undo step, grounding it where it stands.
    pub(crate) fn toggle_ground(&self, cx: &mut Cx<'_>, id: Uuid) {
        Self::cancel_part_drag(cx);
        let Some(built) = self.built(&cx.read()) else {
            return;
        };
        let txs = Self::assembly(&cx.read()).toggle_ground(id, &built);
        if txs.is_empty() {
            return;
        }
        Self::commit(cx, |data, cb| {
            for tx in txs {
                data.apply_persistent(tx, cb);
            }
        });
    }

    /// Why Move can't place `id`, `None` while it is free to move.
    pub(crate) fn move_blocker(&self, cx: &ViewCx<'_>, id: Uuid) -> Option<String> {
        let built = self.built(cx)?;
        if built.freedom(id) == (Freedom::Free { root: id }) {
            return None;
        }
        if let Some((_, error)) = built.instance_errors.iter().find(|(i, _)| *i == id) {
            return Some(match error {
                SourceError::Empty => "The part has no body".into(),
                SourceError::Fails => "The part doesn't build, open it to fix it".into(),
                SourceError::NothingWithValues => {
                    "The part builds nothing with its parameter values".into()
                }
                error => error.to_string(),
            });
        }
        if let Some(copy) = built.copies.iter().find(|c| c.id == id) {
            return Some(format!(
                "Placed by {}",
                Self::pattern_name(cx, copy.pattern)
            ));
        }
        let assembly = Self::assembly(cx);
        if assembly.instance(id).is_some_and(|i| i.grounded) {
            return Some("Grounded, unground it first".into());
        }
        let joint = self
            .holding_joint(cx, id)
            .and_then(|joint| assembly.joint(joint));
        let placed = built.model.occurrences.iter().any(|o| o.id == id);
        // The model built last may lack the part, or still hold it by what let go of it since.
        if self.cache.building(cx.data) && !(placed && joint.is_some()) {
            return Some(crate::export::BUILDING.into());
        }
        Some(joint.map_or_else(
            || "Held by its joints".into(),
            |joint| format!("Placed by {}", joint.name),
        ))
    }

    /// The joint that places `id`, else one that uses it.
    pub(crate) fn holding_joint(&self, cx: &ViewCx<'_>, id: Uuid) -> Option<Uuid> {
        let built = self.built(cx)?;
        let assembly = Self::assembly(cx);
        built
            .joint_moves
            .iter()
            .find(|(_, moved)| *moved == Some(id))
            .map(|(joint, _)| *joint)
            .filter(|joint| assembly.joint(*joint).is_some())
            .or_else(|| assembly.joints().iter().find(|j| j.uses(id)).map(|j| j.id))
    }

    /// Opens the Move dialog of `id`'s placement, else says what holds it.
    pub(crate) fn move_instance(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        self.open_move(cx, id, true);
    }

    /// Opens the Move dialog of `id`'s placement, else says what holds it, keeping the
    /// Interference panel open behind it unless `close_interference`.
    pub(crate) fn open_move(&mut self, cx: &mut Cx<'_>, id: Uuid, close_interference: bool) {
        if Self::draft(&cx.read()).is_some() {
            return;
        }
        if let Some(reason) = self.move_blocker(&cx.read(), id) {
            cx.request(workspace::Request::Notice(reason));
            return;
        }
        let Some(instance) = Self::assembly(&cx.read()).instance(id).cloned() else {
            return;
        };
        self.picker = None;
        if close_interference {
            self.close_analysis(&cx.read());
        } else {
            self.analysis.close_measure(cx.viewport);
            self.analysis.hide_section_panel(cx.viewport);
        }
        self.open_draft(cx, DraftItem::Instance(instance), false, false);
    }
}

/// What F2, Delete and H do with the keyboard's ring on the row of `target`.
pub fn row_key(target: &RowTarget, key: &Key) -> Option<Message> {
    let message = match (key.as_ref(), target) {
        (Key::Named(Named::F2), RowTarget::Copy(_)) => return None,
        (Key::Named(Named::F2), _) => RowMessage::StartRename(target.clone()),
        (Key::Named(Named::Delete | Named::Backspace), RowTarget::Instance(id)) => {
            RowMessage::Delete(*id)
        }
        (Key::Named(Named::Delete | Named::Backspace), RowTarget::Joint(id)) => {
            RowMessage::DeleteJoint(*id)
        }
        (Key::Named(Named::Delete | Named::Backspace), RowTarget::MotionLink(id)) => {
            RowMessage::DeleteLink(*id)
        }
        (Key::Named(Named::Delete | Named::Backspace), RowTarget::Pattern(id)) => {
            RowMessage::DeletePattern(*id)
        }
        (Key::Named(Named::Delete | Named::Backspace), RowTarget::Part(data)) => {
            RowMessage::DeletePart(*data)
        }
        (Key::Named(Named::Delete | Named::Backspace), RowTarget::Explosion(id)) => {
            RowMessage::DeleteExplosion(*id)
        }
        (Key::Character("h"), RowTarget::Instance(id) | RowTarget::Copy(id)) => {
            RowMessage::ToggleHidden(*id)
        }
        (Key::Character("h"), RowTarget::Pattern(id)) => RowMessage::ToggleCopies(*id),
        (Key::Character("h"), RowTarget::Explosion(id)) => RowMessage::ToggleExplosion(*id),
        _ => return None,
    };
    Some(Message::Row(message))
}

/// `row` with `tip`, when there is one.
pub fn with_tip(
    row: icara::TreeRow<'_, Message>,
    tip: Option<String>,
) -> iced::Element<'_, Message> {
    row.mark_tip(tip.clone()).tip(tip).into()
}

/// "Rigid 1 joins it and will be deleted with it.", `None` without joints.
fn joined_sentence(joints: &[String], what: &str) -> Option<String> {
    (!joints.is_empty()).then(|| {
        format!(
            "{} {} {what} and will be deleted with it.",
            and_list(joints),
            if joints.len() == 1 { "joins" } else { "join" },
        )
    })
}
