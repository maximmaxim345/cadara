//! Sketch editing: constraints, dimensions, and the sketch toolbar and panel.

use crate::part::constraint_tool::ConstraintMessage;
use crate::part::sketch_plane;
use crate::{App, Message};
use modeling_module::operation::sketch::{
    axis_line, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use modeling_module::operation::sketch_solve::converged_moves;
use modeling_module::operation::Operation;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_module::topo::name::{SubshapeKind, TopoName};
use modeling_workspace::viewport::ruler;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

/// Sketch messages, see `App::update_sketch`.
#[derive(Debug, Clone)]
pub enum SketchMessage {
    EnterSketch(Uuid),
    SetTool(SketchTool),
    /// A tool's keyboard shortcut, ignored unless the sketch tools show.
    ToolKey(SketchTool),
    /// Opens the value field of the selection's ruler.
    ConvertRuler,
    HoverGlyph(Option<Uuid>),
    ShowConstraints(bool),
    SketchSlice(bool),
    /// Shift+C.
    ToggleShowConstraints,
    CommitRuler,
    /// Deletes the sketch selection while sketching.
    DeleteSelection,
    ToggleConstruction,
    /// Offers the planes in the view again for the drafted sketch.
    ChangeSketchPlane,
    CommitSketchOffset,
}

impl App {
    /// Constraint and dimension editing messages.
    pub(crate) fn update_constraints(
        &mut self,
        message: &ConstraintMessage,
    ) -> iced::Task<Message> {
        match message {
            ConstraintMessage::ConstraintButton(kind) => self.press_constraint(*kind),
            ConstraintMessage::SelectConstraint(id) => {
                self.doc.part.selected_constraint =
                    (self.doc.part.selected_constraint != Some(*id)).then_some(*id);
            }
            ConstraintMessage::DeleteConstraint | ConstraintMessage::DeleteDimension => {
                self.hover_glyph(None);
                let id = if matches!(message, ConstraintMessage::DeleteConstraint) {
                    self.doc.part.selected_constraint.take()
                } else {
                    let existing = self
                        .doc
                        .part
                        .dimension_edit
                        .as_ref()
                        .and_then(|e| e.existing);
                    self.drop_ruler_edit();
                    existing
                };
                if let (Some(id), Some((_, sketch))) = (id, self.active_sketch()) {
                    self.edit_active_sketch(glyph_delete(&sketch, id));
                }
            }
            ConstraintMessage::SelectDimension(id) => return self.edit_dimension(*id),
        }
        iced::Task::none()
    }

    /// Screen-anchored dimension values of the active sketch: id, text with
    /// unit, position, and whether the dimension is driven.
    pub(crate) fn dimension_labels(&self) -> Vec<(Uuid, String, iced::Point, bool)> {
        let Some((step_id, sketch)) = self.active_sketch() else {
            return vec![];
        };
        let step = self.step(step_id);
        let (preview, radii) = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| (s.drag_preview, s.drag_radii))
            .unwrap_or_default();
        sketch
            .constraints
            .iter()
            .filter_map(|(id, constraint)| {
                let ruler = ruler::of_dimension(&sketch, *id, constraint, &preview, &radii)?;
                let placed = sketch.dimension_label(*id).map(|at| ruler.placed_at(at));
                let at = self.dimension_anchor(&ruler, placed)?;
                let label = self.measure_label(ruler.measure, ruler.value);
                let driven = sketch.is_driven(*id);
                let label = match step.as_ref().and_then(|step| {
                    Self::input_parameter(step, crate::part::numbers::Input::Dimension(*id))
                }) {
                    _ if driven => format!("({label})"),
                    Some(name) => format!("{name} = {label}"),
                    None => label,
                };
                Some((*id, label, at, driven))
            })
            .collect()
    }

    /// Flips the construction flag of every selected sketch entity.
    pub(crate) fn toggle_construction(&mut self) {
        let Some((step_id, sketch)) = self.active_sketch().filter(|(id, _)| self.drafting(*id))
        else {
            return;
        };
        let selection = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.sketch_selection)
            .unwrap_or_default();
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
            self.doc.part.construction_armed = !self.doc.part.construction_armed;
        }
        self.edit_sketch(step_id, changes);
    }

    /// Projects the model edges and faces clicked with the Project tool. Runs after every message.
    pub(crate) fn apply_projections(&mut self) {
        let picks = self
            .doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.pending_projections)
            })
            .unwrap_or_default();
        let Some((step_id, sketch)) = self.active_sketch().filter(|_| !picks.is_empty()) else {
            return;
        };
        let built = self.build_session();
        let mut names: Vec<TopoName> = sketch
            .entities
            .iter()
            .filter_map(|(_, e)| match e {
                SketchEntity::ProjectedEdge { reference } => Some(reference.name.clone()),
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
                    entity: SketchEntity::ProjectedEdge {
                        reference: Box::new(edge),
                    },
                });
            }
        }
        self.edit_sketch(step_id, changes);
    }

    /// The model with the open draft, as the viewport shows it.
    pub(crate) fn build_session(&self) -> BuiltModel {
        self.project_view
            .open_data_by_id::<modeling_module::ModelingModule>(self.doc.data_uuid)
            .expect("the open document holds its modeling data")
            .persistent
            .build_session_with(
                self.session(),
                &modeling_workspace::inserts::ViewInputs::of_view(
                    &self.project_view,
                    self.doc.document_id,
                ),
            )
    }

    /// Sketch `step_id` as stored when the viewport last walked it, and as walked.
    fn walked_sketch(&self, step_id: Uuid) -> Option<(Sketch, Sketch)> {
        self.doc
            .viewport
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
    pub(crate) fn shown_sketch(&self, step_id: Uuid, stored: Sketch) -> Sketch {
        match self.walked_sketch(step_id) {
            Some((built_from, walked)) if built_from == stored => walked,
            Some((_, walked)) => stored.with_projections(&walked),
            None => stored,
        }
    }

    /// Applies sketch changes plus the solver's `MovePoint`s as one undo step of the draft.
    pub(crate) fn edit_sketch(&mut self, step_id: Uuid, changes: Vec<SketchChange>) {
        let Some(ModelingOperation::Sketch(mut sketch)) = self.step(step_id).map(|s| s.operation)
        else {
            return;
        };
        if changes.is_empty() {
            return;
        }
        let walked = self.walked_sketch(step_id);
        // Solve from where the walk moved the geometry to follow the model and parameters, as shown.
        let followed = walked
            .as_ref()
            .filter(|(built_from, _)| *built_from == sketch)
            .map(|(_, walked)| followed_changes(&sketch, walked))
            .unwrap_or_default();
        let changes: Vec<SketchChange> = followed.into_iter().chain(changes).collect();
        for change in &changes {
            sketch.apply_change(change.clone());
        }
        let moves = converged_moves(&walked.map_or_else(
            || sketch.clone(),
            |(_, walked)| sketch.with_projections(&walked),
        ));
        let to_draft = self.drafting(step_id);
        self.commit(|data, cb| {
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
    }

    fn edit_active_sketch(&mut self, change: SketchChange) {
        if let Some((step_id, _)) = self.active_sketch() {
            self.edit_sketch(step_id, vec![change]);
        }
    }

    /// The Draw, Modify, and Constrain groups shown in the header while sketching.
    pub(crate) fn sketch_toolbar(&self, active_tool: SketchTool) -> Vec<icara::ToolGroup<Message>> {
        use icara::{Tool, ToolGroup};

        let tool = |glyph, label, tool: SketchTool| {
            let next = if active_tool == tool {
                SketchTool::Select
            } else {
                tool
            };
            Tool::new(
                glyph,
                label,
                active_tool == tool,
                Some(Message::Sketch(SketchMessage::SetTool(next))),
            )
        };
        let draw = ToolGroup::new(
            "Draw",
            vec![
                tool("\u{2571}", "Line", SketchTool::Line),
                tool("\u{25ad}", "Rect", SketchTool::Rectangle),
                tool("\u{25ef}", "Circle", SketchTool::Circle),
                tool("\u{25e0}", "Arc", SketchTool::Arc),
            ],
        );
        let modify = ToolGroup::new(
            "Modify",
            vec![
                tool("\u{2702}", "Trim", SketchTool::Trim),
                tool("\u{21e2}", "Extend", SketchTool::Extend),
                Tool::new(
                    "\u{254d}",
                    "Construction",
                    self.doc.part.construction_armed,
                    Some(Message::Sketch(SketchMessage::ToggleConstruction)),
                ),
                tool("\u{21e9}", "Project", SketchTool::Project)
                    .tip(Some("Project model edges into this sketch")),
            ],
        );
        let mut groups = vec![draw, modify, self.pattern_group()];
        groups.extend(
            self.active_sketch()
                .map(|(_, sketch)| self.constrain_group(&sketch)),
        );
        groups
    }

    /// Opens a committed sketch as a draft in sketch mode, ending any pick aimed at another step.
    pub(crate) fn enter_sketch(&mut self, step_id: Uuid) {
        if self.draft().is_some() {
            return;
        }
        let Some(step) = self.steps().into_iter().find(|s| s.id == step_id) else {
            return;
        };
        self.open_edit_draft(step);
        self.commit_session(SessionChange::EnterSketch(step_id));
    }

    pub(crate) fn delete_selection(&mut self) {
        self.hover_glyph(None);
        let Some((step_id, sketch)) = self.active_sketch() else {
            return;
        };
        let picks = self
            .doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.sketch_selection)
            })
            .unwrap_or_default();
        self.notify_copies(&sketch, &picks);
        let changes: Vec<SketchChange> = self
            .doc
            .part
            .selected_constraint
            .take()
            .into_iter()
            .map(|id| glyph_delete(&sketch, id))
            .chain(modeling_workspace::viewport::sketch_mode::delete_changes(
                &sketch, &picks,
            ))
            .collect();
        self.edit_sketch(step_id, changes);
    }

    /// Sketch mode messages: entering a sketch, its tools, the ruler and the constraint glyphs.
    pub(crate) fn update_sketch(&mut self, message: &SketchMessage) -> iced::Task<Message> {
        match message {
            SketchMessage::EnterSketch(step_id) => self.enter_sketch(*step_id),
            SketchMessage::ToggleConstruction => self.toggle_construction(),
            SketchMessage::CommitSketchOffset => self.commit_sketch_offset(),
            SketchMessage::ConvertRuler => return self.convert_ruler(),
            SketchMessage::HoverGlyph(id) => self.hover_glyph(*id),
            SketchMessage::ShowConstraints(show) => self.set_show_constraints(*show),
            SketchMessage::SketchSlice(slice) => self.part_session.sketch_slice = *slice,
            SketchMessage::ToggleShowConstraints => {
                if self.session().active_sketch.is_some() {
                    self.set_show_constraints(!self.part_session.show_constraints);
                }
            }
            SketchMessage::CommitRuler => self.commit_ruler(true),
            SketchMessage::ChangeSketchPlane => {
                if self.doc.part.plane_pick.is_none() {
                    self.start_plane_pick(sketch_plane::PlanePick::Change);
                }
            }
            SketchMessage::SetTool(tool) => self.commit_session(SessionChange::SetTool(*tool)),
            SketchMessage::ToolKey(tool) => {
                if self.session().active_sketch.is_some() {
                    self.commit_session(SessionChange::SetTool(*tool));
                }
            }
            SketchMessage::DeleteSelection => self.delete_selection(),
        }
        iced::Task::none()
    }
}

/// Deletes the constraint or pattern a glyph stands for.
fn glyph_delete(sketch: &Sketch, id: Uuid) -> SketchChange {
    if sketch.pattern(id).is_some() {
        SketchChange::DeletePattern { id }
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
