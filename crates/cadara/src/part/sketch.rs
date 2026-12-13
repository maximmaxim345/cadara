//! Sketch editing: constraints, dimensions, and the sketch toolbar and panel.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::constraint_tool::ConstraintMessage;
use crate::part::dimension::constraint_value;
use crate::part::sketch_plane;

use modeling_module::operation::sketch::{
    axis_line, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use modeling_module::operation::sketch_collapse::Collapse;
use modeling_module::operation::sketch_solve::{converged_moves, polygon_moves, typed_moves};
use modeling_module::operation::Operation;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::{ConstraintKind, SessionChange, SketchTool};
use modeling_module::topo::name::{SubshapeKind, TopoName};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::{constrain, dimension_layout};
use uuid::Uuid;

/// Sketch messages, see `PartWorkspace::update_sketch`.
#[derive(Debug, Clone)]
pub enum SketchMessage {
    SetTool(SketchTool),
    /// A tool's keyboard shortcut, ignored unless the sketch tools show.
    ToolKey(SketchTool),
    /// Ends a running line chain, else the armed tool.
    #[cfg_attr(not(debug_driver), allow(dead_code))]
    Done,
    /// A press on a tool's toolbar button: arms or disarms it, a double press locks it.
    ToolButton(SketchTool),
    /// Opens the value field of the selection's ruler.
    ConvertRuler,
    /// Deletes projections whose model edge or vertex is gone, with their constraints.
    DeleteLostProjections(Vec<Uuid>),
    HoverGlyph(Option<Uuid>),
    ShowConstraints(bool),
    SketchSlice(bool),
    Snap(bool),
    /// Shift+C.
    ToggleShowConstraints,
    /// Shows the free points and curves of the sketch, or stops showing them.
    ToggleShowFree,
    CommitRuler,
    /// Deletes the sketch selection while sketching.
    DeleteSelection,
    ToggleConstruction,
    /// Offers the planes in the view again for the drafted sketch.
    ChangeSketchPlane,
    CommitSketchOffset,
}

impl PartWorkspace {
    /// Constraint and dimension editing messages.
    pub(crate) fn update_constraints(
        &mut self,
        cx: &mut Cx<'_>,
        message: &ConstraintMessage,
    ) -> iced::Task<Message> {
        match message {
            ConstraintMessage::ConstraintButton(kind) => self.press_constraint(cx, *kind),
            ConstraintMessage::SelectConstraint(id) => {
                self.selected_constraint = (self.selected_constraint != Some(*id)).then_some(*id);
            }
            ConstraintMessage::KeepConstraint => {
                if let Some(id) = self.selected_constraint {
                    self.keep_constraint(cx, id);
                }
            }
            ConstraintMessage::DeleteConstraint | ConstraintMessage::DeleteDimension => {
                self.hover_glyph(&cx.read(), None);
                let id = if matches!(message, ConstraintMessage::DeleteConstraint) {
                    self.selected_constraint.take()
                } else {
                    let existing = self.dimension_edit.as_ref().and_then(|e| e.existing);
                    self.drop_ruler_edit(&cx.read());
                    existing
                };
                if let (Some(id), Some((step_id, sketch))) = (id, Self::active_sketch(&cx.read())) {
                    if !self.refuse_fillet_dimension(&sketch, id) {
                        let change = glyph_delete(&sketch, id);
                        self.name_fillet_drops(cx, step_id, &sketch, std::slice::from_ref(&change));
                        Self::edit_active_sketch(cx, change);
                    }
                }
            }
            ConstraintMessage::SelectDimension(id) => return self.edit_dimension(cx, *id),
            ConstraintMessage::GrabDimension(id) => Self::grab_dimension(&cx.read(), *id),
            ConstraintMessage::ReleaseDimension => Self::release_dimension(&cx.read()),
            #[cfg(debug_driver)]
            ConstraintMessage::MoveDimension(id, at) => Self::move_dimension(cx, *id, *at),
        }
        iced::Task::none()
    }

    /// Screen-anchored dimension values of the active sketch: id, text with
    /// unit, position, and whether the dimension is driven.
    pub(crate) fn dimension_labels(cx: &ViewCx<'_>) -> Vec<(Uuid, String, iced::Point, bool)> {
        let Some((step_id, sketch)) = Self::active_sketch(cx) else {
            return vec![];
        };
        let step = Self::step(cx, step_id);
        Self::dimension_layout(cx, &sketch)
            .into_iter()
            .filter(|placed| sketch.pattern(placed.id).is_none())
            .filter_map(|placed| {
                let (id, ruler) = (placed.id, placed.ruler);
                let at = Self::dimension_anchor(cx, &ruler, placed.at)?;
                let label = Self::dimension_pill_text(cx, step.as_ref(), &sketch, id, &ruler);
                Some((id, label, at, sketch.is_driven(id)))
            })
            .collect()
    }

    /// The text of a dimension's pill: its value, in parentheses when driven, after `fx:` when an expression sets it, like Fusion.
    pub(crate) fn dimension_pill_text(
        cx: &ViewCx<'_>,
        step: Option<&modeling_module::persistent_data::Step>,
        sketch: &modeling_module::operation::sketch::Sketch,
        id: Uuid,
        ruler: &modeling_workspace::viewport::ruler::Ruler,
    ) -> String {
        let label = Self::measure_label(cx, ruler.measure, ruler.value);
        let input = crate::part::numbers::Input::Dimension(id);
        if sketch.is_driven(id) {
            format!("({label})")
        } else if step.is_some_and(|step| step.expressions.iter().any(|(i, _)| *i == input)) {
            format!("fx: {label}")
        } else {
            label
        }
    }

    /// The text of offset `id`'s distance pill, after `fx:` when an expression sets it.
    pub(crate) fn offset_pill_text(
        cx: &ViewCx<'_>,
        step: Option<&modeling_module::persistent_data::Step>,
        id: Uuid,
        ruler: &modeling_workspace::viewport::ruler::Ruler,
    ) -> String {
        let label = Self::measure_label(cx, ruler.measure, ruler.value);
        let input = crate::part::numbers::Input::SketchPattern {
            pattern: id,
            value: modeling_module::operation::sketch_pattern::PatternValue::Distance,
        };
        if step.is_some_and(|step| step.expressions.iter().any(|(i, _)| *i == input)) {
            format!("fx: {label}")
        } else {
            label
        }
    }

    /// Hands the viewport the widths of the active sketch's dimension and offset pills, which its layout leaves room for.
    pub(crate) fn sync_dimension_widths(cx: &ViewCx<'_>) {
        let widths: Vec<(Uuid, f64)> =
            Self::active_sketch(cx).map_or_default(|(step_id, sketch)| {
                let step = Self::step(cx, step_id);
                let offsets = sketch.patterns.iter().filter_map(|(id, _)| {
                    let ruler = modeling_workspace::viewport::ruler::of_offset(&sketch, *id)?;
                    let text = Self::offset_pill_text(cx, step.as_ref(), *id, &ruler);
                    Some((*id, dimension_layout::pill_width(&text)))
                });
                sketch
                    .constraints
                    .iter()
                    .filter_map(|(id, constraint)| {
                        let ruler = modeling_workspace::viewport::ruler::of_stored(
                            &sketch, *id, constraint,
                        )?;
                        let text =
                            Self::dimension_pill_text(cx, step.as_ref(), &sketch, *id, &ruler);
                        Some((*id, dimension_layout::pill_width(&text)))
                    })
                    .chain(offsets)
                    .collect()
            });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.dimension_widths = widths);
    }

    /// Flips the construction flag of every selected sketch entity.
    pub(crate) fn toggle_construction(&mut self, cx: &mut Cx<'_>) {
        let Some((step_id, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let selection = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.sketch_selection.clone());
        self.notify_copies(&sketch, &selection);
        let changes: Vec<SketchChange> = selection
            .iter()
            .filter_map(|pick| match pick {
                SketchPick::Entity(id) if axis_line(*id).is_some() => None,
                SketchPick::Entity(id) => Some(SketchChange::SetConstruction {
                    id: *id,
                    construction: !sketch.construction.contains(id),
                }),
                SketchPick::Point(_) => None,
            })
            .collect();
        if changes.is_empty() {
            self.construction_armed = !self.construction_armed;
        }
        Self::edit_sketch(cx, step_id, changes);
    }

    /// Projects the model edges and faces clicked with the Project tool. Runs after every message.
    pub(crate) fn apply_projections(&mut self, cx: &mut Cx<'_>) {
        let picks = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox.take(|request| match request {
                    ViewRequest::Projection(pick) => Some(pick.clone()),
                    _ => None,
                })
            })
            .unwrap_or_default();
        let Some((step_id, sketch)) = Self::active_sketch(&cx.read()).filter(|_| !picks.is_empty())
        else {
            return;
        };
        let built = Self::model_in_view(&cx.read());
        let mut names: Vec<TopoName> = sketch
            .entities
            .iter()
            .filter_map(|(_, e)| match e {
                SketchEntity::Projected { reference } => Some(reference.name.clone()),
                _ => None,
            })
            .collect();
        let mut changes = Vec::new();
        for pick in picks {
            let reference = pick.reference();
            let edges = match pick.kind {
                SubshapeKind::Face => built.face_edge_refs(&reference),
                _ => vec![reference],
            };
            if let Some(message) = edges
                .iter()
                .find_map(|edge| built.projection_error(edge, step_id))
            {
                self.notify(message.to_string());
                continue;
            }
            for edge in edges {
                if names.contains(&edge.name) {
                    continue;
                }
                names.push(edge.name.clone());
                changes.push(SketchChange::AddEntity {
                    id: Uuid::new_v4(),
                    entity: SketchEntity::Projected {
                        reference: Box::new(edge),
                    },
                });
            }
        }
        Self::edit_sketch(cx, step_id, changes);
    }

    /// Sketch `step_id` as stored when the viewport last walked it, and as walked.
    fn walked_sketch(cx: &ViewCx<'_>, step_id: Uuid) -> Option<(Sketch, Sketch)> {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.walked_sketches
                    .iter()
                    .find(|(id, _, _)| *id == step_id)
                    .map(|(_, stored, walked)| (stored.clone(), walked.clone()))
            })
            .flatten()
    }

    /// `stored` as the viewport shows it, as walked when the walk solves it.
    pub(crate) fn shown_sketch(cx: &ViewCx<'_>, step_id: Uuid, stored: Sketch) -> Sketch {
        match Self::walked_sketch(cx, step_id) {
            Some((built_from, walked)) if built_from == stored => walked,
            Some((_, walked)) => stored.with_projections(&walked),
            None => stored,
        }
    }

    /// Applies sketch changes plus the solver's `MovePoint`s as one undo step of the draft.
    pub(crate) fn edit_sketch(cx: &mut Cx<'_>, step_id: Uuid, changes: Vec<SketchChange>) {
        Self::solve_edit(cx, step_id, changes, false);
    }

    /// Like [`Self::edit_sketch`], unless the solved sketch collapses a curve or closed loop, which it returns instead of editing.
    pub(crate) fn edit_sketch_keeping_shape(
        cx: &mut Cx<'_>,
        step_id: Uuid,
        changes: Vec<SketchChange>,
    ) -> Option<Collapse> {
        Self::solve_edit(cx, step_id, changes, true)
    }

    fn solve_edit(
        cx: &mut Cx<'_>,
        step_id: Uuid,
        changes: Vec<SketchChange>,
        keep_shape: bool,
    ) -> Option<Collapse> {
        let Some(ModelingOperation::Sketch(mut sketch)) =
            Self::step(&cx.read(), step_id).map(|s| s.operation)
        else {
            return None;
        };
        if changes.is_empty() {
            return None;
        }
        let typed = changes.iter().any(|c| match c {
            SketchChange::SetConstraintValue { .. } => true,
            SketchChange::AddConstraint { constraint, .. } => {
                constraint_value(constraint).is_some()
            }
            _ => false,
        });
        let walked = Self::walked_sketch(&cx.read(), step_id);
        // Solve from where the walk moved the geometry to follow the model and parameters, as shown.
        let followed = walked
            .as_ref()
            .filter(|(built_from, _)| *built_from == sketch)
            .map_or_default(|(_, walked)| followed_changes(&sketch, walked));
        for change in &followed {
            sketch.apply_change(change.clone());
        }
        let shown = |sketch: &Sketch| {
            walked.as_ref().map_or_else(
                || sketch.clone(),
                |(_, walked)| sketch.with_projections(walked),
            )
        };
        let before = shown(&sketch);
        for change in &changes {
            sketch.apply_change(change.clone());
        }
        let changes: Vec<SketchChange> = followed.into_iter().chain(changes).collect();
        let solving = shown(&sketch);
        let moves = if typed {
            typed_moves(&solving)
        } else if changes
            .iter()
            .any(|c| matches!(c, SketchChange::SetPolygon { .. }))
        {
            polygon_moves(&solving)
        } else {
            converged_moves(&solving)
        };
        if keep_shape {
            let mut solved = solving;
            for change in &moves {
                solved.apply_change(change.clone());
            }
            if let Some(collapse) = solved.new_collapse(&before) {
                return Some(collapse);
            }
        }
        let to_draft = Self::drafting(&cx.read(), step_id);
        Self::commit(cx, |data, cb| {
            if to_draft {
                data.apply_session(SessionChange::CheckpointDraft, cb);
            }
            for change in changes.into_iter().chain(moves) {
                crate::part::draft::record_edit(
                    data,
                    cb,
                    to_draft,
                    ModelingTransaction::Edit {
                        step_id,
                        change: ModelingChange::Sketch(change),
                    },
                );
            }
        });
        None
    }

    fn edit_active_sketch(cx: &mut Cx<'_>, change: SketchChange) {
        if let Some((step_id, _)) = Self::active_sketch(&cx.read()) {
            Self::edit_sketch(cx, step_id, vec![change]);
        }
    }

    /// The Draw, Modify, and Constrain groups shown in the header while sketching.
    pub(crate) fn sketch_toolbar(
        &self,
        cx: &ViewCx<'_>,
        active_tool: SketchTool,
    ) -> Vec<icara::ToolGroup<Message>> {
        use icara::{Icon, Tool, ToolGroup};

        let locked = self.locked_tool.filter(|t| *t == active_tool);
        let tool = |glyph, label, key, tool: SketchTool| {
            Tool::new(
                glyph,
                label,
                active_tool == tool,
                Some(Message::Sketch(SketchMessage::ToolButton(tool))),
            )
            .locked(locked == Some(tool))
            .key(key)
        };
        let mut draw = vec![
            crate::toolbar::select_tool(
                active_tool == SketchTool::Select,
                Some(Message::Select),
                Some(Message::Analysis(
                    crate::analysis::AnalysisMessage::BoxSelect,
                )),
                crate::box_select::waiting(cx.viewport),
            ),
            tool(Icon::Line, "Line", "L", SketchTool::Line),
        ];
        let mut families = cx.shared.draw_variants.buttons(active_tool, locked);
        let polygon = families.split_off(3);
        draw.extend(families);
        let slot = Tool::new(
            Icon::Slot,
            "Slot",
            active_tool == SketchTool::Slot,
            Some(Message::Sketch(SketchMessage::ToolButton(SketchTool::Slot))),
        )
        .locked(locked == Some(SketchTool::Slot))
        .search_names(&["obround", "oblong"])
        .tip(Some("Center-to-center slot"));
        draw.push(slot);
        draw.extend(polygon);
        draw.push(tool(Icon::Point, "Point", "N", SketchTool::Point));
        let draw = ToolGroup::new("Draw", draw).pinned();
        let modify = ToolGroup::new(
            "Modify",
            vec![
                tool(Icon::Trim, "Trim", "T", SketchTool::Trim),
                tool(Icon::Extend, "Extend", "E", SketchTool::Extend),
                Self::pattern_tool(cx, crate::part::sketch_patterns::PatternType::Offset),
                Tool::new(
                    Icon::Construction,
                    "Construction",
                    false,
                    Some(Message::Sketch(SketchMessage::ToggleConstruction)),
                )
                .pressed(self.construction_armed)
                .key("X")
                .search_names(&["centerline"]),
                tool(Icon::Project, "Project", "P", SketchTool::Project)
                    .search_names(&["include", "convert entities", "use"])
                    .tip(Some("Project model edges into this sketch")),
            ]
            .into_iter()
            .chain(Self::fillet_tools(cx))
            .collect(),
        );
        let mut groups = vec![draw, modify, Self::pattern_group(cx)];
        groups.extend(
            Self::active_sketch(cx).map(|(_, sketch)| Self::constrain_group(cx, &sketch, locked)),
        );
        groups
    }

    /// The sketch tools of the strip on the suggestion bar, none outside sketch mode or without the bar.
    pub(crate) fn tool_strip(&self, cx: &ViewCx<'_>) -> Vec<icara::Tool<Message>> {
        let session = Self::session(cx);
        if session.active_sketch.is_none() || !self.bar_shown(cx) {
            return Vec::new();
        }
        let mut groups = self
            .sketch_toolbar(cx, session.active_tool)
            .into_iter()
            .map(|group| group.tools);
        let (Some(mut draw), Some(modify), Some(pattern)) =
            (groups.next(), groups.next(), groups.next())
        else {
            return Vec::new();
        };
        let dimension = groups.next().and_then(|constrain| {
            constrain
                .into_iter()
                .find(|tool| tool.label == constrain::name(ConstraintKind::Dimension))
        });
        let point = draw.pop();
        let polygon = draw.pop();
        let slot = draw.pop();
        if let Some(select) = draw.first_mut() {
            select.variants.clear();
        }
        draw.into_iter()
            .chain(dimension)
            .chain(slot)
            .chain(polygon)
            .chain(point)
            .chain(modify)
            .chain(pattern)
            .collect()
    }

    /// A press on `tool`'s button: a second press within a double tap locks it armed, a first
    /// one arms it or, armed already, disarms it.
    fn press_tool(&mut self, cx: &mut Cx<'_>, tool: SketchTool) {
        let now = iced::time::Instant::now();
        let double = self.tool_press.is_some_and(|(pressed, at)| {
            pressed == tool
                && now.duration_since(at) < modeling_workspace::viewport::gesture::DOUBLE_TAP
        });
        self.tool_press = (!double).then_some((tool, now));
        let armed = Self::session(&cx.read()).active_tool;
        if double {
            if armed != tool {
                if matches!(tool, SketchTool::Constrain(_)) {
                    Self::set_sketch_picks(&cx.read(), vec![], vec![]);
                }
                Self::remember_variant(cx, tool);
                Self::commit_session(cx, SessionChange::SetTool(tool));
            }
            self.locked_tool = Some(tool);
            return;
        }
        self.locked_tool = None;
        match tool {
            SketchTool::Constrain(kind) => self.press_constraint(cx, kind),
            _ if armed == tool => {
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
            }
            _ => {
                Self::remember_variant(cx, tool);
                Self::commit_session(cx, SessionChange::SetTool(tool));
            }
        }
    }

    /// Ends a running line chain, `false` when none runs.
    pub(crate) fn end_line_chain(cx: &ViewCx<'_>) -> bool {
        Self::session(cx).active_tool == SketchTool::Line
            && cx
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.tool_state.end_chain())
                .unwrap_or(false)
    }

    /// The check dot on the last point of a running line chain, which a click or tap ends it on.
    pub(crate) fn chain_end_mark<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        use iced::widget::container;
        use modeling_workspace::viewport::sketch_mode::CHECK_DOT_RADIUS;

        let end = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .tool_state
            .chain_end()?;
        let at = Self::sketch_to_screen(cx, end)?;
        let dot = container(icara::icon(icara::Icon::Check, 14.0, icara::theme::INK))
            .center(2.0 * CHECK_DOT_RADIUS)
            .style(|_theme| container::Style {
                background: Some(icara::theme::PANEL.into()),
                border: iced::Border {
                    color: icara::theme::OUTLINE,
                    width: 1.2,
                    radius: CHECK_DOT_RADIUS.into(),
                },
                ..container::Style::default()
            });
        Some(
            container(dot)
                .padding(iced::Padding {
                    top: at.y - CHECK_DOT_RADIUS,
                    left: at.x - CHECK_DOT_RADIUS,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }

    /// Makes `tool` the variant its Draw button runs, for the user.
    fn remember_variant(cx: &mut Cx<'_>, tool: SketchTool) {
        if !cx.shared.draw_variants.remember(tool) {
            return;
        }
        let root = crate::ui::library::projects_root();
        if let Err(e) = crate::ui::library::set_draw_variants(&root, cx.shared.draw_variants) {
            cx.request(workspace::Request::FileError(format!(
                "Saving the drawing tool choice failed. {e}"
            )));
        }
    }

    /// Opens a committed sketch as a draft in sketch mode, ending any pick aimed at another step.
    pub(crate) fn enter_sketch(&mut self, cx: &mut Cx<'_>, step_id: Uuid) {
        if Self::draft(&cx.read()).is_some() {
            return;
        }
        let Some(step) = Self::steps(&cx.read())
            .into_iter()
            .find(|s| s.id == step_id)
        else {
            return;
        };
        self.open_edit_draft(cx, step);
        Self::commit_session(cx, SessionChange::EnterSketch(step_id));
    }

    pub(crate) fn delete_selection(&mut self, cx: &mut Cx<'_>) {
        self.hover_glyph(&cx.read(), None);
        let Some((step_id, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let mut picks = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.sketch_selection)
            })
            .unwrap_or_default();
        self.notify_copies(&sketch, &picks);
        self.notify_deleted_polygon(&sketch, &picks);
        let mut fillets = Self::fillet_deletes(&sketch, &mut picks);
        let glyph = self
            .selected_constraint
            .take()
            .filter(|id| !self.refuse_fillet_dimension(&sketch, *id))
            .map(|id| glyph_delete(&sketch, id));
        let glyph = match glyph {
            Some(change @ SketchChange::DeleteFillet { .. }) => {
                if !fillets.contains(&change) {
                    fillets.push(change);
                }
                None
            }
            other => other,
        };
        self.name_fillet_drops(cx, step_id, &sketch, &fillets);
        let changes: Vec<SketchChange> = glyph
            .into_iter()
            .chain(fillets)
            .chain(modeling_workspace::viewport::sketch_mode::delete_changes(
                &sketch, &picks,
            ))
            .collect();
        let mut deleted = sketch.clone();
        for change in &changes {
            deleted.apply_change(change.clone());
        }
        if deleted != sketch {
            Self::edit_sketch(cx, step_id, changes);
        }
    }

    /// Sketch mode messages: entering a sketch, its tools, the ruler and the constraint glyphs.
    pub(crate) fn update_sketch(
        &mut self,
        cx: &mut Cx<'_>,
        message: &SketchMessage,
    ) -> iced::Task<Message> {
        match message {
            SketchMessage::ToggleConstruction => self.toggle_construction(cx),
            SketchMessage::CommitSketchOffset => self.commit_sketch_offset(cx),
            SketchMessage::ConvertRuler => return self.convert_ruler(cx),
            SketchMessage::DeleteLostProjections(entities) => {
                if let Some((step_id, sketch)) = Self::active_sketch(&cx.read()) {
                    let picks: Vec<SketchPick> =
                        entities.iter().copied().map(SketchPick::Entity).collect();
                    let changes =
                        modeling_workspace::viewport::sketch_mode::delete_changes(&sketch, &picks);
                    Self::edit_sketch(cx, step_id, changes);
                }
            }
            SketchMessage::HoverGlyph(id) => self.hover_glyph(&cx.read(), *id),
            SketchMessage::ShowConstraints(show) => Self::set_show_constraints(cx, *show),
            SketchMessage::SketchSlice(slice) => cx.shared.sketch_slice = *slice,
            SketchMessage::Snap(snap) => cx.shared.snap_off = !*snap,
            SketchMessage::ToggleShowConstraints => {
                if Self::session(&cx.read()).active_sketch.is_some() {
                    Self::set_show_constraints(cx, !cx.shared.show_constraints);
                }
            }
            SketchMessage::ToggleShowFree => Self::toggle_show_free(&cx.read()),
            SketchMessage::CommitRuler => self.commit_ruler(cx, true),
            SketchMessage::ChangeSketchPlane => {
                cx.request(workspace::Request::HideDialogPopover);
                if self.plane_pick.is_none() {
                    self.start_plane_pick(cx, sketch_plane::PlanePick::Change);
                }
            }
            SketchMessage::SetTool(tool) => {
                self.locked_tool = None;
                Self::remember_variant(cx, *tool);
                Self::commit_session(cx, SessionChange::SetTool(*tool));
            }
            SketchMessage::ToolButton(tool) => self.press_tool(cx, *tool),
            SketchMessage::ToolKey(tool) => {
                if Self::session(&cx.read()).active_sketch.is_some() {
                    self.locked_tool = None;
                    let tool = cx.shared.draw_variants.resolve(*tool);
                    Self::commit_session(cx, SessionChange::SetTool(tool));
                }
            }
            SketchMessage::DeleteSelection => self.delete_selection(cx),
            SketchMessage::Done => {
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
            }
        }
        iced::Task::none()
    }
}

