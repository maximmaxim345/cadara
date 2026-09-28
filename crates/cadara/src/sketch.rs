//! Sketch editing: constraints, dimensions, and the sketch toolbar and panel.

use crate::dialogs::parse_length;
use crate::{App, Message};
use modeling_module::operation::sketch::{Sketch, SketchChange, SketchConstraint, SketchEntity};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::Operation;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::SketchTool;
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use sketch_solver::{ConstraintState, SolveStatus};
use uuid::Uuid;

impl App {
    /// Constraint and dimension editing messages.
    pub(crate) fn update_constraints(&mut self, message: Message) {
        match message {
            Message::AddConstraint(constraint) => {
                self.commit_sketch_change_with_resolve(SketchChange::AddConstraint {
                    id: Uuid::new_v4(),
                    constraint,
                });
            }
            Message::SelectDimension(id) => {
                self.selected_dimension = Some(id);
                self.dimension_input = self
                    .active_sketch()
                    .and_then(|(_, sketch)| dimension_value(&sketch, id))
                    .map(|v| format!("{v}"))
                    .unwrap_or_default();
            }
            Message::SelectConstraint(id) => {
                self.selected_constraint = (self.selected_constraint != Some(id)).then_some(id);
            }
            Message::DeleteConstraint | Message::DeleteDimension => {
                let id = if matches!(message, Message::DeleteConstraint) {
                    self.selected_constraint.take()
                } else {
                    self.selected_dimension.take()
                };
                if let Some(id) = id {
                    self.commit_sketch_change_with_resolve(SketchChange::DeleteConstraint { id });
                }
                self.selected_dimension = None;
            }
            Message::DimensionInput(text) => self.dimension_input = text,
            _ => {}
        }
    }

    /// Screen-anchored dimension labels of the active sketch: id, text,
    /// and the projected anchor position.
    pub(crate) fn dimension_labels(&self) -> Vec<(Uuid, String, iced::Point)> {
        let Some((_, sketch)) = self.active_sketch() else {
            return vec![];
        };
        let Some(state) = self.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let Some(frame) = state.last_sketch_frame.clone() else {
            return vec![];
        };
        let bounds = self.viewport.bounds();
        let point = |id: &Uuid| {
            sketch
                .points
                .iter()
                .find(|(i, _)| i == id)
                .map(|(_, p)| p.pos)
        };
        let mut out = Vec::new();
        for (id, constraint) in &sketch.constraints {
            let (anchor, label) = match constraint {
                SketchConstraint::Distance { a, b, value } => {
                    let (Some(a), Some(b)) = (point(a), point(b)) else {
                        continue;
                    };
                    (
                        modeling_module::operation::sketch::Point2D::new(
                            f64::midpoint(a.x, b.x),
                            f64::midpoint(a.y, b.y),
                        ),
                        format!("{value:.3}"),
                    )
                }
                SketchConstraint::Radius { entity, value } => {
                    let center = sketch.entities.iter().find_map(|(i, e)| match e {
                        SketchEntity::Circle { center, radius } if i == entity => {
                            Some((point(center)?, *radius))
                        }
                        _ => None,
                    });
                    let Some((c, radius)) = center else {
                        continue;
                    };
                    let half = radius * std::f64::consts::FRAC_1_SQRT_2 / 2.0;
                    (
                        modeling_module::operation::sketch::Point2D::new(c.x + half, c.y + half),
                        format!("R{value:.3}"),
                    )
                }
                _ => continue,
            };
            let world = frame.lift(anchor);
            if let Some(pos) = state
                .camera
                .world_to_screen([world.x(), world.y(), world.z()], bounds)
            {
                out.push((*id, label, pos));
            }
        }
        out
    }

