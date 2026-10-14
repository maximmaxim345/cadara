//! The per-step parameter dialog.

use crate::design_panel::StepMessage;
use crate::inserts::InsertMessage;
use crate::joints::JointMessage;
use crate::numbers::{Field, Number};
use crate::params::DraftMessage;
use crate::selection::PickField;
use crate::{App, ExtentKind, Message, PatternKind};
use modeling_module::operation::{
    chamfer::ChamferTarget,
    extrude::{ExtrudeExtent, ExtrudeMode, RegionSelection},
    fillet::FilletTarget,
    sketch::{Plane, SketchPlane},
    ModelingOperation,
};
use modeling_module::persistent_data::StepWarning;
use modeling_module::session_data::{DraftOrigin, SessionChange};
use modeling_workspace::viewport::state::ModelingViewportState;

/// A warning line of a step dialog.
pub fn notice_line(message: &str) -> iced::Element<'static, Message> {
    iced::widget::text(format!("! {message}"))
        .size(icara::theme::TEXT_CAPTION)
        .color(icara::theme::WARNING_INK)
        .into()
}

/// A step warning, with Looks right beside it when the warning can be accepted.
pub fn warning_line(warning: &StepWarning) -> iced::Element<'static, Message> {
    if warning.accept.is_none() {
        return notice_line(&warning.message);
    }
    iced::widget::row![
        iced::widget::container(notice_line(&warning.message)).width(iced::Length::Fill),
        icara::pill_button("Looks right", Some(Message::AcceptRepair)),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center)
    .into()
}

