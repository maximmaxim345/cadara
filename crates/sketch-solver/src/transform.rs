//! The placements of computed points, shared with code that places copies outside a solve.

type Vec2 = (f64, f64);

/// `p` moved `distance` along the direction from `from` to `to`.
#[must_use]
pub fn translated(p: Vec2, (from, to): (Vec2, Vec2), distance: f64) -> Vec2 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let scale = distance / dx.hypot(dy).max(1e-12);
    (dx.mul_add(scale, p.0), dy.mul_add(scale, p.1))
}

/// `p` turned counterclockwise about `center`.
#[must_use]
pub fn rotated(p: Vec2, center: Vec2, radians: f64) -> Vec2 {
    let (sin, cos) = radians.sin_cos();
    let (rx, ry) = (p.0 - center.0, p.1 - center.1);
    (
        rx.mul_add(cos, -(ry * sin)) + center.0,
        rx.mul_add(sin, ry * cos) + center.1,
    )
}

/// `p` reflected across the infinite line through `from` and `to`.
#[must_use]
pub fn mirrored(p: Vec2, (from, to): (Vec2, Vec2)) -> Vec2 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let along =
        (p.0 - from.0).mul_add(dx, (p.1 - from.1) * dy) / dx.mul_add(dx, dy * dy).max(1e-24);
    let foot = (dx.mul_add(along, from.0), dy.mul_add(along, from.1));
    (2.0f64.mul_add(foot.0, -p.0), 2.0f64.mul_add(foot.1, -p.1))
}

/// `p` moved `distance` along the left normal of the direction from `from` to `to`.
#[must_use]
pub fn line_offset(p: Vec2, (from, to): (Vec2, Vec2), distance: f64) -> Vec2 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let scale = distance / dx.hypot(dy).max(1e-12);
    ((-dy).mul_add(scale, p.0), dx.mul_add(scale, p.1))
}

/// `p` moved `delta` away from `center`.
#[must_use]
pub fn radial_offset(p: Vec2, center: Vec2, delta: f64) -> Vec2 {
    let (rx, ry) = (p.0 - center.0, p.1 - center.1);
    let scale = delta / rx.hypot(ry).max(1e-12);
    (rx.mul_add(scale, p.0), ry.mul_add(scale, p.1))
}

/// A curve moved to the side, as [`corner`] intersects it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Offset {
    /// The line through `from` and `to` moved `distance` to its left.
    Line { from: Vec2, to: Vec2, distance: f64 },
    /// The circle about `center` through `through`, its radius changed by `delta`.
    Circle {
        center: Vec2,
        through: Vec2,
        delta: f64,
    },
}

impl Offset {
    /// Where `p` on the source curve lands on the moved one.
    #[must_use]
    pub fn moved(&self, p: Vec2) -> Vec2 {
        match *self {
            Self::Line { from, to, distance } => line_offset(p, (from, to), distance),
            Self::Circle { center, delta, .. } => radial_offset(p, center, delta),
        }
    }
}

/// Where `first` and `second` meet nearest the two places `near` moves to, their closest point where they miss.
#[must_use]
pub fn corner(near: Vec2, first: Offset, second: Offset) -> Vec2 {
    let (on_first, on_second) = (first.moved(near), second.moved(near));
    let guess = (
        f64::midpoint(on_first.0, on_second.0),
        f64::midpoint(on_first.1, on_second.1),
    );
    let nearest = |roots: [Vec2; 2]| {
        let gap = |p: Vec2| (p.0 - guess.0).hypot(p.1 - guess.1);
        if gap(roots[0]) <= gap(roots[1]) {
            roots[0]
        } else {
            roots[1]
        }
    };
    match (first, second) {
        (
            Offset::Line { from, to, .. },
            Offset::Line {
                from: f2, to: t2, ..
            },
        ) => {
            let (u, v) = ((to.0 - from.0, to.1 - from.1), (t2.0 - f2.0, t2.1 - f2.1));
            let cross = u.0.mul_add(v.1, -u.1 * v.0);
            if cross.abs() <= 1e-9 * u.0.hypot(u.1) * v.0.hypot(v.1) {
                return guess;
            }
            let along =
                (on_second.0 - on_first.0).mul_add(v.1, -(on_second.1 - on_first.1) * v.0) / cross;
            (
                along.mul_add(u.0, on_first.0),
                along.mul_add(u.1, on_first.1),
            )
        }
        (
            Offset::Line { from, to, .. },
            Offset::Circle {
                center,
                through,
                delta,
            },
        )
        | (
            Offset::Circle {
                center,
                through,
                delta,
            },
            Offset::Line { from, to, .. },
        ) => {
            let on_line = if matches!(first, Offset::Line { .. }) {
                on_first
            } else {
                on_second
            };
            let length = (to.0 - from.0).hypot(to.1 - from.1).max(1e-12);
            let dir = ((to.0 - from.0) / length, (to.1 - from.1) / length);
            let radius = (through.0 - center.0).hypot(through.1 - center.1) + delta;
            let rel = (on_line.0 - center.0, on_line.1 - center.1);
            let half = dir.0.mul_add(rel.0, dir.1 * rel.1);
            let root = half
                .mul_add(
                    half,
                    radius.mul_add(radius, -rel.0.mul_add(rel.0, rel.1 * rel.1)),
                )
                .max(0.0)
                .sqrt();
            nearest([-root, root].map(|r| {
                let along = r - half;
                (
                    along.mul_add(dir.0, on_line.0),
                    along.mul_add(dir.1, on_line.1),
                )
            }))
        }
        (
            Offset::Circle {
                center: c1,
                through: p1,
                delta: d1,
            },
            Offset::Circle {
                center: c2,
                through: p2,
                delta: d2,
            },
        ) => {
            let r1 = (p1.0 - c1.0).hypot(p1.1 - c1.1) + d1;
            let r2 = (p2.0 - c2.0).hypot(p2.1 - c2.1) + d2;
            let (dx, dy) = (c2.0 - c1.0, c2.1 - c1.1);
            let apart = dx.hypot(dy);
            if apart <= 1e-12 {
                return guess;
            }
            let e = (dx / apart, dy / apart);
            let along = (apart.mul_add(apart, r1.mul_add(r1, -r2 * r2))) / (2.0 * apart);
            let across = r1.mul_add(r1, -along * along).max(0.0).sqrt();
            let foot = (along.mul_add(e.0, c1.0), along.mul_add(e.1, c1.1));
            nearest([-across, across].map(|h| ((-e.1).mul_add(h, foot.0), e.0.mul_add(h, foot.1))))
        }
    }
}
