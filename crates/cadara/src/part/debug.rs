//! Debug driver dumps and messages of the part on screen.

use crate::part::constraint_tool::ConstraintMessage;
use crate::part::numbers::NumberMessage;
use crate::part::parameters::ParamMessage;
use crate::{App, Message};
use modeling_module::operation::{joint::Snap, ModelingOperation};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::navigation::view_cube;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::HandleShape;

impl App {
    /// Adds a parameter from `name=expression` through the panel's own row editing.
    pub(crate) fn debug_add_parameter(&mut self, definition: &str) {
        let (name, expression) = definition.split_once('=').unwrap_or((definition, ""));
        for message in [
            ParamMessage::Add,
            ParamMessage::NameInput(name.into()),
            ParamMessage::ExpressionInput(expression.replace('_', " ")),
            ParamMessage::Commit,
        ] {
            let _ = self.update_parameters(message);
        }
    }

    /// Logs the pickable mesh of the current document: faces, edges, and
    /// their names, for debugging picking issues.
    pub(crate) fn debug_meshdump(&self) {
        let built = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.doc.data_uuid)
            .unwrap()
            .persistent
            .build_with(&modeling_workspace::inserts::ViewInputs::of_view(
                &self.project_view,
                self.doc.document_id,
            ));
        let mesh = modeling_workspace::viewport::scene_nodes::rich_mesh(&built);
        log::error!(
            "meshdump: faces={} edges={} unnamed_edges={} unnamed={}",
            mesh.faces.len(),
            mesh.edges.len(),
            mesh.unnamed_edges.len(),
            mesh.unnamed
        );
        for edge in &mesh.edges {
            let first = edge.polyline.first();
            let last = edge.polyline.last();
            log::error!(
                "meshdump edge: {:?} pts={} {first:?}..{last:?}",
                edge.name.tag,
                edge.polyline.len()
            );
        }
        for polyline in &mesh.unnamed_edges {
            log::error!(
                "meshdump unnamed edge: pts={} {:?}..{:?}",
                polyline.len(),
                polyline.first(),
                polyline.last()
            );
        }
    }

    /// Logs the value handle and where a drag should press it.
    fn dump_value_handle(&self, s: &ModelingViewportState) {
        let Some(handle) = s.value_handle else {
            return;
        };
        let bounds = self.doc.viewport.bounds();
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
        log::error!(
            "debug dump value handle: {:?}={} grab={grab:?} hover={} drag={:?}",
            handle.number,
            handle.value,
            s.value_handle_hover,
            s.value_drag.as_ref().map(|d| d.value),
        );
    }

    /// Sketch pattern messages, `None` for names the pattern dialog does not take.
    pub(crate) fn debug_pattern_message(&self, head: &str, arg: &str) -> Option<Message> {
        use crate::part::sketch_patterns::{PatternField, PatternMessage};
        use crate::PatternKind;
        use modeling_module::operation::sketch_pattern::{AngleSpread, PatternValue};
        let open = self.doc.part.sketch_pattern.is_some();
        let nth_pattern = || {
            let (_, sketch) = self.active_sketch()?;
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

    /// Logs each reference image's corners and the calibration in progress.
    pub(crate) fn dump_images(&self) {
        let Some(s) = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
        else {
            return;
        };
        for (step, image) in s.model.iter().flat_map(|m| &m.0.images) {
            log::error!(
                "debug dump image: {step} corners={:?} opacity={}",
                image.corners.map(|c| [c.x, c.y, c.z]),
                image.opacity,
            );
        }
        if let Some(calibration) = &s.calibration {
            log::error!(
                "debug dump calibration: points={:?} measured={:?} typed={:?}",
                calibration.points,
                calibration.measured(),
                self.doc
                    .part
                    .calibration
                    .as_ref()
                    .and_then(|c| c.distance.as_ref()),
            );
        }
    }

    /// Logs the open draft's name and undo and redo depth, and the sketch tool.
    pub(crate) fn dump_draft(&self) {
        let session = self.session();
        log::error!(
            "debug dump draft: {:?} tool={:?} sketch={:?}",
            session
                .draft
                .as_ref()
                .map(|d| (d.step.name.clone(), d.history.len(), d.redo.len())),
            session.active_tool,
            session.active_sketch,
        );
    }

    /// Logs pick and selection state, including hover and selected names.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn debug_dump(&self) {
        let state = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>();
        log::error!(
            "debug dump: active_field={:?} state={:?}",
            self.doc.part.active_field,
            state.as_ref().map(|s| (
                s.pick_mode,
                s.selected.len(),
                s.hovered.is_some(),
                s.sketch_selection.clone(),
                s.picked_regions.len(),
                s.tool_state.pending.len(),
            ))
        );
        if let Some(s) = &state {
            let dof = self.active_sketch().map(|(_, sketch)| {
                let solved = modeling_module::operation::sketch_solve::solve_sketch(&sketch, None);
                (solved.status, solved.state)
            });
            let constraints = self
                .active_sketch()
                .map(|(_, sketch)| sketch.constraints.len());
            log::error!(
                "debug dump sketch: armed={:?} picks={:?} selection={:?} hover={:?} at={:?} dof={dof:?} constraints={constraints:?}",
                self.armed_constraint(),
                s.constraint_picks,
                s.sketch_selection,
                s.sketch_hover,
                s.sketch_cursor,
            );
            if let Some((_, sketch)) = self.active_sketch() {
                for (i, (id, constraint)) in sketch.constraints.iter().enumerate() {
                    log::error!(
                        "debug dump constraint: {i} {} {}",
                        crate::part::constraint_tool::constraint_label(constraint),
                        if sketch.is_driven(*id) {
                            "driven"
                        } else {
                            "driving"
                        },
                    );
                }
            }
        }
        if let Some(s) = state {
            log::error!("debug dump hovered: {:?}", s.hovered);
            for pick in &s.selected {
                log::error!("debug dump selected: {:?} {:?}", pick.kind, pick.name);
            }
            if let Some(step) = s.selected_part {
                log::error!("debug dump selected: Part {step}");
            }
            if let Some((snap, near)) = s.hovered_snap {
                log::error!("debug dump snap under cursor: {snap:?} filled={near}");
            }
            for snap in &s.picked_snaps {
                log::error!("debug dump picked snap: {:?}", snap.point);
            }
            log::error!(
                "debug dump view cube: rect={:?} hover={:?} camera yaw={} pitch={} projection={:?}",
                view_cube::cube_rect(self.doc.viewport.bounds(), s.top_inset),
                s.view_cube_hover,
                s.camera.yaw,
                s.camera.pitch,
                s.camera.projection,
            );
            log::error!(
                "debug dump manipulator: {:?} hover={:?} drag={:?}",
                s.manipulator,
                s.manipulator_hover,
                s.manipulator_drag.as_ref().map(|d| (d.handle, d.value)),
            );
            self.dump_value_handle(&s);
        }
        if let Some(ModelingOperation::Joint(joint)) = self.draft().map(|d| &d.step.operation) {
            let field = |snap: &Option<Box<Snap>>| snap.as_ref().map(|s| self.snap_summary(s));
            log::error!(
                "debug dump joint: {:?} moving={:?} fixed={:?} offset={:?} angle={} flip={}",
                joint.kind,
                field(&joint.moving),
                field(&joint.fixed),
                joint.offset,
                joint.angle_deg,
                joint.flip,
            );
        }
        let built = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.doc.data_uuid)
            .unwrap()
            .persistent
            .build_session_with(
                self.session(),
                &modeling_workspace::inserts::ViewInputs::of_view(
                    &self.project_view,
                    self.doc.document_id,
                ),
            );
        for step in self.steps() {
            if let ModelingOperation::Insert(insert) = &step.operation {
                let bounds = built
                    .occurrences
                    .iter()
                    .find(|o| o.step == step.id)
                    .and_then(modeling_module::occurrence::Occurrence::placed)
                    .and_then(|(shape, _)| shape.bounding_box());
                log::error!(
                    "debug dump insert: {} grounded={} placement={:?} bounds={bounds:?}",
                    self.step_title(&step),
                    insert.grounded,
                    insert.placement,
                );
            }
        }
    }
}
