//! Debug driver dumps and messages of the part on screen.

use crate::part::constraint_tool::ConstraintMessage;
use crate::part::design_panel::StepMessage;
use crate::part::inserts::InsertMessage;
use crate::part::joints::JointMessage;
use crate::part::numbers::NumberMessage;
use crate::part::parameters::ParamMessage;
use crate::part::params::{DraftMessage, ExtentKind};
use crate::part::parts_panel::PanelMessage;
use crate::part::section::SectionMessage;
use crate::part::sketch::SketchMessage;
use crate::part::step_kind::StepKind;
use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::operation::{
    extrude::ExtrudeMode,
    joint::{JointKind, Snap},
    pattern::WorldAxis,
    sketch::{Plane, SketchConstraint, SketchPlane},
    ModelingOperation,
};
use modeling_module::session_data::SketchTool;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::constrain;
use modeling_workspace::viewport::navigation::view_cube;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::HandleShape;
use uuid::Uuid;
use workspace::Read;

impl PartWorkspace {
    /// Adds a parameter from `name=expression` through the panel's own row editing.
    pub(crate) fn debug_add_parameter(&mut self, cx: &mut Cx<'_>, definition: &str) {
        let (name, expression) = definition.split_once('=').unwrap_or((definition, ""));
        for message in [
            ParamMessage::Add,
            ParamMessage::NameInput(name.into()),
            ParamMessage::ExpressionInput(expression.replace('_', " ")),
            ParamMessage::Commit,
        ] {
            let _ = self.update_parameters(cx, message);
        }
    }

    /// Lists the pickable mesh of the current document: faces, edges, and
    /// their names, for debugging picking issues.
    pub(crate) fn debug_meshdump(cx: &ViewCx<'_>, lines: &mut Vec<String>) {
        let built = cx
            .view
            .open_data_by_id::<ModelingModule>(cx.data)
            .unwrap()
            .persistent
            .build_with(&modeling_workspace::inserts::ViewInputs::of_view(
                cx.view,
                cx.document,
            ));
        let mesh = modeling_workspace::viewport::scene_nodes::rich_mesh(&built);
        lines.push(format!(
            "meshdump: faces={} edges={} unnamed_edges={} unnamed={}",
            mesh.faces.len(),
            mesh.edges.len(),
            mesh.unnamed_edges.len(),
            mesh.unnamed
        ));
        for edge in &mesh.edges {
            let first = edge.polyline.first();
            let last = edge.polyline.last();
            lines.push(format!(
                "meshdump edge: {:?} pts={} {first:?}..{last:?}",
                edge.name.tag,
                edge.polyline.len()
            ));
        }
        for polyline in &mesh.unnamed_edges {
            lines.push(format!(
                "meshdump unnamed edge: pts={} {:?}..{:?}",
                polyline.len(),
                polyline.first(),
                polyline.last()
            ));
        }
    }

    /// Lists the value handle and where a drag should press it.
    fn dump_value_handle(cx: &ViewCx<'_>, lines: &mut Vec<String>, s: &ModelingViewportState) {
        let Some(handle) = s.value_handle else {
            return;
        };
        let bounds = cx.viewport.bounds();
        let grab = handle
            .outline(handle.value, &s.camera, bounds)
            .and_then(|line| match handle.shape {
                HandleShape::Arrow { .. } => Some(line[0].midpoint(line[1])),
                HandleShape::Arc { .. } => line.last().copied(),
            })
            .and_then(|p| {
                s.camera
                    .world_to_screen(p.to_array().map(f64::from), bounds)
            });
        lines.push(format!(
            "debug dump value handle: {:?}={} grab={grab:?} hover={} drag={:?}",
            handle.number,
            handle.value,
            s.value_handle_hover,
            s.value_drag.as_ref().map(|d| d.value),
        ));
    }

