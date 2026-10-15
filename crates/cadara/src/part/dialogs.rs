//! The per-step parameter dialog.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::design_panel::StepMessage;
use crate::part::inserts::InsertMessage;
use crate::part::joints::JointMessage;
use crate::part::numbers::{Field, Number};
use crate::part::params::DraftMessage;
use crate::part::params::{ExtentKind, PatternKind};
use crate::part::selection::PickField;
use crate::part::sketch::SketchMessage;
use modeling_module::operation::{
    chamfer::ChamferTarget,
    extrude::{ExtrudeExtent, ExtrudeMode, RegionSelection},
    fillet::FilletTarget,
    pattern::PatternSource,
    sketch::{Plane, SketchPlane},
    ModelingOperation,
};
use modeling_module::persistent_data::Step;
use modeling_module::session_data::{DraftOrigin, SessionChange};
use modeling_module::step_error::{SketchError, WalkError};
use modeling_workspace::viewport::state::ModelingViewportState;

impl PartWorkspace {
    /// Rewrites the selected step's repaired picks to what they resolve to now, as one undo step.
    pub(crate) fn accept_repair(&self, cx: &mut Cx<'_>) {
        let Some(step_id) = self.selected_step else {
            return;
        };
        let Some(tx) = cx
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
        if Self::drafting(&cx.read(), step_id) {
            Self::commit(cx, |data, cb| {
                data.apply_session(SessionChange::CheckpointDraft, cb);
                data.apply_session(SessionChange::EditDraft(tx), cb);
            });
        } else if Self::draft(&cx.read()).is_none() {
            Self::commit_tx(cx, tx);
        }
    }

    /// Why the open draft may not show what was drafted.
    pub(crate) fn draft_notice(cx: &ViewCx<'_>) -> Option<String> {
        Self::draft(cx)?;
        Self::session(cx).draft_notice.clone()
    }

