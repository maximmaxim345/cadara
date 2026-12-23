// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::sketch::{
    projected_point_ids, DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPoint, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_commit::{constraint_value, solve_edit};
use modeling_module::operation::sketch_define::{define_rest, DefineError, DefinedRest};
use modeling_module::operation::sketch_fillet::{fillet_changes, CornerSize};
use modeling_module::operation::sketch_pattern::{
    AngleSpread, PatternKind, PatternRow, SketchPattern,
};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_solve::{solve_sketch, taking_freedom};
use modeling_module::operation::Operation;
use sketch_solver::{ConstraintState, SolveStatus};
use std::collections::HashSet;
use uuid::Uuid;

/// Draws into a sketch with ids that count up, from a fixed-seed xorshift generator.
struct Pen {
    sketch: Sketch,
    next: u128,
    seed: u64,
}

impl Pen {
    fn new(seed: u64) -> Self {
        Self {
            sketch: Sketch::default(),
            next: 1,
            seed: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
        }
    }

    const fn id(&mut self) -> Uuid {
        self.next += 1;
        Uuid::from_u128(self.next)
    }

    #[allow(clippy::cast_precision_loss)]
    fn range(&mut self, low: f64, high: f64) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        ((self.seed >> 11) as f64 / (1_u64 << 53) as f64).mul_add(high - low, low)
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn below(&mut self, n: u32) -> u32 {
        self.range(0.0, f64::from(n)) as u32
    }

    /// A length someone draws: often a whole one, else any.
    fn length(&mut self, low: f64, high: f64) -> f64 {
        let any = self.range(low, high);
        if self.below(2) == 0 {
            any.round().max(1.0)
        } else {
            any
        }
    }

    fn point(&mut self, x: f64, y: f64) -> Uuid {
        let id = self.id();
        self.sketch.apply_change(SketchChange::AddPoint {
            id,
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        });
        id
    }

    fn entity(&mut self, entity: SketchEntity) -> Uuid {
        let id = self.id();
        self.sketch
            .apply_change(SketchChange::AddEntity { id, entity });
        id
    }

    fn line(&mut self, start: Uuid, end: Uuid) -> Uuid {
        self.entity(SketchEntity::Line { start, end })
    }

    fn circle(&mut self, x: f64, y: f64, radius: f64) -> Uuid {
        let center = self.point(x, y);
        self.entity(SketchEntity::Circle { center, radius })
    }

    fn constrain(&mut self, constraint: SketchConstraint) -> Uuid {
        let id = self.id();
        self.sketch
            .apply_change(SketchChange::AddConstraint { id, constraint });
        id
    }

    fn path(&mut self, corners: &[(f64, f64)], closed: bool) -> Vec<Uuid> {
        let points: Vec<Uuid> = corners.iter().map(|&(x, y)| self.point(x, y)).collect();
        let mut lines: Vec<Uuid> = points.windows(2).map(|p| self.line(p[0], p[1])).collect();
        if closed {
            lines.push(self.line(points[points.len() - 1], points[0]));
        }
        lines
    }

