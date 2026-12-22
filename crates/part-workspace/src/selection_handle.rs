//! Drafts the handle on the selection opens: Extrude from a face or region arrow, Fillet or Chamfer from an edge knob.

use crate::draft::DraftBatch;
use crate::numbers::{Input, Number};
use crate::params::DraftMessage;
use crate::step_kind::StepKind;
use crate::tool_fit::ToolFit;
use crate::{Cx, PartWorkspace, ViewCx};
use modeling_module::operation::ModelingOperation;
use modeling_module::profile::RegionRef;
use modeling_module::session_data::SessionChange;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{ModelingViewportState, SelectedPick};
use modeling_workspace::viewport::value_handle::SelectionTool;
use std::collections::BTreeSet;
use uuid::Uuid;
use workspace::Read;

/// A drag on the selection's handle, with the selection it started from.
#[derive(Debug)]
pub struct SelectionDrag {
    selected: Shared<BTreeSet<SelectedPick>>,
    regions: Vec<(Uuid, RegionRef)>,
    /// The drag rests at zero, so its release drops the draft.
    at_zero: bool,
}

impl SelectionDrag {
    /// Makes the drag end as a release at zero does.
    pub(crate) const fn cancel(&mut self) {
        self.at_zero = true;
    }
}

impl PartWorkspace {
    /// Offers the handle of the tool the selection fills completely, while no dialog is open.
    pub(crate) fn sync_handle_offer(&self, cx: &ViewCx<'_>) {
        let open = cx.read_only
            || Self::draft(cx).is_some()
            || self.selected_step.is_some()
            || Self::session(cx).active_sketch.is_some()
            || self.analysis.measuring()
            || self.analysis.section_shown()
            || self.flat_pattern.is_some();
        let offer = if open {
            None
        } else {
            let fits = self.tool_fits(cx);
            let complete = |kind| {
                fits.iter()
                    .any(|(k, fit)| *k == kind && *fit == ToolFit::Complete { dropped: None })
            };
            if complete(StepKind::Extrude) {
                Some(SelectionTool::Extrude)
            } else if complete(StepKind::Fillet) {
                Some(SelectionTool::Edge)
            } else {
                None
            }
        };
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.handle_offer = offer);
    }

    /// Opens the draft of `tool` on the first value away from zero and sets its first number to `value`.
    pub(crate) fn drag_selection_handle(
        &mut self,
        cx: &mut Cx<'_>,
        tool: SelectionTool,
        value: f64,
    ) {
        let at_zero = value.abs() < 1e-9;
        if self.selection_drag.is_none() {
            let Some((selected, regions)) = cx
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .map(|s| (s.view.selected.clone(), s.view.picked_regions.clone()))
            else {
                return;
            };
            self.selection_drag = Some(SelectionDrag {
                selected,
                regions,
                at_zero,
            });
        }
        if let Some(drag) = &mut self.selection_drag {
            drag.at_zero = at_zero;
        }
        if Self::draft(&cx.read()).is_none() {
            if at_zero {
                return;
            }
            let (kind, number) = match tool {
                SelectionTool::Extrude => (StepKind::Extrude, Number::Depth),
                SelectionTool::Edge => (StepKind::Fillet, Number::Radius),
            };
            self.update_params(cx, &DraftMessage::AddStep(kind));
            // The drag's values join the opening state, so Undo never shows the defaults.
            self.dialog.batch.join(DraftBatch::Number(number));
        }
        match tool {
            SelectionTool::Extrude if at_zero => self.rest_at_zero(cx, Number::Depth),
            SelectionTool::Extrude => {
                self.leave_zero(cx);
                self.numbers.remove(&Number::Depth);
                self.set_step_number(cx, DraftBatch::Number(Number::Depth), Number::Depth, value);
                if let Some(id) = Self::draft(&cx.read()).map(|d| d.item.id) {
                    Self::set_step_expression(cx, id, Input::Number(Number::Depth), None);
                }
            }
            SelectionTool::Edge => self.set_edge_size(cx, value),
        }
    }

    /// Ends the drag on the selection's handle: a drag released at zero drops its draft and keeps the selection.
    pub(crate) fn end_selection_drag(&mut self, cx: &mut Cx<'_>) {
        let Some(drag) = self.selection_drag.take() else {
            return;
        };
        if !drag.at_zero {
            // The held press kept the new dialog from framing the scene beside it.
            let draft = Self::draft(&cx.read()).map(|d| d.item.id);
            workspace_kit::view_frame::request_fit(
                cx.viewport,
                &cx.layout,
                draft,
                cx.shared.dialog_height,
            );
            return;
        }
        if Self::draft(&cx.read()).is_some() {
            self.cancel_draft(cx);
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.view.selected = drag.selected;
                s.view.picked_regions = drag.regions;
            });
    }

    /// Sizes the drafted fillet from a knob at a positive `value`, a chamfer at a negative one, and keeps the size at zero.
    pub(crate) fn set_edge_size(&mut self, cx: &mut Cx<'_>, value: f64) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let chamfer = value < 0.0;
        let number = if chamfer {
            Number::Distance
        } else {
            Number::Radius
        };
        if value.abs() < 1e-9 {
            self.rest_at_zero(cx, number);
            return;
        }
        self.leave_zero(cx);
        let batch = Some(DraftBatch::Number(Number::Radius));
        self.convert_edge_step(cx, chamfer, batch);
        self.numbers.remove(&Number::Radius);
        self.numbers.remove(&Number::Distance);
        self.edit_draft_in(cx, batch, |op| number.set(op, value.abs()));
        Self::set_step_expression(cx, draft.item.id, Input::Number(number), None);
    }

    /// Turns the drafted fillet into a chamfer or back, renaming a step that kept its default name.
    pub(crate) fn convert_edge_step(
        &mut self,
        cx: &mut Cx<'_>,
        chamfer: bool,
        batch: Option<DraftBatch>,
    ) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let (from, to) = match (&draft.item.operation, chamfer) {
            (ModelingOperation::Fillet(_), true) => ("Fillet", "Chamfer"),
            (ModelingOperation::Chamfer(_), false) => ("Chamfer", "Fillet"),
            _ => return,
        };
        self.edit_draft_in(cx, batch, |op| {
            let converted = match op {
                ModelingOperation::Fillet(fillet) => {
                    fillet.to_chamfer().map(ModelingOperation::Chamfer)
                }
                ModelingOperation::Chamfer(chamfer) => {
                    Some(ModelingOperation::Fillet(chamfer.to_fillet()))
                }
                _ => None,
            };
            if let Some(converted) = converted {
                *op = converted;
            }
        });
        let default_name = draft
            .item
            .name
            .strip_prefix(from)
            .and_then(|rest| rest.strip_prefix(' '))
            .is_some_and(|n| n.parse::<u32>().is_ok());
        let converted = Self::draft(&cx.read())
            .is_some_and(|d| matches!(d.item.operation, ModelingOperation::Chamfer(_)) == chamfer);
        if default_name && converted {
            let name = Self::next_step_name(&cx.read(), to);
            Self::commit_session(cx, SessionChange::RenameDraft(name.clone()));
            self.rename_draft = name;
        }
    }

    /// Shows `number` at zero, which no step takes, with the draft's preview off.
    fn rest_at_zero(&mut self, cx: &mut Cx<'_>, number: Number) {
        self.numbers.insert(number, "0".into());
        let hid = if Self::draft(&cx.read()).is_some_and(|d| d.preview) {
            Self::commit_session(cx, SessionChange::SetDraftPreview(false));
            true
        } else {
            self.zero_rest.is_some_and(|(_, hid)| hid)
        };
        self.zero_rest = Some((number, hid));
    }

    /// Ends a drag's rest at zero: the field shows the step's number and the preview shows again.
    pub(crate) fn leave_zero(&mut self, cx: &mut Cx<'_>) {
        let Some((number, hid)) = self.zero_rest.take() else {
            return;
        };
        self.numbers.remove(&number);
        if hid && Self::draft(&cx.read()).is_some() {
            Self::commit_session(cx, SessionChange::SetDraftPreview(true));
        }
    }

    /// Whether the drafted fillet or chamfer follows the side its knob is dragged to.
    pub(crate) fn edge_kind_follows(cx: &ViewCx<'_>) -> bool {
        let drafted = Self::draft(cx).map(|d| d.item.id);
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| {
                s.tools
                    .knob_draft
                    .is_some_and(|(step, _)| Some(step) == drafted)
            })
    }

    /// The Fillet or Chamfer switch: the kind stays from then on.
    pub(crate) fn pick_edge_kind(&mut self, cx: &mut Cx<'_>, kind: StepKind) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.tools.knob_draft = None);
        self.convert_edge_step(cx, kind == StepKind::Chamfer, None);
        self.load_numbers();
    }
}
