//! Debug driver dumps and messages of the part on screen.

use crate::constraint_tool::ConstraintMessage;
use crate::design_panel::StepMessage;
use crate::glyphs::constraint_picks;
use crate::numbers::NumberMessage;
use crate::parameters::ParamMessage;
use crate::params::{DraftMessage, ExtentKind};
use crate::parts_panel::PanelMessage;
use crate::replace_file::FileMessage;
use crate::selection::PickField;
use crate::sketch::SketchMessage;
use crate::step_kind::StepKind;
use crate::suggestions::{Preset, Suggest};
use crate::thread_dialog::ThreadEdit;
use crate::{Cx, Message, PartWorkspace, ViewCx};
#[cfg(debug_driver)]
use modeling_module::operation::sketch_spline::named_by_curves;
use modeling_module::operation::{
    coil::CoilSection,
    contour_flange::WidthSide,
    extrude::ExtrudeMode,
    flange::{FlangePosition, Relief},
    gear::GearType,
    hole_size::{HoleFit, HoleStandard},
    move_face::MoveFaceKind,
    pattern::WorldAxis,
    rib::RibSide,
    scale::ScaleCenter,
    sketch::{Plane, Point2D, SketchConstraint, SketchPlane},
    sweep::SweepOrientation,
    thread_step::ThreadKind,
    ModelingOperation,
};
use modeling_module::session_data::{Rollback, SketchTool};
use modeling_module::step_error::{SketchError, WalkError};
use modeling_module::tool::coil;
use modeling_module::tool::datum;
use modeling_module::tool::hole::{self, HoleType};
use modeling_module::tool::pattern::{PatternKind, PatternObjects};
use modeling_module::tool::sketch_names::{constraint_label, element_name};
use modeling_module::tool::sweep;
use modeling_module::tool::{chamfer, revolve};
use modeling_module::topo::name::CapSide;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::constrain;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::spline_arms::free_ends;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::{HandleShape, HandleTarget};
use uuid::Uuid;
use workspace::Read;
use workspace_kit::analysis::{AnalysisMessage, SectionMessage};
use workspace_kit::look_up::LookUp;
use workspace_kit::pick_list::PickListMessage;

/// The designation of the metric screw `name` names, in any case.
fn metric_size(name: &str) -> Option<&'static str> {
    let sizes = HoleStandard::IsoMetric.designations();
    sizes
        .into_iter()
        .find(|designation| designation.eq_ignore_ascii_case(name))
}

impl PartWorkspace {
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

