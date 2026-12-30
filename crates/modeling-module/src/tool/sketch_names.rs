//! What the points, curves, relations and shapes of a sketch are called, in a dialog, a notice and
//! the refusal of a tool alike.

use crate::operation::sketch::{Sketch, SketchConstraint, SketchEntity, ORIGIN, X_AXIS, Y_AXIS};
use crate::operation::sketch_collapse::Collapse;
use crate::operation::sketch_fillet::CornerShape;
use crate::operation::sketch_pattern::PatternKind;
use crate::operation::sketch_solve::TOO_LARGE_TO_SOLVE;
use crate::operation::sketch_spline::named_by_curves;
use sketch_solver::SolveStatus;
use uuid::Uuid;

texts::area!(pub(super) words, "sketch");

/// One picked element of a sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SketchPick {
    Point(Uuid),
    Entity(Uuid),
}

impl SketchPick {
    #[must_use]
    pub const fn id(self) -> Uuid {
        let (Self::Point(id) | Self::Entity(id)) = self;
        id
    }

    /// The curve `id` of `sketch`, a point when it has none of that id.
    #[must_use]
    pub fn of(sketch: &Sketch, id: Uuid) -> Self {
        if sketch.entity(id).is_some() {
            Self::Entity(id)
        } else {
            Self::Point(id)
        }
    }
}

/// The curves among `picks`.
pub fn curves(picks: impl IntoIterator<Item = SketchPick>) -> impl Iterator<Item = Uuid> {
    picks.into_iter().filter_map(|pick| match pick {
        SketchPick::Entity(id) => Some(id),
        SketchPick::Point(_) => None,
    })
}

/// The name a curve like `entity` has as the number `number` of its kind.
fn curve_name(entity: &SketchEntity, number: &str) -> String {
    match entity {
        SketchEntity::Line { .. } => words::sketch_line(number),
        SketchEntity::Circle { .. } => words::sketch_circle(number),
        SketchEntity::Arc { .. } => words::sketch_arc(number),
        SketchEntity::Ellipse { .. } => words::sketch_ellipse(number),
        SketchEntity::EllipticalArc { .. } => words::sketch_elliptical_arc(number),
        SketchEntity::Spline { .. } => words::sketch_spline(number),
        SketchEntity::Curve(_) => words::sketch_curve(number),
        SketchEntity::Text(_) => words::sketch_text(number),
        SketchEntity::Projected { .. } => words::sketch_projected_edge(number),
    }
}

/// "Line 3", "Circle 1", "Point 2", numbered among elements of the same kind.
#[must_use]
pub fn element_name(sketch: &Sketch, pick: SketchPick) -> String {
    match pick {
        SketchPick::Point(id) if id == ORIGIN => words::sketch_origin().into(),
        SketchPick::Entity(id) if id == X_AXIS => words::sketch_x_axis().into(),
        SketchPick::Entity(id) if id == Y_AXIS => words::sketch_y_axis().into(),
        SketchPick::Point(id) | SketchPick::Entity(id) if sketch.arm_of(id).is_some() => {
            let own = sketch.arm_of(id).and_then(|arm| {
                let point = sketch.spline_points(arm.spline)?.get(arm.index)?.point;
                Some(element_name(sketch, SketchPick::Point(point)))
            });
            words::sketch_arm(own.unwrap_or_default())
        }
        SketchPick::Point(id) if sketch.arm_behind(id).is_some() => {
            let arm = sketch.arm_behind(id).unwrap_or(id);
            words::sketch_arm_other_side(element_name(sketch, SketchPick::Point(arm)))
        }
        SketchPick::Point(id) => {
            let number = sketch.drawn_points().take_while(|(i, _)| *i != id).count() + 1;
            words::sketch_point(number.to_string())
        }
        SketchPick::Entity(id) => {
            let Some((_, entity)) = sketch.entities.iter().find(|(i, _)| *i == id) else {
                return String::new();
            };
            let kind = std::mem::discriminant(entity);
            let number = sketch
                .entities
                .iter()
                .take_while(|(i, _)| *i != id)
                .filter(|(_, e)| std::mem::discriminant(e) == kind)
                .count()
                + 1;
            curve_name(entity, &number.to_string())
        }
    }
}

/// "Linear pattern 2", numbered among patterns of the same type.
#[must_use]
pub fn pattern_name(sketch: &Sketch, id: Uuid, kind: &PatternKind) -> String {
    let own = std::mem::discriminant(kind);
    let number = sketch
        .patterns
        .iter()
        .take_while(|(i, _)| *i != id)
        .filter(|(_, p)| std::mem::discriminant(&p.kind) == own)
        .count()
        + 1;
    let number = number.to_string();
    match kind {
        PatternKind::Mirror { .. } => words::sketch_mirror(&number),
        PatternKind::Linear { .. } => words::sketch_linear_pattern(&number),
        PatternKind::Circular { .. } => words::sketch_circular_pattern(&number),
        PatternKind::Offset { .. } => words::sketch_offset(&number),
    }
}

