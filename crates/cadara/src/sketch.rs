//! Sketch editing: constraints, dimensions, and the sketch toolbar and panel.

use crate::dimension::measure_label;
use crate::{App, Message};
use modeling_module::operation::sketch::{Sketch, SketchChange, SketchEntity};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::operation::Operation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_module::topo::name::{RefSelector, SubshapeKind, TopoName, TopoRef};
use modeling_workspace::viewport::ruler::Ruler;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use sketch_solver::SolveStatus;
use uuid::Uuid;

impl App {
    /// Constraint and dimension editing messages.
    pub(crate) fn update_constraints(&mut self, message: &Message) {
        match message {
            Message::ConstraintButton(kind) => self.press_constraint(*kind),
            Message::SelectConstraint(id) => {
                self.selected_constraint = (self.selected_constraint != Some(*id)).then_some(*id);
            }
            Message::DeleteConstraint | Message::DeleteDimension => {
                self.hover_glyph(None);
                let id = if matches!(message, Message::DeleteConstraint) {
                    self.selected_constraint.take()
                } else {
                    let existing = self.dimension_edit.as_ref().and_then(|e| e.existing);
                    self.drop_ruler_edit();
                    existing
                };
                if let Some(id) = id {
                    self.edit_active_sketch(SketchChange::DeleteConstraint { id });
                }
            }
            _ => {}
        }
    }