    /// A `w` by `h` rectangle turned by `turn` about its corner at `(x, y)`.
    fn rectangle(&mut self, (x, y): (f64, f64), (w, h): (f64, f64), turn: f64) -> Vec<Uuid> {
        let (sin, cos) = turn.sin_cos();
        let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]
            .map(|(u, v): (f64, f64)| (cos.mul_add(u, -sin * v) + x, sin.mul_add(u, cos * v) + y));
        self.path(&corners, true)
    }

    /// Two lines joined by two half circles, `length` between the centers.
    fn slot(&mut self, (x, y): (f64, f64), length: f64, radius: f64) {
        let (a, b) = (self.point(x, y), self.point(x + length, y));
        let low = (
            self.point(x, y - radius),
            self.point(x + length, y - radius),
        );
        let high = (
            self.point(x, y + radius),
            self.point(x + length, y + radius),
        );
        self.line(low.0, low.1);
        self.line(high.1, high.0);
        self.entity(SketchEntity::Arc {
            center: b,
            start: low.1,
            end: high.1,
        });
        self.entity(SketchEntity::Arc {
            center: a,
            start: high.0,
            end: low.0,
        });
    }

    fn polygon(&mut self, (x, y): (f64, f64), (cx, cy): (f64, f64), sides: u32, fit: PolygonFit) {
        let id = self.id();
        let center = polygon_part(id, PolygonPart::Center);
        for (point, x, y) in [
            (center, x, y),
            (polygon_part(id, PolygonPart::Corner(0)), cx, cy),
        ] {
            self.sketch.apply_change(SketchChange::AddPoint {
                id: point,
                point: SketchPoint {
                    pos: Point2D::new(x, y),
                    fixed: false,
                },
            });
        }
        self.sketch.apply_change(SketchChange::SetPolygon {
            id,
            polygon: SketchPolygon { center, sides, fit },
        });
    }

    fn pattern(&mut self, sources: Vec<Uuid>, kind: PatternKind) {
        let id = self.id();
        let mut pattern = SketchPattern { sources, kind };
        pattern.resolve_offset_sides(&self.sketch, None);
        self.sketch
            .apply_change(SketchChange::SetPattern { id, pattern });
    }

    /// A line of the model on the sketch, as the walk resolves it.
    fn projected_line(&mut self, from: (f64, f64), to: (f64, f64)) {
        let id = self.id();
        let [start, end, _] = projected_point_ids(id);
        for (point, (x, y)) in [(start, from), (end, to)] {
            self.sketch.points.push((
                point,
                SketchPoint {
                    pos: Point2D::new(x, y),
                    fixed: true,
                },
            ));
        }
        self.sketch
            .entities
            .push((id, SketchEntity::Line { start, end }));
    }

    fn fillet(&mut self, corners: &[Uuid], size: CornerSize) {
        let id = self.id();
        let corners: Vec<_> = corners
            .iter()
            .map(|p| self.sketch.corner_at(*p).expect("two lines meet here"))
            .collect();
        let changes =
            fillet_changes(&self.sketch, id, &corners, size).expect("the size fits the corner");
        self.sketch = committed(&self.sketch, changes);
    }
}

/// `sketch` after an edit, as the app commits one.
fn committed(sketch: &Sketch, changes: Vec<SketchChange>) -> Sketch {
    let changes = solve_edit(sketch, None, changes, false).expect("a plain edit is never refused");
    let mut sketch = sketch.clone();
    for change in changes {
        sketch.apply_change(change);
    }
    sketch
}

fn define(sketch: &Sketch) -> DefinedRest {
    define_rest(sketch, &HashSet::<Uuid>::new()).expect("something is missing")
}

/// The constraints `rest` adds.
fn added(rest: &DefinedRest) -> Vec<SketchConstraint> {
    rest.changes
        .iter()
        .filter_map(|change| match change {
            SketchChange::AddConstraint { constraint, .. } => Some(constraint.clone()),
            _ => None,
        })
        .collect()
}

/// The values of the added dimensions, smallest first.
fn values(rest: &DefinedRest) -> Vec<f64> {
    let mut values: Vec<f64> = added(rest).iter().filter_map(constraint_value).collect();
    values.sort_by(f64::total_cmp);
    values
}

