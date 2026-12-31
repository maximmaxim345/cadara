//! Axis-aligned rectangles, drawn between placed points or by size from an anchor.
//! Their points, lines and constraints remain ordinary editable sketch geometry.

use super::sketch::{
    DistanceAxis, Point2D, SketchChange as Change, SketchConstraint as Constraint,
    SketchEntity as Entity, SketchPoint, ORIGIN,
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Corner,
    Center,
}

/// Corners and the sides starting at each, first along X, then along Y.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rectangle {
    pub corners: [Uuid; 4],
    pub lines: [Uuid; 4],
}

const fn point(id: Uuid, pos: Point2D) -> Change {
    Change::AddPoint {
        id,
        point: SketchPoint { pos, fixed: false },
    }
}

const fn line(id: Uuid, start: Uuid, end: Uuid) -> Change {
    Change::AddEntity {
        id,
        entity: Entity::Line { start, end },
    }
}

impl Rectangle {
    /// Complete a rectangle from two opposite points already placed by the caller.
    /// A flat rectangle adds nothing. Supply fresh ids in creation order.
    pub fn between(
        (p0, first): (Uuid, Point2D),
        (p2, opposite): (Uuid, Point2D),
        changes: &mut Vec<Change>,
        mut next: impl FnMut() -> Uuid,
    ) -> Option<Self> {
        let dx = (first.x - opposite.x).abs();
        let dy = (first.y - opposite.y).abs();
        if !dx.is_finite() || !dy.is_finite() || dx < 1e-12 || dy < 1e-12 {
            return None;
        }
        let (p1, p3) = (next(), next());
        changes.extend([
            point(p1, Point2D::new(opposite.x, first.y)),
            point(p3, Point2D::new(first.x, opposite.y)),
        ]);
        let lines = std::array::from_fn(|_| next());
        for (id, (start, end)) in lines
            .into_iter()
            .zip([(p0, p1), (p1, p2), (p2, p3), (p3, p0)])
        {
            changes.push(line(id, start, end));
        }
        for constraint in [
            Constraint::Horizontal { line: lines[0] },
            Constraint::Horizontal { line: lines[2] },
            Constraint::Vertical { line: lines[1] },
            Constraint::Vertical { line: lines[3] },
        ] {
            changes.push(Change::AddConstraint {
                id: next(),
                constraint,
            });
        }
        Some(Self {
            corners: [p0, p1, p2, p3],
            lines,
        })
    }

    /// Keep a placed center at the midpoint of the first construction diagonal.
    pub fn center_at(
        &self,
        center: Uuid,
        changes: &mut Vec<Change>,
        mut next: impl FnMut() -> Uuid,
    ) {
        let [a, b, c, d] = self.corners;
        let (first, second) = (next(), next());
        changes.extend([
            line(first, a, c),
            line(second, b, d),
            Change::SetConstruction {
                id: first,
                construction: true,
            },
            Change::SetConstruction {
                id: second,
                construction: true,
            },
            Change::AddConstraint {
                id: next(),
                constraint: Constraint::Midpoint {
                    point: center,
                    line: first,
                },
            },
        ]);
    }

    /// Width and height on the two sides away from the last corner picked.
    #[must_use]
    pub const fn sizes(&self, anchor: Anchor, width: f64, height: f64) -> [Constraint; 2] {
        let [a, b, c, d] = self.corners;
        let [(w0, w1), (h0, h1)] = match anchor {
            Anchor::Corner => [(a, b), (d, a)],
            Anchor::Center => [(c, d), (b, c)],
        };
        [
            Constraint::Distance {
                a: w0,
                b: w1,
                value: width,
                axis: DistanceAxis::Aligned,
            },
            Constraint::Distance {
                a: h0,
                b: h1,
                value: height,
                axis: DistanceAxis::Aligned,
            },
        ]
    }
}

/// A rectangle ready for [`super::sketch_commit::solve_edit`]. Bind optional formulas to
/// the returned width and height constraint ids with [`crate::number::Input::Dimension`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dimensioned {
    pub rectangle: Rectangle,
    pub anchor: Uuid,
    pub width_constraint: Uuid,
    pub height_constraint: Uuid,
    pub changes: Vec<Change>,
}

/// Locate a center or lower left corner in the sketch frame with editable distances
/// to the origin. On an axis use alignment in place of a zero length dimension.
fn locate(anchor: Uuid, at: Point2D, changes: &mut Vec<Change>, mut next: impl FnMut() -> Uuid) {
    let mut add = |constraint| {
        changes.push(Change::AddConstraint {
            id: next(),
            constraint,
        });
    };
    if at == Point2D::default() {
        add(Constraint::Coincident {
            a: anchor,
            b: ORIGIN,
        });
        return;
    }
    for (offset, axis, aligned) in [
        (
            at.x,
            DistanceAxis::Horizontal,
            Constraint::VerticalPoints {
                a: anchor,
                b: ORIGIN,
            },
        ),
        (
            at.y,
            DistanceAxis::Vertical,
            Constraint::HorizontalPoints {
                a: anchor,
                b: ORIGIN,
            },
        ),
    ] {
        add(if offset == 0.0 {
            aligned
        } else {
            Constraint::Distance {
                a: ORIGIN,
                b: anchor,
                value: offset.abs(),
                axis,
            }
        });
    }
}

/// Draw from a center or lower left corner, using the evaluated width and height in mm.
/// Supply a fresh anchor id and fresh ids for the rest of the geometry.
/// Returns `None` for invalid or collapsed sizes.
pub fn dimensioned(
    anchor: Anchor,
    (id, at): (Uuid, Point2D),
    width: f64,
    height: f64,
    mut next: impl FnMut() -> Uuid,
) -> Option<Dimensioned> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let mut changes = vec![point(id, at)];
    locate(id, at, &mut changes, &mut next);
    let first = match anchor {
        Anchor::Corner => (id, at),
        Anchor::Center => {
            let pos = Point2D::new(at.x - width / 2.0, at.y - height / 2.0);
            let corner = next();
            changes.push(point(corner, pos));
            (corner, pos)
        }
    };
    let opposite = Point2D::new(first.1.x + width, first.1.y + height);
    let other = next();
    changes.push(point(other, opposite));
    let rectangle = Rectangle::between(first, (other, opposite), &mut changes, &mut next)?;
    if anchor == Anchor::Center {
        rectangle.center_at(id, &mut changes, &mut next);
    }
    let [width_constraint, height_constraint] =
        rectangle.sizes(anchor, width, height).map(|constraint| {
            let id = next();
            changes.push(Change::AddConstraint { id, constraint });
            id
        });
    Some(Dimensioned {
        rectangle,
        anchor: id,
        width_constraint,
        height_constraint,
        changes,
    })
}
