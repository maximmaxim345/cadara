//! Debug driver messages and dumps of the Assembly workspace.

use crate::animation::AnimationMessage;
use crate::boundary::{DraftMessage, Message, PickerMessage, RowMessage};
use crate::dialogs::{Number, LIMITS};
use crate::explode::ExplodeMessage;
use crate::export::ExportMessage;
use crate::joints::SnapField;
use crate::panels::RowTarget;
use crate::positions::{Position, PositionMessage};
use crate::slide::SlideMessage;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace_kit::analysis::{AnalysisMessage, SectionMessage};
use workspace_kit::documents::instance_name;
use workspace_kit::look_up::LookUp;
use workspace_kit::parameters::ParamMessage;
use workspace_kit::pick_list::PickListMessage;

use assembly_module::build::SourceError;
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointAxis, JointKind, JointLimits, Snap};
use assembly_module::number::Numbered;
use assembly_module::swing::Swing;
use assembly_module::tool::explode::StepMove;
use assembly_module::tool::pattern::{PatternField, PatternType};
use modeling_module::operation::pattern::WorldAxis;
use modeling_workspace::viewport::part_drag::PartMotion;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::HandleTarget;
use nalgebra::{Isometry3, Vector3};

/// Each number typed as an expression, as `label=text`.
fn expressions(item: &impl Numbered) -> Vec<String> {
    item.expressions()
        .iter()
        .map(|(number, expression)| format!("{}={}", item.label(*number), expression.text))
        .collect()
}

/// The limits of `joint`, those a Rigid, Revolute, Slider or Cylindrical joint has not left out for them.
fn limits_text(joint: &Joint) -> String {
    if joint.kind.slides_across() || joint.kind.swings() {
        return format!("{:?}", joint.limits);
    }
    let JointLimits { angle, offset, .. } = joint.limits;
    format!("JointLimits {{ angle: {angle:?}, offset: {offset:?} }}")
}

/// The tilt and direction of a Ball `joint`, nothing for another.
fn swing_text(joint: &Joint) -> String {
    if !joint.kind.swings() {
        return String::new();
    }
    let Swing {
        tilt_deg,
        direction_deg,
    } = joint.swing;
    format!(" tilt={tilt_deg} direction={direction_deg}")
}