/// Commits what defines the rest of `sketch` and checks that it defines it and moves nothing.
fn check(name: &str, sketch: &Sketch) -> DefinedRest {
    let rest = define_rest(sketch, &HashSet::<Uuid>::new())
        .unwrap_or_else(|e| panic!("{name}: {e} {sketch:?}"));
    assert_eq!(rest.left, 0, "{name}: something is left");
    let after = committed(sketch, rest.changes.clone());
    let solved = solve_sketch(&after, None);
    assert_eq!(solved.status, SolveStatus::Converged, "{name}");
    assert_eq!(
        solved.state,
        Some(ConstraintState::FullyConstrained),
        "{name}: every constraint takes freedom and none is left"
    );
    for (id, p) in &sketch.points {
        let moved = after.point_position(*id).unwrap().distance(p.pos);
        assert!(moved <= 1e-9, "{name}: a point moved {moved} mm");
    }
    for ((id, before), (_, now)) in sketch.entities.iter().zip(&after.entities) {
        if let (SketchEntity::Circle { radius: r, .. }, SketchEntity::Circle { radius, .. }) =
            (before, now)
        {
            assert!((r - radius).abs() <= 1e-9, "{name}: circle {id} changed");
        }
    }
    let mut follows: HashSet<Uuid> = sketch
        .pattern_copies()
        .into_iter()
        .map(|(id, _)| id)
        .chain(sketch.turned_corners())
        .collect();
    for (id, _) in &sketch.entities {
        if sketch.is_projected(*id) {
            follows.insert(*id);
            follows.extend(projected_point_ids(*id));
        }
    }
    for constraint in added(&rest) {
        assert!(
            !constraint.refs().iter().any(|r| follows.contains(r)),
            "{name}: {constraint:?} holds geometry that follows something else"
        );
        assert!(
            constraint_value(&constraint).is_none_or(|v| v.abs() > 1e-6),
            "{name}: {constraint:?} reads 0"
        );
    }
    rest
}

/// One of the shapes people draw, somewhere on the sketch.
fn draw_any(pen: &mut Pen) {
    let at = (pen.length(-80.0, 80.0), pen.length(-80.0, 80.0));
    match pen.below(12) {
        0 => {
            let size = (pen.length(4.0, 40.0), pen.length(4.0, 40.0));
            let lines = pen.rectangle(at, size, 0.0);
            if pen.below(2) == 0 {
                pen.constrain(SketchConstraint::Horizontal { line: lines[0] });
                pen.constrain(SketchConstraint::Vertical { line: lines[1] });
            }
        }
        1 => {
            let size = (pen.length(4.0, 40.0), pen.length(4.0, 40.0));
            let turn = pen.range(0.1, 1.4);
            pen.rectangle(at, size, turn);
        }
        2 => {
            let radius = pen.length(1.0, 12.0);
            pen.circle(at.0, at.1, radius);
            if pen.below(2) == 0 {
                pen.circle(at.0, at.1, radius + 3.0);
            }
        }
        3 => {
            let (length, radius) = (pen.length(5.0, 30.0), pen.length(1.0, 6.0));
            pen.slot(at, length, radius);
        }
        4 => {
            let corners: Vec<(f64, f64)> = (0..2 + pen.below(5))
                .map(|_| (at.0 + pen.range(-30.0, 30.0), at.1 + pen.range(-30.0, 30.0)))
                .collect();
            let closed = corners.len() > 2 && pen.below(2) == 0;
            pen.path(&corners, closed);
        }
        5 => {
            pen.point(at.0, at.1);
        }
        6 => {
            let corner = (at.0 + pen.length(3.0, 20.0), at.1 + pen.length(-9.0, 9.0));
            let sides = 3 + pen.below(7);
            let fit = if pen.below(2) == 0 {
                PolygonFit::Inscribed
            } else {
                PolygonFit::Circumscribed
            };
            pen.polygon(at, corner, sides, fit);
        }
        7 => {
            let radius = pen.length(1.0, 4.0);
            let circle = pen.circle(at.0, at.1, radius);
            let count = 2 + pen.below(4);
            let kind = if pen.below(2) == 0 {
                PatternKind::Linear {
                    first: PatternRow {
                        direction: X_AXIS,
                        count,
                        spacing: 11.0,
                    },
                    second: None,
                }
            } else {
                PatternKind::Circular {
                    center: ORIGIN,
                    count,
                    angle: std::f64::consts::TAU,
                    spread: AngleSpread::Total,
                }
            };
            pen.pattern(vec![circle], kind);
        }
        8 => {
            let size = (pen.length(8.0, 40.0), pen.length(8.0, 40.0));
            let lines = pen.rectangle(at, size, 0.0);
            let kind = if pen.below(2) == 0 {
                PatternKind::Offset {
                    distance: 2.5,
                    right: vec![],
                }
            } else {
                PatternKind::Mirror { axis: Y_AXIS }
            };
            pen.pattern(lines, kind);
        }
        9 => {
            let to = (at.0 + pen.range(5.0, 30.0), at.1 + pen.range(-30.0, 30.0));
            pen.projected_line(at, to);
        }
        10 => {
            let (w, h) = (pen.length(12.0, 40.0), pen.length(12.0, 40.0));
            let lines = pen.rectangle(at, (w, h), 0.0);
            let Some(SketchEntity::Line { start, end }) = pen.sketch.entity(lines[0]) else {
                unreachable!("a rectangle is made of lines")
            };
            let size = if pen.below(2) == 0 {
                CornerSize::Radius(2.5)
            } else {
                CornerSize::Equal(2.0)
            };
            pen.fillet(&[start, end], size);
        }
        _ => {
            // An arc with any two ends.
            let radius = pen.length(3.0, 20.0);
            let (a, b) = (pen.range(0.0, 6.0), pen.range(0.0, 6.0));
            let center = pen.point(at.0, at.1);
            let mut rim =
                |t: f64| pen.point(radius.mul_add(t.cos(), at.0), radius.mul_add(t.sin(), at.1));
            let (start, end) = (rim(a), rim(b));
            pen.entity(SketchEntity::Arc { center, start, end });
        }
    }
}

