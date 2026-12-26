//! Projected edges that are no line, circle or arc, as cubic pieces on the sketch plane.

use super::sketch::Projection;
use crate::free_curve::{distance_to, Chain, Cubic, FixedCurve};
use crate::operation::sketch::{projected_point_ids, Point2D, ResolvedFrame, SketchEntity};
use crate::step_error::ProjectionError;
use nalgebra::Point3;
use occara::shape::Edge;
use uuid::Uuid;

/// How far, in model units, the pieces may lie off the edge.
const CURVE_GAP: f64 = 1e-6;

/// How far a part of the curve may lie off the one it runs back along, above the noise of the kernel's own curves.
const FOLD_GAP: f64 = 1e-5;

/// Points closer than this are one.
const SAME_POINT: f64 = 1e-9;

/// The curve `edge` between `vertices` projects to as the projection `id`, `None` when it degenerates to a point.
pub(super) fn fixed_curve(
    edge: &Edge,
    frame: &ResolvedFrame,
    [a, b]: [Point2D; 2],
    id: Uuid,
) -> Result<Option<Projection>, ProjectionError> {
    // A projection never takes points further apart, so the gap holds on the plane as well.
    let mut pieces: Vec<Cubic> = edge
        .cubics(CURVE_GAP)
        .into_iter()
        .map(|(control, span)| Cubic {
            control: control.map(|p| frame.project(Point3::new(p.x(), p.y(), p.z()))),
            span,
        })
        .collect();
    if pieces.is_empty() {
        return Err(ProjectionError::Unsupported);
    }
    // A piece seen end on takes no room.
    pieces.retain(|p| {
        p.control
            .iter()
            .any(|c| c.distance(p.control[0]) > SAME_POINT)
    });
    if pieces.is_empty() {
        return Ok(None);
    }
    for i in 1..pieces.len() {
        pieces[i].control[0] = pieces[i - 1].control[3];
    }
    let mut closed = a.distance(b) < SAME_POINT;
    let last = pieces.len() - 1;
    let once = without_way_back(&pieces, closed)?;
    let center = if once.is_some() {
        None
    } else if closed {
        Some(a)
    } else {
        let axes = edge.ellipse_axes();
        axes.map(|[c, ..]| frame.project(Point3::new(c.x(), c.y(), c.z())))
    };
    if let Some(once) = once {
        pieces = once;
        closed = false;
    } else {
        // The neighbors of the edge start at its vertices, which the kernel's curve may miss a little.
        pieces[0].control[0] = a;
        pieces[last].control[3] = if closed { a } else { b };
    }
    // Which way the model's edge runs changes with the model and the plane, and pieces are named by where they start.
    if center.is_some_and(|center| swept(&pieces, center) < 0.0) {
        pieces = pieces.iter().rev().map(Cubic::reversed).collect();
    }
    let [start, end, _] = projected_point_ids(id);
    let points = if closed {
        vec![]
    } else {
        let last = &pieces[pieces.len() - 1];
        vec![(start, pieces[0].control[0]), (end, last.control[3])]
    };
    let curve = FixedCurve {
        ends: (!closed).then_some([start, end]),
        pieces,
        projected: true,
    };
    Ok(Some((points, SketchEntity::Curve(Box::new(curve)))))
}

/// The area a ray from `center` sweeps along `pieces`, counterclockwise positive.
#[allow(
    clippy::suboptimal_flops,
    reason = "a fused step rounds differently on the web"
)]
fn swept(pieces: &[Cubic], center: Point2D) -> f64 {
    let ends = |p: &Cubic| (p.control[0], p.control[3]);
    let beside = |(a, b): (Point2D, Point2D)| center.x * (b.y - a.y) - center.y * (b.x - a.x);
    pieces
        .iter()
        .map(|p| p.area() - beside(ends(p)) / 2.0)
        .sum()
}

