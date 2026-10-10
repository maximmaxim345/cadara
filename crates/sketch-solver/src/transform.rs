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
