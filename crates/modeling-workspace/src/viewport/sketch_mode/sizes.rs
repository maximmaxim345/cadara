//! The sizes of the shape a drawing tool draws, shown while it follows the cursor and held at typed values.

use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint,
};
use modeling_module::operation::sketch_solve::takes_freedom;
use modeling_module::operation::Operation;
use modeling_module::session_data::SketchTool;
use uuid::Uuid;

use super::{ellipse, tessellate_entity, Cursor, ToolState};
use crate::viewport::ruler::{Measure, Ruler};

/// A size of the shape the next click completes.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveSize {
    pub name: &'static str,
    /// What the value measures, `None` for a count.
    pub measure: Option<Measure>,
    /// The shown value, a diameter for circles.
    pub value: f64,
    /// Its dimension on the drawn shape, `None` while the shape has no area.
    pub ruler: Option<Ruler>,
    /// The shape's first point, where a value without a ruler shows.
    pub origin: Point2D,
}

/// The sizes `tool` shows while drawing, in the order typing goes through them.
#[must_use]
pub const fn size_names(tool: SketchTool) -> &'static [&'static str] {
    match tool {
        SketchTool::Line => &["Length"],
        SketchTool::Rectangle | SketchTool::CenterRectangle => &["Width", "Height"],
        SketchTool::Circle => &["Diameter"],
        SketchTool::Ellipse => &["Length", "Width"],
        SketchTool::EllipticalArc => &["Radius 1", "Radius 2"],
        SketchTool::Polygon | SketchTool::CircumscribedPolygon => &["Diameter", "Sides"],
        _ => &[],
    }
}

/// Whether `tool` shows its sizes with `clicks` points placed.
pub(super) const fn shown(tool: SketchTool, clicks: usize) -> bool {
    clicks == 1 || clicks == 2 && ellipse::draws(tool)
}

/// The cursor moved so the shape takes the typed sizes, on the side of the first point the cursor is on.
/// A cursor that rests where it placed that point is on no side: a line stays at its start and
/// other shapes go right and up.
pub(super) fn sized(tool: SketchTool, state: &ToolState, cursor: Cursor) -> Cursor {
    let ([first], true) = (state.pending.as_slice(), state.holds_size()) else {
        return cursor;
    };
    let resting = state.undirected(cursor);
    if resting && tool == SketchTool::Line {
        return Cursor {
            pos: first.pos,
            ..cursor
        };
    }
    let (dx, dy) = if resting {
        (0.0, 0.0)
    } else {
        (cursor.pos.x - first.pos.x, cursor.pos.y - first.pos.y)
    };
    let half = if tool == SketchTool::CenterRectangle {
        0.5
    } else {
        1.0
    };
    let held = |typed: Option<f64>, d: f64| typed.map_or(d, |v| (v * half).copysign(d));
    let (x, y) = match (tool, state.typed[0]) {
        (SketchTool::Rectangle | SketchTool::CenterRectangle, _) => {
            (held(state.typed[0], dx), held(state.typed[1], dy))
        }
        (
            SketchTool::Line
            | SketchTool::Circle
            | SketchTool::Ellipse
            | SketchTool::EllipticalArc
            | SketchTool::Polygon
            | SketchTool::CircumscribedPolygon,
            Some(size),
        ) => {
            let length = dx.hypot(dy);
            let (ux, uy) = if length > 1e-12 {
                (dx / length, dy / length)
            } else {
                (1.0, 0.0)
            };
            let reach = if matches!(tool, SketchTool::Line | SketchTool::EllipticalArc) {
                size
            } else {
                size / 2.0
            };
            (ux * reach, uy * reach)
        }
        _ => return cursor,
    };
    Cursor {
        pos: Point2D::new(first.pos.x + x, first.pos.y + y),
        ..cursor
    }
}

/// Screen radius from which a drawn circle's value keeps its side.
const SIDE_HOLD_PX: f64 = 10.0;