/// `pieces` without the parts that run back along another, as the rim of a hole does seen from the side. `None` when none does.
fn without_way_back(pieces: &[Cubic], closed: bool) -> Result<Option<Vec<Cubic>>, ProjectionError> {
    let Some(chain) = Chain::joined(pieces.to_vec(), closed) else {
        return Ok(None);
    };
    let mut cuts: Vec<f64> = Vec::new();
    let mut start = 0.0;
    for piece in pieces {
        for turn in turns(piece) {
            let at = start + turn;
            // The end of a closed curve is its start.
            let at = if at > chain.end() - SAME_PARAM {
                0.0
            } else {
                at
            };
            if (closed || at > SAME_PARAM) && cuts.iter().all(|c| (c - at).abs() > SAME_PARAM) {
                cuts.push(at);
            }
        }
        start += 1.0;
    }
    cuts.sort_by(f64::total_cmp);
    if closed {
        let Some(first) = cuts.first().copied() else {
            return Ok(None);
        };
        cuts.push(first + chain.end());
    } else {
        cuts.insert(0, 0.0);
        cuts.push(chain.end());
    }
    let parts: Vec<Vec<Cubic>> = cuts
        .windows(2)
        .map(|ends| chain.part(ends[0], ends[1]))
        .collect();
    let along = |part: &[Cubic], other: &[Cubic]| {
        part.iter().all(|piece| {
            [0.0, 0.25, 0.5, 0.75, 1.0]
                .iter()
                .all(|t| distance_to(other, piece.at(*t)) <= FOLD_GAP)
        })
    };
    let mut kept = vec![true; parts.len()];
    for i in 0..parts.len() {
        kept[i] = !(0..parts.len()).any(|k| k != i && kept[k] && along(&parts[i], &parts[k]));
    }
    let Some(gone) = kept.iter().position(|kept| !kept) else {
        return Ok(None);
    };
    let first = if closed { gone } else { 0 };
    let rest: Vec<Cubic> = (0..parts.len())
        .map(|i| (first + i) % parts.len())
        .filter(|i| kept[*i])
        .flat_map(|i| parts[i].iter().copied())
        .collect();
    let joined = rest
        .windows(2)
        .all(|pair| pair[0].control[3].distance(pair[1].control[0]) <= FOLD_GAP);
    if joined && !rest.is_empty() {
        Ok(Some(rest))
    } else {
        Err(ProjectionError::Unsupported)
    }
}

/// Places along the curve closer than this, in pieces, are one.
const SAME_PARAM: f64 = 1e-6;

/// The places on `piece` where it stands still, which it does where it turns back.
fn turns(piece: &Cubic) -> Vec<f64> {
    /// How slow, as a share of the piece's fastest leg, counts as standing still.
    const STILL: f64 = 1e-3;
    let c = &piece.control;
    let legs = [0, 1, 2].map(|i| (c[i + 1].x - c[i].x, c[i + 1].y - c[i].y));
    let fastest = |of: fn(&(f64, f64)) -> f64| legs.iter().map(of).fold(0.0, f64::max);
    let (wide, high) = (fastest(|leg| leg.0.abs()), fastest(|leg| leg.1.abs()));
    let [first, middle, last] = legs.map(|leg| if wide >= high { leg.0 } else { leg.1 });
    let scale = wide.max(high);
    // The speed across is a parabola, which is zero at both of its roots.
    let bend = 2.0f64.mul_add(-middle, first + last);
    let slope = 2.0 * (middle - first);
    let roots = if bend.abs() <= 1e-9 * scale {
        vec![-first / slope]
    } else {
        let root = slope.mul_add(slope, -4.0 * bend * first).max(0.0).sqrt();
        vec![
            (root - slope) / (2.0 * bend),
            (-root - slope) / (2.0 * bend),
        ]
    };
    roots
        .into_iter()
        .filter(|t| (-STILL..=1.0 + STILL).contains(t))
        .map(|t| t.clamp(0.0, 1.0))
        .filter(|t| {
            let speed = piece.first(*t);
            speed.distance(Point2D::new(0.0, 0.0)) <= 3.0 * STILL * scale
        })
        .collect()
}
