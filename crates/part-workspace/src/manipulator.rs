//! The placement manipulator of drafted moves and reference images.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::draft::DraftBatch;
use crate::numbers::{Input, Number};

use modeling_module::operation::reference_image::{MovedImage, ReferenceImage};
use modeling_module::operation::ModelingOperation;
use modeling_module::placement::{differs, MovedNumbers, Placement};
use modeling_workspace::viewport::manipulator::Manipulator;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;

/// Gives `operation` the numbers a drag from where `before` lies to `placement` moved, the others
/// staying as it stores them, as one may be behind the parameter its expression reads.
fn place(operation: &mut ModelingOperation, before: &ModelingOperation, placement: &Placement) {
    match (operation, before) {
        (ModelingOperation::Move(own), ModelingOperation::Move(before)) => {
            MovedNumbers::between(&before.placement, placement).apply(&mut own.placement);
        }
        (ModelingOperation::ReferenceImage(own), ModelingOperation::ReferenceImage(before)) => {
            let [x, y, _] = placement.translation;
            let dragged = ReferenceImage {
                center: [x, y],
                rotation_deg: placement.rotation_deg[2],
                ..before.clone()
            };
            MovedImage::between(before, &dragged).apply(own);
        }
        _ => {}
    }
}

impl PartWorkspace {
    /// Shows the manipulator on the drafted move's body or image, or on what the sketch's move dialog moves.
    pub(crate) fn sync_manipulator(&self, cx: &ViewCx<'_>) {
        let resolved = Self::draft(cx).and_then(|d| {
            Self::persistent(cx)
                .resolve(&d.item, &Self::outer_parameters(cx))
                .ok()
        });
        let drafted = resolved.and_then(|step| match step.operation {
            ModelingOperation::Move(m) if m.body.is_some() && m.align.is_none() => {
                Some(Manipulator {
                    step: step.id,
                    placement: m.placement,
                    pivot: m.pivot,
                    plane: None,
                    touch_sized: false,
                })
            }
            ModelingOperation::ReferenceImage(image) => {
                Self::image_manipulator(cx, step.id, &image)
            }
            _ => None,
        });
        let sketched = self.transform_manipulator(cx);
        let drafted = drafted.or(sketched);
        let appeared = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if drafted.is_none() {
                    s.tools.manipulator_drag = None;
                    s.tools.manipulator_hover = None;
                }
                let appeared = drafted
                    .filter(|m| {
                        m.plane.is_some()
                            && sketched.is_none()
                            && s.inbox.manipulator.is_none_or(|old| old.step != m.step)
                    })
                    .map(|m| m.step);
                s.inbox.manipulator = drafted;
                s.inbox.rounding = Self::rounding(cx);
                appeared
            })
            .flatten();
        // An image appears once its plane is picked, so it is framed then.
        // A dialog still waiting for its height frames once it has it.
        if let Some(step) = appeared.filter(|_| cx.shared.dialog_height > 0.0) {
            workspace_kit::view_frame::request_fit(
                cx.viewport,
                &cx.layout,
                Some(step),
                cx.shared.dialog_height,
            );
        }
    }

    /// Moves the drafted body or image where the manipulator was dragged, one draft undo step per drag.
    pub(crate) fn apply_manipulator_moves(&mut self, cx: &mut Cx<'_>) {
        let Some(moved) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::ManipulatorMoved(moved) => Some(*moved),
                        _ => None,
                    })
                    .pop()
            })
            .flatten()
        else {
            return;
        };
        if Self::draft(&cx.read()).map(|d| d.item.id) != Some(moved.step) {
            return;
        }
        if Self::transform_draft(&cx.read()).is_some() {
            self.drag_transform(cx, moved.placement);
            return;
        }
        if moved.first {
            self.dialog.batch.end();
            self.load_numbers();
        }
        // The drag starts where the parameters put the step, not at the numbers it stores.
        let Some(before) = Self::draft(&cx.read()).map(|d| {
            Self::persistent(&cx.read())
                .resolve(&d.item, &Self::outer_parameters(&cx.read()))
                .map_or_else(|_| d.item.operation.clone(), |step| step.operation)
        }) else {
            return;
        };
        self.edit_draft_in(cx, Some(DraftBatch::Placement), |op| {
            place(op, &before, &moved.placement);
        });
        // The dragged value replaces the expression of each placement number it changes.
        let mut after = before.clone();
        place(&mut after, &before, &moved.placement);
        for number in Number::of(&after) {
            let ends = number.get(&before).zip(number.get(&after));
            if ends.is_some_and(|(before, after)| differs(before, after)) {
                Self::set_step_expression(cx, moved.step, Input::Number(number), None);
            }
        }
    }

    /// The value of the manipulator or value handle drag next to the cursor.
    pub(crate) fn drag_label<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        workspace_kit::view_frame::drag_label(cx.viewport, Self::units(cx))
    }
}