    /// Screen-anchored dimension values of the active sketch: id, text with unit, and position.
    pub(crate) fn dimension_labels(&self) -> Vec<(Uuid, String, iced::Point)> {
        let Some((_, sketch)) = self.active_sketch() else {
            return vec![];
        };
        sketch
            .constraints
            .iter()
            .filter_map(|(id, constraint)| {
                let ruler = Ruler::of(&sketch, constraint)?;
                let placed = sketch.dimension_label(*id).map(|at| ruler.placed_at(at));
                let at = self.dimension_anchor(&ruler, placed)?;
                Some((*id, measure_label(ruler.measure, ruler.value), at))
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
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.sketch_selection)
            .unwrap_or_default();
        let changes: Vec<SketchChange> = selection
            .iter()
            .filter_map(|pick| match pick {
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
        self.edit_sketch(step_id, changes);
    }

    /// Projects the model edges and faces clicked with the Project tool. Runs every tick.
    pub(crate) fn apply_projections(&mut self) {
        let picks = self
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
            let reference = TopoRef {
                name: pick.name,
                selector: RefSelector::Single,
                fingerprint: pick.fingerprint,
                adjacency: vec![],
            };
            let edges = match pick.kind {
                SubshapeKind::Face => built.face_edge_refs(&reference),
                _ => vec![reference],
            };
            if let Some(message) = edges
                .iter()
                .find_map(|edge| built.projection_error(edge, step_id))
            {
                self.notify(message.into());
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
            .open_data_by_id::<modeling_module::ModelingModule>(self.data_uuid)
            .expect("the open document holds its modeling data")
            .persistent
            .build_session_with(
                self.session(),
                &modeling_workspace::inserts::ProjectInserts::of_view(
                    &self.project_view,
                    self.document_id,
                ),
            )
    }

    /// Sketch `step_id` as stored when the viewport last walked it, and as walked.
    fn walked_sketch(&self, step_id: Uuid) -> Option<(Sketch, Sketch)> {
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.walked_sketches
                    .iter()
                    .find(|(id, _, _)| *id == step_id)
                    .map(|(_, stored, walked)| (stored.clone(), walked.clone()))
            })
            .flatten()
    }

    /// `stored` as the viewport shows it, with projected edges resolved.
    pub(crate) fn shown_sketch(&self, step_id: Uuid, stored: Sketch) -> Sketch {
        if !stored.has_projections() {
            return stored;
        }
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
        let walked = self
            .walked_sketch(step_id)
            .filter(|_| sketch.has_projections());
        // Solve from where the walk moved the geometry to follow the model, as shown.
        let followed = walked
            .as_ref()
            .filter(|(built_from, _)| *built_from == sketch)
            .map(|(_, walked)| followed_moves(&sketch, walked))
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
                crate::draft::record_edit(
                    data,
                    cb,
                    to_draft,
                    ModelingTransaction::EditSketch { step_id, change },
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
    pub(crate) fn sketch_toolbar(&self, active_tool: SketchTool) -> iced::Element<'_, Message> {
        use iced::widget::row;

        let tool = |glyph, label, tool: SketchTool| {
            let next = if active_tool == tool {
                SketchTool::Select
            } else {
                tool
            };
            icara::labeled_button(
                glyph,
                label,
                active_tool == tool,
                Some(Message::SetTool(next)),
            )
        };
        let draw = icara::captioned_group(
            "Draw",
            row![
                tool("\u{2571}", "Line", SketchTool::Line),
                tool("\u{25ad}", "Rect", SketchTool::Rectangle),
                tool("\u{25ef}", "Circle", SketchTool::Circle),
                tool("\u{25e0}", "Arc", SketchTool::Arc),
            ]
            .spacing(3),
        );
        let modify = icara::captioned_group(
            "Modify",
            row![
                tool("\u{2702}", "Trim", SketchTool::Trim),
                tool("\u{21e2}", "Extend", SketchTool::Extend),
                icara::labeled_button(
                    "\u{254d}",
                    "Construction",
                    self.construction_armed,
                    Some(Message::ToggleConstruction)
                ),
                icara::with_tip(
                    tool("\u{21e9}", "Project", SketchTool::Project),
                    "Project model edges into this sketch"
                ),
            ]
            .spacing(3),
        );
        let constrain = self
            .active_sketch()
            .map(|(_, sketch)| self.constrain_group(&sketch));
        let mut groups = row![draw, modify].spacing(14);
        if let Some(constrain) = constrain {
            groups = groups.push(constrain);
        }
        groups.into()
    }
}

/// Solves the sketch and returns `MovePoint`s for the converged positions.
/// Moves taking the stored points and circles of `stored` to where `walked` has them.
fn followed_moves(stored: &Sketch, walked: &Sketch) -> Vec<SketchChange> {
    let moves = stored.points.iter().filter_map(|(id, p)| {
        let (_, w) = walked.points.iter().find(|(i, _)| i == id)?;
        ((p.pos.x - w.pos.x).hypot(p.pos.y - w.pos.y) > 1e-12).then_some(SketchChange::MovePoint {
            id: *id,
            pos: w.pos,
        })
    });
    let radii = stored.entities.iter().filter_map(|(id, e)| {
        let (
            SketchEntity::Circle { radius: r, .. },
            Some((_, SketchEntity::Circle { radius, .. })),
        ) = (e, walked.entities.iter().find(|(i, _)| i == id))
        else {
            return None;
        };
        ((r - radius).abs() > 1e-12).then_some(SketchChange::SetCircleRadius {
            id: *id,
            radius: *radius,
        })
    });
    moves.chain(radii).collect()
}

pub fn converged_moves(sketch: &Sketch) -> Vec<SketchChange> {
    let solved = solve_sketch(sketch, None);
    if solved.status != SolveStatus::Converged {
        return Vec::new();
    }
    let moves = solved
        .positions
        .into_iter()
        .filter(|(id, pos)| {
            sketch
                .points
                .iter()
                .find(|(i, _)| i == id)
                .is_some_and(|(_, p)| (p.pos.x - pos.x).hypot(p.pos.y - pos.y) > 1e-12)
        })
        .map(|(id, pos)| SketchChange::MovePoint { id, pos });
    let radii = solved
        .radii
        .into_iter()
        .filter(|(id, radius)| {
            sketch.entities.iter().any(|(i, e)| {
                i == id
                    && matches!(e, SketchEntity::Circle { radius: r, .. } if (r - radius).abs() > 1e-12)
            })
        })
        .map(|(id, radius)| SketchChange::SetCircleRadius { id, radius });
    moves.chain(radii).collect()
}
