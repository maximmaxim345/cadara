//! The few vector operations the crate needs on plain arrays.

pub type V2 = [f64; 2];
pub type V3 = [f64; 3];

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// `a` at length 1, or `None` when it is too short to point anywhere.
pub fn unit(a: V3) -> Option<V3> {
    let l = length(a);
    (l > 1e-12).then(|| scale(a, 1.0 / l))
}

pub fn lerp(a: V3, b: V3, t: f64) -> V3 {
    add(a, scale(sub(b, a), t))
}

/// `a` without its part along the unit vector `d`.
pub fn across(a: V3, d: V3) -> V3 {
    sub(a, scale(d, dot(a, d)))
}

pub fn sub2(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub fn dot2(a: V2, b: V2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub fn cross2(a: V2, b: V2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

pub fn length2(a: V2) -> f64 {
    dot2(a, a).sqrt()
}

pub fn lerp2(a: V2, b: V2, t: f64) -> V2 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
/// Two unit vectors across the unit vector `axis`, right handed with it, the first nearest to `toward`.
pub fn basis(axis: V3, toward: V3) -> (V3, V3) {
    let first = unit(across(toward, axis))
        .or_else(|| unit(across([1.0, 0.0, 0.0], axis)))
        .or_else(|| unit(across([0.0, 1.0, 0.0], axis)))
        .unwrap_or([0.0, 0.0, 1.0]);
    (first, cross(axis, first))
}