/// Deletes the constraint, pattern or fillet a glyph stands for.
fn glyph_delete(sketch: &Sketch, id: Uuid) -> SketchChange {
    if sketch.pattern(id).is_some() {
        SketchChange::DeletePattern { id }
    } else if sketch.fillet(id).is_some() {
        SketchChange::DeleteFillet { id }
    } else {
        SketchChange::DeleteConstraint { id }
    }
}

/// Changes taking the stored patterns, points, circles and dimension values of `stored` to where `walked` has them.
fn followed_changes(stored: &Sketch, walked: &Sketch) -> Vec<SketchChange> {
    // Copies are placed from their sources, so they need no changes of their own.
    let copies: std::collections::HashSet<Uuid> = walked
        .pattern_copies()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let positions: std::collections::HashMap<Uuid, modeling_module::operation::sketch::Point2D> =
        walked.points.iter().map(|(id, p)| (*id, p.pos)).collect();
    let moves = stored.points.iter().filter_map(|(id, p)| {
        let w = positions.get(id).filter(|_| !copies.contains(id))?;
        ((p.pos.x - w.x).hypot(p.pos.y - w.y) > 1e-12)
            .then_some(SketchChange::MovePoint { id: *id, pos: *w })
    });
    let radii = stored.entities.iter().filter_map(|(id, e)| {
        let (
            SketchEntity::Circle { radius: r, .. },
            Some((_, SketchEntity::Circle { radius, .. })),
        ) = (
            e,
            walked
                .entities
                .iter()
                .find(|(i, _)| i == id && !copies.contains(id)),
        )
        else {
            return None;
        };
        ((r - radius).abs() > 1e-12).then_some(SketchChange::SetCircleRadius {
            id: *id,
            radius: *radius,
        })
    });
    let values = stored.constraints.iter().filter_map(|(id, c)| {
        let (_, w) = walked.constraints.iter().find(|(i, _)| i == id)?;
        let value = match w {
            SketchConstraint::Distance { value, .. }
            | SketchConstraint::PointLineDistance { value, .. }
            | SketchConstraint::Radius { value, .. } => *value,
            SketchConstraint::Angle { radians, .. } => *radians,
            _ => return None,
        };
        (c != w).then_some(SketchChange::SetConstraintValue { id: *id, value })
    });
    let patterns = stored.patterns.iter().filter_map(|(id, p)| {
        let (_, w) = walked.patterns.iter().find(|(i, _)| i == id)?;
        (p != w).then(|| SketchChange::SetPattern {
            id: *id,
            pattern: w.clone(),
        })
    });
    patterns.chain(moves).chain(radii).chain(values).collect()
}
