//! The Spline tool: a curve through every clicked point, extended click by click like a line chain.

use modeling_module::operation::sketch::{Sketch, SketchChange, SketchConstraint, SketchEntity};
use modeling_module::operation::sketch_spline::SplinePoint;
use uuid::Uuid;

use super::{
    add_point, closes_loop, dist2d, infer_drawn, joined, materialize, placed_changes, Classified,
    Cursor, Ids, Placed, Proposal, ToolOutput, ToolState,
};

/// The proposal of a Spline click: the first one only places its point, the second draws the curve and every later one adds a point to its end.
pub(super) fn draw(
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let subject = ids.take();
    let mut shape = placed_changes(&state.pending).0;
    shape.push(add_point(subject, cursor.pos));
    let inference = infer_drawn(sketch, &shape, subject, cursor, classified, state, None);
    proposal.pos = inference.pos;
    let placed = materialize(sketch, subject, &inference, ids);
    let Some(last) = state.pending.first() else {
        proposal.hints = inference.constraints;
        proposal.pending = vec![placed];
        return;
    };
    if dist2d(last.pos, placed.pos) < 1e-12 {
        return;
    }
    let drawing = state
        .drawing
        .and_then(|id| Some((id, sketch.spline_points(id)?)));
    let landed = placed.landed_on();
    let chain_start = state.chain_start.unwrap_or(last.point);
    let spline = drawing.map_or_else(|| ids.take(), |(id, _)| id);
    let mut closes = false;
    let (changes, inferred) = match drawing {
        None => {
            let (mut changes, inferred) = placed_changes([last, &placed]);
            changes.push(SketchChange::AddEntity {
                id: spline,
                entity: SketchEntity::Spline {
                    through: vec![SplinePoint::new(last.point), SplinePoint::new(placed.point)],
                    closed: false,
                },
            });
            (changes, inferred)
        }
        Some((_, through)) => {
            let coincident: Vec<[Uuid; 2]> = sketch
                .constraints
                .iter()
                .filter_map(|(_, c)| match c {
                    SketchConstraint::Coincident { a, b } => Some([*a, *b]),
                    _ => None,
                })
                .collect();
            let corner = joined(landed, &coincident);
            closes = through.first().is_some_and(|p| corner.contains(&p.point));
            if closes {
                // Two points hold no area between them.
                if through.len() < 3 {
                    return;
                }
                let close = SketchChange::SetSplineClosed {
                    entity: spline,
                    closed: true,
                };
                (vec![close], vec![])
            } else {
                // It runs through each of its points once.
                if through.iter().any(|p| p.point == placed.point) {
                    return;
                }
                let (mut changes, inferred) = placed_changes([&placed]);
                changes.push(SketchChange::AddSplinePoint {
                    entity: spline,
                    between: [Some(last.point), None],
                    point: SplinePoint::new(placed.point),
                });
                (changes, inferred)
            }
        }
    };
    let ends = closes || closes_loop(sketch, last.point, landed, chain_start);
    proposal.pending = if ends {
        vec![]
    } else {
        vec![Placed {
            point: placed.point,
            pos: placed.pos,
            changes: vec![],
            inferred: vec![],
        }]
    };
    proposal.chain_start = (!ends).then_some(chain_start);
    proposal.drawing = (!ends).then_some(spline);
    proposal.hints = inference.constraints;
    proposal.output = ToolOutput {
        changes,
        inferred,
        committed: true,
        finished: ends,
        ..ToolOutput::default()
    };
}
