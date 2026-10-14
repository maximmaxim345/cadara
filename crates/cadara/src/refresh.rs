//! Work after every message: drains viewport gestures, polls background work and syncs the viewport.

use crate::{ui, App, Message};
use modeling_module::operation::sketch::SketchChange;
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

impl App {
    /// Drains pending viewport gestures into one committed batch, then
    /// hands the App state to the viewport.
    pub(crate) fn refresh(&mut self) -> iced::Task<Message> {
        self.poll_autosave();
        self.poll_thumbnails();
        self.close_stale_submenu();
        self.expand_hovered_folder();
        // Drain sketch transactions produced by viewport gestures and commit
        // them through the normal change pipeline. One batch = one
        // ChangeBuilder = one undo step.
        let (drained, tool_done) = self
            .doc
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
            if self.doc.part.construction_armed && !added.is_empty() {
                self.doc.part.construction_armed = false;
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
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or(0, |s| s.sketch_clicks);
        let clicked = clicks != self.doc.part.seen_sketch_clicks;
        if clicked {
            self.doc.part.seen_sketch_clicks = clicks;
            self.doc.part.selected_constraint = None;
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
        self.doc.viewport.update(self.project_view.clone());
        self.model_cache.retain(&self.project_view);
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
        placement
    }

    /// The camera turns to a view, which needs a frame after every drawn one
    /// while its document shows.
    pub(crate) fn animating(&self) -> bool {
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view_animation.is_some())
            .unwrap_or_default()
    }

    /// Something waits for time to pass: an autosave, a notice, a menu or
    /// folder delay, or browser storage.
    pub(crate) fn waits_on_time(&self) -> bool {
        self.autosave
            .as_ref()
            .is_some_and(ui::files::Autosave::pending)
            || self
                .open_projects
                .iter()
                .any(|open| open.autosave.pending())
            || !self.loading_attachments.is_empty()
            || ui::storage::busy()
            || self.doc.part.sketch_notice.is_some()
            || self.doc.part.prompt_blink.is_some()
            || self
                .home
                .menu
                .as_ref()
                .is_some_and(|m| m.submenu_closes.is_some())
            || self
                .home
                .drag
                .as_ref()
                .is_some_and(|d| d.moved && d.over.is_some())
    }
}
