//! The per-step parameter dialog.

use crate::{App, ExtentKind, Message};
use modeling_module::operation::{
    extrude::{ExtrudeExtent, ExtrudeMode, RegionSelection},
    fillet::FilletTarget,
    sketch::{Plane, SketchPlane},
    ModelingOperation,
};
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

impl App {
    /// Right floating dialog with the selected step's parameters.
    pub(crate) fn param_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let step = self.selected_step.and_then(|id| self.step(id))?;
        Some(
            icara::dialog(
                match step.operation {
                    modeling_module::operation::ModelingOperation::Sketch(_) => "Sketch",
                    modeling_module::operation::ModelingOperation::Extrude(_) => "Extrude",
                    modeling_module::operation::ModelingOperation::Fillet(_) => "Fillet",
                    modeling_module::operation::ModelingOperation::Chamfer(_) => "Chamfer",
                    modeling_module::operation::ModelingOperation::Hole(_) => "Hole",
                    modeling_module::operation::ModelingOperation::Datum(_) => "Datum",
                    modeling_module::operation::ModelingOperation::Shell(_) => "Shell",
                    modeling_module::operation::ModelingOperation::Revolve(_) => "Revolve",
                    modeling_module::operation::ModelingOperation::Sweep(_) => "Sweep",
                    modeling_module::operation::ModelingOperation::Loft(_) => "Loft",
                    modeling_module::operation::ModelingOperation::Pattern(_) => "Pattern",
                },
                {
                    let actions = if self.draft().is_some()
                        || (self.pending_step.is_some() && self.pending_step == self.selected_step)
                    {
                        iced::widget::row![
                            icara::pill_button("Cancel", Some(Message::CancelStep)),
                            icara::pill_button("Accept", Some(Message::AcceptStep)),
                        ]
                    } else {
                        iced::widget::row![icara::pill_button("Close", Some(Message::AcceptStep))]
                    }
                    .spacing(4);
                    iced::widget::column![self.param_panel(), actions].spacing(8)
                },
            )
            .width(icara::DIALOG_WIDTH)
            .into(),
        )
    }

    /// Parameters of the selected step.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn param_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text, text_input};

        let Some(step) = self.selected_step.and_then(|id| self.step(id)) else {
            return column![].into();
        };
        let mut panel = column![].spacing(3);
        // Problems of the selected step, with a repair pick where possible.
        let problems = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.step_problems)
            .unwrap_or_default();
        for problem in &problems {
            use modeling_module::persistent_data::{RepairTransactionHint, StepProblem};
            match problem {
                StepProblem::Error(e) if e.step == step.id => {
                    panel = panel.push(text(format!("! {}", e.message)).size(11));
                }
                StepProblem::RepairableReference {
                    step: problem_step,
                    transaction_hint,
                    message,
                } if *problem_step == step.id => {
                    panel = panel.push(text(format!("! {message}")).size(11));
                    let repair: Option<(&str, Message)> = match transaction_hint {
                        RepairTransactionHint::FilletTarget
                        | RepairTransactionHint::ChamferTarget => {
                            Some(("Repair: pick edges", Message::PickEdges))
                        }
                        RepairTransactionHint::ShellFaces => {
                            Some(("Repair: use selected faces", Message::UseSelectedFaces))
                        }
                        RepairTransactionHint::ExtrudeUpToFace => Some((
                            "Repair: to picked face",
                            Message::SetExtrudeExtent(ExtentKind::UpToPickedFace),
                        )),
                        RepairTransactionHint::ExtrudeRegions => {
                            Some(("Repair: pick regions", Message::PickRegions))
                        }
                        RepairTransactionHint::SketchPlaneFace => self
                            .picked_face_plane()
                            .map(|m| ("Repair: use picked face", m)),
                        RepairTransactionHint::ProjectedEdge => None,
                    };
                    if let Some((label, message)) = repair {
                        panel = panel.push(icara::pill_button(label, None).on_press(message));
                    }
                }
                _ => {}
            }
        }
        match &step.operation {
            ModelingOperation::Sketch(sketch) => {
                let plane_label = match &sketch.plane {
                    SketchPlane::World(plane) => format!("Plane: World {plane:?}"),
                    SketchPlane::Offset { base, distance } => {
                        format!("Plane: {base:?} offset {distance}")
                    }
                    SketchPlane::Datum(_) => "Plane: Datum".into(),
                    SketchPlane::Face { .. } => "Plane: Picked face".into(),
                };
                panel = panel.push(text(plane_label).size(12));
                panel = panel.push(
                    row![
                        icara::pill_button("XY", None)
                            .on_press(Message::SetSketchPlane(SketchPlane::World(Plane::XY))),
                        icara::pill_button("YZ", None)
                            .on_press(Message::SetSketchPlane(SketchPlane::World(Plane::YZ))),
                        icara::pill_button("XZ", None)
                            .on_press(Message::SetSketchPlane(SketchPlane::World(Plane::XZ))),
                    ]
                    .spacing(2),
                );
                // Offset planes reuse the value field as the distance.
                if let Some(distance) = parse_length(&self.value_input) {
                    panel = panel.push(
                        row![
                            icara::pill_button("Offset XY", None).on_press(
                                Message::SetSketchPlane(SketchPlane::Offset {
                                    base: Plane::XY,
                                    distance,
                                })
                            ),
                            icara::pill_button("Use picked face", None)
                                .on_press_maybe(self.picked_face_plane()),
                        ]
                        .spacing(2),
                    );
                } else {
                    panel = panel.push(
                        row![icara::pill_button("Use picked face", None)
                            .on_press_maybe(self.picked_face_plane())]
                        .spacing(2),
                    );
                }
                panel = panel.push(
                    text_input("offset distance", &self.value_input)
                        .on_input(Message::ValueInput)
                        .size(12)
                        .width(100),
                );
                let mut datum_row = row![].spacing(2);
                for datum in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Datum(_)))
                {
                    datum_row = datum_row.push(
                        icara::pill_button(datum.name.clone(), None)
                            .on_press(Message::SetSketchPlane(SketchPlane::Datum(datum.id))),
                    );
                }
                panel = panel.push(datum_row);
            }
            ModelingOperation::Chamfer(chamfer) => {
                panel = panel.push(
                    row![
                        text(format!("Distance: {:.3}", chamfer.distance)).size(12),
                        text_input("distance", &self.value_input)
                            .on_input(Message::ValueInput)
                            .on_submit(Message::CommitValue)
                            .size(12)
                            .width(70),
                    ]
                    .spacing(4),
                );
                let modeling_module::operation::chamfer::ChamferTarget::Edges(edges) =
                    &chamfer.target;
                panel = panel.push(text(format!("Target: {} edge(s)", edges.len())).size(12));
                panel = panel.push(
                    row![
                        icara::pill_button("Pick edges", None).on_press(Message::PickEdges),
                        icara::pill_button("Done", None).on_press(Message::FinishPick),
                    ]
                    .spacing(2),
                );
            }
            ModelingOperation::Hole(hole) => {
                panel = panel.push(text(format!("Kind: {:?}", hole.kind)).size(12));
                panel = panel.push(
                    text(format!(
                        "Centers: {} | Extent: {:?}",
                        hole.centers.len(),
                        hole.extent
                    ))
                    .size(12),
                );
                panel = panel.push(
                    text_input("diameter or x,y;x,y", &self.value_input)
                        .on_input(Message::ValueInput)
                        .on_submit(Message::CommitValue)
                        .size(12)
                        .width(140),
                );
            }
            ModelingOperation::Shell(shell) => {
                panel = panel.push(
                    row![
                        text(format!("Thickness: {:.3}", shell.thickness)).size(12),
                        text_input("thickness", &self.value_input)
                            .on_input(Message::ValueInput)
                            .on_submit(Message::CommitValue)
                            .size(12)
                            .width(70),
                    ]
                    .spacing(4),
                );
                panel =
                    panel.push(text(format!("Openings: {} face(s)", shell.faces.len())).size(12));
                panel = panel.push(
                    row![icara::pill_button("Use selected faces", None)
                        .on_press(Message::UseSelectedFaces)]
                    .spacing(2),
                );
            }
            ModelingOperation::Revolve(revolve) => {
                let sketch_name = self
                    .steps()
                    .iter()
                    .find(|s| s.id == revolve.sketch_id)
                    .map_or_else(|| "none".into(), |s| s.name.clone());
                panel = panel.push(text(format!("Sketch: {sketch_name}")).size(12));
                let mut sketch_buttons = row![].spacing(2);
                for candidate in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Sketch(_)))
                {
                    sketch_buttons = sketch_buttons.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::SetRevolveSketch(candidate.id)),
                    );
                }
                panel = panel.push(sketch_buttons);
                panel = panel.push(
                    row![
                        text(format!("Angle: {:.1} deg", revolve.angle.to_degrees())).size(12),
                        text_input("angle deg", &self.value_input)
                            .on_input(Message::ValueInput)
                            .on_submit(Message::CommitValue)
                            .size(12)
                            .width(70),
                    ]
                    .spacing(4),
                );
                // Axis candidates: the sketch's line entities in order.
                if let Some(ModelingOperation::Sketch(sketch)) = self
                    .steps()
                    .into_iter()
                    .find(|s| s.id == revolve.sketch_id)
                    .map(|s| s.operation)
                {
                    let mut axis_row = row![].spacing(2);
                    for (i, (id, _)) in sketch
                        .entities
                        .iter()
                        .filter(|(_, e)| {
                            matches!(
                                e,
                                modeling_module::operation::sketch::SketchEntity::Line { .. }
                            )
                        })
                        .enumerate()
                    {
                        let marker = if *id == revolve.axis_entity { "*" } else { "" };
                        axis_row = axis_row.push(
                            icara::pill_button(format!("Axis L{}{marker}", i + 1), None)
                                .on_press(Message::SetRevolveAxis(*id)),
                        );
                    }
                    panel = panel.push(axis_row);
                }
                panel = panel.push(mode_row(revolve.mode));
            }
            ModelingOperation::Sweep(sweep) => {
                let name_of = |id: Uuid| {
                    self.steps()
                        .iter()
                        .find(|s| s.id == id)
                        .map_or_else(|| "none".into(), |s| s.name.clone())
                };
                panel = panel.push(
                    text(format!(
                        "Profile: {} | Path: {}",
                        name_of(sweep.profile_sketch),
                        name_of(sweep.path_sketch)
                    ))
                    .size(12),
                );
                let mut profile_row = row![text("Profile:").size(11)].spacing(2);
                let mut path_row = row![text("Path:").size(11)].spacing(2);
                for candidate in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Sketch(_)))
                {
                    profile_row = profile_row.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::SetSweepProfileSketch(candidate.id)),
                    );
                    path_row = path_row.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::SetSweepPathSketch(candidate.id)),
                    );
                }
                panel = panel.push(profile_row);
                panel = panel.push(path_row);
                // Path entity candidates from the chosen path sketch.
                if let Some(ModelingOperation::Sketch(sketch)) = self
                    .steps()
                    .into_iter()
                    .find(|s| s.id == sweep.path_sketch)
                    .map(|s| s.operation)
                {
                    let mut entity_row = row![].spacing(2);
                    for (i, (id, _)) in sketch.entities.iter().enumerate() {
                        let marker = if *id == sweep.path_entity { "*" } else { "" };
                        entity_row = entity_row.push(
                            icara::pill_button(format!("Path E{}{marker}", i + 1), None)
                                .on_press(Message::SetSweepPathEntity(*id)),
                        );
                    }
                    panel = panel.push(entity_row);
                }
                panel = panel.push(mode_row(sweep.mode));
            }
            ModelingOperation::Loft(loft) => {
                let section_names: Vec<String> = loft
                    .sections
                    .iter()
                    .map(|id| {
                        self.steps()
                            .iter()
                            .find(|s| s.id == *id)
                            .map_or_else(|| "?".into(), |s| s.name.clone())
                    })
                    .collect();
                panel =
                    panel.push(text(format!("Sections: {}", section_names.join(" > "))).size(12));
                let mut add_row = row![text("Add:").size(11)].spacing(2);
                for candidate in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Sketch(_)))
                {
                    add_row = add_row.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::AddLoftSection(candidate.id)),
                    );
                }
                panel = panel.push(add_row);
                panel = panel.push(
                    row![icara::pill_button("Clear", None).on_press(Message::ClearLoftSections)]
                        .spacing(2),
                );
                panel = panel.push(mode_row(loft.mode));
            }
            ModelingOperation::Pattern(pattern) => {
                panel = panel.push(text(format!("{pattern:?}")).size(11));
                let mut source_row = row![text("Source:").size(11)].spacing(2);
                for candidate in self.steps().iter().filter(|s| {
                    !matches!(
                        s.operation,
                        ModelingOperation::Pattern(_) | ModelingOperation::Datum(_)
                    ) && Some(s.id) != self.selected_step
                }) {
                    source_row = source_row.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::SetPatternSource(candidate.id)),
                    );
                }
                panel = panel.push(source_row);
                panel = panel.push(
                    row![
                        icara::pill_button("Mirror XY", None)
                            .on_press(Message::SetPatternMirror(Plane::XY)),
                        icara::pill_button("Mirror YZ", None)
                            .on_press(Message::SetPatternMirror(Plane::YZ)),
                        icara::pill_button("Mirror XZ", None)
                            .on_press(Message::SetPatternMirror(Plane::XZ)),
                    ]
                    .spacing(2),
                );
                panel = panel.push(
                    row![
                        icara::pill_button("Linear X", None)
                            .on_press(Message::SetPatternLinear([1.0, 0.0, 0.0])),
                        icara::pill_button("Linear Y", None)
                            .on_press(Message::SetPatternLinear([0.0, 1.0, 0.0])),
                        text_input("count,spacing", &self.value_input)
                            .on_input(Message::ValueInput)
                            .size(12)
                            .width(110),
                    ]
                    .spacing(2),
                );
                let mut circular_row = row![text("Circular:").size(11)].spacing(2);
                for datum in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Datum(_)))
                {
                    circular_row = circular_row.push(
                        icara::pill_button(datum.name.clone(), None)
                            .on_press(Message::SetPatternCircular(datum.id)),
                    );
                }
                panel = panel.push(circular_row);
            }
            ModelingOperation::Datum(datum) => {
                panel = panel.push(text(format!("Base: {:?}", datum.base)).size(12));
                panel = panel.push(
                    row![
                        text(format!("Offset: {:.3}", datum.offset)).size(12),
                        text_input("offset", &self.value_input)
                            .on_input(Message::ValueInput)
                            .on_submit(Message::CommitValue)
                            .size(12)
                            .width(70),
                    ]
                    .spacing(4),
                );
            }
            ModelingOperation::Extrude(extrude) => {
                let sketch_name = self
                    .steps()
                    .iter()
                    .find(|s| s.id == extrude.sketch_id)
                    .map_or_else(|| "none".into(), |s| s.name.clone());
                panel = panel.push(text(format!("Sketch: {sketch_name}")).size(12));
                let mut sketch_buttons = row![].spacing(2);
                for candidate in self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Sketch(_)))
                {
                    sketch_buttons = sketch_buttons.push(
                        icara::pill_button(candidate.name.clone(), None)
                            .on_press(Message::SetExtrudeSketch(candidate.id)),
                    );
                }
                panel = panel.push(sketch_buttons);
                let current = extent_kind(&extrude.extent);
                let extent = |label, kind| {
                    icara::segment_button(
                        label,
                        current == Some(kind),
                        Some(Message::SetExtrudeExtent(kind)),
                    )
                };
                panel = panel.push(row![
                    extent("Blind", ExtentKind::Blind),
                    extent("Symmetric", ExtentKind::Symmetric),
                    extent("Through all", ExtentKind::ThroughAll),
                    extent("To face", ExtentKind::UpToPickedFace),
                ]);
                if crate::draft::draft_value(&step.operation).is_some() {
                    panel = panel.push(self.length_field("Depth", Some(Message::AcceptStep)));
                }
                panel = panel.push(mode_row(extrude.mode));
                let regions = match &extrude.regions {
                    RegionSelection::All => "all".to_string(),
                    RegionSelection::Regions(list) => format!("{} selected", list.len()),
                };
                panel = panel.push(text(format!("Regions: {regions}")).size(12));
                if self.region_pick_for.is_none() {
                    panel = panel.push(
                        row![
                            icara::pill_button("Pick regions", None).on_press(Message::PickRegions)
                        ]
                        .spacing(2),
                    );
                }
            }
            ModelingOperation::Fillet(fillet) => {
                panel = panel.push(self.length_field("Radius", Some(Message::AcceptStep)));
                let picking = self.edge_pick_for == Some(step.id);
                let target = if picking {
                    let picked = self
                        .viewport
                        .state
                        .plugin_state::<ModelingViewportState>()
                        .map_or(0, |s| {
                            s.selected
                                .iter()
                                .filter(|p| {
                                    p.kind == modeling_module::topo::name::SubshapeKind::Edge
                                })
                                .count()
                        });
                    format!("{picked} picked")
                } else {
                    match &fillet.target {
                        FilletTarget::WholeBody => "whole body".to_string(),
                        FilletTarget::Face(_) => "1 face".to_string(),
                        FilletTarget::Edges(edges) => format!("{} selected", edges.len()),
                    }
                };
                panel = panel.push(text(format!("Edges: {target}")).size(12));
                panel = panel.push(
                    row![
                        if picking {
                            icara::pill_button("Done", None).on_press(Message::FinishPick)
                        } else {
                            icara::pill_button("Pick edges", None).on_press(Message::PickEdges)
                        },
                        icara::pill_button("Whole body", None).on_press(Message::UseWholeBody),
                    ]
                    .spacing(2),
                );
            }
        }
        panel.into()
    }

    /// A labelled millimetre field bound to the value input.
    fn length_field<'a>(
        &self,
        label: &'a str,
        on_submit: Option<Message>,
    ) -> iced::Element<'a, Message> {
        iced::widget::row![
            iced::widget::text(label).size(12).width(iced::Length::Fill),
            iced::widget::text_input("0 mm", &self.value_input)
                .on_input(Message::ValueInput)
                .on_submit_maybe(on_submit)
                .size(12)
                .width(120),
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center)
        .into()
    }
}

