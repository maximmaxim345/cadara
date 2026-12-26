use super::ColorVertex;
use glam::Vec3;

/// Distance in pixels to an edge that does not fade.
const INSIDE: f32 = 1.0;
/// Least share of its size a shape seen at a flat angle is taken to keep on screen.
const LEAST_FACING: f32 = 0.15;
/// Cosine of the largest bend between two pieces of a band taken for a curve, 30 degrees.
const SMOOTH: f32 = 0.866;

/// Flat shapes in one color each, whose edges fade over the pixel they cross. Each shape reaches
/// a pixel past its edges, and `fs_color` in `overlay.wgsl` fades that by the distances to them.
pub(super) struct SoftShapes {
    pub(super) triangles: Vec<ColorVertex>,
    /// Direction the camera looks along.
    front: Vec3,
    /// Size of a logical pixel where the shapes are.
    pixel: f32,
}

impl SoftShapes {
    pub(super) const fn new(front: Vec3, pixel: f32) -> Self {
        Self {
            triangles: Vec::new(),
            front,
            pixel,
        }
    }

    /// Sets the size of a logical pixel for the shapes that follow.
    pub(super) const fn set_pixel(&mut self, pixel: f32) {
        self.pixel = pixel;
    }

    /// How far a shape in the plane of `a` and `b` reaches past its edges to cover a pixel more.
    fn reach(&self, a: Vec3, b: Vec3) -> f32 {
        let facing = a.cross(b).normalize_or_zero().dot(self.front).abs();
        self.pixel / facing.max(LEAST_FACING)
    }

    fn push(&mut self, corners: [(Vec3, [f32; 4]); 3], color: [f32; 4]) {
        self.triangles
            .extend(corners.map(|(pos, edges)| ColorVertex { pos, color, edges }));
    }

    /// A rectangle around `at` with the half sides `along` and `across`, whose two ends and two
    /// sides fade when `[ends, sides]`.
    pub(super) fn rectangle(
        &mut self,
        at: Vec3,
        along: Vec3,
        across: Vec3,
        [ends, sides]: [bool; 2],
        color: [f32; 4],
    ) {
        let (reach, pixel) = (self.reach(along, across), self.pixel);
        let side = |half: Vec3, fades: bool| {
            let length = half.length();
            let past = if fades { reach } else { 0.0 };
            let grown = half * ((length + past) / length);
            let distances = move |to: f32| {
                if fades {
                    let at = to * (length + past);
                    [(length - at) / pixel, (length + at) / pixel]
                } else {
                    [INSIDE; 2]
                }
            };
            (grown, distances)
        };
        let (along, end_distances) = side(along, ends);
        let (across, side_distances) = side(across, sides);
        let corner = |u: f32, v: f32| {
            let ([a, b], [c, d]) = (end_distances(u), side_distances(v));
            (at + along * u + across * v, [a, b, c, d])
        };
        let corners = [
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ];
        self.push([corners[0], corners[1], corners[2]], color);
        self.push([corners[0], corners[2], corners[3]], color);
    }

    /// A band `width` wide along `line`, facing the camera. Its ends do not fade.
    pub(super) fn strip(&mut self, line: &[Vec3], width: f32, color: [f32; 4]) {
        let across = |pair: &[Vec3]| (pair[1] - pair[0]).cross(self.front).try_normalize();
        let sides: Vec<Option<Vec3>> = line.windows(2).map(across).collect();
        let (half, pixel) = (width / 2.0, self.pixel);
        for (i, pair) in line.windows(2).enumerate() {
            let Some(side) = sides[i] else {
                continue;
            };
            // Pieces of a curve meet on the line between them, which leaves no gap at its outside.
            let meeting = |next: Option<&Option<Vec3>>| match next {
                Some(Some(next)) if next.dot(side) > SMOOTH => {
                    let middle = (*next + side).normalize();
                    middle / middle.dot(side)
                }
                _ => side,
            };
            let ends = [
                (
                    pair[0],
                    meeting(i.checked_sub(1).and_then(|i| sides.get(i))),
                ),
                (pair[1], meeting(sides.get(i + 1))),
            ];
            let reached = half + self.reach(pair[1] - pair[0], side);
            let corner = |end: usize, way: f32| {
                let (at, side) = ends[end];
                let off = way * reached;
                let distances = [(half - off) / pixel, (half + off) / pixel];
                (
                    at + side * off,
                    [INSIDE, INSIDE, distances[0], distances[1]],
                )
            };
            let corners = [
                corner(0, -1.0),
                corner(1, -1.0),
                corner(1, 1.0),
                corner(0, 1.0),
            ];
            self.push([corners[0], corners[1], corners[2]], color);
            self.push([corners[0], corners[2], corners[3]], color);
        }
    }

    /// An arrowhead from `base` to `tip`, `half` as wide on each side of its base, on a band
    /// `width` wide along `shaft`.
    pub(super) fn arrow(
        &mut self,
        shaft: [Vec3; 2],
        width: f32,
        [base, tip]: [Vec3; 2],
        half: f32,
        color: [f32; 4],
    ) {
        let Some(side) = (tip - base).cross(self.front).try_normalize() else {
            return;
        };
        // The shaft runs under the fading base of the head, which would show a gap there.
        let end = shaft[1] + (tip - base).normalize() * self.pixel;
        self.rectangle(
            shaft[0].midpoint(end),
            (end - shaft[0]) / 2.0,
            side * width / 2.0,
            [true; 2],
            color,
        );
        let corners = [base - side * half, base + side * half, tip];
        // The length of the edge across from each corner.
        let edges = [1, 2, 0].map(|i| corners[i].distance(corners[(i + 1) % 3]));
        let around: f32 = edges.iter().sum();
        let area = half * tip.distance(base);
        let inner = 2.0 * area / around;
        let center =
            (corners[0] * edges[0] + corners[1] * edges[1] + corners[2] * edges[2]) / around;
        let past = self.reach(side, tip - base);
        let grown = (inner + past) / inner;
        let grown = [0, 1, 2].map(|i| {
            let mut distances = [-past / self.pixel; 4];
            distances[i] = (2.0 * area / edges[i]).mul_add(grown, -past) / self.pixel;
            distances[3] = INSIDE;
            (center + (corners[i] - center) * grown, distances)
        });
        self.push(grown, color);
    }

    /// A disc of `radius` around `at`, facing the camera.
    pub(super) fn disc(&mut self, at: Vec3, radius: f32, color: [f32; 4]) {
        const STEPS: u16 = 20;
        let Some(right) = self.front.any_orthonormal_vector().try_normalize() else {
            return;
        };
        let up = self.front.cross(right).normalize_or_zero();
        // Distance of the straight sides from the center.
        let inner = radius * (std::f32::consts::PI / f32::from(STEPS)).cos();
        let grown = radius * (inner + self.pixel) / inner;
        let rim = |k: u16| {
            let turn = std::f32::consts::TAU * f32::from(k) / f32::from(STEPS);
            let pos = at + (right * turn.cos() + up * turn.sin()) * grown;
            (pos, [-1.0, INSIDE, INSIDE, INSIDE])
        };
        let center = (at, [inner / self.pixel, INSIDE, INSIDE, INSIDE]);
        for k in 0..STEPS {
            self.push([center, rim(k), rim(k + 1)], color);
        }
    }
}
