//! Debug driver messages and dumps of the Assembly workspace.

use crate::analysis::{AnalysisMessage, SectionMessage};
use crate::assembly::boundary::{DraftMessage, Message, PickerMessage, RowMessage};
use crate::assembly::export::ExportMessage;
use crate::assembly::joints::SnapField;
use crate::assembly::panels::RowTarget;
use crate::assembly::{AssemblyWorkspace, ViewCx};
use crate::parameters::ParamMessage;

use assembly_module::freedom::Freedom;
use assembly_module::joint::{JointAxis, JointKind, Snap};
use modeling_workspace::viewport::state::ModelingViewportState;
use nalgebra::{Isometry3, Vector3};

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
    /// Maps a debug command name to a message of the assembly.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn debug_assembly_message(
        &self,
        cx: &ViewCx<'_>,
        head: &str,
        arg: &str,
    ) -> Option<Message> {
        let section = self.analysis.section_shown();
        if let Some(message) = crate::analysis::debug_message(head, arg, &Self::user(cx).sections) {
            return Some(Message::Analysis(message));
        }
        let nth = |n: &str| n.parse::<usize>().ok();
        let nth_instance = |n: &str| Some(Self::instances(cx).get(nth(n)?)?.id);
        let nth_joint = |n: &str| Some(Self::assembly(cx).joints().get(nth(n)?)?.id);
        let nth_part = |n: &str| Some(Self::assembly(cx).parts().get(nth(n)?)?.data);
        let nth_document = |n: &str| {
            let mut docs: Vec<(String, project::DataId)> = cx
                .view
                .documents()
                .map(|d| (d.name().into_owned(), d.primary()))
                .collect();
            docs.sort();
            Some(docs.get(nth(n)?)?.1)
        };
        let field = |name: &str| match name {
            "first" | "1" => Some(SnapField::First),
            "second" | "2" => Some(SnapField::Second),
            _ => None,
        };
        Some(match head {
            "add" if arg == "insert" => Message::Picker(PickerMessage::Open(None)),
            "add" if arg == "joint" => Message::AddJoint,
            "newpart" => Message::NewPart,
            "export" => Message::Export(match arg.split_once(':') {
                None => ExportMessage::Open,
                Some((format, path)) => ExportMessage::SaveTo(
                    crate::export::Format::from_extension(format)?,
                    path.into(),
                ),
            }),
            "joint" => Message::AddJoint,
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
            "jface" => Message::Draft(DraftMessage::OtherFace(field(arg)?)),
            "field" => Message::Draft(DraftMessage::Activate(field(arg)?)),
            "clear" => Message::Draft(DraftMessage::Clear(field(arg)?)),
            "flip" if section => {
                Message::Analysis(AnalysisMessage::Section(SectionMessage::ToggleFlip))
            }
            "flip" => Message::Draft(DraftMessage::ToggleFlip),
            "value" if section => {
                let (_, text) = arg.split_once('=').unwrap_or(("", arg));
                Message::SectionOffset(text.into())
            }
            "value" => {
                let (name, text) = arg.split_once('=').unwrap_or(("", arg));
                let draft = Self::draft(cx)?;
                let number = crate::assembly::dialogs::numbers_of(&draft.item)
                    .iter()
                    .find(|n| {
                        name.is_empty() || n.label().eq_ignore_ascii_case(&name.replace('_', " "))
                    })?;
                Message::Draft(DraftMessage::Number(*number, text.into()))
            }
            "accept" | "finish" => Message::Draft(DraftMessage::Accept),
            "cancel" => Message::Draft(DraftMessage::Cancel),
            "ground" if arg.is_empty() => Message::Ground,
            "ground" => Message::Row(RowMessage::ToggleGround(nth_instance(arg)?)),
            "move" if arg.is_empty() => Message::Move,
            "move" => Message::Row(RowMessage::Move(nth_instance(arg)?)),
            "part" => Message::Row(RowMessage::Select(nth_instance(arg)?)),
            "parthide" => Message::Row(RowMessage::ToggleHidden(nth_instance(arg)?)),
            "partopen" => Message::Row(RowMessage::Open(nth_instance(arg)?)),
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
            "parammenu" => Message::ParamMenu(arg.into(), iced::Point::new(200.0, 300.0)),
            "editparam" => Message::Params(ParamMessage::Edit(arg.into())),
            "paramname" => Message::Params(ParamMessage::NameInput(arg.into())),
            "paramexpr" => Message::Params(ParamMessage::ExpressionInput(arg.replace('_', " "))),
            "paramcommit" => Message::Params(ParamMessage::Commit),
            "delparam" => Message::Params(ParamMessage::AskDelete(arg.into())),
            "confirmdelparam" => Message::Params(ParamMessage::ConfirmDelete),
            "showuses" => Message::Params(ParamMessage::ShowUses(arg.into())),
            "tabkey" => Message::TabKey,
            _ => return None,
        })
    }

    /// The lines the debug driver logs for `command`.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn debug_lines(&self, cx: &ViewCx<'_>, command: &str) -> Vec<String> {
        if command != "dump" {
            return Vec::new();
        }
        let mut lines = Vec::new();
        let built = self.built(cx);
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let model = state.as_ref().and_then(|s| s.model.clone());
        let world = |snap: &Snap| {
            model
                .as_ref()
                .and_then(|m| snap.frame(&m.0))
                .map_or_else(|| "gone".into(), |f| frame_text(&f))
        };
        for instance in Self::instances(cx) {
            let freedom = built
                .as_ref()
                .map_or("none", |b| match b.freedom(instance.id) {
                    Freedom::Held => "held",
                    Freedom::Free { .. } => "free",
                    Freedom::Joint {
                        turns: true,
                        slides: true,
                        ..
                    } => "turns+slides",
                    Freedom::Joint { turns: true, .. } => "turns",
                    Freedom::Joint { .. } => "slides",
                });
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
            lines.push(format!(
                "debug dump instance: {} grounded={} freedom={freedom} placement={:?} bounds={bounds:?} errors={errors:?}",
                Self::instance_name(cx, instance.id),
                instance.grounded,
                instance.placement,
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
                            crate::assembly::joints::at_label(&snap.at),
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
                "debug dump joint: {} kind={:?} axis={:?} offset={:?} angle={} flip={} first=[{}] second=[{}] moves={moved:?} error={error:?} expressions={:?}",
                joint.name,
                joint.kind,
                joint.axis,
                joint.offset,
                joint.angle_deg,
                joint.flip,
                snap(joint.first.as_deref()),
                snap(joint.second.as_deref()),
                joint
                    .expressions
                    .iter()
                    .map(|(n, e)| format!("{}={}", n.label(), e.text))
                    .collect::<Vec<_>>(),
            ));
        }
        if let Some(state) = &state {
            if let Some(pick) = &state.hovered_snap_pick {
                let frame = model
                    .as_ref()
                    .and_then(|m| pick.frame(&m.0))
                    .map_or_else(|| "none".into(), |f| frame_text(&f));
                lines.push(format!(
                    "debug dump hovered snap: {:?} {frame}",
                    pick.point.kind
                ));
            }
            lines.push(format!(
                "debug dump manipulator: {:?} drag={:?} selected={:?} scene={:?} frame={:?}",
                state.manipulator,
                state.manipulator_drag.as_ref().map(|d| (d.handle, d.value)),
                state.selected_part,
                state.scene_bounds,
                state.free_frame,
            ));
            lines.push(format!(
                "debug dump part drag: draggable={} drag={:?}",
                state.part_motions.len(),
                state
                    .part_drag
                    .as_ref()
                    .map(|d| (d.instance, d.angle_deg, d.offset, d.shift)),
            ));
        }
        lines.push(format!(
            "debug dump assembly: field={:?} draft={:?} picker={:?} hidden={:?}",
            self.field,
            Self::draft(cx).map(|d| (d.item.id(), d.preview, d.history.len())),
            self.picker.as_ref().map(|p| p.selected),
            Self::session(cx).hidden,
        ));
        lines
    }
}
