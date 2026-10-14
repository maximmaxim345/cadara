//! The 20 ms tick: drains viewport gestures, polls background work and redraws.

use crate::{App, Message};
use modeling_module::operation::sketch::SketchChange;
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

impl App {
    /// Drains pending viewport gestures into one committed batch, then
    /// requests a redraw.
    pub(crate) fn tick(&mut self) -> iced::Task<Message> {
        self.poll_autosave();
        self.poll_thumbnails();
        self.close_stale_submenu();
        self.expand_hovered_folder();
        // Drain sketch transactions produced by viewport gestures and commit
        // them through the normal change pipeline (one tick of latency,
        // imperceptible). One batch = one ChangeBuilder = one undo step.
        let (drained, tool_done) = self
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                (
                    std::mem::take(&mut s.pending_changes),
                    std::mem::take(&mut s.tool_done),
                )
            })
            .unwrap_or_default();
        let mut touched: Vec<Uuid> = drained.iter().map(|(id, _)| *id).collect();
        touched.dedup();
        for sketch_id in touched {
            let mut changes: Vec<SketchChange> = drained
                .iter()
                .filter(|(id, _)| *id == sketch_id)
                .map(|(_, change)| change.clone())
                .collect();
            let added: Vec<Uuid> = changes
                .iter()
                .filter_map(|change| match change {
                    SketchChange::AddEntity { id, .. } => Some(*id),
                    _ => None,
                })
                .collect();
            if self.construction_armed && !added.is_empty() {
                self.construction_armed = false;
                changes.extend(added.into_iter().map(|id| SketchChange::SetConstruction {
                    id,
                    construction: true,
                }));
            }
            self.edit_sketch(sketch_id, changes);
        }
        self.apply_constraint_picks();
        self.expire_notices();
        self.apply_projections();
        self.apply_pattern_picks();
        let clicks = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or(0, |s| s.sketch_clicks);
        let clicked = clicks != self.seen_sketch_clicks;
        if clicked {
            self.seen_sketch_clicks = clicks;
            self.selected_constraint = None;
        }
        self.sync_ruler_edit(clicked);
        let placement = self.apply_dimension_placement();
        if tool_done {
            self.commit_session(SessionChange::SetTool(SketchTool::Select));
        }
        self.sync_section();
        self.apply_plane_pick();
        self.apply_manipulator_moves();
        self.apply_value_drags();
        // Ticks also drive redraws: Program::update mutates camera state
        // through a Mutex but does not request a redraw on its own, so
        // without them rotation, panning and resize never reach the screen.
        self.viewport.update(self.project_view.clone());
        self.sync_field();
        self.sync_preview();
        self.sync_calibration();
        self.sync_manipulator();
        self.sync_preview_guard();
        self.restore_document();
        self.reframe_reopened_sketch();
        self.sync_free_frame();
        self.sync_measure();
        self.sync_pattern_highlight();
        self.sync_picked_image();
        self.sync_retained_images();
        iced::Task::batch([placement, self.run_debug_commands()])
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn run_debug_commands(&mut self) -> iced::Task<Message> {
        iced::Task::none()
    }
}