    /// Lists the pickable mesh of the current document: faces, edges, and
    /// their names, for debugging picking issues.
    pub(crate) fn debug_meshdump(cx: &ViewCx<'_>, lines: &mut Vec<String>) {
        let built = cx
            .view
            .open_data_by_id::<ModelingModule>(cx.data)
            .unwrap()
            .persistent
            .build_with(&**cx.view);
        let mesh = modeling_workspace::viewport::scene_nodes::rich_mesh(&built);
        lines.push(format!(
            "meshdump: faces={} edges={} unnamed_edges={} thread_lines={} unnamed={}",
            mesh.faces.len(),
            mesh.edges.len(),
            mesh.unnamed_edges.len(),
            mesh.thread_lines.len(),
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

    /// Lists the handles of the open pattern dialog, where a drag should press each and where its box sits.
    fn dump_pattern_handles(
        &self,
        cx: &ViewCx<'_>,
        lines: &mut Vec<String>,
        s: &ModelingViewportState,
    ) {
        let bounds = cx.viewport.bounds();
        let boxes = self.pattern_boxes_at(cx);
        for handle in &modeling_workspace::viewport::pattern_handles::drawn(s) {
            let grab = s
                .view
                .camera
                .world_to_screen(handle.at(handle.value).to_array().map(f64::from), bounds);
            let value_box = boxes
                .iter()
                .find(|(value, ..)| handle.target == HandleTarget::Pattern(*value))
                .map(|(_, at, typing)| {
                    format!(
                        "({:.0}, {:.0}) typing={typing}",
                        bounds.x + at.x,
                        bounds.y + at.y
                    )
                });
            lines.push(format!(
                "debug dump pattern handle: {:?}={} grab={grab:?} hover={} drag={:?} box={value_box:?}",
                handle.target,
                handle.value,
                s.tools.pattern_handle_hover == Some(handle.target),
                s.tools.value_drag
                    .as_ref()
                    .filter(|d| d.handle.target == handle.target)
                    .map(|d| (d.value, d.step)),
            ));
        }
    }

    /// Lists the value handle and where a drag should press it.
    fn dump_value_handle(
        &self,
        cx: &ViewCx<'_>,
        lines: &mut Vec<String>,
        s: &ModelingViewportState,
    ) {
        let Some(handle) = &s.tools.value_handle else {
            return;
        };
        let bounds = cx.viewport.bounds();
        let grab = handle
            .outline(handle.value, &s.view.camera, bounds)
            .and_then(|line| match handle.shape {
                HandleShape::Arrow { .. } => Some(line[0].midpoint(line[1])),
                HandleShape::Arc { .. } => line.last().copied(),
                HandleShape::Knob { .. } | HandleShape::Steps { .. } | HandleShape::Path(_) => {
                    line.first().copied()
                }
            })
            .and_then(|p| {
                s.view
                    .camera
                    .world_to_screen(p.to_array().map(f64::from), bounds)
            });
        let local = workspace_kit::value_box::local(bounds);
        let step = handle.step_at(
            handle.value,
            handle.floor(&s.view.camera, local, false, s.inbox.rounding),
            s.inbox.rounding,
        );
        let (number, value) = handle.shown(handle.value);
        lines.push(format!(
            "debug dump value handle: {:?} {}={value} anchor={:?} step={step} grab={grab:?} hover={} drag={:?}",
            handle.target,
            Self::draft(cx).map_or_else(
                || number.label(),
                |draft| number.field_label(&draft.item.operation)
            ),
            handle.at(0.0).to_array(),
            s.tools.value_handle_hover,
            s.tools.value_drag.as_ref().map(|d| (handle.shown(d.value).1, d.step)),
        ));
        if let Some((at, editing)) = self.value_box_at(cx).or_else(|| {
            self.pattern_boxes_at(cx)
                .first()
                .map(|(_, at, typing)| (*at, *typing))
        }) {
            let bounds = cx.viewport.bounds();
            lines.push(format!(
                "debug dump value box: at=({:.0}, {:.0}) editing={editing}",
                bounds.x + at.x,
                bounds.y + at.y,
            ));
        }
    }

    /// Sketch pattern messages, `None` for names the pattern dialog does not take.
    pub(crate) fn debug_pattern_message(cx: &ViewCx<'_>, head: &str, arg: &str) -> Option<Message> {
        use crate::sketch_patterns::PatternMessage;
        use modeling_module::operation::sketch_pattern::{AngleSpread, PatternValue};
        use modeling_module::tool::sketch_pattern::{PatternField, PatternType as PatternKind};
        let open = Self::pattern_draft(cx).is_some();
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
                "offset" => PatternKind::Offset,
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
            "value" | "patbox" if open => {
                let (name, text) = arg.split_once('=').unwrap_or(("count", arg));
                let name = if head == "patbox" { arg } else { name };
                let value = [
                    PatternValue::Count,
                    PatternValue::Spacing,
                    PatternValue::SecondCount,
                    PatternValue::SecondSpacing,
                    PatternValue::Angle,
                    PatternValue::Distance,
                ]
                .into_iter()
                .find(|v| v.label().eq_ignore_ascii_case(&name.replace('_', " ")))?;
                if head == "patbox" {
                    return message(PatternMessage::EditBox(value));
                }
                Some(Message::Number(NumberMessage::NumberText(
                    crate::numbers::Field::SketchPattern(value),
                    text.into(),
                )))
            }
            _ => None,
        }
    }

    /// Sketch fillet messages, `None` for names the fillet dialog does not take.
    pub(crate) fn debug_fillet_message(cx: &ViewCx<'_>, head: &str, arg: &str) -> Option<Message> {
        use crate::sketch_fillets::FilletMessage;
        use modeling_module::operation::sketch_fillet::{ChamferKind, CornerShape, FilletValue};
        let (_, sketch) = Self::active_sketch(cx)?;
        let index = || arg.parse::<usize>().ok();
        let nth_fillet = || Some(sketch.fillets.get(index()?)?.0);
        let message = |m| Some(Message::SketchFillet(m));
        match head {
            "sfillet" => message(FilletMessage::Open(match arg {
                "chamfer" => CornerShape::Chamfer(ChamferKind::Equal),
                _ => CornerShape::Fillet,
            })),
            "sfcorner" => message(FilletMessage::Pick(SketchPick::Point(
                sketch.points.get(index()?)?.0,
            ))),
            "sfcurve" => message(FilletMessage::Pick(SketchPick::Entity(
                sketch.entities.get(index()?)?.0,
            ))),
            "sfkind" => message(FilletMessage::SetKind(match arg {
                "two" => ChamferKind::TwoDistances,
                "angle" => ChamferKind::DistanceAngle,
                _ => ChamferKind::Equal,
            })),
            "sfpick" => message(FilletMessage::Activate),
            "sfflip" | "flip" if Self::fillet_draft(cx).is_some() => message(FilletMessage::Flip),
            "sfaccept" => message(FilletMessage::Accept),
            "sfcancel" => message(FilletMessage::Cancel),
            "editfillet" => message(FilletMessage::Edit(nth_fillet()?)),
            "releasefillet" => message(FilletMessage::Release(nth_fillet()?)),
            "delfillet" => message(FilletMessage::Delete(nth_fillet()?)),
            "selfillet" => Some(Message::Constraint(ConstraintMessage::SelectConstraint(
                nth_fillet()?,
            ))),
            "sfvalue" | "value" if Self::fillet_draft(cx).is_some() => {
                let (name, text) = arg.split_once('=')?;
                let value = [
                    FilletValue::Radius,
                    FilletValue::Distance,
                    FilletValue::SecondDistance,
                    FilletValue::Angle,
                ]
                .into_iter()
                .find(|v| {
                    v.label()
                        .replace(' ', "")
                        .eq_ignore_ascii_case(&name.replace(['_', ' '], ""))
                })?;
                Some(Message::Number(NumberMessage::NumberText(
                    crate::numbers::Field::SketchFillet(value),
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
        for (step, image) in s.view.model.iter().flat_map(|m| &m.0.images) {
            lines.push(format!(
                "debug dump image: {step} corners={:?} opacity={}",
                image.corners.map(|c| [c.x, c.y, c.z]),
                image.opacity,
            ));
        }
        if let Some(calibration) = &s.tools.calibration {
            lines.push(format!(
                "debug dump calibration: points={:?} measured={:?} typed={:?}",
                calibration.points,
                calibration.measured(),
                self.calibration.as_ref().and_then(|c| c.distance.as_ref()),
            ));
        }
    }

    /// Lists the open draft's name and undo and redo depth, the sketch tool, and what is hidden.
    pub(crate) fn dump_draft(cx: &ViewCx<'_>, lines: &mut Vec<String>) {
        let session = Self::session(cx);
        lines.push(format!(
            "debug dump draft: {:?} tool={:?} sketch={:?}",
            session
                .draft
                .as_ref()
                .map(|d| (d.item.name.clone(), d.history.len(), d.redo.len())),
            session.active_tool,
            session.active_sketch,
        ));
        let shown = Self::steps(cx);
        let hidden = session.hidden_steps(&shown);
        let hidden: Vec<&str> = shown
            .iter()
            .filter(|step| hidden.contains(&step.id))
            .map(|step| step.name.as_str())
            .collect();
        let parts: Vec<String> = session
            .hidden_parts
            .iter()
            .map(|part| Self::part_title(cx, part))
            .collect();
        lines.push(format!(
            "debug dump hidden: steps={hidden:?} parts={parts:?}"
        ));
    }

    /// Lists pick and selection state, including hover and selected names.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn dump_state(&self, cx: &ViewCx<'_>, lines: &mut Vec<String>) {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        lines.push(format!(
            "debug dump: active_field={:?} {}",
            self.active_field,
            state.as_ref().map_or_default(|s| format!(
                "pick_mode={:?} selected={} hovered={} sketch_selection={:?} picked_regions={} pending={} picked_curves={}",
                s.inbox.pick_mode,
                s.view.selected.len(),
                s.view.hovered.is_some(),
                s.tools.sketch_selection,
                s.view.picked_regions.len(),
                s.tools.tool_state.pending.len(),
                s.view.picked_curves.len(),
            ))
        ));
        if let Some(draft) = Self::draft(cx) {
            let fields: Vec<String> = PickField::fields(&draft.item.operation)
                .into_iter()
                .map(|field| {
                    let name = match (&draft.item.operation, field) {
                        (ModelingOperation::Fillet(f), PickField::SetEdges(_)) => {
                            crate::fillet_sets::place_of(f, field)
                                .map(|place| format!("Set{}", place + 1))
                        }
                        _ => None,
                    }
                    .unwrap_or_else(|| format!("{field:?}"));
                    format!("{name}={:?}", field.summary(&draft.item.operation))
                })
                .collect();
            lines.push(format!("debug dump fields: {}", fields.join(" ")));
            let numbers: Vec<String> = crate::numbers::Number::of(&draft.item.operation)
                .into_iter()
                .map(|number| {
                    let text = self
                        .field_text(cx, crate::numbers::Field::Step(number))
                        .unwrap_or_default();
                    format!("{}={text:?}", number.label_in(&draft.item.operation))
                })
                .collect();
            lines.push(format!("debug dump numbers: {}", numbers.join(" ")));
            let sections: Vec<String> = Self::section_numbers(cx)
                .into_iter()
                .map(|(number, at)| format!("{number}=({:.0}, {:.0})", at.x, at.y))
                .collect();
            if !sections.is_empty() {
                lines.push(format!("debug dump sections: {}", sections.join(" ")));
            }
            if let Some(list) = self.section_rows(cx) {
                lines.push(format!("debug dump section list: {list}"));
            }
            if let Some(gear) = Self::resolved_gear(cx) {
                lines.push(format!(
                    "debug dump gear: {}={} partner={:?}",
                    crate::dialogs::gear_size_label(gear.kind).to_lowercase(),
                    Self::value_text(cx, crate::numbers::Unit::Millimeter, gear.size()),
                    self.partner_line(cx, &gear)
                ));
            }
            if let ModelingOperation::Hole(hole) = &draft.item.operation {
                lines.push(hole.size.as_ref().map_or_else(
                    || "debug dump size: custom".into(),
                    |size| match size.standard {
                        HoleStandard::HexNut | HoleStandard::DShaft => {
                            format!("debug dump size: {size}")
                        }
                        _ => format!("debug dump size: {} {:?}", size.designation, size.fit),
                    },
                ));
                if hole.is_pocket() {
                    lines.push(hole.along.as_ref().map_or_else(
                        || "debug dump pocket: along=none".into(),
                        |along| {
                            let Point2D { x, y } = along.direction;
                            let edge = if along.edge.is_some() {
                                "stored"
                            } else {
                                "none"
                            };
                            format!("debug dump pocket: along=({x:.3}, {y:.3}) edge={edge}")
                        },
                    ));
                }
                lines.push(format!(
                    "debug dump thread: {}",
                    hole.thread
                        .as_ref()
                        .map_or_else(|| "none".into(), ToString::to_string)
                ));
            }
            if let ModelingOperation::Thread(thread) = &draft.item.operation {
                let size = thread.size.as_ref();
                lines.push(format!(
                    "debug dump size: {}",
                    size.map_or("custom", |size| size.designation.as_str())
                ));
                let hand = if thread.left_handed { " left hand" } else { "" };
                lines.push(format!("debug dump thread: {}{hand}", thread.label()));
            }
        }
        let fits: Vec<String> = self
            .tool_fits(cx)
            .into_iter()
            .map(|(kind, fit)| format!("{kind:?}={fit:?}"))
            .collect();
        lines.push(format!("debug dump tools: {}", fits.join(" ")));
        let suppressed: Vec<String> = Self::steps(cx)
            .into_iter()
            .filter(|s| s.suppressed)
            .map(|s| s.name)
            .collect();
        lines.push(format!("debug dump suppressed: {suppressed:?}"));
        let selected: Vec<String> = Self::steps(cx)
            .into_iter()
            .filter(|s| self.rows.contains(s.id))
            .map(|s| s.name)
            .collect();
        lines.push(format!(
            "debug dump selected rows: {selected:?} select_more={}",
            self.rows.more()
        ));
        lines.push(format!("debug dump tree: {:?}", self.tree_dump(cx)));
        if let Some(s) = &state {
            let saved = Self::steps(cx);
            let mut steps = saved.clone();
            if let Some(draft) = Self::session(cx).shown().draft {
                draft.splice_into(&mut steps);
            }
            for step in &steps {
                if self.awaits_end_face(cx, step) {
                    continue;
                }
                let row = saved
                    .iter()
                    .position(|s| s.id == step.id)
                    .map_or_else(|| "draft".to_string(), |i| i.to_string());
                if let Some(error) = s.outbox.step_errors.iter().find(|e| e.step == step.id) {
                    let error = Self::ungrown_tool(cx, error)
                        .unwrap_or_else(|| error.text(Self::units(cx)));
                    lines.push(format!(
                        "debug dump step: {row} {} error: {}",
                        step.name, error
                    ));
                }
                if let Some(warning) = s
                    .outbox
                    .step_warnings
                    .iter()
                    .find(|w| w.step == step.id && !self.hides_warning(cx, w))
                {
                    lines.push(format!(
                        "debug dump step: {row} {} warning: {}",
                        step.name, warning.message
                    ));
                }
                for note in s.outbox.step_notes.iter().filter(|n| n.step == step.id) {
                    lines.push(format!(
                        "debug dump step: {row} {} info: {}",
                        step.name,
                        note.text(Self::units(cx))
                    ));
                }
                if let Some(note) = self.flip_note(cx, step) {
                    lines.push(format!("debug dump step: {row} {} info: {note}", step.name));
                }
            }
        }
        if let Some(step) = self
            .selected_step
            .and_then(|id| Self::step(cx, id))
            .filter(|step| !matches!(step.operation, ModelingOperation::Sketch(_)))
        {
            for line in self.step_dialog_lines(cx, &step) {
                let level = match line.level() {
                    icara::StatusLevel::Error => "error",
                    icara::StatusLevel::Warning => "warning",
                    icara::StatusLevel::Info => "info",
                };
                lines.push(format!("debug dump status: {level}: {}", line.message()));
            }
        }
        if let Some(draft) = Self::draft(cx) {
            let operation = &draft.item.operation;
            let blocked = if self.has_invalid_number(cx, operation) {
                Some(String::new())
            } else {
                self.accept_blocker(operation)
            };
            lines.push(format!("debug dump accept: blocked={blocked:?}"));
            if matches!(operation, ModelingOperation::Extrude(_)) {
                let flip = Self::tool(cx)
                    .flip_pressed(&Self::outer_parameters(cx), self.landed_side(cx))
                    .map_or("greyed", |on| if on { "pressed" } else { "off" });
                lines.push(format!("debug dump flip: {flip}"));
            }
        }
        if let Some(s) = &state {
            let dof = Self::active_sketch(cx).map(|(_, sketch)| {
                let solved = modeling_module::operation::sketch_solve::solve_sketch(&sketch, None);
                (solved.status, solved.state)
            });
            let constraints = Self::active_sketch(cx).map(|(_, sketch)| sketch.constraints.len());
            if let Some(outline) = self.open_outline(cx) {
                lines.push(format!(
                    "debug dump open outline: {} loose ends",
                    outline.ends.len()
                ));
            }
            lines.push(format!(
                "debug dump sketch: armed={:?} picks={:?} selection={:?} hover={:?} at={:?} dof={dof:?} constraints={constraints:?} model_picks={}",
                Self::armed_constraint(cx),
                s.tools.constraint_picks,
                s.tools.sketch_selection,
                s.tools.sketch_hover,
                s.tools.sketch_cursor,
                Self::active_sketch(cx).map_or(0, |(_, sketch)| s.model_refs().unstored(&sketch).0.len()),
            ));
            let inferred: Vec<&str> = s
                .tools
                .tool_state
                .hints
                .iter()
                .map(constraint_label)
                .collect();
            lines.push(format!("debug dump inferred: {inferred:?}"));
            if let Some((_, sketch)) = Self::active_sketch(cx) {
                let sketch = sketch.with_anchors_as_fixes();
                let named = |constraint: &SketchConstraint| {
                    let constraint = &named_by_curves(&sketch, constraint);
                    let names: Vec<String> = constraint_picks(&sketch, constraint)
                        .into_iter()
                        .map(|pick| element_name(&sketch, pick))
                        .collect();
                    format!("{} [{}]", constraint_label(constraint), names.join(", "))
                };
                let points: Vec<String> = sketch
                    .points
                    .iter()
                    .map(|(id, p)| {
                        let name = element_name(&sketch, SketchPick::Point(*id));
                        format!("{name} ({:.3}, {:.3})", p.pos.x, p.pos.y)
                    })
                    .collect();
                lines.push(format!("debug dump points: {}", points.join(", ")));
                for (i, (id, constraint)) in sketch.constraints.iter().enumerate() {
                    let class = if sketch.is_driven(*id) {
                        "driven".to_string()
                    } else if let Some(snapped) = sketch.snapped(*id) {
                        let pick = if sketch.entity(snapped).is_some() {
                            SketchPick::Entity(snapped)
                        } else {
                            SketchPick::Point(snapped)
                        };
                        format!("auto snapped:{}", element_name(&sketch, pick))
                    } else {
                        "user".to_string()
                    };
                    let conflict = if s.outbox.sketch_conflicts.contains(id) {
                        " conflict"
                    } else {
                        ""
                    };
                    lines.push(format!(
                        "debug dump constraint: {i} {} {class}{conflict}",
                        named(constraint)
                    ));
                }
                let glyphs: Vec<String> = (self.placed_glyphs(cx).iter())
                    .map(|glyph| {
                        let what = glyph.tip.lines().next().unwrap_or_default();
                        let beside = element_name(&sketch, glyph.beside);
                        let selected = if self.selected_constraint == Some(glyph.id) {
                            " selected"
                        } else {
                            ""
                        };
                        format!(
                            "[{what}] beside {beside} at {:.0} {:.0}{selected}",
                            glyph.at.x, glyph.at.y
                        )
                    })
                    .collect();
                lines.push(format!("debug dump glyphs: {}", glyphs.join(", ")));
                lines.push(free_line(&sketch, s));
                if let Some(drag) = s.tools.point_drag.as_ref().filter(|_| s.view.dragging) {
                    let at = s
                        .tools
                        .drag_preview
                        .iter()
                        .find(|(id, _)| *id == drag.point)
                        .map(|(_, p)| *p);
                    let held: Vec<String> = drag.held.iter().map(|(_, c)| named(c)).collect();
                    let broken: Vec<String> = drag
                        .broken
                        .iter()
                        .filter_map(|id| sketch.constraints.iter().find(|(i, _)| i == id))
                        .map(|(_, c)| named(c))
                        .collect();
                    let dropping: Vec<String> = drag
                        .held
                        .iter()
                        .filter(|(id, _)| drag.dropping.contains(id))
                        .map(|(_, c)| named(c))
                        .collect();
                    lines.push(format!(
                        "debug dump drag: point={} at={at:?} gap_px={:.1} tentative={held:?} broken={broken:?} holding={:?} dropping={dropping:?} locked={}",
                        element_name(&sketch, SketchPick::Point(drag.point)),
                        drag.gap_px,
                        drag.holding.as_ref().map(named),
                        drag.locked().is_some(),
                    ));
                }
                if let Some(drag) = s.tools.curve_drag.as_ref().filter(|_| s.view.dragging) {
                    let broken: Vec<String> = drag
                        .broken
                        .iter()
                        .filter_map(|id| sketch.constraints.iter().find(|(i, _)| i == id))
                        .map(|(_, c)| named(c))
                        .collect();
                    lines.push(format!(
                        "debug dump curve drag: curve={} gap_px={:.1} broken={broken:?} holding={:?}",
                        element_name(&sketch, SketchPick::Entity(drag.curve)),
                        drag.gap_px,
                        drag.holding.as_ref().map(named),
                    ));
                }
            }
        }
        if let Some(s) = state {
            lines.push(format!("debug dump hovered: {:?}", s.view.hovered));
            lines.push(workspace_kit::box_select::dump(&s));
            lines.push(format!(
                "debug dump axis: shown={:?} hover={:?} draft={:?}",
                s.inbox.shown_axes,
                s.view
                    .axis_hover
                    .as_ref()
                    .map(|candidate| Self::axis_label(cx, &candidate.reference())),
                Self::draft(cx).and_then(|d| crate::selection::axis_of(&d.item.operation).cloned()),
            ));
            for pick in s.view.selected.iter() {
                lines.push(format!(
                    "debug dump selected: {:?} {:?}",
                    pick.kind, pick.name
                ));
            }
            let plane_name =
                |candidate: &PlaneCandidate| Self::plane_candidate_label(cx, candidate);
            lines.push(format!(
                "debug dump datums: selected={:?} hover={:?}",
                s.view
                    .selected_datums
                    .iter()
                    .map(|id| plane_name(&PlaneCandidate::Datum(*id)))
                    .collect::<Vec<_>>(),
                s.view.plane_hover.as_ref().map(plane_name),
            ));
            if let Some((snap, near)) = s.view.hovered_snap {
                lines.push(format!(
                    "debug dump snap under cursor: {snap:?} filled={near}"
                ));
            }
            if let Some(point) = &s.view.point_hover {
                lines.push(format!("debug dump point under cursor: {:?}", point.at));
            }
            if !s.inbox.held_points.is_empty() {
                lines.push(format!("debug dump held points: {:?}", s.inbox.held_points));
            }
            for snap in &s.view.picked_snaps {
                lines.push(format!("debug dump picked snap: {:?}", snap.point));
            }
            lines.push(format!(
                "debug dump view cube: rect={:?} hover={:?} camera yaw={} pitch={} roll={} projection={:?}",
                s.view_cube_rect(cx.viewport.bounds()),
                s.view.view_cube_hover,
                s.view.camera.yaw,
                s.view.camera.pitch,
                s.view.camera.roll,
                s.view.camera.projection,
            ));
            lines.push(format!(
                "debug dump manipulator: {:?} hover={:?} drag={:?}",
                s.inbox.manipulator,
                s.tools.manipulator_hover,
                s.tools
                    .manipulator_drag
                    .as_ref()
                    .map(|d| (d.handle, d.value)),
            ));
            self.dump_value_handle(cx, lines, &s);
            self.dump_pattern_handles(cx, lines, &s);
            let bar = self.suggestion_bar(cx);
            let selection = bar.as_ref().map(|bar| bar.label.as_str());
            let detail = bar.as_ref().and_then(|bar| bar.detail.as_deref());
            let picks: Vec<String> = bar
                .iter()
                .flat_map(|bar| &bar.picks)
                .map(|pick| format!("{}:{:?}", pick.label, pick.state))
                .collect();
            let labels: Vec<&str> = bar
                .iter()
                .flat_map(|bar| &bar.suggestions)
                .map(|s| s.label.as_str())
                .collect();
            let greyed: Vec<&str> = bar
                .iter()
                .flat_map(|bar| &bar.suggestions)
                .filter(|s| s.message.is_none())
                .map(|s| s.label.as_str())
                .collect();
            lines.push(format!(
                "debug dump suggestions: selection={selection:?} detail={detail:?} {labels:?} picks={picks:?} greyed={greyed:?}"
            ));
            if let Some(list) = &s.tools.pick_list {
                let entries = Self::candidate_labels(cx, &list.candidates);
                lines.push(format!(
                    "debug dump pick list: at={:?} hovered={:?} {entries:?}",
                    list.at, list.hovered
                ));
            }
        }
    }

    /// While edited in place: each placement with its overrides, the builds to the end the open
    /// draft runs with their errors, the dialog's lines about them and the Parameters notes.
    fn dump_in_place(&self, cx: &ViewCx<'_>, lines: &mut Vec<String>) {
        let (Some(in_place), Some(placements)) = (cx.in_place, Self::placements(cx)) else {
            return;
        };
        let part = Self::persistent(cx);
        let name_of = |id: &uuid::Uuid| {
            part.parameters()
                .iter()
                .find(|p| p.id == *id)
                .map_or_else(|| id.to_string(), |p| p.name.clone())
        };
        for placement in &placements {
            let overrides: Vec<String> = placement
                .overrides
                .iter()
                .map(|(id, e)| format!("{}={}", name_of(id), e.text))
                .collect();
            lines.push(format!(
                "debug dump in place placement: {} edited={} overrides={overrides:?}",
                placement.name, placement.edited
            ));
        }
        let errors = |model: &modeling_module::persistent_data::BuiltModel| -> Vec<String> {
            model
                .errors
                .iter()
                .map(|e| {
                    let step =
                        Self::step(cx, e.step).map_or_else(|| e.step.to_string(), |s| s.name);
                    format!("{step}: {}", e.text(Self::units(cx)))
                })
                .collect()
        };
        if let Some(own) = self.cache.drafted_ready(cx.view, cx.data) {
            lines.push(format!(
                "debug dump in place build: own values errors={:?}",
                errors(&own)
            ));
        }
        let host = cx
            .view
            .open_data_by_id::<assembly_module::AssemblyModule>(in_place.host);
        let instances = host.map_or(&[][..], |h| h.persistent.instances());
        for run in self
            .cache
            .hosted_runs(in_place.host, in_place.instance, cx.data)
        {
            let Some(id) = run.overrides else {
                continue;
            };
            let names: Vec<String> = instances
                .iter()
                .filter(|i| {
                    i.source == cx.data
                        && model_cache::override_id(cx.view, cx.data, &i.overrides) == Some(id)
                })
                .map(|i| workspace_kit::documents::instance_name(cx.view, instances, i.id))
                .collect();
            lines.push(format!(
                "debug dump in place build: values of {} errors={:?}",
                workspace_kit::documents::and_list(&names),
                run.value
                    .as_deref()
                    .map_or_else(|e| vec![e.to_string()], errors)
            ));
        }
        let (step_errors, step_warnings) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| (s.outbox.step_errors.clone(), s.outbox.step_warnings.clone()));
        for error in &step_errors {
            if let Some(note) = self.builds_with_own_values(cx, error.step) {
                let step = Self::step(cx, error.step).map_or_default(|s| s.name);
                lines.push(format!("debug dump in place step: {step} {note}"));
            }
        }
        if let Some(step) = Self::draft(cx).map(|d| d.item.clone()) {
            for line in self.other_build_lines(cx, &step, &step_errors, &step_warnings) {
                let level = match line.level() {
                    icara::StatusLevel::Error => "error",
                    icara::StatusLevel::Warning => "warning",
                    icara::StatusLevel::Info => "info",
                };
                lines.push(format!(
                    "debug dump in place status: {level}: {}",
                    line.message()
                ));
            }
        }
        for row in self.parameter_rows(cx) {
            for note in &row.notes {
                lines.push(format!(
                    "debug dump in place parameter: {}: {note}",
                    row.name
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
                lines.extend(self.analysis.measure_dump());
                if let Some(dialog) = &self.export {
                    lines.extend(dialog.print_dump(&self.listed(cx)));
                }
                lines.extend(self.flat_pattern_dump(cx));
                lines.extend(
                    self.analysis
                        .interference_dump(|piece| Self::piece_name(cx, piece)),
                );
                lines.extend(self.material_dump(cx));
                lines.extend(self.views.dump::<ModelingModule>(
                    cx.view,
                    cx.document,
                    cx.data,
                    cx.viewport,
                ));
                Self::dump_draft(cx, &mut lines);
                lines.push(format!("debug dump patterns: {}", self.pattern_dump(cx)));
                lines.push(format!("debug dump polygons: {}", self.polygon_dump(cx)));
                lines.push(format!("debug dump drawing: {}", self.drawing_dump()));
                lines.push(format!("debug dump texts: {}", self.text_dump(cx)));
                lines.push(format!("debug dump fillets: {}", self.fillet_dump(cx)));
                lines.push(format!("debug dump move: {}", self.transform_dump(cx)));
                lines.push(format!("debug dump typing: {}", self.typing_dump(cx)));
                lines.push(format!(
                    "debug dump parameters: selected={:?}",
                    self.params.selected
                ));
                if Self::offset_text(cx).is_some() {
                    lines.push(format!("debug dump sketch offset: {:?}", self.offset_input));
                }
                lines.push(format!("debug dump drawsize: {}", self.draw_size_dump(cx)));
                lines.push(format!(
                    "debug dump live pills: tip={:?} pills={:?}",
                    self.hint_tip_bounds(cx),
                    self.live_size_boxes(cx)
                ));
                self.dump_images(cx, &mut lines);
                self.dump_in_place(cx, &mut lines);
                lines.extend(
                    self.comments
                        .debug_dump(cx, |pin| crate::comments::named(cx, pin)),
                );
                lines.extend(self.new_file_dump());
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
            "addparam" | "image" | "dxf" | "openfont" | "replacefile" | "replacepart"
                if cx.refuses(false) => {}
            "addparam" => self.debug_add_parameter(cx, arg),
            "picklist" => workspace_kit::pick_list::open_at_cursor(cx.viewport),
            "image" => self.read_reference_image(std::path::Path::new(arg)),
            "dxf" => self.import_drawing_file(cx, std::path::Path::new(arg)),
            "openfont" => self.open_font_file(cx, std::path::Path::new(arg)),
            "replacefile" if arg == "drop" => {
                return Some(self.handle(cx, Message::File(FileMessage::Drop)));
            }
            "replacefile" => self.replace_with(cx, std::path::Path::new(arg)),
            "replacepart" => {
                let part = self.nth_new_part(&cx.read(), arg.parse().ok()?)?;
                return Some(self.handle(cx, Message::File(FileMessage::SetPart(part))));
            }
            _ => {
                let message = self.debug_part_message(&cx.read(), name, arg)?;
                if cx.refuses(Self::reads(&message)) {
                    return Some(iced::Task::none());
                }
                return Some(self.handle(cx, message));
            }
        }
        Some(iced::Task::none())
    }

    /// Maps a debug command name to a message of the part.
    #[allow(clippy::too_many_lines)]
    fn debug_part_message(&self, cx: &ViewCx<'_>, head: &str, arg: &str) -> Option<Message> {
        if let Some(message) = self.debug_drawing_message(head, arg) {
            return Some(message);
        }
        if let Some(message) = self.comments.debug_message(cx, head, arg) {
            return Some(Message::Comment(message));
        }
        if let Some(message) = Self::debug_polygon_message(cx, head, arg) {
            return Some(message);
        }
        if let Some(message) = Self::debug_text_message(cx, head, arg) {
            return Some(message);
        }
        if let Some(message) = Self::debug_pattern_message(cx, head, arg) {
            return Some(message);
        }
        if let Some(message) = Self::debug_fillet_message(cx, head, arg) {
            return Some(message);
        }
        if head == "interference" {
            return self.analysis.interference_debug(arg).map(Message::Analysis);
        }
        if let Some(message) = self.debug_material_message(head, arg) {
            return Some(message);
        }
        if let Some(message) = Self::debug_transform_message(cx, head, arg) {
            return Some(message);
        }
        if let Some(message) =
            workspace_kit::analysis::debug_message(head, arg, &Self::user(cx).sections)
        {
            return Some(Message::Analysis(message));
        }
        if let Some(message) = workspace_kit::views::debug_message(head, arg, Self::views_setup(cx))
        {
            return Some(Message::Views(message));
        }
        let nth_step = |n: &str| {
            let steps = Self::steps(cx);
            n.parse::<usize>()
                .ok()
                .and_then(|i| steps.get(i).map(|s| s.id))
        };
        // A row by its step, or by its folder as f0, f1 and so on.
        let nth_folder = |n: &str| {
            let rows = self.tree_rows(cx);
            let index: usize = n.strip_prefix('f')?.parse().ok()?;
            rows.folders().get(index).map(|f| f.id)
        };
        let nth_row = |n: &str| nth_folder(n).or_else(|| nth_step(n));
        Some(match head {
            "add" if arg == "align" => {
                Message::Suggest(Suggest::Step(StepKind::Move, Preset::Align))
            }
            "add" if arg == "pipe" => {
                Message::Suggest(Suggest::Step(StepKind::Sweep, Preset::Round))
            }
            "add" => Message::Draft(DraftMessage::AddStep(match arg {
                "sketch" => StepKind::Sketch,
                "extrude" => StepKind::Extrude,
                "fillet" => StepKind::Fillet,
                "chamfer" => StepKind::Chamfer,
                "hole" => StepKind::Hole,
                "thread" => StepKind::Thread,
                "datum" => StepKind::Datum,
                "shell" => StepKind::Shell,
                "lid" => StepKind::Lid,
                "revolve" => StepKind::Revolve,
                "sweep" => StepKind::Sweep,
                "loft" => StepKind::Loft,
                "coil" => StepKind::Coil,
                "contourflange" => StepKind::ContourFlange,
                "flange" => StepKind::Flange,
                "converttosheet" => StepKind::ConvertToSheet,
                "gear" => StepKind::Gear,
                "pattern" => StepKind::Pattern,
                "move" => StepKind::Move,
                "combine" => StepKind::Combine,
                "split" => StepKind::Split,
                "rib" => StepKind::Rib,
                "draft" => StepKind::Draft,
                "deleteface" => StepKind::DeleteFace,
                "offsetface" => StepKind::OffsetFace,
                "moveface" => StepKind::MoveFace,
                "thicken" => StepKind::Thicken,
                "scale" => StepKind::Scale,
                _ => return None,
            })),
            "flatpattern" => return Self::flat_pattern_debug(arg),
            "export" => Message::Export(match arg.split_once(':') {
                None => crate::export::ExportMessage::Open(None),
                Some((format, path)) => crate::export::ExportMessage::SaveTo(
                    workspace_kit::export::Format::from_extension(format)?,
                    path.into(),
                ),
            }),
            "print" => Message::Export(crate::export::ExportMessage::Print),
            "exportreplace" | "printopen" => Message::Export(crate::export::ExportMessage::Save),
            _ if head.starts_with("export") || head.starts_with("print") => {
                let message = self
                    .export
                    .as_ref()?
                    .debug_message(head, arg, &self.listed(cx))?;
                Message::Export(crate::export::ExportMessage::Dialog(message))
            }
            "axis" => Message::Draft(DraftMessage::SetAxis(match arg {
                "x" => WorldAxis::X,
                "y" => WorldAxis::Y,
                "z" => WorldAxis::Z,
                _ => return None,
            })),
            "axis2" => Message::Draft(DraftMessage::SetSecondAxis(match arg {
                "x" => WorldAxis::X,
                "y" => WorldAxis::Y,
                "z" => WorldAxis::Z,
                _ => return None,
            })),
            "edgekind" => Message::Draft(DraftMessage::SetEdgeKind(match arg {
                "fillet" => StepKind::Fillet,
                "chamfer" => StepKind::Chamfer,
                _ => return None,
            })),
            "ptype" => Message::Draft(DraftMessage::SetPatternKind(match arg {
                "mirror" => PatternKind::Mirror,
                "linear" => PatternKind::Linear,
                "circular" => PatternKind::Circular,
                _ => return None,
            })),
            "dtype" => Message::Draft(DraftMessage::SetDatumType(match arg {
                "offset" => datum::DatumType::Offset,
                "angle" => datum::DatumType::Angle,
                "midway" => datum::DatumType::Midway,
                "points" => datum::DatumType::Points,
                "edgepoint" => datum::DatumType::EdgeAndPoint,
                "tangent" => datum::DatumType::Tangent,
                "axis" => datum::DatumType::AxisAlong,
                "axispoints" => datum::DatumType::AxisPoints,
                "axisplanes" => datum::DatumType::AxisPlanes,
                "point" => datum::DatumType::PointAt,
                "pointlines" => datum::DatumType::PointLines,
                "pointplane" => datum::DatumType::PointLineAndPlane,
                _ => return None,
            })),
            "dgroup" => Message::Draft(DraftMessage::SetDatumGroup(match arg {
                "plane" => datum::DatumGroup::Plane,
                "axis" => datum::DatumGroup::Axis,
                "point" => datum::DatumGroup::Point,
                _ => return None,
            })),
            "mtype" => Message::Draft(match arg {
                "along" => DraftMessage::SetMoveFaceKind(MoveFaceKind::Along),
                "turn" => DraftMessage::SetMoveFaceKind(MoveFaceKind::Turn),
                "free" => DraftMessage::SetMoveType(crate::align::MoveType::Free),
                "align" => DraftMessage::SetMoveType(crate::align::MoveType::Align),
                _ => return None,
            }),
            "psource" => Message::Draft(DraftMessage::SetPatternObjects(match arg {
                "features" => PatternObjects::Features,
                "bodies" => PatternObjects::Bodies,
                _ => return None,
            })),
            "psecond" => Message::Draft(DraftMessage::SetSecondDirection(match arg {
                "on" => true,
                "off" => false,
                _ => return None,
            })),
            "flip2" => Message::Draft(DraftMessage::FlipSecondAxis),
            "pnewbody" => Message::Draft(DraftMessage::TogglePatternNewBody),
            "cmode" => Message::Draft(DraftMessage::SetCombineMode(match arg {
                "join" => modeling_module::operation::combine::CombineMode::Join,
                "cut" => modeling_module::operation::combine::CombineMode::Cut,
                "intersect" => modeling_module::operation::combine::CombineMode::Intersect,
                _ => return None,
            })),
            "gap" => {
                let (_, _, gap) = crate::dialogs::GAPS
                    .into_iter()
                    .find(|(_, name, _)| *name == arg)?;
                Message::Draft(DraftMessage::SetGap(gap))
            }
            "snapfit" => Message::Draft(DraftMessage::ToggleSnapFit),
            "scaleabout" => Message::Draft(DraftMessage::SetScaleCenter(match arg {
                "bodies" => ScaleCenter::Bodies,
                "origin" => ScaleCenter::Origin,
                "vertex" => ScaleCenter::Vertex(None),
                _ => return None,
            })),
            "keeptools" => Message::Draft(DraftMessage::ToggleKeepTools),
            "chain" => Message::Draft(DraftMessage::ToggleSweepChain),
            "connected" => Message::Draft(DraftMessage::ToggleConnectedFaces),
            "closed" => Message::Draft(DraftMessage::ToggleLoftClosed),
            "loftstart" | "loftend" => Message::Draft(DraftMessage::SetLoftTangent(
                if head == "loftstart" {
                    CapSide::Start
                } else {
                    CapSide::End
                },
                match arg {
                    "free" => false,
                    "tangent" => true,
                    _ => return None,
                },
            )),
            "sectionup" | "sectiondown" => {
                Message::Loft(crate::loft_sections::LoftMessage::Shift {
                    from: arg.parse().ok()?,
                    later: head == "sectiondown",
                })
            }
            "flip" if self.analysis.section_shown() => {
                Message::Analysis(AnalysisMessage::Section(SectionMessage::ToggleFlip))
            }
            "flip"
                if Self::draft(cx).is_some_and(|d| {
                    matches!(d.item.operation, ModelingOperation::ReferenceImage(_))
                }) =>
            {
                Message::ReferenceImage(crate::reference_images::ImageMessage::ToggleFlip)
            }
            "flip"
                if Self::draft(cx).is_some_and(|d| {
                    matches!(&d.item.operation, ModelingOperation::Datum(datum)
                        if datum::has_flip(&datum.kind))
                }) =>
            {
                Message::Draft(DraftMessage::FlipDatum)
            }
            "flip"
                if Self::draft(cx)
                    .is_some_and(|d| crate::selection::axis_of(&d.item.operation).is_some()) =>
            {
                Message::Draft(DraftMessage::FlipAxis)
            }
            "flip"
                if Self::draft(cx)
                    .is_some_and(|d| matches!(d.item.operation, ModelingOperation::Extrude(_))) =>
            {
                Message::Draft(DraftMessage::FlipExtrude)
            }
            "flip"
                if Self::draft(cx)
                    .is_some_and(|d| matches!(d.item.operation, ModelingOperation::Draft(_))) =>
            {
                Message::Draft(DraftMessage::FlipPull)
            }
            "flip"
                if Self::draft(cx)
                    .is_some_and(|d| matches!(d.item.operation, ModelingOperation::Hole(_))) =>
            {
                Message::Draft(DraftMessage::FlipHole)
            }
            "flip"
                if Self::draft(cx)
                    .is_some_and(|d| matches!(d.item.operation, ModelingOperation::Sweep(_))) =>
            {
                Message::Draft(DraftMessage::FlipSweep)
            }
            "flip"
                if Self::draft(cx)
                    .is_some_and(|d| crate::align::align_of(&d.item.operation).is_some()) =>
            {
                Message::Draft(DraftMessage::FlipAlign)
            }
            "flip"
                if Self::draft(cx)
                    .is_some_and(|d| matches!(d.item.operation, ModelingOperation::Rib(_))) =>
            {
                Message::Draft(DraftMessage::FlipRib)
            }
            "ribside" => Message::Draft(DraftMessage::SetRibSide(match arg {
                "both" => RibSide::Both,
                "one" => RibSide::One,
                "other" => RibSide::Other,
                _ => return None,
            })),
            "flip"
                if Self::draft(cx)
                    .is_some_and(|d| matches!(d.item.operation, ModelingOperation::Chamfer(_))) =>
            {
                Message::Draft(DraftMessage::FlipChamfer)
            }
            "chamfertype" => Message::Draft(DraftMessage::SetChamferType(match arg {
                "equal" => chamfer::SizeKind::Equal,
                "two" => chamfer::SizeKind::Two,
                "angle" => chamfer::SizeKind::Angle,
                _ => return None,
            })),

            "flip"
                if Self::draft(cx).is_some_and(|d| {
                    matches!(d.item.operation, ModelingOperation::ContourFlange(_))
                }) =>
            {
                Message::Draft(DraftMessage::FlipSheet)
            }
            "widthside" => Message::Draft(DraftMessage::SetWidthSide(match arg {
                "one" => WidthSide::One,
                "symmetric" => WidthSide::Symmetric,
                "other" => WidthSide::Other,
                _ => return None,
            })),
            "position" => Message::Draft(DraftMessage::SetFlangePosition(match arg {
                "beyond" => FlangePosition::Beyond,
                "flush" => FlangePosition::Flush,
                _ => return None,
            })),
            "relief" => Message::Draft(DraftMessage::SetRelief(match arg {
                "square" => Relief::Square,
                "round" => Relief::Round,
                "none" => Relief::None,
                _ => return None,
            })),
            "flip"
                if Self::draft(cx)
                    .is_some_and(|d| matches!(d.item.operation, ModelingOperation::Thread(_))) =>
            {
                Message::Draft(DraftMessage::Thread(ThreadEdit::Flip))
            }
            "hsize" | "tsize" if arg == "list" => Message::ToggleSizeList,
            "moreoptions" => Message::ToggleMoreOptions,
            "tsize" => Message::Draft(DraftMessage::Thread(ThreadEdit::Size(match arg {
                "custom" => None,
                _ => Some(metric_size(arg)?),
            }))),
            "tkind" => Message::Draft(DraftMessage::Thread(ThreadEdit::Kind(match arg {
                "screw" => ThreadKind::Screw,
                "jarlid" => ThreadKind::JarLid,
                _ => return None,
            }))),
            "tlength" => Message::Draft(DraftMessage::Thread(ThreadEdit::WholeFace(match arg {
                "whole" => true,
                "distance" => false,
                _ => return None,
            }))),
            "tleft" => Message::Draft(DraftMessage::Thread(ThreadEdit::LeftHand)),
            "htype" => Message::Draft(DraftMessage::SetHoleType(match arg {
                "simple" => HoleType::Simple,
                "counterbore" => HoleType::Counterbore,
                "countersink" => HoleType::Countersink,
                "hexagon" => HoleType::Hexagon,
                "dshaft" => HoleType::DShaft,
                _ => return None,
            })),
            "hextent" => Message::Draft(DraftMessage::SetHoleExtent(match arg {
                "distance" => hole::ExtentKind::Distance,
                "toface" => hole::ExtentKind::ToFace,
                "all" => hole::ExtentKind::ThroughAll,
                _ => return None,
            })),
            "htip" => Message::Draft(DraftMessage::SetHoleAngledTip(match arg {
                "flat" => false,
                "angle" => true,
                _ => return None,
            })),
            "hsize" => Message::Draft(DraftMessage::SetHoleSize(match arg {
                "custom" => None,
                _ => Some(HoleStandard::ALL.into_iter().find_map(|standard| {
                    // A nut shares its name with the screw it goes on.
                    let after = match standard {
                        HoleStandard::HexNut => "nut",
                        _ => "",
                    };
                    let typed = arg.replace(' ', "");
                    let name = standard.designations().into_iter().find(|name| {
                        let name = format!("{}{after}", name.replace(' ', ""));
                        name.eq_ignore_ascii_case(&typed)
                    })?;
                    Some((standard, name))
                })?),
            })),
            "hsizes" => Message::ListSizes(match arg {
                "screw" => HoleStandard::IsoMetric,
                "insert" => HoleStandard::HeatSetInsert,
                "wood" => HoleStandard::WoodScrew,
                "nut" => HoleStandard::HexNut,
                _ => return None,
            }),
            "hfit" => Message::Draft(DraftMessage::SetHoleFit(match arg {
                "close" => HoleFit::Close,
                "normal" => HoleFit::Normal,
                "loose" => HoleFit::Loose,
                "tap" => HoleFit::TapDrill,
                _ => return None,
            })),
            "hprint" => Message::Draft(DraftMessage::MakePrintable),
            "hthread" => Message::Draft(DraftMessage::SetHoleThreaded(match arg {
                "on" => true,
                "off" => false,
                _ => return None,
            })),
            "looksright" => Message::AcceptRepair(arg.parse().unwrap_or(0)),
            "valuebox" if Self::pattern_draft(cx).is_some() => {
                Message::SketchPattern(crate::sketch_patterns::PatternMessage::EditBox(
                    modeling_module::operation::sketch_pattern::PatternValue::Distance,
                ))
            }
            "valuebox" => Message::ValueBox(crate::value_box::ValueBoxMessage::Edit),
            "suggest" if arg == "done" => self.suggestion_bar(cx)?.done?,
            "suggest" => {
                let n: usize = arg.parse().ok()?;
                self.suggestion_bar(cx)?
                    .suggestions
                    .into_iter()
                    .nth(n.checked_sub(1)?)?
                    .message?
            }
            "pickchoose" => Message::PickList(PickListMessage::Choose(arg.parse().ok()?)),
            "pickhover" => Message::PickList(PickListMessage::Hover(arg.parse().ok())),
            "plane" if arg == "face" => return Self::picked_face_plane(cx),
            "plane" => {
                let plane = SketchPlane::World(match arg {
                    "xy" => Plane::XY,
                    "yz" => Plane::YZ,
                    "xz" => Plane::XZ,
                    _ => return None,
                });
                let aligns = Self::draft(cx)
                    .is_some_and(|d| crate::align::align_of(&d.item.operation).is_some());
                Message::Draft(if aligns {
                    DraftMessage::SetAlignPlane(plane)
                } else {
                    DraftMessage::SetPlane(plane)
                })
            }
            "plane2" => Message::Draft(DraftMessage::SetSecondPlane(SketchPlane::World(
                match arg {
                    "xy" => Plane::XY,
                    "yz" => Plane::YZ,
                    "xz" => Plane::XZ,
                    _ => return None,
                },
            ))),
            "tool" => Message::Sketch(SketchMessage::SetTool(tool_named(arg)?)),
            "toolbutton" => Message::Sketch(SketchMessage::ToolButton(tool_named(arg).or_else(
                || {
                    crate::constraint_tool::KINDS
                        .into_iter()
                        .find(|kind| constrain::name(*kind).eq_ignore_ascii_case(arg))
                        .map(SketchTool::Constrain)
                },
            )?)),
            "selecttool" => Message::Select,
            "done" => Message::Sketch(SketchMessage::Done),
            "select" | "edit" => Message::Step(StepMessage::EditStep(nth_step(arg)?)),
            "row" => Message::Step(StepMessage::SelectRow(nth_row(arg)?)),
            "addrow" => Message::Step(StepMessage::ToggleRow(nth_row(arg)?)),
            "rowsto" => Message::Step(StepMessage::SelectRowsTo(nth_row(arg)?)),
            "selectmore" => Message::Step(StepMessage::SelectMore(nth_row(arg)?)),
            "selectdone" => Message::Step(StepMessage::DoneSelecting),
            "hoverrow" => match arg {
                "off" => Message::Step(StepMessage::HoverRow(self.hovered_row?.0, false)),
                _ => Message::Step(StepMessage::HoverRow(nth_step(arg)?, true)),
            },
            "eye" => Message::Panel(PanelMessage::ToggleStepVisibility(nth_step(arg)?)),
            "suppress" | "unsuppress" => {
                let steps = vec![nth_step(arg)?];
                Message::Step(StepMessage::Suppress(steps, head == "suppress"))
            }
            "rollback" if arg == "end" => Message::Step(StepMessage::SetRollback(Rollback::End)),
            "rollback" => Message::Step(StepMessage::SetRollback(Rollback::After(nth_step(arg)?))),
            "group" => Message::Step(StepMessage::Group),
            "ungroup" => Message::Step(StepMessage::Ungroup(nth_folder(arg)?)),
            "togglefolder" => Message::Step(StepMessage::ToggleFolder(nth_folder(arg)?)),
            "moverow" => {
                let mut parts = arg.split(':');
                Message::Step(StepMessage::MoveRow(
                    modeling_module::tool::folders::RowMove {
                        row: nth_row(parts.next()?)?,
                        to: parts.next()?.parse().ok()?,
                        folder: parts.next().and_then(nth_folder),
                    },
                ))
            }
            "rename" => Message::Step(StepMessage::StartRename(nth_folder(arg).map_or_else(
                || nth_step(arg).map(crate::design_panel::RenameTarget::Step),
                |id| Some(crate::design_panel::RenameTarget::Folder(id)),
            )?)),
            "renametext" => Message::Step(StepMessage::RenameInput(arg.replace('_', " "))),
            "renamecommit" => Message::Step(StepMessage::CommitRename),
            "menu" => {
                let n: u16 = arg.trim_start_matches('f').parse().ok()?;
                let target = match nth_folder(arg) {
                    Some(id) => crate::design_panel::MenuTarget::Folder(id),
                    None => crate::design_panel::MenuTarget::Step(nth_step(arg)?),
                };
                Message::OpenMenu(
                    target,
                    iced::Point::new(
                        120.0,
                        32.0f32.mul_add(f32::from(n), workspace_kit::view_frame::PANEL_TOP + 110.0),
                    ),
                )
            }
            "parammenu" => Message::OpenMenu(
                crate::design_panel::MenuTarget::Parameter(arg.into()),
                iced::Point::new(120.0, 600.0),
            ),
            "editparam" => Message::Params(ParamMessage::Edit(arg.into())),
            "editparamvalue" => Message::Params(ParamMessage::EditValue(arg.into())),
            "paramname" => Message::Params(ParamMessage::NameInput(arg.into())),
            "paramexpr" => Message::Params(ParamMessage::ExpressionInput(arg.into())),
            "paramcommit" => Message::Params(ParamMessage::Commit),
            "delparam" => Message::Params(ParamMessage::AskDelete(arg.into())),
            "confirmdelparam" => Message::Params(ParamMessage::ConfirmDelete),
            "showuses" => Message::Params(ParamMessage::ShowUses(arg.into())),
            "openparams" => Message::Panel(PanelMessage::Open(LookUp::Parameters)),
            "openviews" => Message::Panel(PanelMessage::Open(LookUp::Views)),
            "tabkey" => Message::Number(NumberMessage::TabKey(icara::focus::Direction::Forward)),
            "units" => Message::Number(NumberMessage::SetUnits(workspace_kit::units::named(
                Self::units(cx),
                arg,
            ))),
            "part" | "partrename" | "parthide" | "partisolate" | "partmenu" => {
                let parts = cx
                    .viewport
                    .state
                    .plugin_state::<ModelingViewportState>()
                    .map_or_default(|s| s.outbox.parts.clone());
                let part = parts.get(arg.parse::<usize>().ok()?)?.0.clone();
                match head {
                    "part" => Message::Panel(PanelMessage::SelectPart(part)),
                    "partrename" => Message::Step(StepMessage::StartRename(
                        crate::design_panel::RenameTarget::Part(part),
                    )),
                    "partisolate" => Message::Panel(PanelMessage::IsolatePart(part)),
                    "partmenu" => Message::OpenMenu(
                        crate::design_panel::MenuTarget::Part(part),
                        iced::Point::new(120.0, 500.0),
                    ),
                    _ => Message::Panel(PanelMessage::TogglePartVisibility(part)),
                }
            }
            "treekey" => Message::Step(StepMessage::TreeKey(match arg {
                "up" => crate::design_panel::TreeKey::Up,
                "down" => crate::design_panel::TreeKey::Down,
                "shiftup" => crate::design_panel::TreeKey::GrowUp,
                "shiftdown" => crate::design_panel::TreeKey::GrowDown,
                "enter" => crate::design_panel::TreeKey::Edit,
                "f2" => crate::design_panel::TreeKey::Rename,
                "delete" => crate::design_panel::TreeKey::Delete,
                "h" => crate::design_panel::TreeKey::ToggleVisibility,
                "left" => crate::design_panel::TreeKey::Collapse,
                "right" => crate::design_panel::TreeKey::Open,
                "group" => crate::design_panel::TreeKey::Group,
                "ungroup" => crate::design_panel::TreeKey::Ungroup,
                _ => return None,
            })),
            "calibrate" => {
                Message::ReferenceImage(crate::reference_images::ImageMessage::Calibrate)
            }
            "value" if arg.starts_with("distance=") && self.calibration.is_some() => {
                Message::Number(NumberMessage::NumberText(
                    crate::numbers::Field::Calibration,
                    arg["distance=".len()..].into(),
                ))
            }
            "value"
                if arg.starts_with("offset=")
                    && Self::draft(cx).is_some_and(|d| {
                        matches!(d.item.operation, ModelingOperation::Sketch(_))
                    }) =>
            {
                Message::Number(NumberMessage::NumberText(
                    crate::numbers::Field::SketchOffset,
                    arg["offset=".len()..].into(),
                ))
            }
            "partnerteeth" => Message::Number(NumberMessage::NumberText(
                crate::numbers::Field::PartnerTeeth,
                arg.into(),
            )),
            "offsetcommit" => Message::Sketch(SketchMessage::CommitSketchOffset),
            "drawsize" => {
                Message::DrawSize(crate::draw_size::DrawSizeMessage::Edit(arg.parse().ok()?))
            }
            "value" if self.analysis.section_shown() => {
                let (_, text) = arg.split_once('=').unwrap_or(("", arg));
                Message::Number(NumberMessage::NumberText(
                    crate::numbers::Field::SectionOffset,
                    text.into(),
                ))
            }
            "value" => {
                let (name, text) = arg.split_once('=').unwrap_or(("", arg));
                Self::draft(cx)
                    .and_then(|d| {
                        crate::numbers::Number::of(&d.item.operation)
                            .into_iter()
                            .find(|n| {
                                name.is_empty()
                                    || [
                                        n.field_label(&d.item.operation),
                                        n.label_in(&d.item.operation),
                                    ]
                                    .iter()
                                    .any(|l| l.eq_ignore_ascii_case(&name.replace('_', " ")))
                            })
                    })
                    .map_or_else(
                        || Message::Draft(DraftMessage::ValueInput(text.into())),
                        |number| {
                            Message::Number(NumberMessage::NumberText(
                                crate::numbers::Field::Step(number),
                                text.into(),
                            ))
                        },
                    )
            }
            "field" | "clear" | "pickagain" | "removelost" => {
                let field = match arg {
                    "profiles" => PickField::Profiles,
                    "endface" => PickField::EndFace,
                    "edges" => PickField::Edges,
                    "face" => PickField::Face,
                    "faces" => PickField::Faces,
                    "axis" => PickField::Axis,
                    "center" => PickField::Center,
                    "secondaxis" => PickField::SecondAxis,
                    "centers" => PickField::Centers,
                    "references" => PickField::References,
                    "features" => PickField::Features,
                    "bodies" => PickField::Bodies,
                    "plane" => PickField::Plane,
                    "secondplane" => PickField::SecondPlane,
                    "points" => PickField::Points,
                    "point" => PickField::Point,
                    "cylinder" => PickField::Cylinder,
                    "path" => PickField::Path,
                    "guide" => PickField::GuideRail,
                    "sections" => PickField::Sections,
                    "centerline" => PickField::Centerline,
                    "body" => PickField::MoveBody,
                    "target" => PickField::Target,
                    "tools" => PickField::Tools,
                    "rim" => PickField::Rim,
                    "splitter" => PickField::Splitter,
                    "vertex" => PickField::Vertex,
                    "from" => PickField::AlignFrom,
                    "to" => PickField::AlignTo,
                    "curve" => PickField::Curve,
                    _ => match &Self::draft(cx)?.item.operation {
                        ModelingOperation::Fillet(f) => {
                            let place: usize = arg.strip_prefix("set")?.parse().ok()?;
                            crate::fillet_sets::field_at(f, place.checked_sub(1)?)?
                        }
                        _ => return None,
                    },
                };
                Message::Draft(match head {
                    "field" => DraftMessage::ActivateField(field),
                    "clear" => DraftMessage::ClearField(field),
                    "pickagain" => DraftMessage::PickAgain(field),
                    _ => DraftMessage::RemoveLost(field),
                })
            }
            "addradius" => Message::Draft(DraftMessage::AddRadius),
            "removeradius" => {
                let place: usize = arg.parse().ok()?;
                Message::Draft(DraftMessage::RemoveRadius(place.checked_sub(1)?))
            }
            "changeradius" | "oneradius" | "swapends" => {
                let place = arg.parse::<usize>().ok()?.checked_sub(1)?;
                Message::Draft(match head {
                    "changeradius" => DraftMessage::ChangeRadius(place),
                    "oneradius" => DraftMessage::UseOneRadius(place),
                    _ => DraftMessage::SwapRadiusEnds(place),
                })
            }
            "extent" => Message::Draft(DraftMessage::SetExtrudeExtent(match arg {
                "blind" => ExtentKind::Blind,
                "symmetric" => ExtentKind::Symmetric,
                "through" => ExtentKind::ThroughAll,
                "toface" => ExtentKind::UpToFace,
                "tonext" => ExtentKind::UpToNext,
                _ => return None,
            })),
            "rextent" => Message::Draft(DraftMessage::SetRevolveExtent(match arg {
                "oneside" => revolve::ExtentKind::OneSide,
                "symmetric" => revolve::ExtentKind::Symmetric,
                "twosides" => revolve::ExtentKind::TwoSides,
                _ => return None,
            })),
            "emode" => Message::Draft(DraftMessage::SetExtrudeMode(match arg {
                "add" => ExtrudeMode::Add,
                "subtract" => ExtrudeMode::Subtract,
                "newbody" => ExtrudeMode::NewBody,
                _ => return None,
            })),
            "coilsize" => Message::Draft(DraftMessage::SetCoilSize(match arg {
                "pitch" => coil::SizeKind::Pitch,
                "height" => coil::SizeKind::Height,
                _ => return None,
            })),
            "coilsection" => Message::Draft(DraftMessage::SetCoilSection(match arg {
                "circle" => CoilSection::Circle,
                "square" => CoilSection::Square,
                "sketch" => CoilSection::Sketch,
                _ => return None,
            })),
            "geartype" => Message::Draft(DraftMessage::SetGearType(match arg {
                "outside" => GearType::Outside,
                "ring" => GearType::Ring,
                "rack" => GearType::Rack,
                _ => return None,
            })),
            "sweepprofile" => Message::Draft(DraftMessage::SetSweepRound(match arg {
                "sketch" => false,
                "round" => true,
                _ => return None,
            })),
            "sweepextent" => Message::Draft(DraftMessage::SetSweepExtent(match arg {
                "whole" => sweep::ExtentKind::WholePath,
                "distance" => sweep::ExtentKind::Distance,
                "share" => sweep::ExtentKind::Share,
                _ => return None,
            })),
            "hollow" => Message::Draft(DraftMessage::ToggleSweepHollow),
            "side" => Message::Draft(DraftMessage::SetThickenInside(match arg {
                "outside" => false,
                "inside" => true,
                _ => return None,
            })),
            "sweeptype" => Message::Draft(DraftMessage::SetSweepGuided(match arg {
                "path" => false,
                "guide" => true,
                _ => return None,
            })),
            "orientation" => Message::Draft(DraftMessage::SetSweepOrientation(match arg {
                "perpendicular" => SweepOrientation::Perpendicular,
                "parallel" => SweepOrientation::Parallel,
                _ => return None,
            })),
            "scaling" => Message::Draft(DraftMessage::SetGuideScale(match arg {
                "none" => false,
                "scale" => true,
                _ => return None,
            })),
            "constraint" => Message::Constraint(ConstraintMessage::ConstraintButton(
                crate::constraint_tool::KINDS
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
                                | SketchConstraint::ArmLength { .. }
                                | SketchConstraint::Angle { .. }
                        )
                    })
                    .map(|(i, _)| *i)
                    .collect();
                Message::Constraint(ConstraintMessage::SelectDimension(
                    *dims.get(arg.parse::<usize>().ok()?)?,
                ))
            }
            "dimdrag" => {
                let mut args = arg.split(':');
                let n = args.next()?.parse::<usize>().ok()?;
                let mut next = || args.next()?.parse::<f32>().ok();
                let (x, y) = (next()?, next()?);
                let (_, sketch) = Self::active_sketch(cx)?;
                let id = Self::dimension_layout(cx, &sketch).get(n)?.id;
                Message::Constraint(ConstraintMessage::MoveDimension(id, iced::Point::new(x, y)))
            }
            "selcon" => {
                let (_, sketch) = Self::active_sketch(cx)?;
                Message::Constraint(ConstraintMessage::SelectConstraint(
                    sketch
                        .with_anchors_as_fixes()
                        .constraints
                        .get(arg.parse::<usize>().ok()?)?
                        .0,
                ))
            }
            "delcon" => Message::Constraint(ConstraintMessage::DeleteConstraint),
            "keepcon" => Message::Constraint(ConstraintMessage::KeepConstraint),
            "hovercon" => {
                let (_, sketch) = Self::active_sketch(cx)?;
                Message::Sketch(SketchMessage::HoverGlyph(
                    sketch
                        .with_anchors_as_fixes()
                        .constraints
                        .get(arg.parse::<usize>().ok()?)?
                        .0,
                ))
            }
            "dimval" => Message::Number(NumberMessage::NumberText(
                crate::numbers::Field::Dimension,
                arg.into(),
            )),
            "dimcommit" => Message::Sketch(SketchMessage::CommitRuler),
            "accept" | "finish" => Message::Step(StepMessage::AcceptStep),
            "cancel" if self.export.is_some() => {
                Message::Export(crate::export::ExportMessage::Close)
            }
            "cancel" => Message::Step(StepMessage::CancelStep),
            "slice" => Message::Sketch(SketchMessage::SketchSlice(arg != "off")),
            "snap" => Message::Sketch(SketchMessage::Snap(arg != "off")),
            "showfree" => Message::Sketch(SketchMessage::ToggleShowFree),
            "deletelost" => {
                let (sketch, _) = Self::active_sketch(cx)?;
                let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
                Message::Sketch(SketchMessage::DeleteLostProjections(
                    state
                        .outbox
                        .step_errors
                        .iter()
                        .filter(|e| e.step == sketch && e.suppressed.is_none())
                        .filter_map(|e| match e.error {
                            WalkError::Sketch(SketchError::MissingProjection { entity }) => {
                                Some(entity)
                            }
                            _ => None,
                        })
                        .collect(),
                ))
            }
            "delete" => Message::Step(StepMessage::DeleteStep),
            "confirmstep" => Message::Step(StepMessage::ConfirmDeleteStep),
            _ => return None,
        })
    }
}

/// The sketch tool `name` names in `msg tool:<name>`.
fn tool_named(name: &str) -> Option<SketchTool> {
    Some(match name {
        "select" => SketchTool::Select,
        "line" => SketchTool::Line,
        "slot" => SketchTool::Slot,
        "spline" => SketchTool::Spline,
        "text" => SketchTool::Text,
        "point" => SketchTool::Point,
        "trim" => SketchTool::Trim,
        "project" => SketchTool::Project,
        "extend" => SketchTool::Extend,
        "rect" => SketchTool::Rectangle,
        "rect-center" => SketchTool::CenterRectangle,
        "rect-3pt" => SketchTool::ThreePointRectangle,
        "circle" => SketchTool::Circle,
        "circle-2pt" => SketchTool::TwoPointCircle,
        "circle-3pt" => SketchTool::ThreePointCircle,
        "ellipse" => SketchTool::Ellipse,
        "ellipse-arc" => SketchTool::EllipticalArc,
        "arc" => SketchTool::Arc,
        "arc-center" => SketchTool::CenterArc,
        "arc-tangent" => SketchTool::TangentArc,
        "polygon" => SketchTool::Polygon,
        "polygon-out" => SketchTool::CircumscribedPolygon,
        _ => return None,
    })
}

/// The free points of `sketch` with where they slide, the groups that move together and the marked arm ends.
fn free_line(
    sketch: &modeling_module::operation::sketch::Sketch,
    state: &ModelingViewportState,
) -> String {
    use modeling_module::operation::sketch_freedom::Slide;
    let slide = |slide: Option<Slide>| match slide {
        Some(Slide::Along(d)) => format!("along ({:.2}, {:.2})", d.x, d.y),
        Some(Slide::Anywhere) => "anywhere".to_string(),
        None => "still".to_string(),
    };
    let name = |id: Uuid| element_name(sketch, SketchPick::Point(id));
    let freedom = modeling_module::operation::sketch_solve::sketch_freedom(sketch);
    let points: Vec<String> = freedom
        .slides
        .iter()
        .map(|(id, s)| format!("{} {}", name(*id), slide(Some(*s))))
        .collect();
    let arms: Vec<String> = free_ends(state, sketch, &freedom)
        .into_iter()
        .filter_map(|(end, s)| Some(format!("{} {}", name(end.own_id(sketch)?), slide(Some(s)))))
        .collect();
    let groups: Vec<String> = freedom
        .groups
        .iter()
        .map(|group| {
            let members: Vec<String> = group.points.iter().map(|id| name(*id)).collect();
            format!(
                "[{}] slides {}{}",
                members.join(", "),
                slide(group.slide),
                if group.turns { " turns" } else { "" }
            )
        })
        .collect();
    format!(
        "debug dump free: shown={} points=[{}] groups=[{}] arms=[{}]",
        state.tools.show_free,
        points.join(", "),
        groups.join(", "),
        arms.join(", ")
    )
}