/// The dialog's extent choice an extrude currently uses, if any.
const fn extent_kind(extent: &ExtrudeExtent) -> Option<ExtentKind> {
    match extent {
        ExtrudeExtent::Blind { .. } => Some(ExtentKind::Blind),
        ExtrudeExtent::Symmetric { .. } => Some(ExtentKind::Symmetric),
        ExtrudeExtent::ThroughAll => Some(ExtentKind::ThroughAll),
        ExtrudeExtent::UpToFace(_) => Some(ExtentKind::UpToPickedFace),
        ExtrudeExtent::TwoSides { .. } | ExtrudeExtent::UpToNext => None,
    }
}

/// Add / Subtract / New body segment row highlighting the active mode.
pub fn mode_row<'a>(current: ExtrudeMode) -> iced::Element<'a, Message> {
    let seg = |label, mode| {
        icara::segment_button(label, current == mode, Some(Message::SetExtrudeMode(mode)))
    };
    iced::widget::row![
        seg("Add", ExtrudeMode::Add),
        seg("Subtract", ExtrudeMode::Subtract),
        seg("New body", ExtrudeMode::NewBody),
    ]
    .into()
}

/// Parses a length, accepting unit suffixes (model units are mm):
/// "0.5", "10mm", "1.2cm", "0.5in", "2m".
pub fn parse_length(input: &str) -> Option<f64> {
    let t = input.trim();
    for (suffix, factor) in [("mm", 1.0), ("cm", 10.0), ("in", 25.4), ("m", 1000.0)] {
        if let Some(v) = t.strip_suffix(suffix) {
            return v.trim().parse::<f64>().ok().map(|n| n * factor);
        }
    }
    t.parse::<f64>().ok()
}
