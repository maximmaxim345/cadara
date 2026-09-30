//! The per-step parameter dialog.

use crate::numbers::{format_value, Number};
use crate::selection::PickField;
use crate::{App, ExtentKind, Message, PatternKind};
use modeling_module::operation::{
    chamfer::ChamferTarget,
    extrude::{ExtrudeExtent, ExtrudeMode, RegionSelection},
    fillet::FilletTarget,
    sketch::{Plane, SketchPlane},
    ModelingOperation,
};
use modeling_module::session_data::DraftOrigin;
use modeling_workspace::viewport::state::ModelingViewportState;

impl App {
    /// Floating dialog beside the left column with the selected step's parameters.
    pub(crate) fn param_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let step = self.selected_step.and_then(|id| self.step(id))?;
        if let ModelingOperation::Sketch(sketch) = &step.operation {
            let sketch = if sketch.has_projections() {
                self.walked_sketch(step.id)
                    .unwrap_or_else(|| sketch.clone())
            } else {
                sketch.clone()
            };
            return self.drafting(step.id).then(|| self.sketch_dialog(&sketch));
        }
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
                    modeling_module::operation::ModelingOperation::Insert(_)
                        if matches!(
                            self.draft().map(|d| &d.origin),
                            Some(DraftOrigin::Edit { .. })
                        ) =>
                    {
                        "Move"
                    }
                    modeling_module::operation::ModelingOperation::Insert(_) => "Insert",
                    modeling_module::operation::ModelingOperation::Joint(_) => "Joint",
                },
                {
                    let drafting = self.draft().is_some();
                    let blocker = drafting
                        .then(|| self.accept_blocker(&step.operation))
                        .flatten();
                    let actions: iced::Element<'_, Message> = if drafting
                        || (self.pending_step.is_some() && self.pending_step == self.selected_step)
                    {
                        icara::dialog_footer(
                            ("Cancel", Some(Message::CancelStep)),
                            (
                                "Accept",
                                (blocker.is_none() && !self.has_invalid_number(&step.operation))
                                    .then_some(Message::AcceptStep),
                            ),
                        )
                    } else {
                        icara::pill_button("Close", Some(Message::AcceptStep)).into()
                    };
                    // An always present wrapper keeps the fields' widget state when the reason clears.
                    let reason = iced::widget::container(blocker.map(|reason| {
                        iced::widget::container(
                            iced::widget::text(reason)
                                .size(12)
                                .color(icara::theme::DISABLED_INK),
                        )
                        .padding(iced::Padding::default().bottom(8))
                    }));
                    iced::widget::column![
                        reason,
                        iced::widget::column![self.param_panel(), actions].spacing(8),
                    ]
                },
            )
            .style(icara::theme::panel_translucent_style)
            .width(icara::DIALOG_WIDTH)
            .into(),
        )
    }

    /// Parameters of the selected step.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn param_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text};

        let Some(step) = self.selected_step.and_then(|id| self.step(id)) else {
            return column![].into();
        };
        let mut panel = column![].spacing(3);
        let (problems, warnings) = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| (s.step_problems, s.step_warnings))
            .unwrap_or_default();
        for warning in warnings.iter().filter(|w| w.step == step.id) {
            panel = panel.push(
                text(format!("! {}", warning.message))
                    .size(11)
                    .color(icara::theme::WARNING_INK),
            );
        }
        // Problems of the selected step, with a repair pick where possible.
        for problem in &problems {
            use modeling_module::persistent_data::{RepairTransactionHint, StepProblem};
            match problem {
                StepProblem::Error(e) if e.step == step.id => {
                    panel = panel.push(icara::error_line(e.message.clone()));
                }
                StepProblem::RepairableReference {
                    step: problem_step,
                    transaction_hint,
                    message,
                } if *problem_step == step.id => {
                    panel = panel.push(icara::error_line(message.clone()));
                    let repair: Option<(&str, Message)> = match transaction_hint {
                        RepairTransactionHint::FilletTarget
                        | RepairTransactionHint::ChamferTarget => Some((
                            "Repair: pick edges",
                            Message::ActivateField(PickField::Edges),
                        )),
                        RepairTransactionHint::ShellFaces => Some((
                            "Repair: pick faces",
                            Message::ActivateField(PickField::OpenFaces),
                        )),
                        RepairTransactionHint::ExtrudeUpToFace => Some((
                            "Repair: pick the end face",
                            Message::ActivateField(PickField::EndFace),
                        )),
                        RepairTransactionHint::ExtrudeRegions => Some((
                            if matches!(step.operation, ModelingOperation::Extrude(_)) {
                                "Repair: pick profiles"
                            } else {
                                "Repair: pick regions"
                            },
                            Message::ActivateField(PickField::Profiles),
                        )),
                        RepairTransactionHint::SketchPlaneFace => self
                            .picked_face_plane()
                            .map(|m| ("Repair: use picked face", m)),
                        RepairTransactionHint::ProjectedEdge | RepairTransactionHint::JointSnap => {
                            None
                        }
                    };
                    if let Some((label, message)) = repair {
                        panel = panel.push(icara::pill_button(label, None).on_press(message));
                    }
                }
                _ => {}
            }
        }
        match &step.operation {
            ModelingOperation::Joint(joint) => {
                use modeling_module::operation::joint::JointKind;
                if !self.joint_intro_dismissed {
                    panel = panel.push(
                        row![
                            text("A joint snaps two parts together and sets how they can move.")
                                .size(12)
                                .width(iced::Length::Fill),
                            icara::pill_button("\u{2715}", Some(Message::DismissJointIntro)),
                        ]
                        .spacing(6)
                        .align_y(iced::Alignment::Center),
                    );
                }
                if let Some(note) = self.joint_swap_note(joint) {
                    panel = panel.push(text(note).size(12).color(icara::theme::DISABLED_INK));
                }
                for (field, snap) in [
                    (PickField::MovingSnap, &joint.moving),
                    (PickField::FixedSnap, &joint.fixed),
                ] {
                    panel = panel.push(icara::selection_field(
                        field.label(),
                        snap.as_ref().map(|s| self.snap_summary(s)),
                        field.placeholder(&step.operation),
                        self.active_field == Some(field),
                        Message::ActivateField(field),
                        Message::ClearField(field),
                        None,
                    ));
                }
                let kind = |label, kind| {
                    icara::segment_button(
                        label,
                        joint.kind == kind,
                        Some(Message::SetJointKind(kind)),
                    )
                };
                panel = panel.push(caption(
                    "Motion",
                    row![
                        kind("Rigid", JointKind::Rigid),
                        kind("Revolute", JointKind::Revolute),
                        kind("Slider", JointKind::Slider),
                    ],
                ));
                panel = panel.push(self.number_fields(&step.operation));
                panel = panel.push(row![icara::segment_button(
                    "Flip",
                    joint.flip,
                    Some(Message::ToggleJointFlip)
                )]);
            }
            ModelingOperation::Insert(insert) => {
                let new = self
                    .draft()
                    .is_some_and(|d| matches!(d.origin, DraftOrigin::New { .. }));
                if new && insert.grounded {
                    panel = panel.push(
                        text(format!(
                            "{} is grounded, it won't move.",
                            self.step_title(&step)
                        ))
                        .size(12)
                        .color(icara::theme::DISABLED_INK),
                    );
                }
                panel = panel
                    .push(text(format!("Document: {}", self.insert_source_name(insert))).size(12))
                    .push(self.number_fields(&step.operation))
                    .push(row![icara::segment_button(
                        "Grounded",
                        insert.grounded,
                        Some(Message::ToggleInsertGrounded)
                    )]);
            }
            ModelingOperation::Sketch(_) => {}
            ModelingOperation::Chamfer(_) | ModelingOperation::Fillet(_) => {
                panel = panel.push(self.pick_field(PickField::Edges, &step.operation));
                panel = panel.push(self.number_fields(&step.operation));
            }
            ModelingOperation::Hole(_) => {
                panel = panel.push(self.pick_field(PickField::Centers, &step.operation));
                panel = panel.push(self.number_fields(&step.operation));
            }
            ModelingOperation::Shell(_) => {
                panel = panel.push(self.pick_field(PickField::OpenFaces, &step.operation));
                panel = panel.push(self.number_fields(&step.operation));
            }
            ModelingOperation::Revolve(revolve) => {
                use modeling_module::operation::pattern::{AxisRef, WorldAxis};
                panel = panel.push(self.pick_field(PickField::Profiles, &step.operation));
                panel = panel.push(self.pick_field(PickField::Axis, &step.operation));
                let axis = |label, world| {
                    icara::segment_button(
                        label,
                        revolve.axis == Some(AxisRef::World(world)),
                        Some(Message::SetRevolveAxis(world)),
                    )
                };
                panel = panel.push(caption(
                    "Origin axis",
                    row![
                        axis("X", WorldAxis::X),
                        axis("Y", WorldAxis::Y),
                        axis("Z", WorldAxis::Z),
                    ],
                ));
                panel = panel.push(self.number_fields(&step.operation));
                panel = panel.push(caption("Operation", mode_row(revolve.mode)));
            }
            ModelingOperation::Sweep(sweep) => {
                panel = panel.push(self.pick_field(PickField::Profiles, &step.operation));
                panel = panel.push(self.pick_field(PickField::Path, &step.operation));
                panel = panel.push(caption("Operation", mode_row(sweep.mode)));
            }
            ModelingOperation::Loft(loft) => {
                panel = panel.push(self.pick_field(PickField::Sections, &step.operation));
                panel = panel.push(caption("Operation", mode_row(loft.mode)));
            }
            ModelingOperation::Pattern(pattern) => {
                use modeling_module::operation::pattern::{AxisRef, Pattern, WorldAxis};
                let kind = |label, kind, active| {
                    icara::segment_button(label, active, Some(Message::SetPatternKind(kind)))
                };
                panel = panel.push(caption(
                    "Type",
                    row![
                        kind(
                            "Mirror",
                            PatternKind::Mirror,
                            matches!(pattern, Pattern::Mirror { .. })
                        ),
                        kind(
                            "Linear",
                            PatternKind::Linear,
                            matches!(pattern, Pattern::Linear { .. })
                        ),
                        kind(
                            "Circular",
                            PatternKind::Circular,
                            matches!(pattern, Pattern::Circular { .. })
                        ),
                    ],
                ));
                panel = panel.push(self.pick_field(PickField::Features, &step.operation));
                match pattern {
                    Pattern::Mirror { .. } => {
                        panel =
                            panel.push(self.pick_field(PickField::MirrorPlane, &step.operation));
                    }
                    Pattern::Linear {
                        direction,
                        along,
                        flip,
                        ..
                    } => {
                        panel = panel
                            .push(self.pick_field(PickField::PatternDirection, &step.operation));
                        let axis = |label, world, unit: [f64; 3]| {
                            icara::segment_button(
                                label,
                                along.is_none()
                                    && direction
                                        .iter()
                                        .zip(unit)
                                        .all(|(a, b)| (a.abs() - b).abs() < 1e-9),
                                Some(Message::SetPatternDirection(world)),
                            )
                        };
                        panel = panel.push(caption(
                            "Origin axis",
                            row![
                                row![
                                    axis("X", WorldAxis::X, [1.0, 0.0, 0.0]),
                                    axis("Y", WorldAxis::Y, [0.0, 1.0, 0.0]),
                                    axis("Z", WorldAxis::Z, [0.0, 0.0, 1.0]),
                                ],
                                icara::segment_button(
                                    "Flip",
                                    if along.is_some() {
                                        *flip
                                    } else {
                                        direction.iter().sum::<f64>() < 0.0
                                    },
                                    Some(Message::FlipPatternDirection),
                                ),
                            ]
                            .spacing(8),
                        ));
                    }
                    Pattern::Circular { axis, .. } => {
                        panel =
                            panel.push(self.pick_field(PickField::PatternAxis, &step.operation));
                        let origin = |label, world| {
                            icara::segment_button(
                                label,
                                *axis == AxisRef::World(world),
                                Some(Message::SetPatternAxis(world)),
                            )
                        };
                        panel = panel.push(caption(
                            "Origin axis",
                            row![
                                origin("X", WorldAxis::X),
                                origin("Y", WorldAxis::Y),
                                origin("Z", WorldAxis::Z),
                            ],
                        ));
                    }
                }
                panel = panel.push(self.number_fields(&step.operation));
            }
            ModelingOperation::Datum(datum) => {
                panel = panel.push(self.pick_field(PickField::BasePlane, &step.operation));
                let plane = |label, world| {
                    icara::segment_button(
                        label,
                        datum.base == SketchPlane::World(world),
                        Some(Message::SetDatumPlane(world)),
                    )
                };
                panel = panel.push(caption(
                    "Origin plane",
                    row![
                        plane("XY", Plane::XY),
                        plane("YZ", Plane::YZ),
                        plane("XZ", Plane::XZ),
                    ],
                ));
                panel = panel.push(self.number_fields(&step.operation));
            }
            ModelingOperation::Extrude(extrude) => {
                panel = panel.push(self.pick_field(PickField::Profiles, &step.operation));
                let current = if self.end_face_pending {
                    Some(ExtentKind::UpToFace)
                } else {
                    extent_kind(&extrude.extent)
                };
                let extent = |label, kind| {
                    icara::segment_button(
                        label,
                        current == Some(kind),
                        Some(Message::SetExtrudeExtent(kind)),
                    )
                };
                panel = panel.push(caption(
                    "Extent",
                    row![
                        extent("Distance", ExtentKind::Blind),
                        extent("Symmetric", ExtentKind::Symmetric),
                        extent("All", ExtentKind::ThroughAll),
                        extent("To face", ExtentKind::UpToFace),
                    ],
                ));
                if current == Some(ExtentKind::UpToFace) {
                    panel = panel.push(self.pick_field(PickField::EndFace, &step.operation));
                } else {
                    panel = panel.push(self.number_fields(&step.operation));
                }
                panel = panel.push(caption("Operation", mode_row(extrude.mode)));
            }
        }
        panel.into()
    }

    /// The selection field of one pick input of the drafted operation.
    fn pick_field<'a>(
        &self,
        field: PickField,
        operation: &ModelingOperation,
    ) -> iced::Element<'a, Message> {
        icara::selection_field(
            field.label(),
            field.summary(operation),
            field.placeholder(operation),
            self.active_field == Some(field),
            Message::ActivateField(field),
            Message::ClearField(field),
            None,
        )
    }

    /// Labelled number fields of the drafted operation, with units and hints.
    fn number_fields<'a>(&self, operation: &ModelingOperation) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text, text_input};
        let mut fields = column![].spacing(4);
        for number in Number::of(operation) {
            let number = *number;
            let typed = self.numbers.get(&number);
            let valid = typed.is_none_or(|t| number.parse(t).is_some());
            let value = typed
                .cloned()
                .unwrap_or_else(|| number.get(operation).map(format_value).unwrap_or_default());
            fields = fields.push(
                row![
                    text(number.label()).size(12).width(iced::Length::Fill),
                    icara::select_on_focus(
                        text_input("", &value)
                            .on_input(move |t| Message::NumberInput(number, t))
                            .on_submit(Message::AcceptStep)
                            .style(if valid {
                                text_input::default
                            } else {
                                icara::theme::invalid_text_input_style
                            })
                            .size(12)
                            .width(150)
                    ),
                    text(number.unit().suffix())
                        .size(12)
                        .color(icara::theme::DISABLED_INK)
                        .width(26),
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
            );
            if !valid {
                fields = fields.push(text(number.hint()).size(11).color(icara::theme::DANGER));
            }
        }
        fields.into()
    }

    /// Whether a number field of the draft holds text that does not parse.
    pub(crate) fn has_invalid_number(&self, operation: &ModelingOperation) -> bool {
        Number::of(operation)
            .iter()
            .any(|n| self.numbers.get(n).is_some_and(|t| n.parse(t).is_none()))
    }

    /// Why the draft cannot be accepted yet besides invalid numbers, `None` when nothing blocks it.
    pub(crate) fn accept_blocker(&self, operation: &ModelingOperation) -> Option<String> {
        let reason = match operation {
            ModelingOperation::Extrude(e) => {
                if e.faces.is_empty()
                    && matches!(&e.regions, RegionSelection::Regions(list) if list.is_empty())
                {
                    "Pick the regions or faces to extrude."
                } else if self.end_face_pending && !matches!(e.extent, ExtrudeExtent::UpToFace(_)) {
                    "Pick the face to extrude up to."
                } else {
                    return None;
                }
            }
            ModelingOperation::Fillet(f) if matches!(&f.target, FilletTarget::Edges(e) if e.is_empty()) => {
                "Pick the edges to round."
            }
            ModelingOperation::Chamfer(c) => {
                let ChamferTarget::Edges(edges) = &c.target;
                if edges.is_empty() {
                    "Pick the edges to chamfer."
                } else {
                    return None;
                }
            }
            ModelingOperation::Hole(h) if h.centers.is_empty() => {
                "Pick points for the hole centers."
            }
            ModelingOperation::Sweep(sw) => {
                if matches!(&sw.regions, RegionSelection::Regions(list) if list.is_empty()) {
                    "Pick the regions to sweep."
                } else if sw.path_entity.is_nil() {
                    "Pick the path to sweep along."
                } else {
                    return None;
                }
            }
            ModelingOperation::Loft(l) if l.sections.len() < 2 => {
                "Pick a region in each of at least two sketches."
            }
            ModelingOperation::Pattern(p) if p.source_steps().is_empty() => {
                "Pick the features to pattern."
            }
            ModelingOperation::Joint(j) => return self.joint_blocker(j),
            ModelingOperation::Revolve(r) => {
                if matches!(&r.regions, RegionSelection::Regions(list) if list.is_empty()) {
                    "Pick the regions to revolve."
                } else if r.axis.is_none() && r.axis_entity.is_nil() {
                    "Pick the axis to revolve around."
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        Some(reason.into())
    }
}

/// A captioned control row of a dialog.
pub fn caption<'a>(
    label: &'a str,
    content: impl Into<iced::Element<'a, Message>>,
) -> iced::Element<'a, Message> {
    iced::widget::column![iced::widget::text(label).size(12), content.into()]
        .spacing(2)
        .into()
}

/// The dialog's extent choice an extrude currently uses, if any.
const fn extent_kind(extent: &ExtrudeExtent) -> Option<ExtentKind> {
    match extent {
        ExtrudeExtent::Blind { .. } => Some(ExtentKind::Blind),
        ExtrudeExtent::Symmetric { .. } => Some(ExtentKind::Symmetric),
        ExtrudeExtent::ThroughAll => Some(ExtentKind::ThroughAll),
        ExtrudeExtent::UpToFace(_) => Some(ExtentKind::UpToFace),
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
    let (number, factor) = [("mm", 1.0), ("cm", 10.0), ("in", 25.4), ("m", 1000.0)]
        .into_iter()
        .find_map(|(suffix, factor)| t.strip_suffix(suffix).map(|v| (v.trim(), factor)))
        .unwrap_or((t, 1.0));
    number
        .parse::<f64>()
        .ok()
        .map(|n| n * factor)
        .filter(|n| n.is_finite())
}
