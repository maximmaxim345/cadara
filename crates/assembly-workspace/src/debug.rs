//! Debug driver messages and dumps of the Assembly workspace.

use crate::animation::AnimationMessage;
use crate::boundary::{DraftMessage, Message, PickerMessage, RowMessage};
use crate::dialogs::{Number, LIMITS};
use crate::export::ExportMessage;
use crate::joints::SnapField;
use crate::panels::RowTarget;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace_kit::analysis::{AnalysisMessage, SectionMessage};
use workspace_kit::parameters::ParamMessage;

use assembly_module::freedom::Freedom;
use assembly_module::joint::{JointAxis, JointKind, Snap};
use assembly_module::tool::pattern::{PatternField, PatternType};
use modeling_module::operation::pattern::WorldAxis;
use modeling_workspace::viewport::part_drag::PartMotion;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::HandleTarget;
use nalgebra::{Isometry3, Vector3};

/// Each number typed as an expression, as `label=text`.
fn expressions(expressions: &assembly_module::number::Expressions) -> Vec<String> {
    expressions
        .iter()
        .map(|(number, expression)| format!("{}={}", number.label(), expression.text))
        .collect()
}

const fn freedom_text(freedom: &Freedom) -> &'static str {
    match freedom {
        Freedom::Held => "held",
        Freedom::Linkage { .. } => "linkage",
        Freedom::Free { .. } => "free",
        Freedom::Joint {
            turns: true,
            slides: true,
            ..
        } => "turns+slides",
        Freedom::Joint { turns: true, .. } => "turns",
        Freedom::Joint { .. } => "slides",
    }
}

/// A frame as its origin, X and Z.
fn frame_text(frame: &Isometry3<f64>) -> String {
    let p = frame.translation.vector;
    let x = frame.rotation * Vector3::x();
    let z = frame.rotation * Vector3::z();
    let round = |v: f64| (v * 1000.0).round() / 1000.0;
    format!(
        "origin=({}, {}, {}) x=({}, {}, {}) z=({}, {}, {})",
        round(p.x),
        round(p.y),
        round(p.z),
        round(x.x),
        round(x.y),
        round(x.z),
        round(z.x),
        round(z.y),
        round(z.z),
    )
}

impl AssemblyWorkspace {
    /// Adds a parameter from `name=expression` through the panel's own row editing.
    pub(crate) fn debug_add_parameter(&mut self, cx: &mut Cx<'_>, definition: &str) {
        let (name, expression) = definition.split_once('=').unwrap_or((definition, ""));
        for message in [
            ParamMessage::Add,
            ParamMessage::NameInput(name.into()),
            ParamMessage::ExpressionInput(expression.into()),
            ParamMessage::Commit,
        ] {
            let _ = self.update_parameters(cx, message);
        }
    }