/// Adds some dimensions the sketch meets, as a user who started to define it did.
fn constrain_some(pen: &mut Pen) {
    let candidates: Vec<SketchConstraint> = pen
        .sketch
        .entities
        .iter()
        .filter(|(id, _)| pen.sketch.pattern_copy(*id).is_none())
        .filter_map(|(id, e)| match *e {
            SketchEntity::Line { start, end } => Some(SketchConstraint::Distance {
                a: start,
                b: end,
                value: 0.0,
                axis: DistanceAxis::Aligned,
            }),
            SketchEntity::Circle { .. } | SketchEntity::Arc { .. } => {
                Some(SketchConstraint::Radius {
                    entity: *id,
                    value: 0.0,
                })
            }
            SketchEntity::Spline { .. } | SketchEntity::Projected { .. } => None,
        })
        .filter_map(|c| c.measured(&pen.sketch))
        .collect();
    let mut changes = Vec::new();
    for constraint in candidates {
        if pen.below(4) == 0 {
            changes.push(SketchChange::AddConstraint {
                id: pen.id(),
                constraint,
            });
        }
    }
    let (kept, _) = taking_freedom(&pen.sketch, changes);
    for change in kept {
        pen.sketch.apply_change(change);
    }
    show_some(pen);
}

/// Adds some dimensions in parentheses, whose stored values nothing keeps up to date.
fn show_some(pen: &mut Pen) {
    let lines: Vec<Uuid> = pen
        .sketch
        .entities
        .iter()
        .filter(|(id, e)| {
            matches!(e, SketchEntity::Line { .. }) && pen.sketch.pattern_copy(*id).is_none()
        })
        .map(|(id, _)| *id)
        .collect();
    for pair in lines.windows(2) {
        let shown = match pen.below(16) {
            0 => SketchConstraint::Angle {
                a: pair[1],
                b: pair[0],
                radians: 1.0,
                reversed: pen.below(2) == 0,
            },
            1 => SketchConstraint::Angle {
                a: pair[0],
                b: Y_AXIS,
                radians: 1.0,
                reversed: false,
            },
            2 => {
                let Some(SketchEntity::Line { end: point, .. }) = pen.sketch.entity(pair[1]) else {
                    unreachable!("only lines were kept")
                };
                SketchConstraint::PointLineDistance {
                    point,
                    line: pair[0],
                    value: 1.0,
                }
            }
            _ => continue,
        };
        let id = pen.constrain(shown);
        pen.sketch
            .apply_change(SketchChange::SetDriven { id, driven: true });
    }
}