/// Puts a circle's or polygon's diameter on the side away from the cursor at `at` until its radius reaches [`SIDE_HOLD_PX`], then holds it there.
pub(super) fn hold_side(tool: SketchTool, state: &mut ToolState, at: Point2D, px_per_world: f64) {
    let (
        [first],
        SketchTool::Circle | SketchTool::Polygon | SketchTool::CircumscribedPolygon,
        false,
    ) = (state.pending.as_slice(), tool, state.side_held)
    else {
        return;
    };
    let (dx, dy) = (first.pos.x - at.x, first.pos.y - at.y);
    if dx.hypot(dy) > 0.0 {
        state.size_side = Some(dy.atan2(dx));
        state.side_held = dx.hypot(dy) * px_per_world >= SIDE_HOLD_PX;
    }
}

/// How far off the line being drawn the middle of its chain lies in pixels before the length
/// changes sides, so it doesn't jump back and forth while the line runs straight on.
const LINE_SIDE_PX: f64 = 12.0;

/// Puts the length of a line that can close a loop on the side away from the lines before it, or
/// from the curves its first point joins.
pub(super) fn hold_line_side(state: &mut ToolState, sketch: &Sketch, px_per_world: f64) {
    let Some(ruler) = state.sizes.first().and_then(|size| size.ruler.as_ref()) else {
        return;
    };
    let mut passed: Vec<Point2D> = (state.chain.iter())
        .filter_map(|id| sketch.point_position(*id))
        .collect();
    if let (true, Some(start)) = (passed.is_empty(), state.pending.first()) {
        passed = along_curves_at(sketch, start.point);
    }
    if passed.is_empty() || state.chain_start.is_none() && state.closing.is_empty() {
        return;
    }
    #[allow(clippy::cast_precision_loss, reason = "few points lie along a chain")]
    let across = passed
        .iter()
        .map(|at| ruler.offset_through(*at) / passed.len() as f64)
        .sum::<f64>();
    if state.line_side.is_none() || across.abs() * px_per_world >= LINE_SIDE_PX {
        state.line_side = Some(if across > 0.0 { -1.0 } else { 1.0 });
    }
}

/// Points along the curves of `sketch` that end in `point`.
fn along_curves_at(sketch: &Sketch, point: Uuid) -> Vec<Point2D> {
    (sketch.entities.iter())
        .filter(|(_, entity)| entity.points().contains(&point))
        .filter_map(|(id, _)| tessellate_entity(sketch, *id, &[], &[]))
        .flatten()
        .collect()
}

/// Turns the side above a drawing finger, in radians, so little that it only decides between two
/// other sides as far from it.
const AWAY_FROM_FINGER: f64 = 1e-6;

/// Holds a circle's or polygon's diameter above the shape while a finger draws it, from under the
/// `finger` toward the point `placed` above it, or beside the shape away from the finger.
pub fn hold_side_up(tool: SketchTool, state: &mut ToolState, [finger, placed]: [Point2D; 2]) {
    let ([first], SketchTool::Circle | SketchTool::Polygon | SketchTool::CircumscribedPolygon) =
        (state.pending.as_slice(), tool)
    else {
        return;
    };
    let (up_x, up_y) = (placed.x - finger.x, placed.y - finger.y);
    if up_x.hypot(up_y) > 0.0 {
        let (dx, dy) = (placed.x - first.pos.x, placed.y - first.pos.y);
        let left_of_up = up_x.mul_add(dy, -(up_y * dx));
        state.size_side = Some(up_y.atan2(up_x) - AWAY_FROM_FINGER.copysign(left_of_up));
        state.side_held = true;
    }
}

/// The width and height of the rectangle with opposite corners `c0` and `c2`, on the sides `width` and `height`.
pub(super) fn rectangle_sizes(
    width: (Uuid, Uuid),
    height: (Uuid, Uuid),
    c0: Point2D,
    c2: Point2D,
) -> Vec<SketchConstraint> {
    vec![
        SketchConstraint::Distance {
            a: width.0,
            b: width.1,
            value: (c2.x - c0.x).abs(),
            axis: DistanceAxis::Aligned,
        },
        SketchConstraint::Distance {
            a: height.0,
            b: height.1,
            value: (c2.y - c0.y).abs(),
            axis: DistanceAxis::Aligned,
        },
    ]
}