    /// The status block of `step`: its errors, its warnings and the draft's notice.
    pub(crate) fn step_status(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
    ) -> iced::Element<'static, Message> {
        let (errors, warnings) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| (s.step_errors, s.step_warnings))
            .unwrap_or_default();
        let mut lines = Vec::new();
        for error in errors.into_iter().filter(|e| e.step == step.id) {
            let line = match self.failed_input(cx, &error.error, step) {
                Some((label, repair)) => {
                    icara::StatusLine::error(format!("{label}: {}", error.error))
                        .action("Pick again", repair)
                }
                None => icara::StatusLine::error(error.error.to_string()),
            };
            lines.push(line);
        }
        for warning in warnings.into_iter().filter(|w| w.step == step.id) {
            lines.push(
                icara::StatusLine::warning(warning.message)
                    .action("Looks right", warning.accept.map(|_| Message::AcceptRepair)),
            );
        }
        if let Some(notice) = Self::draft_notice(cx) {
            lines.push(icara::StatusLine::warning(notice));
        }
        icara::status_block(lines)
    }

    /// The label of the input `error` reports as failed, with the message
    /// that picks it again while the step is drafted and not already picking it.
    fn failed_input(
        &self,
        cx: &ViewCx<'_>,
        error: &WalkError,
        step: &Step,
    ) -> Option<(&'static str, Option<Message>)> {
        let drafting = Self::drafting(cx, step.id);
        if matches!(error, WalkError::Sketch(SketchError::Plane(_))) {
            let pick = drafting && self.plane_pick.is_none() && self.sketch_pattern.is_none();
            return Some((
                "Plane",
                pick.then_some(Message::Sketch(SketchMessage::ChangeSketchPlane)),
            ));
        }
        let field = PickField::failed(error, &step.operation)?;
        let pick = drafting && self.active_field != Some(field);
        Some((
            field.label(),
            pick.then_some(Message::Draft(DraftMessage::ActivateField(field))),
        ))
    }

    /// Floating dialog beside the left column with the selected step's parameters.
    pub(crate) fn param_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let step = self.selected_step.and_then(|id| Self::step(cx, id))?;
        if let ModelingOperation::Sketch(sketch) = &step.operation {
            if self.sketch_pattern.is_some() {
                return self.pattern_dialog(cx);
            }
            let sketch = Self::shown_sketch(cx, step.id, sketch.clone());
            return Self::drafting(cx, step.id).then(|| self.sketch_dialog(cx, step.id, &sketch));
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
                            Self::draft(cx).map(|d| &d.origin),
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
                    let drafting = Self::draft(cx).is_some();
                    let blocker = drafting
                        .then(|| self.accept_blocker(cx, &step.operation))
                        .flatten();
                    let actions: iced::Element<'_, Message> = if drafting
                        || (self.pending_step.is_some() && self.pending_step == self.selected_step)
                    {
                        icara::dialog_footer(
                            ("Cancel", Some(Message::Step(StepMessage::CancelStep))),
                            (
                                "Accept",
                                (blocker.is_none()
                                    && !self.has_invalid_number(cx, &step.operation))
                                .then_some(Message::Step(StepMessage::AcceptStep)),
                            ),
                        )
                    } else {
                        icara::pill_button("Close", Some(Message::Step(StepMessage::AcceptStep)))
                            .into()
                    };
                    // An always present wrapper keeps the fields' widget state when the reason clears.
                    let reason =
                        iced::widget::container(blocker.filter(|r| !r.is_empty()).map(|reason| {
                            iced::widget::container(
                                iced::widget::text(reason)
                                    .size(icara::theme::TEXT_SMALL)
                                    .color(icara::theme::DISABLED_INK),
                            )
                            .padding(iced::Padding::default().bottom(8))
                        }));
                    iced::widget::column![
                        reason,
                        iced::widget::column![self.param_panel(cx), actions].spacing(8),
                    ]
                },
            )
            .style(icara::theme::panel_translucent_style)
            .width(crate::part::design_panel::DIALOG_WIDTH)
            .into(),
        )
    }

    /// Parameters of the selected step.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn param_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};

        let Some(step) = self.selected_step.and_then(|id| Self::step(cx, id)) else {
            return column![].into();
        };
        let mut panel = column![].spacing(3);
        match &step.operation {
            ModelingOperation::Joint(joint) => {
                use modeling_module::operation::joint::JointKind;
                if !cx.shared.joint_intro_dismissed {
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
                if let Some(note) = Self::joint_swap_note(cx, joint) {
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
                            snap.as_ref().map(|s| Self::snap_summary(cx, s)),
                            field.placeholder(&step.operation),
                        )
                        .active(self.active_field == Some(field))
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
                panel = panel.push(self.number_fields(cx, &step.operation));
                panel = panel.push(row![icara::segment_button(
                    "Flip",
                    joint.flip,
                    Some(Message::Joint(JointMessage::ToggleJointFlip))
                )]);
            }
            ModelingOperation::Insert(insert) => {
                let new =
                    Self::draft(cx).is_some_and(|d| matches!(d.origin, DraftOrigin::New { .. }));
                if new && insert.grounded {
                    panel = panel.push(
                        text(format!(
                            "{} is grounded, it won't move.",
                            Self::step_title(cx, &step)
                        ))
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DISABLED_INK),
                    );
                }
                panel = panel
                    .push(
                        text(format!(
                            "Document: {}",
                            Self::insert_source_name(cx, insert)
                        ))
                        .size(icara::theme::TEXT_SMALL),
                    )
                    .push(self.number_fields(cx, &step.operation))
                    .push(row![icara::segment_button(
                        "Grounded",
                        insert.grounded,
                        Some(Message::Insert(InsertMessage::ToggleInsertGrounded))
                    )]);
            }
            ModelingOperation::Sketch(_) => {}
            ModelingOperation::Import(import) => {
                let size = cx
                    .view
                    .attachment(import.attachment)
                    .map_or_else(|| "missing".into(), |file| file_size(file.len()));
                panel = panel.push(
                    text(format!("File: {} ({size})", import.file_name))
                        .size(icara::theme::TEXT_SMALL),
                );
            }
            ModelingOperation::Move(_) => {
                panel = panel.push(self.pick_field(PickField::MoveBody, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
            }
            ModelingOperation::Chamfer(_) | ModelingOperation::Fillet(_) => {
                panel = panel.push(self.pick_field(PickField::Edges, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
            }
            ModelingOperation::Hole(_) => {
                panel = panel.push(self.pick_field(PickField::Centers, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
            }
            ModelingOperation::Shell(_) => {
                panel = panel.push(self.pick_field(PickField::OpenFaces, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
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
                panel = panel.push(self.number_fields(cx, &step.operation));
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
                use crate::part::params::PatternObjects;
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
                let objects = |label, objects, active| {
                    icara::segment_button(
                        label,
                        active,
                        Some(Message::Draft(DraftMessage::SetPatternObjects(objects))),
                    )
                };
                let bodies = match pattern.source() {
                    PatternSource::Bodies { new_body, .. } => Some(*new_body),
                    PatternSource::Features(_) => None,
                };
                panel = panel.push(caption(
                    "Objects",
                    row![
                        objects("Features", PatternObjects::Features, bodies.is_none()),
                        objects("Bodies", PatternObjects::Bodies, bodies.is_some()),
                    ],
                ));
                if let Some(new_body) = bodies {
                    panel = panel.push(self.pick_field(PickField::Bodies, &step.operation));
                    panel = panel.push(icara::checkbox("New body", new_body, |_| {
                        Message::Draft(DraftMessage::TogglePatternNewBody)
                    }));
                } else {
                    panel = panel.push(self.pick_field(PickField::Features, &step.operation));
                }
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
                panel = panel.push(self.number_fields(cx, &step.operation));
            }
            ModelingOperation::ReferenceImage(image) => {
                panel = panel.push(self.pick_field(PickField::ImagePlane, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
                panel = panel.push(self.calibration_controls(cx));
                panel = panel.push(icara::checkbox("Flip", image.flipped, |_| {
                    Message::ReferenceImage(crate::part::reference_images::ImageMessage::ToggleFlip)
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
                panel = panel.push(self.number_fields(cx, &step.operation));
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
                    panel = panel.push(self.number_fields(cx, &step.operation));
                }
                panel = panel.push(caption("Operation", mode_row(extrude.mode())));
            }
        }
        // An always present status slot keeps the fields' widget state when a line comes or goes.
        column![self.step_status(cx, &step), panel].into()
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
        .active(self.active_field == Some(field))
        .on_activate(Message::Draft(DraftMessage::ActivateField(field)))
        .on_clear(Message::Draft(DraftMessage::ClearField(field)))
        .into()
    }

    /// Labelled number fields of the drafted operation, with units and hints.
    fn number_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
    ) -> iced::Element<'a, Message> {
        let mut fields = iced::widget::column![].spacing(4);
        for number in Number::of(operation) {
            let text = self.numbers.get(number).cloned().unwrap_or_else(|| {
                Self::draft(cx).map_or_else(
                    || {
                        number
                            .get(operation)
                            .map(|v| Self::value_text(cx, number.unit(), v))
                            .unwrap_or_default()
                    },
                    |draft| Self::step_field_text(cx, &draft.step, *number),
                )
            });
            fields = fields.push(self.number_field(
                cx,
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
    pub(crate) fn has_invalid_number(
        &self,
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
    ) -> bool {
        Number::of(operation).iter().any(|n| {
            self.numbers
                .get(n)
                .is_some_and(|t| self.parse_field(cx, Field::Step(*n), t).is_none())
        })
    }

    /// Why the draft cannot be accepted yet besides invalid numbers, `None` when nothing blocks it.
    pub(crate) fn accept_blocker(
        &self,
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
    ) -> Option<String> {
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
                } else if sw.path_entity.is_none() {
                    "Pick the path to sweep along."
                } else {
                    return None;
                }
            }
            ModelingOperation::Loft(l) if l.sections.len() < 2 => {
                "Pick a region in each of at least two sketches."
            }
            ModelingOperation::Pattern(p) => match p.source() {
                PatternSource::Features(steps) if steps.is_empty() => {
                    "Pick the features to pattern."
                }
                PatternSource::Bodies { bodies, .. } if bodies.is_empty() => {
                    "Pick the bodies to pattern."
                }
                _ => return None,
            },
            // An empty reason blocks Accept without a line, the status block names the error.
            ModelingOperation::Joint(j) => {
                return Self::joint_blocker(cx, j)
                    .or_else(|| Self::joint_failed(cx).then(String::new));
            }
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