    /// Sketch pattern messages, `None` for names the pattern dialog does not take.
    pub(crate) fn debug_pattern_message(
        &self,
        cx: &ViewCx<'_>,
        head: &str,
        arg: &str,
    ) -> Option<Message> {
        use crate::part::params::PatternKind;
        use crate::part::sketch_patterns::{PatternField, PatternMessage};
        use modeling_module::operation::sketch_pattern::{AngleSpread, PatternValue};
        let open = self.sketch_pattern.is_some();
        let nth_pattern = || {
            let (_, sketch) = Self::active_sketch(cx)?;
            Some(sketch.patterns.get(arg.parse::<usize>().ok()?)?.0)
        };
        let message = |m| Some(Message::SketchPattern(m));
        match head {
            "spattern" => message(PatternMessage::Open(match arg {
                "mirror" => PatternKind::Mirror,
                "linear" => PatternKind::Linear,
                "circular" => PatternKind::Circular,
                _ => return None,
            })),
            "spfield" => message(PatternMessage::Activate(match arg {
                "curves" => PatternField::Curves,
                "direction" => PatternField::Direction,
                "direction2" => PatternField::SecondDirection,
                "center" => PatternField::Center,
                "line" => PatternField::MirrorLine,
                _ => return None,
            })),
            "spsecond" => message(PatternMessage::SecondDirection(arg != "off")),
            "spspread" => message(PatternMessage::Spread(match arg {
                "step" => AngleSpread::Step,
                _ => AngleSpread::Total,
            })),
            "selpat" => {
                nth_pattern().map(|id| Message::Constraint(ConstraintMessage::SelectConstraint(id)))
            }
            "editpat" => nth_pattern().and_then(|id| message(PatternMessage::Edit(id))),
            "flip" if open => message(PatternMessage::Flip),
            "value" if open => {
                let (name, text) = arg.split_once('=').unwrap_or(("count", arg));
                let value = [
                    PatternValue::Count,
                    PatternValue::Spacing,
                    PatternValue::SecondCount,
                    PatternValue::SecondSpacing,
                    PatternValue::Angle,
                ]
                .into_iter()
                .find(|v| v.label().eq_ignore_ascii_case(&name.replace('_', " ")))?;
                Some(Message::Number(NumberMessage::NumberText(
                    crate::part::numbers::Field::SketchPattern(value),
                    text.into(),
                )))
            }
            _ => None,
        }
    }

    /// Lists each reference image's corners and the calibration in progress.
    pub(crate) fn dump_images(&self, cx: &ViewCx<'_>, lines: &mut Vec<String>) {
        let Some(s) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        for (step, image) in s.model.iter().flat_map(|m| &m.0.images) {
            lines.push(format!(
                "debug dump image: {step} corners={:?} opacity={}",
                image.corners.map(|c| [c.x, c.y, c.z]),
                image.opacity,
            ));
        }
        if let Some(calibration) = &s.calibration {
            lines.push(format!(
                "debug dump calibration: points={:?} measured={:?} typed={:?}",
                calibration.points,
                calibration.measured(),
                self.calibration.as_ref().and_then(|c| c.distance.as_ref()),
            ));
        }
    }

    /// Lists the open draft's name and undo and redo depth, and the sketch tool.
    pub(crate) fn dump_draft(cx: &ViewCx<'_>, lines: &mut Vec<String>) {
        let session = Self::session(cx);
        lines.push(format!(
            "debug dump draft: {:?} tool={:?} sketch={:?}",
            session
                .draft
                .as_ref()
                .map(|d| (d.step.name.clone(), d.history.len(), d.redo.len())),
            session.active_tool,
            session.active_sketch,
        ));
    }

