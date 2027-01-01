//! Work after every message: drains viewport gestures and syncs the viewport with the part.

use crate::design_panel::StepMessage;
use crate::numbers::Input;
use crate::parts_panel::PanelMessage;
use crate::selection::PickField;
use crate::sketch_transforms::TransformField;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::body::PartId;
use modeling_module::operation::sketch::{OwnedShape, SketchChange, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_module::tool::sketch_delete::{changed, deleted_curves};
use modeling_module::tool::sketch_pattern::PatternField;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace::Read;

impl PartWorkspace {
    /// Opens the step a double tap on the view asked for, like a double click on its tree row.
    fn open_double_tapped(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        let id = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::OpenStep(step) => Some(*step),
                        _ => None,
                    })
                    .pop()
            })
            .flatten();
        id.map_or_else(iced::Task::none, |id| {
            self.update_tree(cx, &StepMessage::EditStep(id))
        })
    }

    /// Opens the dialog of the polygon, fillet, pattern or text a double tap in sketch mode asked for.
    fn open_tapped_shape(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        let shape = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::OpenShape(shape) => Some(*shape),
                        _ => None,
                    })
                    .pop()
            })
            .flatten();
        match shape {
            Some(OwnedShape::Polygon(id)) => self.edit_polygon(cx, id),
            Some(OwnedShape::Fillet(id)) => self.edit_fillet(cx, id),
            Some(OwnedShape::Pattern(id)) => self.edit_pattern(cx, id),
            Some(OwnedShape::Text(id)) => return self.edit_text(cx, id),
            None => {}
        }
        iced::Task::none()
    }

    /// Drops the Parts row selection a plain click in the view replaced, then selects the Parts row
    /// of the body the pick list chose.
    fn select_picked_body(&mut self, cx: &mut Cx<'_>) {
        let (replaced, face) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let replaced = s
                    .outbox
                    .withdraw(|request| matches!(request, ViewRequest::SelectionReplaced));
                let face = s
                    .outbox
                    .take(|request| match request {
                        ViewRequest::BodyPicked(face) => Some(face.clone()),
                        _ => None,
                    })
                    .pop();
                (replaced, face)
            })
            .unwrap_or_default();
        if replaced {
            self.body_selected = None;
        }
        if let Some(body) = face.and_then(|face| Self::body_of(&cx.read(), &face)) {
            self.update_panels(cx, PanelMessage::SelectPart(PartId::Body(body)));
        }
    }

    /// Drops a lock whose tool ended, then hands a tool that is `done` back to Select unless it is locked.
    pub(crate) fn hand_back_tool(&mut self, cx: &mut Cx<'_>, done: bool) {
        let armed = Self::session(&cx.read()).active_tool;
        self.locked_tool = self.locked_tool.filter(|tool| *tool == armed);
        if done && self.locked_tool.is_none() {
            Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
        }
    }

    /// Names in a notice what `changes` remove besides the trimmed curve while Trim is armed.
    fn name_trimmed(&mut self, cx: &Cx<'_>, sketch_id: Uuid, changes: &[SketchChange]) {
        if Self::session(&cx.read()).active_tool != SketchTool::Trim {
            return;
        }
        let Some((_, sketch)) = Self::active_sketch(&cx.read()).filter(|(id, _)| *id == sketch_id)
        else {
            return;
        };
        let after = changed(&sketch, changes);
        let trimmed = deleted_curves(changes);
        self.name_losses(cx, sketch_id, [&sketch, &after], &trimmed, "Trim");
    }

    /// Stores the formulas typed for the sizes of a placed shape in its dimensions, in the undo step that placed it.
    fn keep_drawn_formulas(cx: &mut Cx<'_>) {
        let formulas = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox.take(|request| match request {
                    ViewRequest::DimensionFormula(sketch, dimension, formula) => {
                        Some((*sketch, *dimension, formula.clone()))
                    }
                    _ => None,
                })
            })
            .unwrap_or_default();
        for (step_id, dimension, formula) in formulas {
            let holds = Self::step(&cx.read(), step_id).is_some_and(|step| {
                matches!(&step.operation, ModelingOperation::Sketch(sketch)
                    if sketch.constraints.iter().any(|(id, _)| *id == dimension))
            });
            if holds {
                let input = Input::Dimension(dimension);
                Self::set_step_expression(cx, step_id, input, Some(formula));
            }
        }
    }

    /// Drains pending viewport gestures into one committed batch, then hands the part's state to the viewport.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn catch_up(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        self.follow_units(cx);
        self.drop_stale_rename(&cx.read());
        self.cancelled.take_if(|c| !c.holds(cx.project));
        self.keep_more_open(&cx.read());
        let parameters = self.follow_parameters(cx);
        self.follow_edited_step(cx);
        if parameters {
            self.apply_typed_numbers(cx);
        }
        let row = self.follow_edited_parameter(cx);
        self.turn_landed_cut(cx);
        self.turn_landed_mode(cx);
        self.poll_new_file(cx);
        self.poll_picked_image(cx);
        self.accept_landed(cx);
        self.land_export(cx);
        self.guard_sketch(cx);
        // Drain sketch transactions produced by viewport gestures and commit
        // them through the normal change pipeline. One batch = one
        // ChangeBuilder = one undo step.
        let (drained, tool_done) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_list_offered = true;
                (
                    s.outbox.take(|request| match request {
                        ViewRequest::SketchChange(sketch, change) => {
                            Some((*sketch, change.clone()))
                        }
                        _ => None,
                    }),
                    s.outbox.withdraw(|r| matches!(r, ViewRequest::ToolDone)),
                )
            })
            .unwrap_or_default();
        let placed = drained.iter().any(|(_, c)| drawn_curve(c).is_some());
        let mut touched: Vec<Uuid> = drained.iter().map(|(id, _)| *id).collect();
        touched.dedup();
        for sketch_id in touched {
            let mut changes: Vec<SketchChange> = drained
                .iter()
                .filter(|(id, _)| *id == sketch_id)
                .map(|(_, change)| change.clone())
                .collect();
            let added: Vec<Uuid> = changes.iter().filter_map(drawn_curve).collect();
            if self.construction_armed && !added.is_empty() {
                self.construction_armed = false;
                changes.extend(added.into_iter().map(|id| SketchChange::SetConstruction {
                    id,
                    construction: true,
                }));
            }
            self.name_trimmed(cx, sketch_id, &changes);
            Self::edit_sketch(cx, sketch_id, changes);
        }
        Self::keep_drawn_formulas(cx);
        Self::forget_missing_points(&cx.read());
        let refused = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::Refused(reason) => Some(*reason),
                        _ => None,
                    })
                    .pop()
            })
            .flatten();
        if let Some(reason) = refused {
            self.notify(icara::pointer::tap_word(reason).into_owned());
        }
        self.sync_draw_size(&cx.read(), placed);
        let constrained = self.apply_constraint_picks(cx);
        self.expire_notices();
        self.expire_failed_step(&cx.read());
        self.apply_projections(cx);
        self.apply_pattern_picks(cx);
        self.apply_fillet_picks(cx);
        self.apply_transform_picks(cx);
        let clicked = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox.withdraw(|r| matches!(r, ViewRequest::SketchClick))
            })
            .unwrap_or(false);
        if clicked {
            self.selected_constraint = None;
        }
        let opened = self.open_tapped_shape(cx);
        self.catch_up_polygons(cx, &drained, clicked);
        self.catch_up_drawing(cx);
        let placed_text = self.catch_up_texts(cx, &drained);
        self.sync_ruler_edit(cx, clicked);
        let mut placement = self.apply_dimension_placement(cx);
        let pill_clicked = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::DimensionClicked(id) => Some(*id),
                        _ => None,
                    })
                    .pop()
            })
            .flatten();
        if let Some(id) = pill_clicked {
            placement = iced::Task::batch([placement, self.edit_dimension(cx, id)]);
        }
        placement = iced::Task::batch([
            placement,
            row,
            opened,
            placed_text,
            self.open_double_tapped(cx),
            self.keep_dimension_keyboard(),
        ]);
        self.select_picked_body(cx);
        self.hand_back_tool(cx, tool_done || constrained);
        let (slice, snap_off) = (cx.shared.sketch_slice, cx.shared.snap_off);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.sketch_slice = slice;
                s.inbox.snap_off = snap_off;
            });
        let covered =
            self.selected_step.is_some() || Self::session(&cx.read()).active_sketch.is_some();
        let units = Self::units(&cx.read());
        let cache = &self.cache;
        let built = |view: &_, data| cache.built_ready(view, data);
        self.analysis
            .sync_sections::<modeling_module::ModelingModule, _>(cx, covered, units, built, built);
        self.sync_origin_planes(&cx.read());
        self.apply_plane_pick(cx);
        self.apply_axis_pick(cx);
        self.apply_manipulator_moves(cx);
        self.apply_value_drags(cx);
        self.sync_value_box(&cx.read());
        self.sync_material(cx);
        placement = iced::Task::batch([placement, self.follow_material()]);
        cx.viewport.update(cx.view.clone());
        self.cache.retain(cx.view);
        self.settle_landed(cx);
        self.reshow_held_picks(cx);
        self.sync_field(cx);
        self.fill_printable(cx);
        self.sync_preview(&cx.read());
        Self::sync_shown_axes(&cx.read());
        self.sync_held_points(&cx.read());
        self.sync_hole_guides(&cx.read());
        self.sync_held_picks(&cx.read());
        Self::sync_dimension_widths(&cx.read());
        self.sync_ruler_pill(&cx.read());
        self.hold_glyphs(&cx.read());
        self.sync_glyph_boxes(&cx.read());
        placement = iced::Task::batch([placement, self.sync_calibration(cx)]);
        self.sync_manipulator(&cx.read());
        self.sync_handle_offer(&cx.read());
        Self::sync_preview_guard(cx);
        self.restore_document(cx);
        self.sync_interference(&cx.read());
        self.sync_dialog_frame(cx);
        self.request_typed_fit(&cx.read());
        Self::drop_hidden_picks(&cx.read());
        self.analysis.sync_measure(cx.viewport, |_| None);
        self.sync_densities(&cx.read());
        self.sync_flat_pattern(cx);
        self.sync_single_pick(&cx.read());
        self.sync_open_outline(&cx.read());
        self.sync_step_highlight(&cx.read());
        self.sync_part_highlight(&cx.read());
        self.sync_export(&cx.read());
        self.sync_pattern_highlight(&cx.read());
        self.sync_fillet_highlight(&cx.read());
        Self::sync_transform_highlight(&cx.read());
        Self::sync_picked_image(&cx.read());
        self.sync_fit_key(&cx.read());
        iced::Task::batch([
            placement,
            self.show_new_row(&cx.read()),
            self.sync_comments(cx),
        ])
    }

    /// Tells the view whether the active field takes one pick, so a drag in it draws no box.
    fn sync_single_pick(&self, cx: &ViewCx<'_>) {
        let single = (Self::pattern_draft(cx).is_some()
            && self
                .pattern_field
                .is_some_and(|f| f != PatternField::Curves))
            || (Self::transform_draft(cx).is_some()
                && self.transform_field == Some(TransformField::Center))
            || self.active_field.is_some_and(PickField::takes_one);
        if cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.inbox.single_pick != single)
        {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.single_pick = single;
                });
        }
    }

    /// Once the model landed, settles the region a new step picked by itself, drops the picks it
    /// lost and keeps the sizes of the finished step, unless the step failed there.
    fn settle_landed(&mut self, cx: &mut Cx<'_>) {
        if self.cache.building(cx.data) {
            return;
        }
        self.settle_only_region(cx);
        if self.recheck_picks {
            self.drop_vanished_picks(&cx.read());
        }
        if self.seed_on_land {
            self.seed_landed_field(&cx.read());
        }
        let Some((step, operation, mark)) = self.accepted.take() else {
            return;
        };
        let failed = self
            .cache
            .shown_ready(cx.view, cx.data)
            .is_none_or(|shown| shown.model().errors.iter().any(|e| e.step == step));
        if failed {
            self.tell_failed(step, mark);
        } else {
            let rounding = Self::rounding(&cx.read());
            cx.shared.last_sizes.remember(&operation, rounding);
        }
    }
}

/// The curve `change` draws, `None` for changes adding none and for projections.
const fn drawn_curve(change: &SketchChange) -> Option<Uuid> {
    match change {
        SketchChange::AddEntity {
            entity: SketchEntity::Projected { .. } | SketchEntity::Text(_),
            ..
        } => None,
        SketchChange::AddEntity { id, .. } => Some(*id),
        _ => None,
    }
}
