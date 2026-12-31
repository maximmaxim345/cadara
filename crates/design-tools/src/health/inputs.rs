//! Bound sketch traversal and translation before asking the solver for rank.

use modeling_module::{
    number::Input,
    operation::{
        sketch::{Sketch, SketchEntity},
        sketch_pattern::PatternKind,
    },
    persistent_data::Step,
};

pub(super) const SKETCH_BUDGET: usize = 256;
const BYTES_PER_ITEM: usize = 128;

// A small number of curves can still include many spline points, pattern
// sources or copies. Keep nested data bounded before traversing or cloning it.
fn weight(s: &Sketch) -> Option<usize> {
    let mut room = SKETCH_BUDGET.checked_sub(
        s.points.len()
            + s.entities.len()
            + s.constraints.len()
            + s.driven.len()
            + s.patterns.len()
            + s.fillets.len()
            + s.polygons.len()
            + s.automatic.len()
            + s.construction.len()
            + s.dimension_labels.len()
            + s.from_circles.len(),
    )?;
    for (_, entity) in &s.entities {
        let extra = match entity {
            SketchEntity::Spline { through, .. } => through.len(),
            SketchEntity::Curve(curve) => curve.pieces.len(),
            SketchEntity::Text(text) => {
                (text.content.len() + text.font.name().len()).div_ceil(BYTES_PER_ITEM)
            }
            _ => 0,
        };
        room = room.checked_sub(extra)?;
    }
    for (_, pattern) in &s.patterns {
        if !pattern.kind.fits() {
            return None;
        }
        room = room.checked_sub(pattern.sources.len())?;
        room = room.checked_sub(pattern.sources.len() * pattern.kind.instances().len())?;
        if let PatternKind::Offset { right, .. } = &pattern.kind {
            room = room.checked_sub(right.len())?;
        }
    }
    for (_, polygon) in &s.polygons {
        room = room.checked_sub(polygon.sides as usize)?;
    }
    for (_, fillet) in &s.fillets {
        room = room.checked_sub(fillet.corners.len())?;
        for corner in &fillet.corners {
            room = room.checked_sub(corner.constraints.len())?;
        }
    }
    Some(SKETCH_BUDGET - room)
}

pub fn cost(step: &Step, stored: &Sketch, built: Option<&Sketch>) -> Option<usize> {
    let saved = weight(stored)?;
    let elements = if let Some(s) = built {
        saved.max(weight(s)?)
    } else {
        saved
    };
    let mut room = (SKETCH_BUDGET - elements).checked_sub(step.expressions.len())?;
    for (_, expression) in &step.expressions {
        room = room.checked_sub(expression.text.len().div_ceil(BYTES_PER_ITEM))?;
    }
    Some(SKETCH_BUDGET - room)
}

// A plain sketch passes through the build unchanged. Formulas and projections
// can move geometry, and a pattern count can add or remove entire copies.
// The caller still needs to supply a build from the same project revision.
pub(super) fn stale(step: &Step, stored: &Sketch, built: &Sketch) -> bool {
    let derived = !stored.patterns.is_empty() || !stored.polygons.is_empty();
    if !derived && step.expressions.is_empty() && !step.solves_in_walk() {
        return stored != built;
    }
    if !derived
        && stored.points.iter().any(|(id, p)| {
            !built
                .points
                .iter()
                .any(|(i, q)| i == id && p.fixed == q.fixed)
        })
    {
        return true;
    }
    let changes_copies = step
        .expressions
        .iter()
        .any(|(input, _)| matches!(input, Input::SketchPattern { .. }));
    !changes_copies
        && (stored.driven != built.driven
            || stored
                .constraints
                .iter()
                .map(|(id, _)| id)
                .ne(built.constraints.iter().map(|(id, _)| id)))
}

// A successful walk keeps a projected edge seen end-on without adding
// a curve or point. A projected vertex, on the other hand, adds a point.
pub(super) fn empty(s: &Sketch) -> bool {
    s.points.is_empty()
        && s.entities
            .iter()
            .all(|(_, entity)| matches!(entity, SketchEntity::Projected { .. }))
}