    /// Screen-anchored glyphs for the active sketch's geometric
    /// constraints (dimensional ones render as value pills instead).
    pub(crate) fn constraint_glyphs(&self) -> Vec<(Uuid, &'static str, iced::Point)> {
        let Some((_, sketch)) = self.active_sketch() else {
            return vec![];
        };
        let Some(state) = self.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let Some(frame) = state.last_sketch_frame.clone() else {
            return vec![];
        };
        let bounds = self.viewport.bounds();
        let point = |id: &Uuid| {
            sketch
                .points
                .iter()
                .find(|(i, _)| i == id)
                .map(|(_, p)| p.pos)
        };
        // Lines anchor at their midpoint, circles left of center.
        let entity_anchor = |id: &Uuid| {
            sketch.entities.iter().find_map(|(i, e)| {
                if i != id {
                    return None;
                }
                match e {
                    SketchEntity::Line { start, end } => {
                        let (a, b) = (point(start)?, point(end)?);
                        Some(modeling_module::operation::sketch::Point2D::new(
                            f64::midpoint(a.x, b.x),
                            f64::midpoint(a.y, b.y),
                        ))
                    }
                    SketchEntity::Circle { center, radius } => {
                        let c = point(center)?;
                        let half = radius * std::f64::consts::FRAC_1_SQRT_2 / 2.0;
                        Some(modeling_module::operation::sketch::Point2D::new(
                            c.x - half,
                            c.y + half,
                        ))
                    }
                    SketchEntity::Arc { center, .. } => point(center),
                    SketchEntity::ProjectedEdge { .. } => None,
                }
            })
        };
        let mut out = Vec::new();
        for (id, constraint) in &sketch.constraints {
            use SketchConstraint as C;
            let (glyph, anchors) = match constraint {
                C::Horizontal { line } => ("H", vec![entity_anchor(line)]),
                C::Vertical { line } => ("V", vec![entity_anchor(line)]),
                C::Parallel { a, b } => ("\u{2225}", vec![entity_anchor(a), entity_anchor(b)]),
                C::Perpendicular { a, b } => ("\u{22a5}", vec![entity_anchor(a), entity_anchor(b)]),
                C::EqualLength { a, b } => ("=", vec![entity_anchor(a), entity_anchor(b)]),
                C::Tangent { a, b } => ("\u{25e0}", vec![entity_anchor(a), entity_anchor(b)]),
                C::Coincident { a, .. } => ("\u{2299}", vec![point(a)]),
                C::PointOnEntity { point: p, .. } => ("\u{2295}", vec![point(p)]),
                C::Symmetric { a, .. } => ("S", vec![point(a)]),
                C::Midpoint { point: p, .. } => ("M", vec![point(p)]),
                C::Distance { .. } | C::Radius { .. } | C::Angle { .. } => continue,
            };
            for anchor in anchors.into_iter().flatten() {
                let world = frame.lift(anchor);
                if let Some(pos) = state
                    .camera
                    .world_to_screen([world.x(), world.y(), world.z()], bounds)
                {
                    out.push((*id, glyph, pos));
                }
            }
        }
        out
    }

    /// Flips the construction flag of every selected sketch entity.
    pub(crate) fn toggle_construction(&mut self) {
        let Some((step_id, sketch)) = self.active_sketch() else {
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
            return;
        }
        self.commit(|data, cb| {
            for change in changes {
                data.apply_persistent(ModelingTransaction::EditSketch { step_id, change }, cb);
            }
        });
    }

