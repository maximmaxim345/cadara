//! Sketch editing: constraints, dimensions, and the sketch toolbar and panel.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use std::sync::Arc;
use workspace::Read;

use crate::constraint_tool::ConstraintMessage;
use crate::sketch_plane;
use crate::toolbar::OPEN_STEP_TIP;

use modeling_module::operation::sketch::{axis_line, Sketch, SketchChange, SketchEntity};
use modeling_module::operation::sketch_collapse::Collapse;
use modeling_module::operation::sketch_commit::{self, EditError};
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
    HoverGlyph(Uuid),
    /// The cursor left this glyph, perhaps after it entered the next one.
    LeaveGlyph(Uuid),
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
    /// Adds a point to the selected spline.
    AddSplinePoint,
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
                    self.delete_from_sketch(
                        cx,
                        step_id,
                        &sketch,
                        vec![],
                        Some(id),
                        "the selection",
                    );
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
        let input = crate::numbers::Input::Dimension(id);
        if sketch.is_driven(id) {
            format!("({label})")
        } else if step.is_some_and(|step| step.formula(&input).is_some()) {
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
        let input = crate::numbers::Input::SketchPattern {
            pattern: id,
            value: modeling_module::operation::sketch_pattern::PatternValue::Distance,
        };
        if step.is_some_and(|step| step.formula(&input).is_some()) {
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
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.dimension_widths = widths;
            });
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
            .map_or_default(|s| s.tools.sketch_selection.clone());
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
        let Some((step_id, _)) = Self::active_sketch(&cx.read()).filter(|_| !picks.is_empty())
        else {
            return;
        };
        let built = Self::model_in_view(&cx.read());
        // The sketch as shown holds the curves its projections resolved to, only the stored one names their edges.
        let stored = Self::step(&cx.read(), step_id);
        let mut names: Vec<TopoName> = stored
            .iter()
            .filter_map(|step| match &step.operation {
                ModelingOperation::Sketch(sketch) => Some(&sketch.entities),
                _ => None,
            })
            .flatten()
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
                        reference: Arc::new(edge),
                    },
                });
            }
        }
        Self::edit_sketch(cx, step_id, changes);
    }

    /// What `read` makes of sketch `step_id` as stored when the viewport last walked it, and as walked.
    fn walked_sketch<R>(
        cx: &ViewCx<'_>,
        step_id: Uuid,
        read: impl FnOnce(&Sketch, &Sketch) -> R,
    ) -> Option<R> {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools
                    .walked_sketches
                    .iter()
                    .find(|(id, _, _)| *id == step_id)
                    .map(|(_, stored, walked)| read(stored, walked))
            })
            .flatten()
    }

    /// `stored` as the viewport shows it, as walked when the walk solves it.
    pub(crate) fn shown_sketch(cx: &ViewCx<'_>, step_id: Uuid, stored: &Sketch) -> Sketch {
        Self::walked_sketch(cx, step_id, |built_from, walked| {
            if built_from == stored {
                walked.clone()
            } else {
                stored.with_projections(walked)
            }
        })
        .unwrap_or_else(|| stored.clone())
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
        mut changes: Vec<SketchChange>,
        keep_shape: bool,
    ) -> Option<Collapse> {
        let step = Self::step(&cx.read(), step_id)?;
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            return None;
        };
        if changes.is_empty() {
            return None;
        }
        let shown = Self::model_in_view(&cx.read());
        let place = shown.placing();
        for change in &mut changes {
            if let SketchChange::AddEntity {
                entity: SketchEntity::Projected { reference },
                ..
            } = change
            {
                if let Some(placed) = place(reference) {
                    *reference = Arc::new(placed);
                }
            }
        }
        let walked = Self::walked_sketch(&cx.read(), step_id, |built_from, walked| {
            (built_from.clone(), walked.clone())
        });
        let walked = walked
            .as_ref()
            .map(|(built_from, walked)| (built_from, walked));
        let changes = match sketch_commit::solve_edit(sketch, walked, changes, keep_shape) {
            Ok(changes) => changes,
            Err(EditError::Collapses(collapse)) => return Some(collapse),
            Err(EditError::MissingPoint) => return None,
        };
        let halved = step.halved_by(&changes);
        let to_draft = Self::drafting(&cx.read(), step_id);
        Self::commit(cx, |data, cb| {
            if to_draft {
                data.apply_session(SessionChange::CheckpointDraft, cb);
            }
            let edits = changes.into_iter().map(|change| ModelingTransaction::Edit {
                step_id,
                change: ModelingChange::Sketch(change),
            });
            let halved =
                halved
                    .into_iter()
                    .map(|(input, expression)| ModelingTransaction::SetExpression {
                        step_id,
                        input,
                        expression: Some(expression),
                        settled: None,
                    });
            crate::draft::record_edits(data, cb, to_draft, edits.chain(halved).collect());
        });
        None
    }

    /// The Draw, Modify, and Constrain groups shown in the header while sketching.
    #[allow(clippy::too_many_lines)]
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
            workspace_kit::box_select::select_tool(
                active_tool == SketchTool::Select,
                Some(Message::Select),
                Some(Message::Analysis(
                    workspace_kit::analysis::AnalysisMessage::BoxSelect,
                )),
                workspace_kit::box_select::waiting(cx.viewport),
            ),
            tool(Icon::Line, "Line", "L", SketchTool::Line),
        ];
        let mut families = crate::draw_tools::buttons(cx.shared.draw_variants, active_tool, locked);
        let polygon = families.split_off(3);
        draw.extend(families);
        draw.push(
            Tool::new(
                Icon::Spline,
                "Spline",
                active_tool == SketchTool::Spline,
                Some(Message::Sketch(SketchMessage::ToolButton(
                    SketchTool::Spline,
                ))),
            )
            .locked(locked == Some(SketchTool::Spline))
            .search_names(&["curve", "bezier", "fit point"])
            .tip(Some("A smooth curve through the points you click")),
        );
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
        draw.push(
            Tool::new(
                Icon::Text,
                "Text",
                active_tool == SketchTool::Text,
                Some(Message::Sketch(SketchMessage::ToolButton(SketchTool::Text))),
            )
            .search_names(&["label", "letters", "engrave", "font"])
            .tip(Some("Letters on a line, to engrave or raise")),
        );
        let draw = ToolGroup::new("Draw", draw).narrows_last();
        let modify = ToolGroup::new(
            "Modify",
            vec![
                tool(Icon::Trim, "Trim", "T", SketchTool::Trim),
                tool(Icon::Extend, "Extend", "E", SketchTool::Extend),
                Self::pattern_tool(cx, crate::sketch_patterns::PatternType::Offset),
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
            .chain([Self::transform_tool(cx), self.drawing_tool(cx)])
            .collect(),
        );
        let mut groups = vec![draw, modify, Self::pattern_group(cx)];
        groups.extend(
            Self::active_sketch(cx).map(|(_, sketch)| Self::constrain_group(cx, &sketch, locked)),
        );
        if self.open_drawing().is_some() {
            for tool in groups.iter_mut().flat_map(|group| &mut group.tools) {
                tool.on_press = None;
                tool.tip = Some(OPEN_STEP_TIP.into());
            }
        }
        // Cancel in the dialog takes back everything done since it opened.
        if Self::sketch_dialog_open(cx) {
            for tool in groups.iter_mut().flat_map(|group| &mut group.tools) {
                if matches!(tool.on_press, Some(Message::Sketch(_))) {
                    tool.on_press = None;
                    tool.fit = icara::Fit::Invalid;
                    tool.tip = Some(OPEN_STEP_TIP.into());
                    tool.variants = std::mem::take(&mut tool.variants)
                        .into_iter()
                        .map(icara::MenuItem::greyed)
                        .collect();
                }
            }
        }
        groups
    }

    /// Whether a dialog of the sketch is open: a pattern, an offset, a fillet, a chamfer, a polygon, a move or a text.
    pub(crate) fn sketch_dialog_open(cx: &ViewCx<'_>) -> bool {
        Self::pattern_draft(cx).is_some()
            || Self::fillet_draft(cx).is_some()
            || Self::polygon_draft(cx).is_some()
            || Self::transform_draft(cx).is_some()
            || Self::text_draft(cx).is_some()
    }

    /// Whether an open dialog takes back what else changes the sketch, with its Cancel or its next choice.
    pub(crate) fn sketch_held(&self, cx: &ViewCx<'_>) -> bool {
        self.open_drawing().is_some() || Self::sketch_dialog_open(cx)
    }

    /// Finishes what edits the sketch before a dialog of it opens: the open value field and the
    /// active tool with the shape it was drawing. The selection stays to seed the dialog. `false`
    /// when the field holds text it can't read and stays open instead.
    pub(crate) fn clear_for_dialog(&mut self, cx: &mut Cx<'_>) -> bool {
        let (selection, picks) = Self::sketch_picks(&cx.read());
        if !self.finish_dimension_edit(cx) {
            return false;
        }
        self.selected_constraint = None;
        Self::set_sketch_picks(&cx.read(), selection, picks);
        if Self::session(&cx.read()).active_tool != SketchTool::Select {
            Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
        }
        true
    }

    /// Drops what the running tool starts from once the sketch no longer holds it, however it went.
    pub(crate) fn forget_missing_points(cx: &ViewCx<'_>) {
        let drawing = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| !s.tools.tool_state.pending.is_empty());
        if !drawing {
            return;
        }
        if let Some((_, sketch)) = Self::active_sketch(cx) {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.tools.tool_state.forget_missing(&sketch);
                });
        }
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
        let text = draw.pop();
        let point = draw.pop();
        let polygon = draw.pop();
        let slot = draw.pop();
        let spline = draw.pop();
        if let Some(select) = draw.first_mut() {
            select.variants.clear();
        }
        draw.into_iter()
            .chain(dimension)
            .chain(spline)
            .chain(slot)
            .chain(polygon)
            .chain(point)
            .chain(text)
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

    /// Ends a running chain of lines or a spline being drawn, `false` when none runs.
    pub(crate) fn end_line_chain(cx: &ViewCx<'_>) -> bool {
        modeling_workspace::viewport::sketch_mode::draws_chain(Self::session(cx).active_tool)
            && cx
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.tools.tool_state.end_chain()
                })
                .unwrap_or(false)
    }

    /// Adds a point to the one selected spline, where it was picked.
    fn add_spline_point(cx: &mut Cx<'_>) {
        let Some((step_id, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let picked = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| match s.tools.sketch_selection[..] {
                [SketchPick::Entity(id)] => {
                    let at = s.tools.spline_pick.filter(|(spline, _)| *spline == id);
                    Some((id, at.map(|(_, at)| at)))
                }
                _ => None,
            });
        let changes = picked.and_then(|(id, at)| {
            modeling_workspace::viewport::sketch_mode::spline_point_changes(&sketch, id, at)
        });
        // A second press goes on in the longest piece left.
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.tools.spline_pick = None);
        if let Some(changes) = changes {
            Self::edit_sketch(cx, step_id, changes);
        }
    }

    /// The check dot on the last point of a running line chain, which a click or tap ends it on.
    pub(crate) fn chain_end_mark<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let end = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .tools
            .tool_state
            .chain_end()?;
        let at = Self::sketch_to_screen(cx, end)?;
        let check = icara::icon(icara::Icon::Check, 14.0, icara::theme::INK);
        Some(Self::dot_at(at, check))
    }

    /// An outlined dot in the view around `at` with `content` in it.
    pub(crate) fn dot_at<'a>(
        at: iced::Point,
        content: impl Into<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::container;
        use modeling_workspace::viewport::sketch_mode::CHECK_DOT_RADIUS;

        let dot = container(content)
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
        container(dot)
            .padding(iced::Padding {
                top: (at.y - CHECK_DOT_RADIUS).max(0.0),
                left: (at.x - CHECK_DOT_RADIUS).max(0.0),
                right: 0.0,
                bottom: 0.0,
            })
            .into()
    }

    /// Makes `tool` the variant its Draw button runs, for the user.
    fn remember_variant(cx: &mut Cx<'_>, tool: SketchTool) {
        if !cx.shared.draw_variants.remember(tool) {
            return;
        }
        let root = storage::layout::projects_root();
        if let Err(e) =
            workspace_kit::ui::library::set_draw_variants(&root, cx.shared.draw_variants)
        {
            cx.request(workspace::Request::FileError(format!(
                "Saving the drawing tool choice failed. {e}"
            )));
        }
    }

    /// Opens a committed sketch as a draft in sketch mode, ending any pick aimed at another step.
    pub(crate) fn enter_sketch(&mut self, cx: &mut Cx<'_>, step_id: Uuid) {
        if cx.refuses(false) || Self::draft(&cx.read()).is_some() {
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
        let picks = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.tools.sketch_selection)
            })
            .unwrap_or_default();
        let glyph = self.selected_constraint.take();
        self.delete_from_sketch(cx, step_id, &sketch, picks.clone(), glyph, "the selection");
        if let Some((_, after)) = Self::active_sketch(&cx.read()) {
            self.notify_deleted_texts(&sketch, &after, &picks);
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
            SketchMessage::CommitSketchOffset => return self.commit_sketch_offset(cx),
            SketchMessage::ConvertRuler => return self.convert_ruler(cx),
            SketchMessage::DeleteLostProjections(entities) => {
                if let Some((step_id, sketch)) = Self::active_sketch(&cx.read()) {
                    let picks: Vec<SketchPick> =
                        entities.iter().copied().map(SketchPick::Entity).collect();
                    self.delete_from_sketch(cx, step_id, &sketch, picks, None, "the lost edges");
                }
            }
            SketchMessage::HoverGlyph(id) => self.hover_glyph(&cx.read(), Some(*id)),
            SketchMessage::LeaveGlyph(id) if self.hovered_glyph == Some(*id) => {
                self.hover_glyph(&cx.read(), None);
            }
            SketchMessage::LeaveGlyph(_) => {}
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
            SketchMessage::AddSplinePoint => Self::add_spline_point(cx),
            SketchMessage::Done => {
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
            }
        }
        iced::Task::none()
    }
}

/// Deletes the constraint, pattern or fillet a glyph stands for.
pub fn glyph_delete(sketch: &Sketch, id: Uuid) -> SketchChange {
    if sketch.pattern(id).is_some() {
        SketchChange::DeletePattern { id }
    } else if sketch.fillet(id).is_some() {
        SketchChange::DeleteFillet { id }
    } else {
        sketch.constraint_removal(id)
    }
}