const fn freedom_text(freedom: &Freedom) -> &'static str {
    match freedom {
        Freedom::Held => "held",
        Freedom::Linkage { .. } => "linkage",
        Freedom::Free { .. } => "free",
        Freedom::Joint {
            across: Some(_), ..
        } => "turns+slides across",
        Freedom::Joint { ball: Some(_), .. } => "turns every way",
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
        if let Some(message) = self.comments.debug_message(cx, head, arg) {
            return Some(Message::Comment(message));
        }
        if let Some(message) = workspace_kit::views::debug_message(head, arg, Self::views_setup(cx))
        {
            return Some(Message::Views(message));
        }
        let nth = |n: &str| n.parse::<usize>().ok();
        let nth_instance = |n: &str| Some(Self::instances(cx).get(nth(n)?)?.id);
        let nth_joint = |n: &str| Some(Self::assembly(cx).joints().get(nth(n)?)?.id);
        let nth_pattern = |n: &str| Some(Self::assembly(cx).patterns().get(nth(n)?)?.id);
        let nth_copy = |n: &str| Some(self.built(cx)?.copies.get(nth(n)?)?.id);
        let nth_explosion = |n: &str| Some(Self::assembly(cx).explosions().get(nth(n)?)?.id);
        let nth_step = |n: &str| Some(Self::draft_explosion(cx)?.steps.get(nth(n)?)?.id);
        let explode = |message| Message::Draft(DraftMessage::Explode(message));
        let nth_link = |n: &str| Some(Self::assembly(cx).motion_links().get(nth(n)?)?.id);
        let nth_inside = |at: &str| Self::debug_path(&self.built(cx)?.model, at);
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
        let axis = Self::draft_joint(cx).map_or_default(|j| j.axis);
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
            "partslist" => Message::TogglePartsList,
            "units" => Message::SetUnits(workspace_kit::units::named(Self::units(cx), arg)),
            "export" => Message::Export(match arg.split_once(':') {
                None => ExportMessage::Open,
                Some((format, path)) => ExportMessage::SaveTo(
                    workspace_kit::export::Format::from_extension(format)?,
                    path.into(),
                ),
            }),
            "print" => Message::Export(ExportMessage::Print),
            "exportreplace" | "printopen" => Message::Export(ExportMessage::Save),
            _ if head.starts_with("export") || head.starts_with("print") => {
                let message = self
                    .export
                    .as_ref()?
                    .debug_message(head, arg, &self.listed(cx))?;
                Message::Export(ExportMessage::Dialog(message))
            }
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
            "insert" if arg == "file" => Message::Picker(PickerMessage::FromFile),
            "motionlink" => Message::AddMotionLink(nth_joint(arg)),
            "linkmotion" => {
                let (side, number) = arg.split_once('=')?;
                let number = assembly_module::number::Number::JOINT
                    .into_iter()
                    .find(|n| n.label(axis).eq_ignore_ascii_case(number))?;
                Message::Draft(DraftMessage::SetLinked(field(side)?, number))
            }
            "reverse" => Message::Draft(DraftMessage::ToggleReverse),
            "useteeth" => Message::Draft(DraftMessage::UseTeeth),
            "interlock" => Message::Draft(DraftMessage::Interlock),
            "updatelink" => Message::Row(RowMessage::UpdateLink(nth_link(arg)?)),
            "editlink" => Message::Row(RowMessage::EditLink(nth_link(arg)?)),
            "dellink" => Message::Row(RowMessage::DeleteLink(nth_link(arg)?)),
            "hoverlink" => Message::Row(RowMessage::HoverJoint(nth_link(arg))),
            "selectlink" => Message::Row(RowMessage::SelectJoint(nth_link(arg)?)),
            "linkrename" => Message::Row(RowMessage::StartRename(RowTarget::MotionLink(nth_link(
                arg,
            )?))),
            "linkmenu" => Message::OpenMenu(
                RowTarget::MotionLink(nth_link(arg)?),
                iced::Point::new(200.0, 500.0),
            ),
            "inside" => Message::Row(RowMessage::SelectInside(nth_inside(arg)?)),
            "insidefold" => Message::Row(RowMessage::ToggleInside(nth_inside(arg)?)),
            "insidehide" => Message::Row(RowMessage::ToggleHiddenInside(nth_inside(arg)?)),
            "insideopen" => Message::Row(RowMessage::OpenInside(nth_inside(arg)?)),
            "insidemenu" => Message::OpenMenu(
                RowTarget::Inside(nth_inside(arg)?),
                iced::Point::new(200.0, 300.0),
            ),
            "pickchoose" => Message::PickList(PickListMessage::Choose(arg.parse().ok()?)),
            "pickhover" => Message::PickList(PickListMessage::Hover(arg.parse().ok())),
            "insert" => Message::Picker(PickerMessage::Open(nth_document(arg))),
            "insertfilter" => Message::Picker(PickerMessage::Filter(arg.to_owned())),
            "insertsrc" => Message::Picker(PickerMessage::Insert(nth_document(arg)?)),
            "jtype" => Message::Draft(DraftMessage::SetKind(match arg {
                "rigid" => JointKind::Rigid,
                "revolute" => JointKind::Revolute,
                "slider" => JointKind::Slider,
                "cylindrical" => JointKind::Cylindrical,
                "planar" => JointKind::Planar,
                "ball" => JointKind::Ball,
                _ => return None,
            })),
            "jaxis" => Message::Draft(DraftMessage::SetAxis(match arg {
                "x" => JointAxis::X,
                "y" => JointAxis::Y,
                "z" => JointAxis::Z,
                _ => return None,
            })),
            "limits" => Message::ToggleLimits,
            "jlimit" => {
                Message::Draft(DraftMessage::ToggleLimit(LIMITS.into_iter().find(|n| {
                    n.label(axis).eq_ignore_ascii_case(&arg.replace('_', " "))
                })?))
            }
            "jface" => Message::Draft(DraftMessage::OtherFace(field(arg)?)),
            "field" => Message::Draft(DraftMessage::Activate(field(arg)?)),
            "clear" => Message::Draft(DraftMessage::Clear(field(arg)?)),
            "flip" if section => {
                Message::Analysis(AnalysisMessage::Section(SectionMessage::ToggleFlip))
            }
            "flip" if Self::draft_explosion(cx).is_some() => explode(ExplodeMessage::Flip),
            "flip" => Message::Draft(DraftMessage::ToggleFlip),
            "offsetbox" => Message::Draft(DraftMessage::EditBox(Self::box_number(cx)?)),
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
                let number = Self::dialog_numbers(cx).into_iter().find(|n| {
                    name.is_empty() || n.label(axis).eq_ignore_ascii_case(&name.replace('_', " "))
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
                let id = Self::overridden_parameter(cx, name)?;
                Message::Draft(DraftMessage::Override(id, text.into()))
            }
            "overridereset" => {
                let id = Self::overridden_parameter(cx, arg)?;
                Message::Draft(DraftMessage::ResetOverride(id))
            }
            "explode" if arg.is_empty() => Message::Explode,
            "explode" => Message::Row(RowMessage::EditExplosion(nth_explosion(arg)?)),
            "explosioneye" => Message::Row(RowMessage::ToggleExplosion(nth_explosion(arg)?)),
            "explosioncopy" => Message::Row(RowMessage::DuplicateExplosion(nth_explosion(arg)?)),
            "explosiondelete" => Message::Row(RowMessage::DeleteExplosion(nth_explosion(arg)?)),
            "explosionrename" => Message::Row(RowMessage::StartRename(RowTarget::Explosion(
                nth_explosion(arg)?,
            ))),
            "explosionmenu" => Message::OpenMenu(
                RowTarget::Explosion(nth_explosion(arg)?),
                iced::Point::new(200.0, 500.0),
            ),
            "puttogether" => Message::PutTogether,
            "slide" => Message::Slide(SlideMessage::To(arg.parse().ok()?)),
            "playexploded" => Message::Slide(SlideMessage::TogglePlay),
            "playframe" => Message::Slide(self.play_frame_at(arg.parse().ok()?)?),
            "evenly" => explode(ExplodeMessage::Evenly(!Self::tool(cx).open_step()?.evenly)),
            "suggeststeps" => explode(ExplodeMessage::Suggest),
            "traillines" => explode(ExplodeMessage::Trails(!Self::draft_explosion(cx)?.trails)),
            "step" => explode(ExplodeMessage::Open(nth_step(arg)?)),
            "nextstep" => explode(ExplodeMessage::NextStep),
            "stepup" => explode(ExplodeMessage::Move(nth_step(arg)?, StepMove::Up)),
            "stepdown" => explode(ExplodeMessage::Move(nth_step(arg)?, StepMove::Down)),
            "stepdelete" => explode(ExplodeMessage::Delete(nth_step(arg)?)),
            "stepmenu" => Message::OpenMenu(
                RowTarget::Step(nth_step(arg)?),
                iced::Point::new(700.0, 200.0),
            ),
            "along" => explode(match arg {
                "x" => ExplodeMessage::Axis(0),
                "y" => ExplodeMessage::Axis(1),
                "z" => ExplodeMessage::Axis(2),
                "" => ExplodeMessage::PickAlong,
                _ => return None,
            }),
            "partflexible" => Message::Row(RowMessage::ToggleFlexible(nth_instance(arg)?)),
            "partpositions" => Message::Row(RowMessage::Positions(nth_instance(arg)?)),
            "position" => {
                let (name, text) = arg.split_once('=')?;
                let position = Self::debug_position(cx, name)?;
                Message::Draft(DraftMessage::Position(PositionMessage::Type(
                    position,
                    text.into(),
                )))
            }
            "positionreset" => {
                let position = Self::debug_position(cx, arg)?;
                Message::Draft(DraftMessage::Position(PositionMessage::Reset(position)))
            }
            "part" => Message::Row(RowMessage::Select(nth_instance(arg)?)),
            "parthide" => Message::Row(RowMessage::ToggleHidden(nth_instance(arg)?)),
            "partopen" => Message::Row(RowMessage::Open(nth_instance(arg)?)),
            "partinplace" | "embedpart" => {
                let way = if arg.contains('/') {
                    nth_inside(arg)?
                } else {
                    vec![nth_instance(arg)?]
                };
                Message::Row(RowMessage::EditInPlace(way))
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
            "solvetogether" => Message::Row(RowMessage::SolveTogether),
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
            "openparams" => Message::OpenLookUp(LookUp::Parameters),
            "openviews" => Message::OpenLookUp(LookUp::Views),
            _ => return None,
        })
    }

    /// The parameter `name` of the part the open dialog places.
    fn overridden_parameter(cx: &ViewCx<'_>, name: &str) -> Option<uuid::Uuid> {
        let source = Self::draft_instance(cx)?.source;
        let part = Self::placed_part(cx, source)?;
        part.parameters()
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.id)
    }

    /// The number of a joint in the open Positions dialog that `name` stands for, `Hinge` its first
    /// one and `Hinge/offset` a certain one, spaces written as `_`.
    fn debug_position(cx: &ViewCx<'_>, name: &str) -> Option<Position> {
        let (joint, number) = name.split_once('/').unwrap_or((name, ""));
        let moving = Self::moving_joints(cx, Self::draft_instance(cx)?);
        let joint = (moving.iter()).find(|m| m.name.replace(' ', "_") == joint)?;
        let position = joint.positions().find(|p| {
            let label = joint.label(p.number).replace(' ', "_");
            number.is_empty() || label.eq_ignore_ascii_case(number)
        });
        position
    }

    /// A line per flexible instance with its positions and per part in it with how it moves.
    fn flexible_lines(&self, cx: &ViewCx<'_>) -> Vec<String> {
        let mut lines = Vec::new();
        for instance in Self::instances(cx).iter().filter(|i| i.flexible.is_some()) {
            let name = Self::instance_name(cx, instance.id);
            let positions: Vec<String> = (Self::moving_joints(cx, instance).iter())
                .flat_map(|joint| {
                    let shown = |position: Position| {
                        let [own, set] = joint.values(position.number);
                        let label = joint.label(position.number).to_lowercase();
                        let said = (self.position_note(cx, instance, joint, &position))
                            .map_or_else(String::new, |said| format!(" said={said}"));
                        format!("{} {label}={set} in document={own}{said}", joint.name)
                    };
                    joint.positions().map(shown).collect::<Vec<_>>()
                })
                .collect();
            lines.push(format!(
                "debug dump positions: {name} {positions:?} note={:?} fails={:?}",
                self.positions_note(cx, instance),
                self.position_failure(cx, instance)
            ));
        }
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        for (path, motion) in state.iter().flat_map(|s| &s.inbox.part_motions) {
            let [outer @ .., part] = &path[..] else {
                continue;
            };
            let Some(around) = (!outer.is_empty())
                .then(|| self.placed_at(cx, outer))
                .flatten()
            else {
                continue;
            };
            let name = instance_name(cx.view, around.assembly.instances(), *part);
            let moves = match motion {
                PartMotion::Linkage { .. } => "linkage",
                _ => "joint",
            };
            let stands = (around.built.model.occurrences.iter())
                .find(|o| o.id == *part)
                .map(|o| frame_text(&(around.placement * o.placement)));
            lines.push(format!(
                "debug dump inside: {} {name} moves={moves} {}",
                Self::instance_name(cx, path[0]),
                stands.unwrap_or_default()
            ));
        }
        lines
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
        if let Some(dialog) = &self.export {
            lines.extend(dialog.print_dump(&self.listed(cx)));
        }
        lines.extend(self.views.dump::<assembly_module::AssemblyModule>(
            cx.view,
            cx.document,
            cx.data,
            cx.viewport,
        ));
        lines.extend(
            self.analysis
                .interference_dump(|piece| Self::piece_name(cx, piece)),
        );
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let model = state.as_ref().and_then(|s| s.view.model.clone());
        let world = |snap: &Snap| {
            model
                .as_ref()
                .and_then(|m| snap.frame(&m.0))
                .map_or_else(|| "gone".into(), |f| frame_text(&f))
        };
        lines.extend(self.comments_dump(cx));
        let wrongs = self.wrongs_inside(cx);
        for instance in Self::instances(cx) {
            let inside = wrongs.get(&instance.id);
            let freedom = built
                .as_ref()
                .map_or("none", |b| freedom_text(&b.freedom(instance.id)));
            let own = self.instance_error(cx, &instance, inside);
            let errors: Vec<String> = built
                .iter()
                .flat_map(|b| b.instance_errors.iter())
                .filter(|(i, e)| *i == instance.id && *e == SourceError::Empty)
                .map(|(_, e)| e.to_string())
                .filter(|e| !own.iter().any(|own| own.contains(e)))
                .chain(own.clone())
                .collect();
            let warnings: Vec<_> = Self::instance_warning(inside).into_iter().collect();
            let bounds = model.as_ref().and_then(|m| {
                m.0.occurrences
                    .iter()
                    .find(|o| o.id == instance.id)
                    .and_then(modeling_module::occurrence::Occurrence::placed_shape)
                    .and_then(|shape| shape.bounding_box())
            });
            let overrides: Vec<&str> = instance
                .overrides
                .values()
                .map(|e| e.text.as_str())
                .collect();
            lines.push(format!(
                "debug dump instance: {} grounded={} freedom={freedom} placement={:?} bounds={bounds:?} overrides={overrides:?} note={:?} errors={errors:?} expressions={:?} warnings={warnings:?}",
                Self::instance_name(cx, instance.id),
                instance.grounded,
                instance.placement,
                Self::overrides_note(cx, &instance),
                expressions(&instance),
            ));
        }
        lines.extend(self.flexible_lines(cx));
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
                            snap.at.label(),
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
                .map(|(_, e)| self.joint_error_text(cx, &joint, e));
            let moved = self
                .moved_by(cx, joint.id)
                .map(|id| Self::instance_name(cx, id));
            lines.push(format!(
                "debug dump joint: {} kind={:?} axis={:?} offset={:?} angle={}{} flip={} limits={} first=[{}] second=[{}] moves={moved:?} error={error:?} expressions={:?} together={}{}",
                joint.name,
                joint.kind,
                joint.axis,
                joint.offset,
                joint.angle_deg,
                swing_text(&joint),
                joint.flip,
                limits_text(&joint),
                snap(joint.first.as_deref()),
                snap(joint.second.as_deref()),
                expressions(&joint),
                joint.together,
                self.joint_warning(cx, &joint)
                    .map_or_else(String::new, |warning| format!(" warning={warning:?}")),
            ));
        }
        for pattern in Self::patterns(cx) {
            lines.push(format!(
                "debug dump pattern: {} parts={:?} kind={:?} skipped={:?} expressions={:?} error={:?} warning={:?} note={:?}",
                pattern.name,
                Self::copied_names(cx, &pattern),
                pattern.kind,
                pattern.skipped,
                expressions(&pattern),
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
        lines.extend(Self::explosion_lines(cx));
        lines.push(self.slide_dump(cx));
        for link in Self::motion_links(cx) {
            let sides: Vec<String> = (link.motion.sides.iter().flatten())
                .map(|side| {
                    let joint = Self::assembly(cx).joint(side.joint);
                    let axis = joint.map_or_default(|joint| joint.axis);
                    format!(
                        "{} {} per={} at={}",
                        joint.map_or("gone", |joint| joint.name.as_str()),
                        side.number.label(axis),
                        side.per,
                        side.at
                    )
                })
                .collect();
            let gears = (self.built(cx)).and_then(|built| built.gear_pair(&link.motion));
            let gears = gears.map(|pair| (pair.teeth(), pair.misfit(), pair.interlocked()));
            lines.push(format!(
                "debug dump motion link: {} {sides:?} reversed={} teeth={:?} gears={gears:?} error={:?}",
                link.name,
                link.motion.reversed,
                link.motion.teeth,
                self.link_error(cx, link.id),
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
            lines.extend(self.inside_dump(cx, state));
            let bar = self.suggestion_bar(cx);
            let labels: Vec<&str> = bar
                .iter()
                .flat_map(|bar| &bar.suggestions)
                .map(|s| s.label.as_str())
                .collect();
            lines.push(format!(
                "debug dump suggestions: selection={:?} detail={:?} {labels:?}",
                bar.as_ref().map(|bar| bar.label.as_str()),
                bar.as_ref().and_then(|bar| bar.detail.as_deref()),
            ));
            lines.push(format!(
                "debug dump part drag: draggable={} linkage={:?} drag={:?} label={:?}",
                state.inbox.part_motions.len(),
                (state.tools.part_drag.as_ref())
                    .and_then(|d| match d.motion {
                        PartMotion::Linkage { joint, .. } => self.linkage_value(joint),
                        _ => None,
                    })
                    .map(|own| (own.joint, own.angle_deg, own.offset, own.across)),
                state.tools.part_drag.as_ref().map(|d| (
                    &d.path,
                    d.angle_deg,
                    d.offset,
                    d.across,
                    d.shift,
                    d.handle
                )),
                self.part_drag_text(cx),
            ));
            let place = |at: iced::Rectangle| {
                [at.x, at.y, at.x + at.width, at.y + at.height].map(f32::round)
            };
            let label =
                (self.part_drag_text(cx)).and_then(|label| self.part_drag_label_at(cx, &label));
            lines.push(format!(
                "debug dump drag label: at={:?} lock={:?}",
                label.map(place),
                self.lock_mark_at(cx).map(place),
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
                Self::box_number(cx).is_some_and(|number| self.typing_in_box(number)),
            ));
            self.dump_pattern_handles(cx, &mut lines, state);
            for arrow in &state.inbox.way_arrows {
                lines.push(format!(
                    "debug dump way arrow: {} along={:.3?} at={:.3?}",
                    if arrow.turns { "turns" } else { "slides" },
                    arrow.along.to_array(),
                    arrow.at.to_array(),
                ));
            }
            lines.push(format!(
                "debug dump handles: joint={:?} hover={:?} lock={:?}",
                state.inbox.joint_handles.map(|h| h.instance),
                state.tools.joint_handle_hover,
                self.held_part(cx),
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
        for gap in self.export.iter().flat_map(|_| self.export_gaps(cx)) {
            lines.push(format!("debug dump export gap: {gap}"));
        }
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

    /// The exploded views with their steps, the one shown, and the arrows of the open Explode
    /// dialog with where a press takes each.
    fn explosion_lines(cx: &ViewCx<'_>) -> Vec<String> {
        let mut lines = Vec::new();
        let drafted = Self::draft_explosion(cx);
        let shown = Self::shown_explosion(cx).map(|e| e.id);
        let stored = Self::assembly(cx).explosions();
        for explosion in stored
            .iter()
            .filter(|e| drafted.is_none_or(|d| d.id != e.id))
            .chain(drafted)
        {
            let steps: Vec<String> = explosion
                .steps
                .iter()
                .map(|step| {
                    let parts: Vec<String> = step
                        .instances
                        .iter()
                        .map(|id| Self::instance_name(cx, *id))
                        .collect();
                    format!(
                        "{}mm{} along={:?} of={:?} parts={parts:?}",
                        step.distance,
                        if step.evenly { " each" } else { "" },
                        step.along.direction,
                        step.along.of.map(|id| Self::instance_name(cx, id)),
                    )
                })
                .collect();
            lines.push(format!(
                "debug dump exploded view: {} shown={} open={} steps={steps:?}",
                explosion.name,
                shown == Some(explosion.id),
                drafted.is_some_and(|d| d.id == explosion.id),
            ));
        }
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return lines;
        };
        for arrow in &state.inbox.arrows {
            let grab = arrow
                .outline(arrow.value, &state.view.camera, cx.viewport.bounds())
                .and_then(|line| {
                    let middle = (*line.first()? + *line.get(1)?) / 2.0;
                    state.view.camera.world_to_screen(
                        [middle.x.into(), middle.y.into(), middle.z.into()],
                        cx.viewport.bounds(),
                    )
                });
            lines.push(format!(
                "debug dump explode arrow: {:?} value={} grab={:?}",
                arrow.target,
                arrow.value,
                grab.map(|at| (at.x.round(), at.y.round())),
            ));
        }
        lines
    }
}