#[test]
fn every_random_sketch_ends_fully_defined_where_it_was() {
    let mut defined = 0;
    for seed in 1..=400 {
        let mut pen = Pen::new(seed);
        for _ in 0..=pen.below(6) {
            draw_any(&mut pen);
        }
        constrain_some(&mut pen);
        match define_rest(&pen.sketch, &HashSet::<Uuid>::new()) {
            // Only projected edges were drawn.
            Err(DefineError::FullyDefined) => {
                assert!(pen.sketch.points.iter().all(|(_, p)| p.fixed), "{seed}");
            }
            _ => {
                check(&format!("seed {seed}"), &pen.sketch);
                defined += 1;
            }
        }
    }
    assert!(defined > 380, "{defined} sketches were defined");
}

#[test]
fn a_plain_rectangle_gets_directions_then_sizes_then_its_place() {
    let mut pen = Pen::new(1);
    let lines = pen.rectangle((10.0, 5.0), (40.0, 25.0), 0.0);
    let Some(SketchEntity::Line { start: corner, .. }) = pen.sketch.entity(lines[0]) else {
        unreachable!("a rectangle is made of lines")
    };
    let rest = check("rectangle", &pen.sketch);
    let added = added(&rest);
    assert_eq!(
        added[..4],
        [
            SketchConstraint::Horizontal { line: lines[0] },
            SketchConstraint::Vertical { line: lines[1] },
            SketchConstraint::Horizontal { line: lines[2] },
            SketchConstraint::Vertical { line: lines[3] },
        ]
    );
    assert!(
        matches!(added[4], SketchConstraint::Distance { value, axis: DistanceAxis::Aligned, .. } if (value - 40.0).abs() < 1e-12)
    );
    assert!(
        matches!(added[5], SketchConstraint::Distance { value, axis: DistanceAxis::Aligned, .. } if (value - 25.0).abs() < 1e-12)
    );
    for (constraint, axis) in added[6..]
        .iter()
        .zip([DistanceAxis::Horizontal, DistanceAxis::Vertical])
    {
        assert!(
            matches!(constraint, SketchConstraint::Distance { a: ORIGIN, b, axis: along, .. } if *b == corner && *along == axis),
            "the corner nearest the origin is placed from it: {constraint:?}"
        );
    }
    assert_eq!((rest.constraints, rest.dimensions), (4, 4));
}

#[test]
fn an_uneven_size_is_kept_exactly() {
    let mut pen = Pen::new(1);
    pen.circle(7.25, 3.0, 23.4817);
    let rest = check("circle", &pen.sketch);
    assert!(values(&rest).contains(&23.4817));
}

#[test]
fn a_slot_gets_tangents_and_equal_arcs_instead_of_four_sizes() {
    let mut pen = Pen::new(1);
    pen.slot((10.0, 10.0), 30.0, 5.0);
    let rest = check("slot", &pen.sketch);
    let count = |is: fn(&SketchConstraint) -> bool| added(&rest).iter().filter(|c| is(c)).count();
    assert!(count(|c| matches!(c, SketchConstraint::Tangent { .. })) >= 2);
    assert_eq!(count(|c| matches!(c, SketchConstraint::Radius { .. })), 1);
    assert_eq!(rest.dimensions, 4, "radius, length and the place");
}

#[test]
fn a_slanted_line_stays_slanted_however_little() {
    let mut pen = Pen::new(1);
    let lines = pen.path(&[(0.0, 0.0), (50.0, 0.01)], false);
    let rest = check("slanted", &pen.sketch);
    assert!(!added(&rest).contains(&SketchConstraint::Horizontal { line: lines[0] }));
}

