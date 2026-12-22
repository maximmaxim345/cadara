//! The placement manipulator of drafted moves, reference images and path points.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::draft::DraftBatch;
use crate::numbers::{Input, Number};

use modeling_module::operation::ModelingOperation;
use modeling_workspace::viewport::manipulator::{Handle, Manipulator};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;

impl PartWorkspace {
    /// Shows the manipulator on the drafted move's body, image or path point.
    pub(crate) fn sync_manipulator(&self, cx: &ViewCx<'_>) {
        let resolved = Self::draft(cx).and_then(|d| {
            Self::persistent(cx)
                .resolve(&d.item, &Self::outer_parameters(cx))
                .ok()
        });
        let drafted = resolved.and_then(|step| match step.operation {
            ModelingOperation::Move(m) if m.body.is_some() => Some(Manipulator {
                step: step.id,
                placement: m.placement,
                pivot: m.pivot,
                plane: None,
                touch_sized: false,
                point: false,
            }),
            ModelingOperation::ReferenceImage(image) => {
                Self::image_manipulator(cx, step.id, &image)
            }
            ModelingOperation::Path(path) => self.path_manipulator(cx, step.id, &path),
            _ => None,
        });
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
                            && s.inbox.manipulator.is_none_or(|old| old.step != m.step)
                    })
                    .map(|m| m.step);
                s.inbox.manipulator = drafted;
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

    /// Moves the drafted body, image or path point where the manipulator was dragged, one draft undo step per drag.
    pub(crate) fn apply_manipulator_moves(&mut self, cx: &mut Cx<'_>) {
        let Some(moved) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::ManipulatorMoved(moved) => Some(moved.clone()),
                        _ => None,
                    })
                    .pop()
            })
            .flatten()
        else {
            return;
        };
        let read = cx.read();
        let Some(draft) = Self::draft(&read).filter(|d| d.item.id == moved.step) else {
            return;
        };
        if matches!(draft.item.operation, ModelingOperation::Path(_)) {
            self.drag_path_point(cx, &moved);
            return;
        }
        if moved.first {
            self.dialog.batch.end();
            self.load_numbers();
        }
        let before = Self::draft(&cx.read())
            .and_then(|d| {
                Self::persistent(&cx.read())
                    .resolve(&d.item, &Self::outer_parameters(&cx.read()))
                    .ok()
            })
            .map(|step| step.operation);
        self.edit_draft_in(cx, Some(DraftBatch::Placement), |op| match op {
            ModelingOperation::Move(m) => m.placement = moved.placement,
            ModelingOperation::ReferenceImage(image) => {
                let [x, y, _] = moved.placement.translation;
                image.center = [x, y];
                image.rotation_deg = moved.placement.rotation_deg[2];
            }
            _ => {}
        });
        // The dragged value replaces the expression of each placement number it changes.
        let after = Self::draft(&cx.read()).map(|d| d.item.operation.clone());
        if let (Some(before), Some(after)) = (before, after) {
            for number in Number::of(&after).iter() {
                if number.get(&before) != number.get(&after) {
                    Self::set_step_expression(cx, moved.step, Input::Number(*number), None);
                }
            }
        }
    }

    /// The value of the manipulator drag next to the cursor, for a path point over a point of the
    /// model its name. The arrows of a path point have their value box.
    pub(crate) fn drag_label<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        if state.inbox.manipulator.is_some_and(|m| m.point) {
            let drag = state.tools.manipulator_drag.as_ref()?;
            if matches!(drag.handle, Handle::Arrow(_)) {
                return None;
            }
            if let Some(over) = &state.view.point_hover {
                let label = Self::point_label(cx, &over.pick.reference()?);
                return workspace_kit::view_frame::drag_tip(cx.viewport, label);
            }
        }
        workspace_kit::view_frame::drag_label(cx.viewport, Self::units(cx))
    }
}