impl App {
    /// Rewrites the selected step's repaired picks to what they resolve to now, as one undo step.
    pub(crate) fn accept_repair(&mut self) {
        let Some(step_id) = self.doc.part.selected_step else {
            return;
        };
        let Some(tx) = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| {
                s.step_warnings
                    .into_iter()
                    .find(|w| w.step == step_id && w.accept.is_some())
            })
            .and_then(|w| w.accept)
        else {
            return;
        };
        if self.drafting(step_id) {
            self.commit(|data, cb| {
                data.apply_session(SessionChange::CheckpointDraft, cb);
                data.apply_session(SessionChange::EditDraft(tx), cb);
            });
        } else if self.draft().is_none() {
            self.commit_tx(tx);
        }
    }

    /// Why the open draft may not show what was drafted.
    pub(crate) fn draft_notice(&self) -> Option<String> {
        self.draft()?;
        self.session().draft_notice.clone()
    }

    /// Floating dialog beside the left column with the selected step's parameters.
    pub(crate) fn param_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let step = self.doc.part.selected_step.and_then(|id| self.step(id))?;
        if let ModelingOperation::Sketch(sketch) = &step.operation {
            if self.doc.part.sketch_pattern.is_some() {
                return self.pattern_dialog();
            }
            let sketch = self.shown_sketch(step.id, sketch.clone());
            return self
                .drafting(step.id)
                .then(|| self.sketch_dialog(step.id, &sketch));
        }
        Some(
            icara::panel(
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
                    modeling_module::operation::ModelingOperation::Move(_) => "Move",
                    modeling_module::operation::ModelingOperation::ReferenceImage(_) => "Image",
                    modeling_module::operation::ModelingOperation::Import(_) => "Import",
                },
                {
                    let drafting = self.draft().is_some();
                    let blocker = drafting
                        .then(|| self.accept_blocker(&step.operation))
                        .flatten();
                    let actions: iced::Element<'_, Message> = if drafting
                        || (self.doc.part.pending_step.is_some()
                            && self.doc.part.pending_step == self.doc.part.selected_step)
                    {
                        icara::dialog_footer(
                            ("Cancel", Some(Message::Step(StepMessage::CancelStep))),
                            (
                                "Accept",
                                (blocker.is_none() && !self.has_invalid_number(&step.operation))
                                    .then_some(Message::Step(StepMessage::AcceptStep)),
                            ),
                        )
                    } else {
                        icara::pill_button("Close", Some(Message::Step(StepMessage::AcceptStep)))
                            .into()
                    };
                    // An always present wrapper keeps the fields' widget state when the reason clears.
                    let reason = iced::widget::container(blocker.map(|reason| {
                        iced::widget::container(
                            iced::widget::text(reason)
                                .size(icara::theme::TEXT_SMALL)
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
            .width(crate::design_panel::DIALOG_WIDTH)
            .into(),
        )
    }

    /// Parameters of the selected step.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn param_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text};

        let Some(step) = self.doc.part.selected_step.and_then(|id| self.step(id)) else {
            return column![].into();
        };
        let mut notices = column![].spacing(3);
        let (errors, warnings) = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| (s.step_errors, s.step_warnings))
            .unwrap_or_default();
        for warning in warnings.iter().filter(|w| w.step == step.id) {
            notices = notices.push(warning_line(warning));
        }
        // Errors of the selected step, with a repair pick where possible.
        for error in errors.iter().filter(|e| e.step == step.id) {
            use modeling_module::persistent_data::RepairTransactionHint;
            notices = notices.push(icara::error_line(error.error.to_string()));
            let repair: Option<(&str, Message)> = match error.error.repair() {
                Some(
                    RepairTransactionHint::FilletTarget | RepairTransactionHint::ChamferTarget,
                ) => Some((
                    "Repair: pick edges",
                    Message::Draft(DraftMessage::ActivateField(PickField::Edges)),
                )),
                Some(RepairTransactionHint::ShellFaces) => Some((
                    "Repair: pick faces",
                    Message::Draft(DraftMessage::ActivateField(PickField::OpenFaces)),
                )),
                Some(RepairTransactionHint::ExtrudeUpToFace) => Some((
                    "Repair: pick the end face",
                    Message::Draft(DraftMessage::ActivateField(PickField::EndFace)),
                )),
                Some(RepairTransactionHint::ExtrudeRegions) => Some((
                    if matches!(step.operation, ModelingOperation::Extrude(_)) {
                        "Repair: pick profiles"
                    } else {
                        "Repair: pick regions"
                    },
                    Message::Draft(DraftMessage::ActivateField(PickField::Profiles)),
                )),
                Some(RepairTransactionHint::SketchPlaneFace) => self
                    .picked_face_plane()
                    .map(|m| ("Repair: use picked face", m)),
                Some(RepairTransactionHint::ProjectedEdge | RepairTransactionHint::JointSnap)
                | None => None,
            };
            if let Some((label, message)) = repair {
                notices = notices.push(icara::pill_button(label, None).on_press(message));
            }
        }
        let draft_notice = self.draft_notice();
        if let Some(notice) = &draft_notice {
            notices = notices.push(notice_line(notice));
        }
        let has_notices = draft_notice.is_some()
            || warnings.iter().any(|w| w.step == step.id)
            || errors.iter().any(|e| e.step == step.id);
        let mut panel = column![].spacing(3);
        match &step.operation {
            ModelingOperation::Joint(joint) => {
                use modeling_module::operation::joint::JointKind;
                if !self.part_session.joint_intro_dismissed {
                    panel = panel.push(
                        row![
                            text("A joint snaps two parts together and sets how they can move.")
                                .size(icara::theme::TEXT_SMALL)
                                .width(iced::Length::Fill),
                            icara::pill_button(
                                "\u{2715}",
                                Some(Message::Joint(JointMessage::DismissJointIntro))
                            ),
                        ]
                        .spacing(6)
                        .align_y(iced::Alignment::Center),
                    );
                }
                if let Some(note) = self.joint_swap_note(joint) {
                    panel = panel.push(
                        text(note)
                            .size(icara::theme::TEXT_SMALL)
                            .color(icara::theme::DISABLED_INK),
                    );
                }
                for (field, snap) in [
                    (PickField::MovingSnap, &joint.moving),
                    (PickField::FixedSnap, &joint.fixed),
                ] {
                    panel = panel.push(
                        icara::selection_field(
                            field.label(),
                            snap.as_ref().map(|s| self.snap_summary(s)),
                            field.placeholder(&step.operation),
                        )
                        .active(self.doc.part.active_field == Some(field))
                        .on_activate(Message::Draft(DraftMessage::ActivateField(field)))
                        .on_clear(Message::Draft(DraftMessage::ClearField(field))),
                    );
                }
                let kind = |label, kind| {
                    icara::segment_button(
                        label,
                        joint.kind == kind,
                        Some(Message::Joint(JointMessage::SetJointKind(kind))),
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
                    Some(Message::Joint(JointMessage::ToggleJointFlip))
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
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DISABLED_INK),
                    );
                }
                panel = panel
                    .push(
                        text(format!("Document: {}", self.insert_source_name(insert)))
                            .size(icara::theme::TEXT_SMALL),
                    )
                    .push(self.number_fields(&step.operation))
                    .push(row![icara::segment_button(
                        "Grounded",
                        insert.grounded,
                        Some(Message::Insert(InsertMessage::ToggleInsertGrounded))
                    )]);
            }
            ModelingOperation::Sketch(_) => {}
            ModelingOperation::Import(import) => {
                let size = self
                    .project_view
                    .attachment(import.attachment)
                    .map_or_else(|| "missing".into(), |file| file_size(file.len()));
                panel = panel.push(
                    text(format!("File: {} ({size})", import.file_name))
                        .size(icara::theme::TEXT_SMALL),
                );
            }
            ModelingOperation::Move(_) => {
                panel = panel.push(self.pick_field(PickField::MoveBody, &step.operation));
                panel = panel.push(self.number_fields(&step.operation));
            }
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
                        Some(Message::Draft(DraftMessage::SetRevolveAxis(world))),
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
                    icara::segment_button(
                        label,
                        active,
                        Some(Message::Draft(DraftMessage::SetPatternKind(kind))),
                    )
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
                                Some(Message::Draft(DraftMessage::SetPatternDirection(world))),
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
                                    Some(Message::Draft(DraftMessage::FlipPatternDirection)),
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
                                Some(Message::Draft(DraftMessage::SetPatternAxis(world))),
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
            ModelingOperation::ReferenceImage(image) => {
                panel = panel.push(self.pick_field(PickField::ImagePlane, &step.operation));
                panel = panel.push(self.number_fields(&step.operation));
                panel = panel.push(self.calibration_controls());
                panel = panel.push(icara::checkbox("Flip", image.flipped, |_| {
                    Message::ReferenceImage(crate::reference_images::ImageMessage::ToggleFlip)
                }));
            }
            ModelingOperation::Datum(datum) => {
                panel = panel.push(self.pick_field(PickField::BasePlane, &step.operation));
                let plane = |label, world| {
                    icara::segment_button(
                        label,
                        datum.base == SketchPlane::World(world),
                        Some(Message::Draft(DraftMessage::SetDatumPlane(world))),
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
                let current = if self.doc.part.end_face_pending {
                    Some(ExtentKind::UpToFace)
                } else {
                    extent_kind(&extrude.extent)
                };
                let extent = |label, kind| {
                    icara::segment_button(
                        label,
                        current == Some(kind),
                        Some(Message::Draft(DraftMessage::SetExtrudeExtent(kind))),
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
                panel = panel.push(caption("Operation", mode_row(extrude.mode())));
            }
        }
        // An always present notices slot keeps the fields' widget state when a notice comes or goes.
        let gap = if has_notices { 3.0 } else { 0.0 };
        column![
            iced::widget::container(notices).padding(iced::Padding::default().bottom(gap)),
            panel
        ]
        .into()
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
        )
        .active(self.doc.part.active_field == Some(field))
        .on_activate(Message::Draft(DraftMessage::ActivateField(field)))
        .on_clear(Message::Draft(DraftMessage::ClearField(field)))
        .into()
    }

    /// Labelled number fields of the drafted operation, with units and hints.
    fn number_fields<'a>(&'a self, operation: &ModelingOperation) -> iced::Element<'a, Message> {
        let mut fields = iced::widget::column![].spacing(4);
        for number in Number::of(operation) {
            let text = self
                .doc
                .part
                .numbers
                .get(number)
                .cloned()
                .unwrap_or_else(|| {
                    self.draft().map_or_else(
                        || {
                            number
                                .get(operation)
                                .map(|v| self.value_text(number.unit(), v))
                                .unwrap_or_default()
                        },
                        |draft| self.step_field_text(&draft.step, *number),
                    )
                });
            fields = fields.push(self.number_field(
                Field::Step(*number),
                number.label(),
                text,
                Some(Message::Step(StepMessage::AcceptStep)),
                None,
            ));
        }
        fields.into()
    }

    /// Whether a number field of the draft holds text that does not parse.
    pub(crate) fn has_invalid_number(&self, operation: &ModelingOperation) -> bool {
        Number::of(operation).iter().any(|n| {
            self.doc
                .part
                .numbers
                .get(n)
                .is_some_and(|t| self.parse_field(Field::Step(*n), t).is_none())
        })
    }

    /// Why the draft cannot be accepted yet besides invalid numbers, `None` when nothing blocks it.
    pub(crate) fn accept_blocker(&self, operation: &ModelingOperation) -> Option<String> {
        let reason = match operation {
            ModelingOperation::Extrude(e) => {
                if e.faces.is_empty()
                    && matches!(&e.regions, RegionSelection::Regions(list) if list.is_empty())
                {
                    "Pick the regions or faces to extrude."
                } else if self.doc.part.end_face_pending
                    && !matches!(e.extent, ExtrudeExtent::UpToFace(_))
                {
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
                } else if sw.path_entity.is_none() {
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
                } else if r.axis.is_none() {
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
    iced::widget::column![
        iced::widget::text(label).size(icara::theme::TEXT_SMALL),
        content.into()
    ]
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
        icara::segment_button(
            label,
            current == mode,
            Some(Message::Draft(DraftMessage::SetExtrudeMode(mode))),
        )
    };
    iced::widget::row![
        seg("Add", ExtrudeMode::Add),
        seg("Subtract", ExtrudeMode::Subtract),
        seg("New body", ExtrudeMode::NewBody),
    ]
    .into()
}

/// `bytes` in B, KB, MB or GB, whichever stays under 1000.
fn file_size(bytes: usize) -> String {
    #[allow(clippy::cast_precision_loss)]
    let mut size = bytes as f64;
    for unit in ["B", "KB", "MB"] {
        if size.round() < 1000.0 {
            return format!("{size:.0} {unit}");
        }
        size /= 1000.0;
    }
    format!("{size:.1} GB")
}