/// "Polygon 2", numbered in the order the sketch stores them.
#[must_use]
pub fn polygon_name(sketch: &Sketch, id: Uuid) -> String {
    let number = sketch
        .polygons
        .iter()
        .position(|(i, _)| *i == id)
        .unwrap_or(sketch.polygons.len())
        + 1;
    words::sketch_polygon(number.to_string())
}

/// "Fillet 2" or "Chamfer 1", numbered among the sketch's fillets or its chamfers.
#[must_use]
pub fn fillet_name(sketch: &Sketch, id: Uuid, shape: CornerShape) -> String {
    let round = |shape| matches!(shape, CornerShape::Fillet);
    let number = sketch
        .fillets
        .iter()
        .take_while(|(i, _)| *i != id)
        .filter(|(_, f)| round(f.shape) == round(shape))
        .count()
        + 1;
    let number = number.to_string();
    if round(shape) {
        words::sketch_fillet(&number)
    } else {
        words::sketch_chamfer(&number)
    }
}

/// What a constraint is called in notices and tips.
#[must_use]
pub fn constraint_label(constraint: &SketchConstraint) -> &'static str {
    use SketchConstraint as C;
    match constraint {
        C::Coincident { .. } => words::sketch_coincident(),
        C::Horizontal { .. } | C::HorizontalPoints { .. } => words::sketch_horizontal(),
        C::Vertical { .. } | C::VerticalPoints { .. } => words::sketch_vertical(),
        C::Distance { .. } | C::PointLineDistance { .. } => words::sketch_distance(),
        C::Radius { .. } => words::sketch_radius(),
        C::ArmLength { .. } => words::sketch_arm_length(),
        C::Parallel { .. } => words::sketch_parallel(),
        C::Collinear { .. } => words::sketch_collinear(),
        C::Perpendicular { .. } => words::sketch_perpendicular(),
        C::Angle { .. } => words::sketch_angle(),
        C::EqualLength { .. } | C::EqualRadius { .. } => words::sketch_equal(),
        C::EqualDistance { .. } => words::sketch_equal_distance(),
        C::Tangent { .. } => words::sketch_tangent(),
        C::PointOnEntity { .. } => words::sketch_point_on_curve(),
        C::Symmetric { .. } => words::sketch_symmetric(),
        C::Midpoint { .. } | C::MidpointBetween { .. } => words::sketch_midpoint(),
        C::Concentric { .. } => words::sketch_concentric(),
        C::Fix { .. } => words::sketch_fix(),
    }
}

/// "Vertical 2", numbered among the constraints of the same label.
#[must_use]
pub fn constraint_name(sketch: &Sketch, id: Uuid) -> String {
    let Some((_, constraint)) = sketch.constraints.iter().find(|(i, _)| *i == id) else {
        return String::new();
    };
    let label = |c: &SketchConstraint| constraint_label(&named_by_curves(sketch, c));
    let name = label(constraint);
    let number = sketch
        .constraints
        .iter()
        .take_while(|(i, _)| *i != id)
        .filter(|(_, c)| label(c) == name)
        .count()
        + 1;
    words::sketch_numbered(name, number.to_string())
}

/// The most names a notice lists before it counts the others.
pub const LISTED: usize = 3;

/// "A", or "A, B and C" of `names`.
#[must_use]
pub fn all_of(mut names: Vec<String>) -> String {
    let last = names.pop().unwrap_or_default();
    if names.is_empty() {
        last
    } else {
        words::sketch_names(names.join(", "), &last)
    }
}

/// `names` as [`all_of`] lists them, those past `most` counted once more than one is.
#[must_use]
pub fn listed(mut names: Vec<String>, most: usize) -> String {
    if names.len() <= most + 1 {
        return all_of(names);
    }
    let more = names.len() - most;
    names.truncate(most);
    words::sketch_names_and_more(names.join(", "), more.to_string())
}

/// The refusal of a change that would collapse `collapse`: "That would collapse Line 3".
#[must_use]
pub fn collapse_notice(sketch: &Sketch, collapse: &Collapse) -> String {
    let name = |id: Uuid| element_name(sketch, SketchPick::Entity(id));
    match collapse {
        Collapse::Curve(id) => words::sketch_collapses_curve(name(*id)),
        Collapse::Region(lines) => {
            words::sketch_collapses_region(all_of(lines.iter().map(|id| name(*id)).collect()))
        }
        Collapse::Folded { curve, fillet } => {
            let fillet = sketch
                .fillet(*fillet)
                .map_or_default(|f| fillet_name(sketch, *fillet, f.shape));
            words::sketch_folds_back(name(*curve), &fillet)
        }
    }
}

/// Why a tool that leaves the sketch with `status` can't be accepted, `None` when it solves.
#[must_use]
pub fn unsolved(status: SolveStatus) -> Option<&'static str> {
    match status {
        SolveStatus::Converged => None,
        SolveStatus::Inconsistent => Some(words::sketch_over_defined()),
        SolveStatus::TooLarge => Some(TOO_LARGE_TO_SOLVE),
    }
}