    /// Maps a debug command name to a message of the assembly.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn debug_assembly_message(
        &self,
        cx: &ViewCx<'_>,
        head: &str,
        arg: &str,
    ) -> Option<Message> {
        let section = self.analysis.section_shown();
        if let Some(message) =
            workspace_kit::analysis::debug_message(head, arg, &Self::user(cx).sections)
        {
            return Some(Message::Analysis(message));
        }
        let nth = |n: &str| n.parse::<usize>().ok();
        let nth_instance = |n: &str| Some(Self::instances(cx).get(nth(n)?)?.id);
        let nth_joint = |n: &str| Some(Self::assembly(cx).joints().get(nth(n)?)?.id);
        let nth_pattern = |n: &str| Some(Self::assembly(cx).patterns().get(nth(n)?)?.id);
        let nth_copy = |n: &str| Some(self.built(cx)?.copies.get(nth(n)?)?.id);
        let nth_part = |n: &str| Some(Self::assembly(cx).parts().get(nth(n)?)?.data);
        let nth_document = |n: &str| {
            let mut docs: Vec<(String, project::DataId)> = cx
                .view
                .documents()
                .map(|d| (d.name().into_owned(), d.primary()))
                .collect();
            docs.sort_by(|a, b| {
                workspace_kit::ui::library::name_order(&a.0, &b.0).then(a.1.cmp(&b.1))
            });
            Some(docs.get(nth(n)?)?.1)
        };
        let field = |name: &str| match name {
            "first" | "1" => Some(SnapField::First),
            "second" | "2" => Some(SnapField::Second),
            _ => None,
        };
        let pattern_field = |name: &str| match name {
            "parts" => Some(PatternField::Parts),
            "axis" => Some(PatternField::Axis),
            _ => None,
        };
        Some(match head {
            "interference" => Message::Analysis(self.analysis.interference_debug(arg)?),
            "add" if arg == "insert" => Message::Picker(PickerMessage::Open(None)),
            "add" if arg == "joint" => Message::AddJoint,
            "newpart" => Message::NewPart,
            "export" => Message::Export(match arg.split_once(':') {
                None => ExportMessage::Open,
                Some((format, path)) => ExportMessage::SaveTo(
                    workspace_kit::export::Format::from_extension(format)?,
                    path.into(),
                ),
            }),
            "joint" => Message::AddJoint,
            "pattern" => Message::AddPattern,
            "fillholes" => Message::FillHoles,
            "pjoin" => Message::Draft(DraftMessage::JoinPatternPart),
            "pjoint" => Message::Draft(DraftMessage::SetPatternJoint(
                self.seen_holes().get(arg.parse::<usize>().ok()?)?.joint,
            )),
            "ptype" => Message::Draft(DraftMessage::SetPatternType(
                PatternType::ALL
                    .into_iter()
                    .find(|ty| ty.label().eq_ignore_ascii_case(arg))?,
            )),
            "paxis" => Message::Draft(DraftMessage::SetPatternAxis(match arg {
                "x" => WorldAxis::X,
                "y" => WorldAxis::Y,
                "z" => WorldAxis::Z,
                _ => return None,
            })),
            "pfield" => Message::Draft(DraftMessage::ActivatePattern(pattern_field(arg)?)),
            "pclear" => Message::Draft(DraftMessage::ClearPattern(pattern_field(arg)?)),
            "patternrow" => Message::Row(RowMessage::SelectPattern(nth_pattern(arg)?)),
            "patternopen" => Message::Row(RowMessage::TogglePattern(nth_pattern(arg)?)),
            "patternhide" => Message::Row(RowMessage::ToggleCopies(nth_pattern(arg)?)),
            "editpattern" => Message::Row(RowMessage::EditPattern(nth_pattern(arg)?)),
            "delpattern" => Message::Row(RowMessage::DeletePattern(nth_pattern(arg)?)),
            "patternrename" => Message::Row(RowMessage::StartRename(RowTarget::Pattern(
                nth_pattern(arg)?,
            ))),
            "patternmenu" => Message::OpenMenu(
                RowTarget::Pattern(nth_pattern(arg)?),
                iced::Point::new(200.0, 300.0),
            ),
            "copy" => Message::Row(RowMessage::Select(nth_copy(arg)?)),
            "copyhide" => Message::Row(RowMessage::ToggleHidden(nth_copy(arg)?)),
            "copyout" => Message::Row(RowMessage::LeaveOut(nth_copy(arg)?)),
            "copytake" => Message::Row(RowMessage::TakeOut(nth_copy(arg)?)),
            "patternbreak" => Message::Row(RowMessage::BreakUp(nth_pattern(arg)?)),
            "restoreplaces" => Message::Draft(DraftMessage::RestorePlaces),
            "copymenu" => Message::OpenMenu(
                RowTarget::Copy(nth_copy(arg)?),
                iced::Point::new(200.0, 300.0),
            ),
            "insert" => Message::Picker(PickerMessage::Open(nth_document(arg))),
            "insertsrc" => Message::Picker(PickerMessage::Insert(nth_document(arg)?)),
            "jtype" => Message::Draft(DraftMessage::SetKind(match arg {
                "rigid" => JointKind::Rigid,
                "revolute" => JointKind::Revolute,
                "slider" => JointKind::Slider,
                "cylindrical" => JointKind::Cylindrical,
                _ => return None,
            })),
            "jaxis" => Message::Draft(DraftMessage::SetAxis(match arg {
                "x" => JointAxis::X,
                "y" => JointAxis::Y,
                "z" => JointAxis::Z,
                _ => return None,
            })),
            "jlimit" => Message::Draft(DraftMessage::ToggleLimit(
                LIMITS
                    .into_iter()
                    .find(|n| n.label().eq_ignore_ascii_case(&arg.replace('_', " ")))?,
            )),
            "jface" => Message::Draft(DraftMessage::OtherFace(field(arg)?)),
            "field" => Message::Draft(DraftMessage::Activate(field(arg)?)),
            "clear" => Message::Draft(DraftMessage::Clear(field(arg)?)),
            "flip" if section => {
                Message::Analysis(AnalysisMessage::Section(SectionMessage::ToggleFlip))
            }
            "flip" => Message::Draft(DraftMessage::ToggleFlip),
            "offsetbox" => Message::Draft(DraftMessage::EditBox(Number::Offset)),
            "patbox" => Message::Draft(DraftMessage::EditBox(match arg {
                "count" => Number::Count,
                "spacing" => Number::Spacing,
                "angle" => Number::Angle,
                _ => return None,
            })),
            "value" if section => {
                let (_, text) = arg.split_once('=').unwrap_or(("", arg));
                Message::SectionOffset(text.into())
            }
            "value" => {
                let (name, text) = arg.split_once('=').unwrap_or(("", arg));
                let draft = Self::draft(cx)?;
                let number = Number::of(&draft.draft.item).into_iter().find(|n| {
                    name.is_empty() || n.label().eq_ignore_ascii_case(&name.replace('_', " "))
                })?;
                Message::Draft(DraftMessage::Number(number, text.into()))
            }
            "accept" | "finish" => Message::Draft(DraftMessage::Accept),
            "cancel" if self.export.is_some() => Message::Export(ExportMessage::Close),
            "cancel" => Message::Draft(DraftMessage::Cancel),
            "selecttool" => Message::Select,
            "ground" if arg.is_empty() => Message::Ground,
            "ground" => Message::Row(RowMessage::ToggleGround(nth_instance(arg)?)),
            "move" if arg.is_empty() => Message::Move,
            "move" => Message::Row(RowMessage::Move(nth_instance(arg)?)),
            "partparams" => Message::Row(RowMessage::Parameters(nth_instance(arg)?)),
            "override" => {
                let (name, text) = arg.split_once('=')?;
                let instance = Self::draft_instance(cx)?;
                let part = cx
                    .view
                    .open_data_by_id::<modeling_module::ModelingModule>(instance.source)?;
                let id = part
                    .persistent
                    .parameters()
                    .iter()
                    .find(|p| p.name == name)?
                    .id;
                Message::Draft(DraftMessage::Override(id, text.into()))
            }
            "part" => Message::Row(RowMessage::Select(nth_instance(arg)?)),
            "parthide" => Message::Row(RowMessage::ToggleHidden(nth_instance(arg)?)),
            "partopen" => Message::Row(RowMessage::Open(nth_instance(arg)?)),
            "partinplace" | "embedpart" => {
                Message::Row(RowMessage::EditInPlace(nth_instance(arg)?))
            }
            "partdelete" => Message::Row(RowMessage::Delete(nth_instance(arg)?)),
            "partowndoc" => Message::Row(RowMessage::OwnDocument(nth_instance(arg)?)),
            "place" => Message::Row(RowMessage::Place(nth_part(arg)?)),
            "inlinemenu" => Message::OpenMenu(
                RowTarget::Part(nth_part(arg)?),
                iced::Point::new(200.0, 300.0),
            ),
            "deletepart" => Message::Row(RowMessage::DeletePart(nth_part(arg)?)),
            "partrename" => Message::Row(RowMessage::StartRename(RowTarget::Instance(
                nth_instance(arg)?,
            ))),
            "partmenu" => Message::OpenMenu(
                RowTarget::Instance(nth_instance(arg)?),
                iced::Point::new(200.0, 300.0),
            ),
            "confirmdelete" => Message::Row(RowMessage::ConfirmDelete),
            "editjoint" => Message::Row(RowMessage::EditJoint(nth_joint(arg)?)),
            "hoverjoint" => Message::Row(RowMessage::HoverJoint(nth_joint(arg))),
            "selectjoint" => Message::Row(RowMessage::SelectJoint(nth_joint(arg)?)),
            "deljoint" => Message::Row(RowMessage::DeleteJoint(nth_joint(arg)?)),
            "jointrename" => {
                Message::Row(RowMessage::StartRename(RowTarget::Joint(nth_joint(arg)?)))
            }
            "jointmenu" => Message::OpenMenu(
                RowTarget::Joint(nth_joint(arg)?),
                iced::Point::new(200.0, 500.0),
            ),
            "renametext" => Message::Row(RowMessage::RenameInput(arg.replace('_', " "))),
            "renamecommit" => Message::Row(RowMessage::CommitRename),
            "animate" => Message::Animation(AnimationMessage::Joint(nth_joint(arg)?)),
            "animatemodel" => Message::Animation(AnimationMessage::Model),
            "janimate" => Message::Animation(AnimationMessage::Draft),
            "stopanimation" => Message::Animation(AnimationMessage::Stop),
            "parammenu" => Message::ParamMenu(arg.into(), iced::Point::new(200.0, 300.0)),
            "editparam" => Message::Params(ParamMessage::Edit(arg.into())),
            "editparamvalue" => Message::Params(ParamMessage::EditValue(arg.into())),
            "paramname" => Message::Params(ParamMessage::NameInput(arg.into())),
            "paramexpr" => Message::Params(ParamMessage::ExpressionInput(arg.into())),
            "paramcommit" => Message::Params(ParamMessage::Commit),
            "delparam" => Message::Params(ParamMessage::AskDelete(arg.into())),
            "confirmdelparam" => Message::Params(ParamMessage::ConfirmDelete),
            "showuses" => Message::Params(ParamMessage::ShowUses(arg.into())),
            "openparams" => Message::OpenParamsPanel,
            _ => return None,
        })
    }

    /// Lists the handles of the open Pattern dialog, where a drag should press each and where its
    /// box sits.
    fn dump_pattern_handles(
        &self,
        cx: &ViewCx<'_>,
        lines: &mut Vec<String>,
        state: &ModelingViewportState,
    ) {
        let boxes = self.pattern_boxes_at(cx);
        for handle in &modeling_workspace::viewport::pattern_handles::drawn(state) {
            let HandleTarget::Pattern(value) = handle.target else {
                continue;
            };
            let grab = state.view.camera.world_to_screen(
                handle.at(handle.value).to_array().map(f64::from),
                cx.viewport.bounds(),
            );
            let number = crate::pattern_handles::number_of(value);
            let value_box = boxes.iter().find(|(n, _)| Some(*n) == number);
            lines.push(format!(
                "debug dump pattern handle: {}={} grab={:?} hover={} drag={} box={:?} editing={}",
                value.label(),
                handle.value,
                grab.map(|at| (at.x.round(), at.y.round())),
                state.tools.pattern_handle_hover == Some(handle.target),
                state
                    .tools
                    .value_drag
                    .as_ref()
                    .is_some_and(|d| d.handle.target == handle.target),
                value_box.map(|(_, at)| (at.x.round(), at.y.round())),
                number.is_some_and(|n| self.typing_in_box(n)),
            ));
        }
    }

    /// The lines the debug driver logs for `command`.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn debug_lines(&self, cx: &ViewCx<'_>, command: &str) -> Vec<String> {
        if command != "dump" {
            return Vec::new();
        }
        let mut lines = Vec::new();
        let built = self.built(cx);
        lines.extend(self.analysis.measure_dump());
        lines.extend(
            self.analysis
                .interference_dump(|id| Self::instance_name(cx, id)),
        );
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let model = state.as_ref().and_then(|s| s.view.model.clone());
        let world = |snap: &Snap| {
            model
                .as_ref()
                .and_then(|m| snap.frame(&m.0))
                .map_or_else(|| "gone".into(), |f| frame_text(&f))
        };
        for instance in Self::instances(cx) {
            let freedom = built
                .as_ref()
                .map_or("none", |b| freedom_text(&b.freedom(instance.id)));
            let errors: Vec<String> = built
                .iter()
                .flat_map(|b| b.instance_errors.iter())
                .filter(|(i, _)| *i == instance.id)
                .map(|(_, e)| e.to_string())
                .collect();
            let bounds = model.as_ref().and_then(|m| {
                m.0.occurrences
                    .iter()
                    .find(|o| o.id == instance.id)
                    .and_then(modeling_module::occurrence::Occurrence::placed)
                    .and_then(|(shape, _)| shape.bounding_box())
            });
            let overrides: Vec<&str> = instance
                .overrides
                .values()
                .map(|e| e.text.as_str())
                .collect();
            lines.push(format!(
                "debug dump instance: {} grounded={} freedom={freedom} placement={:?} bounds={bounds:?} overrides={overrides:?} note={:?} errors={errors:?} expressions={:?}",
                Self::instance_name(cx, instance.id),
                instance.grounded,
                instance.placement,
                Self::overrides_note(cx, &instance),
                expressions(&instance.expressions),
            ));
        }
        for instance in Self::instances(cx)
            .iter()
            .filter(|i| Self::keeps_draft(cx, i))
        {
            lines.push(format!(
                "debug dump kept draft: {} under {}",
                Self::instance_name(cx, instance.id),
                Self::source_name(cx, instance.source)
            ));
        }
        for parameter in Self::assembly(cx).parameters().iter() {
            lines.push(format!(
                "debug dump parameter: {} = {}",
                parameter.name, parameter.expression.text
            ));
        }
        for (id, error) in built.iter().flat_map(|b| b.input_errors.iter()) {
            lines.push(format!("debug dump input error: {id} {error}"));
        }
        for part in Self::assembly(cx).parts() {
            let placed = Self::instances(cx)
                .iter()
                .filter(|i| i.source == part.data)
                .count();
            lines.push(format!(
                "debug dump inline part: {} data={} instances={placed}",
                part.name,
                part.data.uuid(),
            ));
        }
        for joint in Self::joints(cx) {
            let snap = |snap: Option<&Snap>| {
                snap.map_or_else(
                    || "none".into(),
                    |snap| {
                        format!(
                            "{} on {} {}",
                            crate::joints::at_label(&snap.at),
                            Self::instance_name(cx, snap.instance),
                            world(snap),
                        )
                    },
                )
            };
            let error = built
                .iter()
                .flat_map(|b| b.joint_errors.iter())
                .find(|(j, _)| *j == joint.id)
                .map(|(_, e)| e.to_string());
            let moved = self
                .moved_by(cx, joint.id)
                .map(|id| Self::instance_name(cx, id));
            lines.push(format!(
                "debug dump joint: {} kind={:?} axis={:?} offset={:?} angle={} flip={} limits={:?} first=[{}] second=[{}] moves={moved:?} error={error:?} expressions={:?}",
                joint.name,
                joint.kind,
                joint.axis,
                joint.offset,
                joint.angle_deg,
                joint.flip,
                joint.limits,
                snap(joint.first.as_deref()),
                snap(joint.second.as_deref()),
                expressions(&joint.expressions),
            ));
        }
        for pattern in Self::patterns(cx) {
            lines.push(format!(
                "debug dump pattern: {} parts={:?} kind={:?} skipped={:?} expressions={:?} error={:?} warning={:?} note={:?}",
                pattern.name,
                Self::copied_names(cx, &pattern),
                pattern.kind,
                pattern.skipped,
                expressions(&pattern.expressions),
                self.pattern_error(cx, pattern.id),
                self.pattern_warning(cx, &pattern),
                self.pattern_note(cx, &pattern),
            ));
        }
        for copy in built.iter().flat_map(|b| b.copies.iter()) {
            let placed = model.as_ref().and_then(|m| {
                let occurrence = m.0.occurrences.iter().find(|o| o.id == copy.id)?;
                Some(frame_text(&occurrence.placement))
            });
            lines.push(format!(
                "debug dump copy: {} of {} freedom={} {}",
                Self::instance_name(cx, copy.id),
                Self::pattern_name(cx, copy.pattern),
                built
                    .as_ref()
                    .map_or("none", |b| freedom_text(&b.freedom(copy.id))),
                placed.unwrap_or_else(|| "gone".into()),
            ));
        }
        if let Some(state) = &state {
            if let Some(pick) = &state.view.hovered_snap_pick {
                let frame = model
                    .as_ref()
                    .and_then(|m| pick.frame(&m.0))
                    .map_or_else(|| "none".into(), |f| frame_text(&f));
                let at = pick.point.at;
                let distance = state
                    .view
                    .camera
                    .world_to_screen(
                        [f64::from(at.x), f64::from(at.y), f64::from(at.z)],
                        cx.viewport.bounds(),
                    )
                    .map_or(f32::INFINITY, |p| p.distance(state.view.cursor_position));
                lines.push(format!(
                    "debug dump hovered snap: {:?} pick={:?} lit={:?} dist={distance:.0} {frame}",
                    pick.point.kind,
                    pick.pick.kind,
                    state.view.hovered.as_ref().map(|name| name.kind),
                ));
            }
            lines.push(workspace_kit::box_select::dump(state));
            lines.push(format!(
                "debug dump manipulator: {:?} drag={:?} selected={:?} scene={:?} frame={:?}",
                state.inbox.manipulator,
                state
                    .tools
                    .manipulator_drag
                    .as_ref()
                    .map(|d| (d.handle, d.value)),
                state.view.selected_parts,
                state.view.scene_bounds,
                state.inbox.free_frame,
            ));
            lines.push(format!(
                "debug dump part drag: draggable={} linkage={:?} drag={:?} label={:?}",
                state.inbox.part_motions.len(),
                (state.tools.part_drag.as_ref())
                    .and_then(|d| match d.motion {
                        PartMotion::Linkage { joint } => self.linkage_value(joint),
                        _ => None,
                    })
                    .map(|own| (own.joint, own.angle_deg, own.offset)),
                state.tools.part_drag.as_ref().map(|d| (
                    d.instance,
                    d.angle_deg,
                    d.offset,
                    d.shift,
                    d.handle
                )),
                self.part_drag_text(cx),
            ));
            let bounds = cx.viewport.bounds();
            let arrow = self.offset_handle(cx).and_then(|handles| {
                let [from, base, _] =
                    handles.slide_arrow(&state.view.camera, bounds, state.handle_scale())?;
                let middle = (from + base) / 2.0;
                state
                    .view
                    .camera
                    .world_to_screen([middle.x.into(), middle.y.into(), middle.z.into()], bounds)
            });
            lines.push(format!(
                "debug dump offset arrow: grab={:?}",
                arrow.map(|at| (at.x.round(), at.y.round()))
            ));
            lines.push(format!(
                "debug dump offset box: {:?} editing={}",
                self.offset_box_at(cx)
                    .map(|(center, value, _)| (center, value)),
                self.typing_in_box(Number::Offset),
            ));
            self.dump_pattern_handles(cx, &mut lines, state);
            lines.push(format!(
                "debug dump handles: joint={:?} hover={:?} lock={:?}",
                state.inbox.joint_handles.map(|h| h.instance),
                state.tools.joint_handle_hover,
                self.held_selection(cx),
            ));
        }
        lines.push(self.animation_dump(cx));
        if let Some(bar) = self.suggestion_bar(cx) {
            let labels: Vec<&str> = bar.suggestions.iter().map(|s| s.label.as_str()).collect();
            lines.push(format!(
                "debug dump suggestions: selection={:?} {labels:?}",
                bar.label
            ));
        }
        lines.push(format!(
            "debug dump assembly: field={:?} draft={:?} picker={:?} hidden={:?}",
            self.field,
            Self::draft(cx).map(|d| (d.draft.item.id(), d.draft.preview, d.draft.history.len())),
            self.picker
                .as_ref()
                .map(|p| (p.selected, p.filter.as_str())),
            Self::session(cx).hidden,
        ));
        lines.push(format!(
            "debug dump pattern field: {:?}",
            self.pattern_field
        ));
        if Self::draft(cx).is_some() {
            for line in self.status_lines(cx) {
                let level = match line.level() {
                    icara::StatusLevel::Error => "error",
                    icara::StatusLevel::Warning => "warning",
                    icara::StatusLevel::Info => "info",
                };
                lines.push(format!("debug dump status: {level}: {}", line.message()));
            }
            lines.push(format!(
                "debug dump accept: blocked={:?}",
                self.accept_blocker(cx)
            ));
        }
        lines
    }
}