    /// Adds projected-edge entities for the model edges picked before the
    /// sketch was opened.
    pub(crate) fn project_selected_edges(&mut self) {
        let Some((step_id, _)) = self.active_sketch() else {
            return;
        };
        let refs: Vec<TopoRef> = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| {
                s.selected
                    .iter()
                    .filter(|p| p.kind == modeling_module::topo::name::SubshapeKind::Edge)
                    .map(|p| TopoRef {
                        name: p.name.clone(),
                        selector: RefSelector::Single,
                        fingerprint: p.fingerprint,
                        adjacency: vec![],
                    })
                    .collect()
            })
            .unwrap_or_default();
        if refs.is_empty() {
            return;
        }
        self.commit(|data, cb| {
            for reference in refs {
                data.apply_persistent(
                    ModelingTransaction::EditSketch {
                        step_id,
                        change: SketchChange::AddEntity {
                            id: Uuid::new_v4(),
                            entity: SketchEntity::ProjectedEdge {
                                reference: Box::new(reference),
                            },
                        },
                    },
                    cb,
                );
            }
        });
    }

    /// Applies a sketch change plus the `MovePoint`s that keep the geometry
    /// satisfying its constraints, in one undo step.
    pub(crate) fn commit_sketch_change_with_resolve(&mut self, change: SketchChange) {
        if let Some((step_id, mut sketch)) = self.active_sketch() {
            sketch.apply_change(change.clone());
            let moves = converged_moves(&sketch);
            self.commit(|data, cb| {
                data.apply_persistent(ModelingTransaction::EditSketch { step_id, change }, cb);
                for change in moves {
                    data.apply_persistent(ModelingTransaction::EditSketch { step_id, change }, cb);
                }
            });
        }
    }

    /// Applies the edited dimension value to its constraint.
    pub(crate) fn commit_dimension(&mut self) {
        let (Some(id), Some(value)) =
            (self.selected_dimension, parse_length(&self.dimension_input))
        else {
            return;
        };
        self.commit_sketch_change_with_resolve(SketchChange::SetConstraintValue { id, value });
    }

    /// The sketch tool strip plus constraint/status rows while sketching.
    pub(crate) fn sketch_toolbar(
        &self,
        active: Uuid,
        active_tool: SketchTool,
    ) -> (
        iced::Element<'_, Message>,
        Option<iced::Element<'_, Message>>,
    ) {
        use iced::widget::{row, text};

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
        let tools = icara::captioned_group(
            "Sketch",
            row![
                tool("\u{2571}", "Line", SketchTool::Line),
                tool("\u{25ad}", "Rect", SketchTool::Rectangle),
                tool("\u{25ef}", "Circle", SketchTool::Circle),
                tool("\u{25e0}", "Arc", SketchTool::Arc),
                tool("\u{2702}", "Trim", SketchTool::Trim),
                tool("\u{21e2}", "Extend", SketchTool::Extend),
                icara::labeled_button(
                    "\u{254d}",
                    "Constr",
                    false,
                    Some(Message::ToggleConstruction)
                ),
                icara::labeled_button(
                    "\u{21e9}",
                    "Project",
                    false,
                    Some(Message::ProjectSelectedEdges)
                ),
            ]
            .spacing(3),
        );
        let name = self
            .steps()
            .iter()
            .find(|s| s.id == active)
            .map_or_else(|| "?".into(), |s| s.name.clone());
        let first = row![
            tools,
            icara::pill_button("Finish sketch", Some(Message::LeaveSketch)),
            text(name).size(14),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        let constraints = self
            .active_sketch()
            .map(|(_, sketch)| self.sketch_panel(&sketch));
        (first.into(), constraints)
    }

    /// Constraint buttons, solver status, and dimension editing.
    pub(crate) fn sketch_panel(&self, sketch: &Sketch) -> iced::Element<'_, Message> {
        use iced::widget::{row, text};

        let selection = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.sketch_selection)
            .unwrap_or_default();
        let constraint_row = constraint_buttons(sketch, &selection);

        let solved = solve_sketch(sketch, None);
        let mut status = match (solved.status, solved.state) {
            (SolveStatus::Inconsistent, _) => "Conflicting constraints".to_string(),
            (_, Some(ConstraintState::UnderConstrained { dof })) => {
                format!("Under-constrained ({dof} degrees of freedom)")
            }
            (_, Some(ConstraintState::FullyConstrained)) => "Fully constrained".into(),
            (_, Some(ConstraintState::Redundant)) => "Redundant constraints".into(),
            (_, None) => String::new(),
        };
        if selection.is_empty() {
            status = format!("Select geometry to add constraints. {status}");
        }

        row![
            icara::captioned_group("Constraints", constraint_row),
            text(status).size(12),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .into()
    }
}

/// Solves the sketch and returns `MovePoint`s for the converged positions.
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