#[test]
fn circles_in_a_row_share_a_height_and_a_size() {
    let mut pen = Pen::new(1);
    for x in [10.0, 25.0, 47.0] {
        pen.circle(x, 12.0, 3.0);
    }
    let rest = check("row", &pen.sketch);
    let mut expected = vec![3.0, 10.0, 12.0, 25.0, 47.0];
    expected.sort_by(f64::total_cmp);
    assert_eq!(values(&rest), expected);
}

#[test]
fn a_polygon_is_placed_by_its_center_and_turned_by_its_corner() {
    let mut pen = Pen::new(1);
    pen.polygon((40.0, 26.0), (33.0, 25.0), 6, PolygonFit::Inscribed);
    let (id, polygon) = pen.sketch.polygons[0];
    let corner = polygon_part(id, PolygonPart::Corner(0));
    let rest = check("polygon", &pen.sketch);
    let measured: Vec<(Uuid, Uuid)> = added(&rest)
        .iter()
        .filter_map(|c| match *c {
            SketchConstraint::Distance { a, b, .. } => Some((a, b)),
            _ => None,
        })
        .collect();
    assert_eq!(
        measured,
        [
            (ORIGIN, polygon.center),
            (ORIGIN, polygon.center),
            (polygon.center, corner),
        ]
    );
}

#[test]
fn a_filleted_side_is_measured_to_its_corners() {
    let mut pen = Pen::new(1);
    let lines = pen.rectangle((0.0, 0.0), (40.0, 20.0), 0.0);
    for (i, line) in lines.iter().enumerate() {
        pen.constrain(if i % 2 == 0 {
            SketchConstraint::Horizontal { line: *line }
        } else {
            SketchConstraint::Vertical { line: *line }
        });
    }
    let corners: Vec<Uuid> = pen.sketch.points.iter().map(|(id, _)| *id).collect();
    pen.fillet(&corners, CornerSize::Radius(3.0));
    let rest = check("filleted", &pen.sketch);
    assert_eq!(values(&rest), [20.0, 40.0]);
}

#[test]
fn a_dimension_in_parentheses_drives_unless_an_expression_sets_it() {
    let mut pen = Pen::new(1);
    let circle = pen.circle(5.0, 6.0, 4.0);
    let radius = pen.constrain(SketchConstraint::Radius {
        entity: circle,
        value: 3.0,
    });
    pen.sketch.apply_change(SketchChange::SetDriven {
        id: radius,
        driven: true,
    });
    let rest = check("driven", &pen.sketch);
    let after = committed(&pen.sketch, rest.changes);
    assert!(!after.is_driven(radius));
    assert_eq!(after.constraints.len(), 3);

    let bound = define_rest(&pen.sketch, &HashSet::from([radius])).unwrap();
    assert!(committed(&pen.sketch, bound.changes).is_driven(radius));
}

/// Puts `constraint` into `pen`'s sketch in parentheses, checks what defines the rest and that it drives now with what it measures.
fn starts_to_drive(name: &str, pen: &mut Pen, constraint: SketchConstraint) -> DefinedRest {
    let measured = constraint.measured(&pen.sketch).unwrap();
    let id = pen.constrain(constraint);
    pen.sketch
        .apply_change(SketchChange::SetDriven { id, driven: true });
    let rest = check(name, &pen.sketch);
    let after = committed(&pen.sketch, rest.changes.clone());
    assert!(!after.is_driven(id), "{name}");
    let (_, stored) = after.constraints.iter().find(|(c, _)| *c == id).unwrap();
    assert_eq!(*stored, measured, "{name}");
    rest
}

