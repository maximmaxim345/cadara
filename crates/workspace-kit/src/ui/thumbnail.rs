//! Software rendering of document thumbnails: an isometric, flat shaded
//! view of a triangle mesh on a transparent background.

/// Width of a stored thumbnail in pixels.
pub const WIDTH: u32 = 128;
/// Height of a stored thumbnail in pixels.
pub const HEIGHT: u32 = 80;

/// What rendering a document produced.
#[derive(Debug, Clone)]
pub enum Rendered {
    /// RGBA pixels of [`WIDTH`] times [`HEIGHT`].
    Image(Vec<u8>),
    /// The document holds nothing to show.
    Empty,
    /// The document did not build, so the last good thumbnail stays.
    Failed,
}

/// Samples per pixel along each axis, averaged down for smooth edges.
const SUPERSAMPLE: u32 = 2;

/// The color of a lit face without a material, the blue grey of the viewport.
pub const BASE: [f32; 3] = [168.0, 176.0, 214.0];

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0].mul_add(b[0], a[1].mul_add(b[1], a[2] * b[2]))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1].mul_add(b[2], -a[2] * b[1]),
        a[2].mul_add(b[0], -a[0] * b[2]),
        a[0].mul_add(b[1], -a[1] * b[0]),
    ]
}

fn normalize(a: [f64; 3]) -> [f64; 3] {
    let length = dot(a, a).sqrt();
    if length == 0.0 {
        a
    } else {
        [a[0] / length, a[1] / length, a[2] / length]
    }
}

/// The color of a lit face whose material has the sRGB color `srgb`, light enough on a near black
/// one to tell its faces apart, like in the viewport.
#[must_use]
pub fn material_base(srgb: [u8; 3]) -> [f32; 3] {
    let shown = srgb.map(|c| f32::from(c) / 255.0);
    let brightness = shown[0].mul_add(0.2126, shown[1].mul_add(0.7152, shown[2] * 0.0722));
    // Fades out with the brightest channel, as in `faces.wgsl`.
    let t = ((shown[0].max(shown[1]).max(shown[2]) - 0.2) / 0.7).clamp(0.0, 1.0);
    let dark = (t * t).mul_add(-2.0f32.mul_add(-t, 3.0), 1.0);
    let lift = dark * (brightness.hypot(0.25) - brightness);
    shown.map(|c| ((c + lift) * 255.0).min(255.0))
}

/// Renders the Z-up triangles `indices` of `positions` fitted into transparent RGBA pixels, the
/// n-th triangle in the color `base(n)` where the light falls straight on it.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "pixel coordinates and color channels are small, clamped numbers"
)]
pub fn render(
    positions: &[[f64; 3]],
    indices: &[usize],
    base: impl Fn(usize) -> [f32; 3],
    width: u32,
    height: u32,
) -> Vec<u8> {
    let (sw, sh) = (width * SUPERSAMPLE, height * SUPERSAMPLE);
    let eye = normalize([1.0, -1.0, 1.0]);
    let right = normalize(cross([0.0, 0.0, 1.0], eye));
    let up = cross(eye, right);
    let light = normalize([0.4, -0.8, 1.0]);
    let projected: Vec<[f64; 3]> = positions
        .iter()
        .map(|p| [dot(*p, right), dot(*p, up), dot(*p, eye)])
        .collect();
    if projected.is_empty() {
        return vec![0; (width * height * 4) as usize];
    }
    let mut samples = vec![[0.0f32; 4]; (sw * sh) as usize];
    let (mut min, mut max) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in &projected {
        min = [min[0].min(p[0]), min[1].min(p[1])];
        max = [max[0].max(p[0]), max[1].max(p[1])];
    }
    let span = [(max[0] - min[0]).max(1e-9), (max[1] - min[1]).max(1e-9)];
    let scale = (f64::from(sw) * 0.9 / span[0]).min(f64::from(sh) * 0.9 / span[1]);
    let center = [f64::midpoint(min[0], max[0]), f64::midpoint(min[1], max[1])];
    let to_screen = |p: [f64; 3]| {
        [
            (p[0] - center[0]).mul_add(scale, f64::from(sw) / 2.0),
            (center[1] - p[1]).mul_add(scale, f64::from(sh) / 2.0),
            p[2],
        ]
    };
    let mut depth = vec![f64::MIN; (sw * sh) as usize];
    for (n, triangle) in indices.as_chunks::<3>().0.iter().enumerate() {
        let (Some(va), Some(vb), Some(vc)) = (
            positions.get(triangle[0]),
            positions.get(triangle[1]),
            positions.get(triangle[2]),
        ) else {
            continue;
        };
        let normal = normalize(cross(sub(*vb, *va), sub(*vc, *va)));
        let shade = dot(normal, light).abs().mul_add(0.6, 0.4) as f32;
        let base = base(n);
        let color = [base[0] * shade, base[1] * shade, base[2] * shade, 255.0];
        let [p0, p1, p2] = [
            to_screen(projected[triangle[0]]),
            to_screen(projected[triangle[1]]),
            to_screen(projected[triangle[2]]),
        ];
        let area = (p1[0] - p0[0]).mul_add(p2[1] - p0[1], -(p2[0] - p0[0]) * (p1[1] - p0[1]));
        if area.abs() < 1e-12 {
            continue;
        }
        let x0 = p0[0].min(p1[0]).min(p2[0]).floor().max(0.0) as u32;
        let x1 = (p0[0].max(p1[0]).max(p2[0]).ceil() as u32).min(sw - 1);
        let y0 = p0[1].min(p1[1]).min(p2[1]).floor().max(0.0) as u32;
        let y1 = (p0[1].max(p1[1]).max(p2[1]).ceil() as u32).min(sh - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                let edge = |u: [f64; 3], v: [f64; 3]| {
                    (v[0] - u[0]).mul_add(py - u[1], -(v[1] - u[1]) * (px - u[0])) / area
                };
                let (l0, l1, l2) = (edge(p1, p2), edge(p2, p0), edge(p0, p1));
                if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                    continue;
                }
                let here = l0.mul_add(p0[2], l1.mul_add(p1[2], l2 * p2[2]));
                let index = (y * sw + x) as usize;
                if here > depth[index] {
                    depth[index] = here;
                    samples[index] = color;
                }
            }
        }
    }
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    let count = (SUPERSAMPLE * SUPERSAMPLE) as f32;
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0f32; 3];
            let mut covered = 0.0f32;
            for sy in 0..SUPERSAMPLE {
                for sx in 0..SUPERSAMPLE {
                    let sample =
                        samples[((y * SUPERSAMPLE + sy) * sw + x * SUPERSAMPLE + sx) as usize];
                    if sample[3] > 0.0 {
                        covered += 1.0;
                        for (total, value) in sum.iter_mut().zip(sample) {
                            *total += value;
                        }
                    }
                }
            }
            for total in sum {
                pixels.push((total / covered.max(1.0)).round() as u8);
            }
            pixels.push((covered / count * 255.0).round() as u8);
        }
    }
    pixels
}
