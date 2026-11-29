//! Undo and redo of the part on screen and of its open draft.

use crate::part::{Cx, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::selection::PickField;
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_workspace::viewport::state::ModelingViewportState;

/// Why Undo does nothing in a sketch without edits of its own.
pub const SKETCH_UNDO_TIP: &str =
    "Nothing to undo in this sketch. Finish it to undo earlier changes";

impl PartWorkspace {
    /// Steps the change log one entry back or forward, naming what changed.
    pub(crate) fn undo_redo(&mut self, cx: &mut Cx<'_>, undo: bool) -> Option<String> {
        if Self::draft(&cx.read()).is_some() {
            if undo && Self::sketch_undo_empty(&cx.read()) {
                self.notify(SKETCH_UNDO_TIP.into());
                return None;
            }
            self.drop_ruler_edit(&cx.read());
            if Self::armed_constraint(&cx.read()).is_some() {
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
            }
            let before = Self::draft(&cx.read()).map(|d| d.step.clone());
            Self::commit_session(
                cx,
                if undo {
                    SessionChange::UndoDraft
                } else {
                    SessionChange::RedoDraft
                },
            );
            self.draft_batch = None;
            if let Some((_, sketch)) = Self::active_sketch(&cx.read()) {
                cx.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.tool_state.forget_missing(&sketch);
                    });
            }
            let changed = Self::draft(&cx.read()).map(|d| &d.step) != before.as_ref();
            if changed
                && Self::end_preview_hold(cx)
                && !self.active_field.is_some_and(PickField::picks_model)
            {
                Self::commit_session(cx, SessionChange::SetDraftPreview(true));
            }
            let name = Self::draft(&cx.read()).map(|d| d.step.name.clone());
            if let Some(name) = name.clone() {
                self.rename_draft = name;
            }
            self.load_numbers();
            self.sync_offset_input(&cx.read());
            if let Some(field) = self.active_field {
                self.activate_field(cx, field);
            }
            return name
                .filter(|_| changed)
                .map(|name| crate::history::draft_notice(undo, &name));
        }
        let before = Self::steps(&cx.read());
        let data_before = Self::persistent(&cx.read()).clone();
        let view_before = std::sync::Arc::clone(cx.view);
        cx.step_history(!undo);
        let after = Self::steps(&cx.read());
        let named = |steps: &[modeling_module::persistent_data::Step]| -> Vec<_> {
            steps
                .iter()
                .map(|s| (s.id, s.name.clone(), s.clone()))
                .collect()
        };
        let notice = crate::history::change_notice(undo, &named(&before), &named(&after))
            .or_else(|| crate::history::rename_notice(undo, &view_before, cx.view, cx.data))
            .or_else(|| {
                (*Self::persistent(&cx.read()) != data_before)
                    .then(|| crate::history::last_change_notice(undo))
            });
        Self::carry_rollback_over(cx, &before);
        // Undo can remove the sketch being edited: leave sketch mode
        // instead of editing a step that no longer exists.
        if let Some(active) = Self::session(&cx.read()).active_sketch {
            if !Self::steps(&cx.read()).iter().any(|s| s.id == active) {
                Self::commit_session(cx, SessionChange::LeaveSketch);
            }
        }
        // The selected step can vanish the same way, taking its dialog.
        if let Some(selected) = self.selected_step {
            if !Self::steps(&cx.read()).iter().any(|s| s.id == selected) {
                self.selected_step = None;
                self.pending_step = None;
            }
        }
        self.drop_vanished_picks(&cx.read());
        notice
    }

    /// Whether the sketch being edited has no edits of its own to undo.
    pub(crate) fn sketch_undo_empty(cx: &ViewCx<'_>) -> bool {
        Self::session(cx)
            .active_sketch
            .is_some_and(|id| Self::drafting(cx, id))
            && Self::draft(cx).is_some_and(|d| d.history.is_empty())
    }

    /// Keeps the steps the bar rolled back rolled back after the steps changed from `before`.
    pub(crate) fn carry_rollback_over(
        cx: &mut Cx<'_>,
        before: &[modeling_module::persistent_data::Step],
    ) {
        let (rollback, removed) =
            Self::session(&cx.read()).carried_over(before, &Self::steps(&cx.read()));
        if rollback != Self::session(&cx.read()).rollback {
            Self::commit_session(cx, SessionChange::SetRollback(rollback));
        }
        if removed != Self::session(&cx.read()).removed_rolled_back {
            Self::commit_session(cx, SessionChange::SetRemovedRolledBack(removed));
        }
    }
}
