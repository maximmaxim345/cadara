//! What the Polygon dialog of a sketch decides: what it writes, what its side count takes along
//! and why the sketch can't take it.

use super::sketch_delete::losses;
use super::sketch_names::{listed, pattern_name, unsolved, words, LISTED};
use crate::operation::sketch::{Sketch, SketchChange, SketchConstraint};
use crate::operation::sketch_pattern::PatternKind;
use crate::operation::sketch_polygon::SketchPolygon;
use crate::operation::sketch_solve::solve_sketch;
use crate::operation::Operation;
use uuid::Uuid;

/// What makes polygon `id` of `sketch` `polygon`, `None` when it is that already.
#[must_use]
pub fn change(sketch: &Sketch, id: Uuid, polygon: SketchPolygon) -> Option<SketchChange> {
    (sketch.polygon(id) != Some(&polygon)).then_some(SketchChange::SetPolygon { id, polygon })
}

/// What makes polygon `id` of `sketch` `polygon` and turns it into plain lines, with ids of `new_id`.
pub fn take_control(
    mut sketch: Sketch,
    id: Uuid,
    polygon: SketchPolygon,
    new_id: impl FnMut() -> Uuid,
) -> Vec<SketchChange> {
    let mut changes: Vec<SketchChange> = change(&sketch, id, polygon).into_iter().collect();
    for change in &changes {
        sketch.apply_change(change.clone());
    }
    changes.extend(sketch.take_control_changes(id, new_id));
    changes
}

/// Why `sketch` with its changed polygon can't be accepted.
#[must_use]
pub fn refusal(sketch: &Sketch) -> Option<&'static str> {
    unsolved(solve_sketch(sketch, None).status)
}

/// The patterns of `before` that a polygon's `sides` removed from `now` with the line, direction or
/// center they need, one sentence each.
fn pattern_drops(before: &Sketch, now: &Sketch, sides: u32) -> Vec<String> {
    let sides = sides.to_string();
    let gone = |line: Uuid| now.entity(line).is_none();
    let patterns = before.patterns.iter();
    patterns
        .filter(|(id, _)| now.pattern(*id).is_none())
        .map(|(id, pattern)| {
            let name = pattern_name(before, *id, &pattern.kind);
            match &pattern.kind {
                PatternKind::Mirror { axis } if gone(*axis) => {
                    words::sketch_sides_drop_mirror_line(&sides, &name)
                }
                PatternKind::Linear { first, .. } if gone(first.direction) => {
                    words::sketch_sides_drop_direction(&sides, &name)
                }
                PatternKind::Linear {
                    second: Some(row), ..
                } if gone(row.direction) => {
                    words::sketch_sides_drop_second_direction(&sides, &name)
                }
                PatternKind::Circular { center, .. } if now.point_position(*center).is_none() => {
                    words::sketch_sides_drop_center(&sides, &name)
                }
                _ => words::sketch_sides_drop(&sides, &name),
            }
        })
        .collect()
}

/// What a polygon's `sides` took from `before` with the sides and corners it dropped, as `now`
/// lacks it, `None` when nothing. `name` names a constraint of `before`.
#[must_use]
pub fn drops(
    before: &Sketch,
    now: &Sketch,
    sides: u32,
    name: impl Fn(Uuid) -> String,
) -> Option<String> {
    let mut lines = pattern_drops(before, now, sides);
    let patterns: Vec<Uuid> = before.patterns.iter().map(|(id, _)| *id).collect();
    let no_constraint = |_: Uuid, _: &SketchConstraint| false;
    let mut names = losses([before, now], &patterns, no_constraint, &name);
    let constraints = before.constraints.iter();
    names.extend(
        constraints
            .filter(|(id, _)| now.constraints.iter().all(|(i, _)| i != id))
            .map(|(id, _)| name(*id)),
    );
    if !names.is_empty() {
        lines.push(words::sketch_sides_drop(
            sides.to_string(),
            listed(names, LISTED),
        ));
    }
    (!lines.is_empty()).then(|| lines.join(" "))
}