/// Current value of a dimensional constraint.
pub fn dimension_value(sketch: &Sketch, id: Uuid) -> Option<f64> {
    sketch
        .constraints
        .iter()
        .find(|(i, _)| *i == id)
        .and_then(|(_, c)| match c {
            SketchConstraint::Distance { value, .. } | SketchConstraint::Radius { value, .. } => {
                Some(*value)
            }
            SketchConstraint::Angle { radians, .. } => Some(*radians),
            _ => None,
        })
}

/// Constraint buttons enabled by the current selection shape.
pub fn constraint_buttons<'a>(
    sketch: &Sketch,
    selection: &[SketchPick],
) -> iced::Element<'a, Message> {
    use iced::widget::row;
    let glyph = |label| match label {
        "Coincident" => "\u{2299}",
        "Horizontal" => "H",
        "Vertical" => "V",
        "Parallel" => "\u{2225}",
        "Perpendicular" => "\u{22a5}",
        "Equal" => "=",
        "Tangent" => "\u{25e0}",
        "Angle" => "\u{2220}",
        "Distance" => "\u{2194}",
        "Radius" => "R",
        _ => "\u{2022}",
    };
    let items: Vec<iced::Element<'a, Message>> = available_constraints(sketch, selection)
        .into_iter()
        .map(|(label, constraint)| {
            icara::labeled_button(
                glyph(label),
                label,
                false,
                constraint.map(Message::AddConstraint),
            )
            .into()
        })
        .collect();
    row(items).spacing(3).into()
}

/// True when an equivalent constraint (same kind on the same geometry,
/// ignoring dimension values) is already in the sketch.
pub fn constraint_exists(sketch: &Sketch, candidate: &SketchConstraint) -> bool {
    use SketchConstraint as C;
    let pair = |a1: &Uuid, b1: &Uuid, a2: &Uuid, b2: &Uuid| {
        (a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)
    };
    sketch
        .constraints
        .iter()
        .any(|(_, e)| match (e, candidate) {
            (C::Coincident { a, b }, C::Coincident { a: a2, b: b2 })
            | (C::Distance { a, b, .. }, C::Distance { a: a2, b: b2, .. })
            | (C::Parallel { a, b }, C::Parallel { a: a2, b: b2 })
            | (C::Perpendicular { a, b }, C::Perpendicular { a: a2, b: b2 })
            | (C::Angle { a, b, .. }, C::Angle { a: a2, b: b2, .. })
            | (C::EqualLength { a, b }, C::EqualLength { a: a2, b: b2 })
            | (C::Tangent { a, b }, C::Tangent { a: a2, b: b2 }) => pair(a, b, a2, b2),
            (C::Horizontal { line }, C::Horizontal { line: l2 })
            | (C::Vertical { line }, C::Vertical { line: l2 }) => line == l2,
            (C::Radius { entity, .. }, C::Radius { entity: e2, .. }) => entity == e2,
            (
                C::PointOnEntity { point, entity },
                C::PointOnEntity {
                    point: p2,
                    entity: e2,
                },
            ) => point == p2 && entity == e2,
            (
                C::Midpoint { point, line },
                C::Midpoint {
                    point: p2,
                    line: l2,
                },
            ) => point == p2 && line == l2,
            _ => false,
        })
}