/// The length of the line with ends `ends` at `start` and `end`.
pub(super) fn line_sizes(
    ends: (Uuid, Uuid),
    start: Point2D,
    end: Point2D,
) -> Vec<SketchConstraint> {
    vec![SketchConstraint::Distance {
        a: ends.0,
        b: ends.1,
        value: (end.x - start.x).hypot(end.y - start.y),
        axis: DistanceAxis::Aligned,
    }]
}

/// The sizes of the shape whose second point lands at `at`, with the rulers of `measured` on `drawn` once it is drawn.
pub(super) fn live(
    tool: SketchTool,
    state: &ToolState,
    at: Point2D,
    measured: &[SketchConstraint],
    drawn: Option<&Sketch>,
) -> Vec<LiveSize> {
    let Some(first) = state
        .pending
        .first()
        .filter(|_| shown(tool, state.pending.len()))
    else {
        return vec![];
    };
    let (dx, dy) = ((at.x - first.pos.x).abs(), (at.y - first.pos.y).abs());
    let length = Some(Measure::Length);
    let diameter = (2.0 * dx.hypot(dy), Some(Measure::Diameter));
    let values = match tool {
        SketchTool::Line => vec![(dx.hypot(dy), length)],
        SketchTool::Rectangle => vec![(dx, length), (dy, length)],
        SketchTool::CenterRectangle => vec![(2.0 * dx, length), (2.0 * dy, length)],
        SketchTool::Circle => vec![diameter],
        SketchTool::Ellipse | SketchTool::EllipticalArc => {
            let radii = ellipse::radii(tool, state, at).unwrap_or_default();
            radii
                .map(|r| (r * ellipse::shown_per_radius(tool), length))
                .to_vec()
        }
        SketchTool::Polygon | SketchTool::CircumscribedPolygon => {
            vec![diameter, (f64::from(state.sides()), None)]
        }
        _ => return vec![],
    };
    size_names(tool)
        .iter()
        .zip(values)
        .zip(state.typed)
        .enumerate()
        .map(|(i, ((name, (value, measure)), typed))| LiveSize {
            name,
            measure,
            value: typed.unwrap_or(value),
            ruler: drawn
                .zip(measured.get(i))
                .and_then(|(sketch, constraint)| Ruler::of(sketch, constraint)),
            origin: first.pos,
        })
        .collect()
}

/// Those of [`typed_dimensions`] that take freedom from `sketch` once `changes` closed a loop in it,
/// as the loop may already give the length typed for its last side.
pub(super) fn taking_freedom(
    sketch: &Sketch,
    changes: &[SketchChange],
    mut dimensions: Vec<(usize, Uuid, SketchChange)>,
) -> Vec<(usize, Uuid, SketchChange)> {
    let mut drawn = sketch.clone();
    for change in changes {
        drawn.apply_change(change.clone());
    }
    dimensions.retain(|(.., dimension)| takes_freedom(&drawn, dimension) == Some(true));
    dimensions
}

/// Driving dimensions holding the typed sizes on what `measured` measures, each with the index of its size and its id.
pub(super) fn typed_dimensions(
    tool: SketchTool,
    state: &ToolState,
    measured: &[SketchConstraint],
) -> Vec<(usize, Uuid, SketchChange)> {
    measured
        .iter()
        .zip(state.typed)
        .zip(state.settled)
        .enumerate()
        .filter_map(|(index, ((constraint, typed), settled))| {
            let shown = typed.or(settled)?;
            let radius = if ellipse::draws(tool) {
                shown / ellipse::shown_per_radius(tool)
            } else {
                shown / 2.0
            };
            let value = if ellipse::draws(tool) { radius } else { shown };
            let constraint = match constraint.clone() {
                SketchConstraint::Distance { a, b, axis, .. } => {
                    SketchConstraint::Distance { a, b, value, axis }
                }
                SketchConstraint::Radius { entity, .. } => SketchConstraint::Radius {
                    entity,
                    value: radius,
                },
                _ => return None,
            };
            let id = Uuid::new_v4();
            Some((index, id, SketchChange::AddConstraint { id, constraint }))
        })
        .collect()
}