    /// Lists pick and selection state, including hover and selected names.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn dump_state(&self, cx: &ViewCx<'_>, lines: &mut Vec<String>) {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        lines.push(format!(
            "debug dump: active_field={:?} state={:?}",
            self.active_field,
            state.as_ref().map(|s| (
                s.pick_mode,
                s.selected.len(),
                s.hovered.is_some(),
                s.sketch_selection.clone(),
                s.picked_regions.len(),
                s.tool_state.pending.len(),
                s.picked_curves.len(),
            ))
        ));
        let fits: Vec<String> = self
            .tool_fits(cx)
            .into_iter()
            .map(|(kind, fit)| format!("{kind:?}={fit:?}"))
            .collect();
        lines.push(format!("debug dump tools: {}", fits.join(" ")));
        if let Some(s) = &state {
            let dof = Self::active_sketch(cx).map(|(_, sketch)| {
                let solved = modeling_module::operation::sketch_solve::solve_sketch(&sketch, None);
                (solved.status, solved.state)
            });
            let constraints = Self::active_sketch(cx).map(|(_, sketch)| sketch.constraints.len());
            lines.push(format!(
                "debug dump sketch: armed={:?} picks={:?} selection={:?} hover={:?} at={:?} dof={dof:?} constraints={constraints:?}",
                Self::armed_constraint(cx),
                s.constraint_picks,
                s.sketch_selection,
                s.sketch_hover,
                s.sketch_cursor,
            ));
            if let Some((_, sketch)) = Self::active_sketch(cx) {
                for (i, (id, constraint)) in sketch.constraints.iter().enumerate() {
                    lines.push(format!(
                        "debug dump constraint: {i} {} {}",
                        crate::part::constraint_tool::constraint_label(constraint),
                        if sketch.is_driven(*id) {
                            "driven"
                        } else {
                            "driving"
                        },
                    ));
                }
            }
        }
        if let Some(s) = state {
            lines.push(format!("debug dump hovered: {:?}", s.hovered));
            for pick in &s.selected {
                lines.push(format!(
                    "debug dump selected: {:?} {:?}",
                    pick.kind, pick.name
                ));
            }
            if let Some(step) = s.selected_part {
                lines.push(format!("debug dump selected: Part {step}"));
            }
            if let Some((snap, near)) = s.hovered_snap {
                lines.push(format!(
                    "debug dump snap under cursor: {snap:?} filled={near}"
                ));
            }
            for snap in &s.picked_snaps {
                lines.push(format!("debug dump picked snap: {:?}", snap.point));
            }
            lines.push(format!(
                "debug dump view cube: rect={:?} hover={:?} camera yaw={} pitch={} projection={:?}",
                view_cube::cube_rect(cx.viewport.bounds(), s.top_inset),
                s.view_cube_hover,
                s.camera.yaw,
                s.camera.pitch,
                s.camera.projection,
            ));
            lines.push(format!(
                "debug dump manipulator: {:?} hover={:?} drag={:?}",
                s.manipulator,
                s.manipulator_hover,
                s.manipulator_drag.as_ref().map(|d| (d.handle, d.value)),
            ));
            Self::dump_value_handle(cx, lines, &s);
        }
        if let Some(ModelingOperation::Joint(joint)) = Self::draft(cx).map(|d| &d.step.operation) {
            let field = |snap: &Option<Box<Snap>>| snap.as_ref().map(|s| Self::snap_summary(cx, s));
            lines.push(format!(
                "debug dump joint: {:?} moving={:?} fixed={:?} offset={:?} angle={} flip={}",
                joint.kind,
                field(&joint.moving),
                field(&joint.fixed),
                joint.offset,
                joint.angle_deg,
                joint.flip,
            ));
        }
        let built = cx
            .view
            .open_data_by_id::<ModelingModule>(cx.data)
            .unwrap()
            .persistent
            .build_session_with(
                Self::session(cx),
                &modeling_workspace::inserts::ViewInputs::of_view(cx.view, cx.document),
            );
        for step in Self::steps(cx) {
            if let ModelingOperation::Insert(insert) = &step.operation {
                let bounds = built
                    .occurrences
                    .iter()
                    .find(|o| o.step == step.id)
                    .and_then(modeling_module::occurrence::Occurrence::placed)
                    .and_then(|(shape, _)| shape.bounding_box());
                lines.push(format!(
                    "debug dump insert: {} grounded={} placement={:?} bounds={bounds:?}",
                    Self::step_title(cx, &step),
                    insert.grounded,
                    insert.placement,
                ));
            }
        }
    }

    /// The lines the debug driver logs for `command`.
    pub(crate) fn debug_lines(&self, cx: &ViewCx<'_>, command: &str) -> Vec<String> {
        let mut lines = Vec::new();
        match command {
            "meshdump" => Self::debug_meshdump(cx, &mut lines),
            "dump" => {
                self.dump_state(cx, &mut lines);
                Self::dump_draft(cx, &mut lines);
                lines.push(format!("debug dump patterns: {}", self.pattern_dump(cx)));
                self.dump_images(cx, &mut lines);
            }
            _ => {}
        }
        lines
    }

    /// Runs the debug driver message `name` with `arg`, `None` for names the part does not know.
    pub(crate) fn run_debug_message(
        &mut self,
        cx: &mut Cx<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<Message>> {
        match name {
            "addparam" => self.debug_add_parameter(cx, arg),
            "image" => self.add_reference_image_file(cx, std::path::Path::new(arg)),
            _ => {
                let message = self.debug_part_message(&cx.read(), name, arg)?;
                return Some(self.handle(cx, message));
            }
        }
        Some(iced::Task::none())
    }

    /// Maps a debug command name to a message of the part.
    #[allow(clippy::too_many_lines)]
    fn debug_part_message(&self, cx: &ViewCx<'_>, head: &str, arg: &str) -> Option<Message> {
        if let Some(message) = self.debug_pattern_message(cx, head, arg) {
            return Some(message);
        }
        let nth_step = |n: &str| {
            let steps = Self::steps(cx);
            n.parse::<usize>()
                .ok()
                .and_then(|i| steps.get(i).map(|s| s.id))
        };
        let nth_document = |n: &str| {
            let mut docs: Vec<(String, project::DocumentId)> = cx
                .view
                .documents()
                .map(|d| (d.name().into_owned(), d.id))
                .collect();
            docs.sort();
            n.parse::<usize>()
                .ok()
                .and_then(|i| docs.get(i).map(|d| d.1))
        };
        Some(match head {
            "add" => Message::Draft(DraftMessage::AddStep(match arg {
                "sketch" => StepKind::Sketch,
                "extrude" => StepKind::Extrude,
                "fillet" => StepKind::Fillet,
                "chamfer" => StepKind::Chamfer,
                "hole" => StepKind::Hole,
                "datum" => StepKind::Datum,
                "shell" => StepKind::Shell,
                "revolve" => StepKind::Revolve,
                "sweep" => StepKind::Sweep,
                "loft" => StepKind::Loft,
                "pattern" => StepKind::Pattern,
                "insert" => StepKind::Insert,
                "joint" => StepKind::Joint,
                "move" => StepKind::Move,
                _ => return None,
            })),
            "joint" => Message::Draft(DraftMessage::AddStep(StepKind::Joint)),
            "measure" => Message::ToggleMeasure,
            "export" => Message::Export(match arg.split_once(':') {
                None => crate::part::export::ExportMessage::Open(None),
                Some((format, path)) => crate::part::export::ExportMessage::SaveTo(
                    crate::part::export::Format::from_extension(format)?,
                    path.into(),
                ),
            }),
            "jtype" => Message::Joint(JointMessage::SetJointKind(match arg {
                "rigid" => JointKind::Rigid,
                "revolute" => JointKind::Revolute,
                "slider" => JointKind::Slider,
                _ => return None,
            })),
            "raxis" => Message::Draft(DraftMessage::SetRevolveAxis(match arg {
                "x" => WorldAxis::X,
                "y" => WorldAxis::Y,
                "z" => WorldAxis::Z,
                _ => return None,
            })),
            "ptype" => Message::Draft(DraftMessage::SetPatternKind(match arg {
                "mirror" => crate::part::params::PatternKind::Mirror,
                "linear" => crate::part::params::PatternKind::Linear,
                "circular" => crate::part::params::PatternKind::Circular,
                _ => return None,
            })),
            "psource" => Message::Draft(DraftMessage::SetPatternObjects(match arg {
                "features" => crate::part::params::PatternObjects::Features,
                "bodies" => crate::part::params::PatternObjects::Bodies,
                _ => return None,
            })),
            "pnewbody" => Message::Draft(DraftMessage::TogglePatternNewBody),
            "flip" if self.section_shown() => Message::Section(SectionMessage::ToggleFlip),
            "flip"
                if Self::draft(cx).is_some_and(|d| {
                    matches!(d.step.operation, ModelingOperation::ReferenceImage(_))
                }) =>
            {
                Message::ReferenceImage(crate::part::reference_images::ImageMessage::ToggleFlip)
            }
            "flip" => Message::Joint(JointMessage::ToggleJointFlip),
            "section" => Message::Section(match arg {
                "" => SectionMessage::Toggle,
                "pick" => SectionMessage::PickPlane,
                "off" => SectionMessage::Remove,
                "xy" => SectionMessage::OnPlane(Plane::XY),
                "yz" => SectionMessage::OnPlane(Plane::YZ),
                "xz" => SectionMessage::OnPlane(Plane::XZ),
                _ => return None,
            }),
            "looksright" => Message::AcceptRepair,
            "ground" => Message::Insert(InsertMessage::ToggleInsertGrounded),
            "move" if arg.is_empty() => Message::Insert(InsertMessage::MoveInsert),
            "move" => {
                let inserts: Vec<Uuid> = Self::steps(cx)
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Insert(_)))
                    .map(|s| s.id)
                    .collect();
                Message::Step(StepMessage::EditStep(
                    *inserts.get(arg.parse::<usize>().ok()?)?,
                ))
            }
            "plane" => match arg {
                "face" => return Self::picked_face_plane(cx),
                _ => Message::Draft(DraftMessage::SetSketchPlane(SketchPlane::World(
                    match arg {
                        "xy" => Plane::XY,
                        "yz" => Plane::YZ,
                        "xz" => Plane::XZ,
                        _ => return None,
                    },
                ))),
            },
            "tool" => Message::Sketch(SketchMessage::SetTool(match arg {
                "select" => SketchTool::Select,
                "line" => SketchTool::Line,
                "rect" => SketchTool::Rectangle,
                "circle" => SketchTool::Circle,
                "arc" => SketchTool::Arc,
                "trim" => SketchTool::Trim,
                "project" => SketchTool::Project,
                "extend" => SketchTool::Extend,
                _ => return None,
            })),
            "select" | "edit" => Message::Step(StepMessage::EditStep(nth_step(arg)?)),
            "row" => Message::Step(StepMessage::SelectRow(nth_step(arg)?)),
            "eye" => Message::Panel(PanelMessage::ToggleStepVisibility(nth_step(arg)?)),
            "rename" => Message::Step(StepMessage::StartRename(
                crate::part::design_panel::RenameTarget::Step(nth_step(arg)?),
            )),
            "renametext" => Message::Step(StepMessage::RenameInput(arg.replace('_', " "))),
            "renamecommit" => Message::Step(StepMessage::CommitRename),
            "menu" => {
                let n: u16 = arg.parse().ok()?;
                Message::OpenMenu(
                    crate::part::design_panel::MenuTarget::Step(nth_step(arg)?),
                    iced::Point::new(
                        120.0,
                        32.0f32.mul_add(f32::from(n), crate::PANEL_TOP + 110.0),
                    ),
                )
            }
            "parammenu" => Message::OpenMenu(
                crate::part::design_panel::MenuTarget::Parameter(arg.into()),
                iced::Point::new(120.0, 600.0),
            ),
            "editparam" => Message::Params(ParamMessage::Edit(arg.into())),
            "paramname" => Message::Params(ParamMessage::NameInput(arg.into())),
            "paramexpr" => Message::Params(ParamMessage::ExpressionInput(arg.replace('_', " "))),
            "paramcommit" => Message::Params(ParamMessage::Commit),
            "delparam" => Message::Params(ParamMessage::AskDelete(arg.into())),
            "confirmdelparam" => Message::Params(ParamMessage::ConfirmDelete),
            "showuses" => Message::Params(ParamMessage::ShowUses(arg.into())),
            "tabkey" => Message::Number(NumberMessage::TabKey),
            "units" => {
                let units = Self::units(cx);
                let length = modeling_module::expression::LengthUnit::ALL
                    .into_iter()
                    .find(|l| l.suffix() == arg);
                let angle = modeling_module::expression::AngleUnit::ALL
                    .into_iter()
                    .find(|a| {
                        matches!(
                            (a, arg),
                            (modeling_module::expression::AngleUnit::Degree, "deg")
                                | (modeling_module::expression::AngleUnit::Radian, "rad")
                        )
                    });
                Message::Number(NumberMessage::SetUnits(
                    modeling_module::expression::Units {
                        length: length.unwrap_or(units.length),
                        angle: angle.unwrap_or(units.angle),
                    },
                ))
            }
            "part" | "partrename" | "parthide" | "partmenu" => {
                let parts = cx
                    .viewport
                    .state
                    .plugin_state::<ModelingViewportState>()
                    .map(|s| s.parts)
                    .unwrap_or_default();
                let part = parts.get(arg.parse::<usize>().ok()?)?.0.clone();
                match head {
                    "part" => Message::Panel(PanelMessage::SelectPart(part)),
                    "partrename" => Message::Step(StepMessage::StartRename(
                        crate::part::design_panel::RenameTarget::Part(part),
                    )),
                    "partmenu" => Message::OpenMenu(
                        crate::part::design_panel::MenuTarget::Part(part),
                        iced::Point::new(120.0, 500.0),
                    ),
                    _ => Message::Panel(PanelMessage::TogglePartVisibility(part)),
                }
            }
            "treekey" => Message::Step(StepMessage::TreeKey(match arg {
                "up" => crate::part::design_panel::TreeKey::Up,
                "down" => crate::part::design_panel::TreeKey::Down,
                "enter" => crate::part::design_panel::TreeKey::Edit,
                "f2" => crate::part::design_panel::TreeKey::Rename,
                "delete" => crate::part::design_panel::TreeKey::Delete,
                "h" => crate::part::design_panel::TreeKey::ToggleVisibility,
                _ => return None,
            })),
            "insert" => {
                Message::InsertPicker(crate::part::inserts::PickerMessage::Open(nth_document(arg)))
            }
            "insertsrc" => Message::Insert(InsertMessage::PickInsertSource(
                nth_document(arg)?,
                modeling_module::operation::insert::InsertTarget::Whole,
            )),
            "insertbody" => {
                let (doc, body) = arg.split_once(':')?;
                let doc = nth_document(doc)?;
                let body = Self::named_bodies(cx, doc)
                    .get(body.parse::<usize>().ok()?)?
                    .0
                    .clone();
                Message::Insert(InsertMessage::PickInsertSource(
                    doc,
                    modeling_module::operation::insert::InsertTarget::Body(body),
                ))
            }
            "calibrate" => {
                Message::ReferenceImage(crate::part::reference_images::ImageMessage::Calibrate)
            }
            "value" if arg.starts_with("distance=") && self.calibration.is_some() => {
                Message::Number(NumberMessage::NumberText(
                    crate::part::numbers::Field::Calibration,
                    arg["distance=".len()..].into(),
                ))
            }
            "value"
                if arg.starts_with("offset=")
                    && Self::draft(cx).is_some_and(|d| {
                        matches!(d.step.operation, ModelingOperation::Sketch(_))
                    }) =>
            {
                Message::Number(NumberMessage::NumberText(
                    crate::part::numbers::Field::SketchOffset,
                    arg["offset=".len()..].into(),
                ))
            }
            "offsetcommit" => Message::Sketch(SketchMessage::CommitSketchOffset),
            "value" if self.section_shown() => {
                let (_, text) = arg.split_once('=').unwrap_or(("", arg));
                Message::Number(NumberMessage::NumberText(
                    crate::part::numbers::Field::SectionOffset,
                    text.into(),
                ))
            }
            "value" => {
                let (name, text) = arg.split_once('=').unwrap_or(("", arg));
                Self::draft(cx)
                    .and_then(|d| {
                        crate::part::numbers::Number::of(&d.step.operation)
                            .iter()
                            .find(|n| {
                                name.is_empty()
                                    || n.label().eq_ignore_ascii_case(&name.replace('_', " "))
                            })
                            .copied()
                    })
                    .map_or_else(
                        || Message::Draft(DraftMessage::ValueInput(text.into())),
                        |number| {
                            Message::Number(NumberMessage::NumberText(
                                crate::part::numbers::Field::Step(number),
                                text.into(),
                            ))
                        },
                    )
            }
            "field" | "clear" => {
                use crate::part::selection::PickField;
                let field = match arg {
                    "profiles" => PickField::Profiles,
                    "endface" => PickField::EndFace,
                    "edges" => PickField::Edges,
                    "faces" => PickField::OpenFaces,
                    "axis" => PickField::Axis,
                    "centers" => PickField::Centers,
                    "base" => PickField::BasePlane,
                    "features" => PickField::Features,
                    "bodies" => PickField::Bodies,
                    "mirror" => PickField::MirrorPlane,
                    "plane" => PickField::ImagePlane,
                    "paxis" => PickField::PatternAxis,
                    "pdir" => PickField::PatternDirection,
                    "path" => PickField::Path,
                    "sections" => PickField::Sections,
                    "moving" => PickField::MovingSnap,
                    "fixed" => PickField::FixedSnap,
                    "body" => PickField::MoveBody,
                    _ => return None,
                };
                if head == "field" {
                    Message::Draft(DraftMessage::ActivateField(field))
                } else {
                    Message::Draft(DraftMessage::ClearField(field))
                }
            }
            "extent" => Message::Draft(DraftMessage::SetExtrudeExtent(match arg {
                "blind" => ExtentKind::Blind,
                "symmetric" => ExtentKind::Symmetric,
                "through" => ExtentKind::ThroughAll,
                "toface" => ExtentKind::UpToFace,
                _ => return None,
            })),
            "emode" => Message::Draft(DraftMessage::SetExtrudeMode(match arg {
                "add" => ExtrudeMode::Add,
                "subtract" => ExtrudeMode::Subtract,
                "newbody" => ExtrudeMode::NewBody,
                _ => return None,
            })),
            "constraint" => Message::Constraint(ConstraintMessage::ConstraintButton(
                crate::part::constraint_tool::KINDS
                    .into_iter()
                    .find(|kind| constrain::name(*kind).eq_ignore_ascii_case(arg))?,
            )),
            "dim" => {
                let (_, sketch) = Self::active_sketch(cx)?;
                let dims: Vec<Uuid> = sketch
                    .constraints
                    .iter()
                    .filter(|(_, c)| {
                        matches!(
                            c,
                            SketchConstraint::Distance { .. }
                                | SketchConstraint::PointLineDistance { .. }
                                | SketchConstraint::Radius { .. }
                                | SketchConstraint::Angle { .. }
                        )
                    })
                    .map(|(i, _)| *i)
                    .collect();
                Message::Constraint(ConstraintMessage::SelectDimension(
                    *dims.get(arg.parse::<usize>().ok()?)?,
                ))
            }
            "selcon" => {
                let (_, sketch) = Self::active_sketch(cx)?;
                Message::Constraint(ConstraintMessage::SelectConstraint(
                    sketch.constraints.get(arg.parse::<usize>().ok()?)?.0,
                ))
            }
            "delcon" => Message::Constraint(ConstraintMessage::DeleteConstraint),
            "hovercon" => {
                let (_, sketch) = Self::active_sketch(cx)?;
                Message::Sketch(SketchMessage::HoverGlyph(Some(
                    sketch.constraints.get(arg.parse::<usize>().ok()?)?.0,
                )))
            }
            "dimval" => Message::Number(NumberMessage::NumberText(
                crate::part::numbers::Field::Dimension,
                arg.into(),
            )),
            "dimcommit" => Message::Sketch(SketchMessage::CommitRuler),
            "accept" | "finish" => Message::Step(StepMessage::AcceptStep),
            "cancel" => Message::Step(StepMessage::CancelStep),
            "fit" => Message::FitView,
            "projection" => Message::ToggleProjection,
            "lookat" => Message::LookAt,
            "slice" => Message::Sketch(SketchMessage::SketchSlice(arg != "off")),
            "view" => Message::SetView(match arg {
                "front" => StandardView::Front,
                "back" => StandardView::Back,
                "top" => StandardView::Top,
                "bottom" => StandardView::Bottom,
                "left" => StandardView::Left,
                "right" => StandardView::Right,
                "iso" => StandardView::Iso,
                _ => return None,
            }),
            "delete" => Message::Step(StepMessage::DeleteStep),
            _ => return None,
        })
    }
}