#[test]
fn an_angle_in_parentheses_drives_whichever_line_was_picked_first() {
    for swapped in [false, true] {
        let mut pen = Pen::new(1);
        let lines = pen.path(&[(3.0, 4.0), (33.0, 14.0), (50.0, 40.0)], false);
        let (a, b) = if swapped {
            (lines[1], lines[0])
        } else {
            (lines[0], lines[1])
        };
        let angle = SketchConstraint::Angle {
            a,
            b,
            radians: 0.0,
            reversed: true,
        };
        starts_to_drive(&format!("swapped {swapped}"), &mut pen, angle);
    }
}

#[test]
fn an_angle_to_an_axis_in_parentheses_drives_in_place_of_a_new_distance() {
    let mut pen = Pen::new(1);
    let end = pen.point(30.0, 20.0);
    let line = pen.line(ORIGIN, end);
    let length = SketchConstraint::Distance {
        a: ORIGIN,
        b: end,
        value: 0.0,
        axis: DistanceAxis::Aligned,
    };
    let length = length.measured(&pen.sketch).unwrap();
    pen.constrain(length);
    let angle = SketchConstraint::Angle {
        a: line,
        b: X_AXIS,
        radians: 0.0,
        reversed: false,
    };
    let rest = starts_to_drive("axis", &mut pen, angle);
    assert_eq!(added(&rest), []);
}

#[test]
fn a_distance_to_a_line_in_parentheses_drives() {
    let mut pen = Pen::new(1);
    let line = pen.path(&[(2.0, 3.0), (40.0, 17.0)], false)[0];
    let point = pen.point(12.0, 35.0);
    let distance = SketchConstraint::PointLineDistance {
        point,
        line,
        value: 0.0,
    };
    starts_to_drive("point to line", &mut pen, distance);
}

#[test]
fn a_repeated_constraint_is_named_and_nothing_added() {
    let mut pen = Pen::new(1);
    let lines = pen.rectangle((0.0, 0.0), (40.0, 20.0), 0.0);
    let sides = [
        SketchConstraint::Horizontal { line: lines[0] },
        SketchConstraint::Horizontal { line: lines[2] },
        SketchConstraint::Parallel {
            a: lines[0],
            b: lines[2],
        },
    ]
    .map(|c| pen.constrain(c));
    let Err(DefineError::OverDefined(mut named)) =
        define_rest(&pen.sketch, &HashSet::<Uuid>::new())
    else {
        panic!("the three constraints repeat each other");
    };
    named.sort();
    assert_eq!(named, sides);
}

#[test]
fn a_defined_or_empty_sketch_lacks_nothing() {
    let mut pen = Pen::new(1);
    let nothing = |sketch: &Sketch| define_rest(sketch, &HashSet::<Uuid>::new());
    assert_eq!(nothing(&pen.sketch), Err(DefineError::FullyDefined));
    pen.circle(5.0, 6.0, 4.0);
    let after = committed(&pen.sketch, define(&pen.sketch).changes);
    assert_eq!(nothing(&after), Err(DefineError::FullyDefined));
}

#[test]
fn curves_without_one_of_their_points_are_left_out() {
    let mut pen = Pen::new(1);
    let lines = pen.path(&[(0.0, 0.0), (30.0, 8.0), (22.0, 25.0)], false);
    let good = define(&pen.sketch);
    let missing = pen.id();
    let end = pen.sketch.points[0].0;
    pen.line(end, missing);
    pen.entity(SketchEntity::Circle {
        center: missing,
        radius: 4.0,
    });
    pen.entity(SketchEntity::Arc {
        center: end,
        start: pen.sketch.points[1].0,
        end: missing,
    });

    let rest = define(&pen.sketch);

    assert_eq!(lines.len(), 2);
    assert_eq!(
        (rest.constraints, rest.dimensions),
        (good.constraints, good.dimensions),
        "the two good lines are defined as without the others"
    );
}

#[test]
fn two_hundred_curves_are_all_defined() {
    let mut pen = Pen::new(7);
    while pen.sketch.entities.len() < 200 {
        draw_any(&mut pen);
    }
    check("200 curves", &pen.sketch);
}