/// Every constraint kind with the instance the current selection would
/// create, `None` when the selection shape does not fit.
#[allow(clippy::too_many_lines)]
pub fn available_constraints(
    sketch: &Sketch,
    selection: &[SketchPick],
) -> Vec<(&'static str, Option<SketchConstraint>)> {
    let points: Vec<Uuid> = selection
        .iter()
        .filter_map(|p| match p {
            SketchPick::Point(id) => Some(*id),
            SketchPick::Entity(_) => None,
        })
        .collect();
    let entity_kind = |id: &Uuid| {
        sketch
            .entities
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, e)| e.clone())
    };
    let lines: Vec<Uuid> = selection
        .iter()
        .filter_map(|p| match p {
            SketchPick::Entity(id)
                if matches!(entity_kind(id), Some(SketchEntity::Line { .. })) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .collect();
    let rounds: Vec<Uuid> = selection
        .iter()
        .filter_map(|p| match p {
            SketchPick::Entity(id)
                if matches!(
                    entity_kind(id),
                    Some(SketchEntity::Circle { .. } | SketchEntity::Arc { .. })
                ) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .collect();
    let point_pos = |id: &Uuid| {
        sketch
            .points
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, p)| p.pos)
    };

    let mut items: Vec<(&'static str, Option<SketchConstraint>)> = Vec::new();
    let mut add = |label: &'static str, constraint: Option<SketchConstraint>| {
        items.push((label, constraint.filter(|c| !constraint_exists(sketch, c))));
    };

    add(
        "Coincident",
        (points.len() == 2).then(|| SketchConstraint::Coincident {
            a: points[0],
            b: points[1],
        }),
    );
    add(
        "Horizontal",
        (lines.len() == 1).then(|| SketchConstraint::Horizontal { line: lines[0] }),
    );
    add(
        "Vertical",
        (lines.len() == 1).then(|| SketchConstraint::Vertical { line: lines[0] }),
    );
    add(
        "Parallel",
        (lines.len() == 2).then(|| SketchConstraint::Parallel {
            a: lines[0],
            b: lines[1],
        }),
    );
    add(
        "Perpendicular",
        (lines.len() == 2).then(|| SketchConstraint::Perpendicular {
            a: lines[0],
            b: lines[1],
        }),
    );
    add(
        "Equal",
        (lines.len() == 2).then(|| SketchConstraint::EqualLength {
            a: lines[0],
            b: lines[1],
        }),
    );
    add(
        "Tangent",
        ((lines.len() == 1 && rounds.len() == 1) || rounds.len() == 2).then(|| {
            if rounds.len() == 2 {
                SketchConstraint::Tangent {
                    a: rounds[0],
                    b: rounds[1],
                }
            } else {
                SketchConstraint::Tangent {
                    a: lines[0],
                    b: rounds[0],
                }
            }
        }),
    );
    add(
        "Angle",
        (lines.len() == 2)
            .then(|| {
                let ends = |id: &Uuid| {
                    sketch.entities.iter().find_map(|(i, e)| match e {
                        SketchEntity::Line { start, end } if i == id => {
                            Some((point_pos(start)?, point_pos(end)?))
                        }
                        _ => None,
                    })
                };
                let (a1, a2) = ends(&lines[0])?;
                let (b1, b2) = ends(&lines[1])?;
                let da = (a2.x - a1.x, a2.y - a1.y);
                let db = (b2.x - b1.x, b2.y - b1.y);
                Some(SketchConstraint::Angle {
                    a: lines[0],
                    b: lines[1],
                    radians: f64::atan2(
                        da.0.mul_add(db.1, -(da.1 * db.0)),
                        da.0.mul_add(db.0, da.1 * db.1),
                    ),
                })
            })
            .flatten(),
    );
    add(
        "Distance",
        (points.len() == 2)
            .then(|| {
                let (a, b) = (point_pos(&points[0])?, point_pos(&points[1])?);
                Some(SketchConstraint::Distance {
                    a: points[0],
                    b: points[1],
                    value: (a.x - b.x).hypot(a.y - b.y),
                })
            })
            .flatten(),
    );
    add(
        "Radius",
        (rounds.len() == 1)
            .then(|| {
                let radius = match entity_kind(&rounds[0])? {
                    SketchEntity::Circle { radius, .. } => radius,
                    SketchEntity::Arc { center, start, .. } => {
                        let (c, s) = (point_pos(&center)?, point_pos(&start)?);
                        (c.x - s.x).hypot(c.y - s.y)
                    }
                    SketchEntity::Line { .. } | SketchEntity::ProjectedEdge { .. } => return None,
                };
                Some(SketchConstraint::Radius {
                    entity: rounds[0],
                    value: radius,
                })
            })
            .flatten(),
    );
    items
}
