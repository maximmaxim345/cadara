//! Software rendering of document thumbnails and orthographic model images
//! on a transparent background.

use std::ops::Range;

mod pictures;
mod spans;
mod steps;

use pictures::Samples;
pub use pictures::{Layering, Level, Picture, Pictures, Source};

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

/// The color each of `bodies` draws in.
#[must_use]
pub fn bases(bodies: Vec<Option<std::sync::Arc<materials::Resolved>>>) -> Vec<[f32; 3]> {
    bodies
        .into_iter()
        .map(|body| {
            body.and_then(|body| body.look()).map_or(BASE, |look| {
                material_base(materials::srgb8(look.base_color))
            })
        })
        .collect()
}

/// The color of each triangle of `mesh`, a mesh of `shape` or of a copy of it, from the color of
/// each solid.
#[must_use]
pub fn triangle_bases(
    shape: &occara::shape::Shape,
    mesh: &occara::shape::MappedMesh,
    solids: &[[f32; 3]],
) -> Vec<[f32; 3]> {
    use occara::shape::Shape;
    if solids.iter().all(|base| *base == BASE) {
        return Vec::new();
    }
    let of_face: std::collections::HashMap<u64, [f32; 3]> = shape
        .solids()
        .iter()
        .zip(solids)
        .flat_map(|(solid, base)| {
            solid
                .faces()
                .map(|face| (Shape::from_face(&face).identity_hash(), *base))
        })
        .collect();
    let mut bases = vec![BASE; mesh.indices().len() / 3];
    for (span, face) in mesh.face_spans().iter().zip(shape.faces()) {
        if let Some(base) = of_face.get(&Shape::from_face(&face).identity_hash()) {
            bases[span.start / 3..(span.start + span.count) / 3].fill(*base);
        }
    }
    bases
}

/// Renders the Z-up triangles `indices` of `positions` fitted into transparent RGBA pixels, the
/// n-th triangle in the color `base(n)` where the light falls straight on it.
///
/// # Panics
/// If the supersampled dimensions or the sample count overflow.
#[must_use]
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
    let projected: Vec<[f64; 3]> = positions
        .iter()
        .map(|p| [dot(*p, right), dot(*p, up), dot(*p, eye)])
        .collect();
    if projected.is_empty() || width == 0 || height == 0 {
        return vec![0; (width * height * 4) as usize];
    }
    let (mut min, mut max) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in &projected {
        min = [min[0].min(p[0]), min[1].min(p[1])];
        max = [max[0].max(p[0]), max[1].max(p[1])];
    }
    let span = [(max[0] - min[0]).max(1e-9), (max[1] - min[1]).max(1e-9)];
    let scale = (f64::from(sw) * 0.9 / span[0]).min(f64::from(sh) * 0.9 / span[1]);
    let center = [f64::midpoint(min[0], max[0]), f64::midpoint(min[1], max[1])];
    let frame = Frame {
        width,
        height,
        center,
        pixels_per_unit: scale / f64::from(SUPERSAMPLE),
        cut: None,
    };
    let mesh = Triangles {
        positions,
        projected: &projected,
        indices,
        hatches: &[],
    };
    let pictures = Pictures::default();
    let whole = [0..width, 0..height];
    draw::<false>(&frame, whole, &mesh, base, u64::MAX, 0.0, pictures)
        .expect("an in-memory thumbnail fits the unrestricted sample budget")
}

/// A plane in camera coordinates. Keep points with normal dot position <= distance.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub normal: [f64; 3],
    pub distance: f64,
    pub hatch: bool,
}

/// Drafting pattern for one body of a section. Number bodies in placement
/// order, including hidden ones, so hiding a neighbor keeps the same ink.
#[derive(Clone, Copy, Debug)]
pub struct Hatch {
    reverse: bool,
    spacing: u8,
    style: Style,
}

#[derive(Clone, Copy, Debug)]
enum Style {
    Single,
    Paired,
    Alternating,
}

impl Hatch {
    /// Alternate the angle, spacing and line style as in the viewport's
    /// `faces.wgsl`. Body zero keeps the original 12 pixel diagonal repeat.
    #[must_use]
    pub const fn for_body(body: usize) -> Self {
        let style = match body / 8 % 3 {
            0 => Style::Single,
            1 => Style::Paired,
            _ => Style::Alternating,
        };
        let intervals = match style {
            Style::Paired => [20, 26, 34, 45],
            _ => [12, 16, 21, 28],
        };
        Self {
            reverse: body % 2 == 1,
            spacing: intervals[body / 2 % 4],
            style,
        }
    }

    fn ink(self, x: u32, y: u32) -> bool {
        // Full-frame supersample coordinates. The other diagonal can be
        // negative, including in the middle of a tile.
        let unit = i64::from(SUPERSAMPLE);
        let x = i64::from(x);
        let y = if self.reverse {
            -i64::from(y)
        } else {
            i64::from(y)
        };
        let across = x + y;
        let spacing = i64::from(self.spacing) * unit;
        let phase = across.rem_euclid(spacing);
        if matches!(self.style, Style::Paired) && (6 * unit..8 * unit).contains(&phase) {
            return true;
        }
        phase < 2 * unit
            && (!matches!(self.style, Style::Alternating)
                || across.div_euclid(spacing) % 2 == 0
                || (x - y).rem_euclid(14 * unit) < 8 * unit)
    }
}

impl Cut {
    // A face on the plane belongs to the solid on its inward side.
    fn removes(self, sides: [f64; 3], normal: [f64; 3]) -> bool {
        sides.iter().all(|&d| d >= -1e-9)
            && (sides.iter().any(|&d| d > 1e-9) || dot(normal, self.normal) < 0.0)
    }

    // As in the viewport's behind-cut pass, the nearest kept surface is
    // a back face where the ray enters a solid through the cutting plane.
    // Tint the paper and ink so a highlighted body still stands out.
    fn cap(self, x: u32, y: u32, base: [f32; 3], hatch: Hatch) -> [f32; 4] {
        let line = self.hatch && hatch.ink(x, y);
        let [red, green, blue] = base.map(|c| {
            if line {
                c * 0.4
            } else {
                c.mul_add(0.45, 140.0)
            }
        });
        [red, green, blue, 255.0]
    }
}

/// An orthographic view of a mesh already projected onto right, up and toward the eye.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub center: [f64; 2],
    pub pixels_per_unit: f64,
    /// Only section closed, outward-oriented solids.
    pub cut: Option<Cut>,
}

impl Frame {
    // Keep projection in the full frame. Only buffer indices are local
    // to the tile, including when a step needs the surrounding pixels.
    fn screen(&self) -> impl Fn([f64; 3]) -> [f64; 3] + '_ {
        let scale = self.pixels_per_unit * f64::from(SUPERSAMPLE);
        let [x, y] = [self.width, self.height].map(|n| f64::from(n) * f64::from(SUPERSAMPLE) / 2.0);
        move |p| {
            [
                (p[0] - self.center[0]).mul_add(scale, x),
                (self.center[1] - p[1]).mul_add(scale, y),
                p[2],
            ]
        }
    }

    /// Draw camera-space triangles, returning None when the frame or the
    /// raster work exceeds the budget in supersamples. Thin triangles pay
    /// for each scanline and the samples in its clipped span.
    #[must_use]
    pub fn render(
        &self,
        projected: &[[f64; 3]],
        indices: &[usize],
        base: impl Fn(usize) -> [f32; 3],
        budget: u64,
    ) -> Option<Vec<u8>> {
        self.render_tile(
            [0..self.width, 0..self.height],
            projected,
            indices,
            base,
            budget,
        )
    }

    /// Render columns and rows of this frame, measured from the top left.
    /// Empty or out-of-frame ranges and tiles over budget return None.
    /// Only the tile needs storage, even when the frame is much larger.
    #[must_use]
    pub fn render_tile(
        &self,
        tile: [Range<u32>; 2],
        projected: &[[f64; 3]],
        indices: &[usize],
        base: impl Fn(usize) -> [f32; 3],
        budget: u64,
    ) -> Option<Vec<u8>> {
        if tile[0].end > self.width || tile[1].end > self.height {
            return None;
        }
        let mesh = Triangles {
            positions: projected,
            projected,
            indices,
            hatches: &[],
        };
        let pictures = Pictures::default();
        draw::<false>(self, tile, &mesh, base, budget, -1e-12, pictures).ok()
    }

    /// Like [`Self::render_tile`], with visible steps between parallel
    /// faces outlined and one cap pattern per triangle. All
    /// triangles of the same body should use the same [`Hatch`]. An empty
    /// slice uses the first pattern throughout. Any other mismatch returns
    /// `None`. A one-pixel rim around the tile counts against the budget.
    #[must_use]
    pub fn render_model_tile(
        &self,
        tile: [Range<u32>; 2],
        projected: &[[f64; 3]],
        indices: &[usize],
        base: impl Fn(usize) -> [f32; 3],
        hatches: &[Hatch],
        budget: u64,
    ) -> Option<Vec<u8>> {
        let mesh = (projected, indices, hatches);
        self.render_scene_tile(tile, mesh, base, Pictures::default(), budget)
            .ok()
    }

    /// Like [`Self::render_model_tile`] of the points, triangles and hatches of `mesh`, with
    /// `pictures` lying in the model.
    ///
    /// # Errors
    /// Says what went over `budget`. A tile outside the frame or hatches that don't match count as
    /// the bodies.
    pub fn render_scene_tile(
        &self,
        tile: [Range<u32>; 2],
        (projected, indices, hatches): (&[[f64; 3]], &[usize], &[Hatch]),
        base: impl Fn(usize) -> [f32; 3],
        pictures: Pictures<'_>,
        budget: u64,
    ) -> Result<Vec<u8>, OverBudget> {
        if !hatches.is_empty() && hatches.len() != indices.len() / 3 {
            return Err(OverBudget::Bodies);
        }
        if tile[0].end > self.width || tile[1].end > self.height || tile.iter().any(Range::is_empty)
        {
            return Err(OverBudget::Bodies);
        }
        let mesh = Triangles {
            positions: projected,
            projected,
            indices,
            hatches,
        };
        // Both triangles sharing an edge can round an on-edge weight
        // slightly negative, letting the back face show as a false cap.
        let padded = steps::pad(&tile, self);
        let rim = padded.clone();
        let pixels = draw::<true>(self, rim, &mesh, base, budget, -1e-12, pictures)?;
        Ok(steps::trim(pixels, &padded, tile))
    }
}

/// What took more work than a picture may.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverBudget {
    Bodies,
    Pictures,
}

struct Triangles<'a> {
    positions: &'a [[f64; 3]],
    projected: &'a [[f64; 3]],
    indices: &'a [usize],
    hatches: &'a [Hatch],
}

fn draw<const MARK_STEPS: bool>(
    frame: &Frame,
    region: [Range<u32>; 2],
    mesh: &Triangles<'_>,
    base: impl Fn(usize) -> [f32; 3],
    budget: u64,
    min_weight: f64,
    pictures: Pictures<'_>,
) -> Result<Vec<u8>, OverBudget> {
    let (drawn, visible, budget) =
        rasterize::<MARK_STEPS>(frame, region, mesh, base, budget, min_weight)
            .ok_or(OverBudget::Bodies)?;
    finish(frame, drawn, mesh, visible, pictures, budget)
}

/// The samples of the triangles, which of them each shows, and what is left of `budget`. `None`
/// when that isn't enough.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pixel coordinates and color channels are small, clamped numbers"
)]
fn rasterize<const MARK_STEPS: bool>(
    frame: &Frame,
    [columns, rows]: [Range<u32>; 2],
    mesh: &Triangles<'_>,
    base: impl Fn(usize) -> [f32; 3],
    mut budget: u64,
    min_weight: f64,
) -> Option<(Samples, Option<steps::Visible>, u64)> {
    let projected = mesh.projected;
    let right = columns.end.checked_mul(SUPERSAMPLE)?;
    let bottom = rows.end.checked_mul(SUPERSAMPLE)?;
    let (left, top) = (columns.start * SUPERSAMPLE, rows.start * SUPERSAMPLE);
    let sw = right.checked_sub(left)?;
    let count = sw.checked_mul(bottom.checked_sub(top)?)?;
    if count == 0 || u64::from(count) > budget {
        return None;
    }
    let to_screen = frame.screen();
    let light = normalize([0.4, -0.8, 1.0]);
    let mut visible = if MARK_STEPS {
        Some(steps::Visible::new(count, mesh.indices.len() / 3)?)
    } else {
        None
    };
    let mut samples = vec![[0.0f32; 4]; count as usize];
    let mut depth = vec![f64::MIN; count as usize];
    for (n, triangle) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let (Some(va), Some(vb), Some(vc)) = (
            mesh.positions.get(triangle[0]),
            mesh.positions.get(triangle[1]),
            mesh.positions.get(triangle[2]),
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
        let x0 = (p0[0].min(p1[0]).min(p2[0]).floor() as u32).max(left);
        let x1 = (p0[0].max(p1[0]).max(p2[0]).ceil() as u32).min(right - 1);
        let y0 = (p0[1].min(p1[1]).min(p2[1]).floor() as u32).max(top);
        let y1 = (p0[1].max(p1[1]).max(p2[1]).ceil() as u32).min(bottom - 1);
        if x0 > x1 || y0 > y1 {
            continue;
        }
        let section = frame.cut.map(|plane| {
            let sides = triangle.map(|index| dot(projected[index], plane.normal) - plane.distance);
            let hatch = mesh.hatches.get(n).copied().unwrap_or(Hatch::for_body(0));
            (plane, sides, hatch)
        });
        if section.is_some_and(|(plane, sides, _)| plane.removes(sides, normal)) {
            continue;
        }
        let cap = frame
            .cut
            .is_some_and(|plane| plane.normal[2] > 0.0 && normal[2] < 0.0);
        let spans = spans::Spans::new(
            [p0, p1, p2],
            x0..x1 + 1,
            y1 - y0 + 1,
            area,
            min_weight,
            &mut budget,
        )?;
        for y in y0..=y1 {
            let py = f64::from(y) + 0.5;
            for x in spans.row(py, &mut budget)? {
                let [l0, l1, l2] = spans.weights(x, py);
                if l0 < min_weight || l1 < min_weight || l2 < min_weight {
                    continue;
                }
                let here = l0.mul_add(p0[2], l1.mul_add(p1[2], l2 * p2[2]));
                let index = ((y - top) * sw + (x - left)) as usize;
                if here > depth[index] {
                    let mut sample = color;
                    if let Some((plane, [d0, d1, d2], hatch)) = section {
                        if l0.mul_add(d0, l1.mul_add(d1, l2 * d2)) > 1e-9 {
                            continue;
                        }
                        if cap {
                            sample = plane.cap(x, y, base, hatch);
                        }
                    }
                    if let Some(visible) = &mut visible {
                        visible.record(index, n, cap);
                    }
                    depth[index] = here;
                    samples[index] = sample;
                }
            }
        }
    }
    let drawn = Samples {
        color: samples,
        depth,
        columns,
        rows,
    };
    Some((drawn, visible, budget))
}

/// Inks steps, lays the pictures into the drawn triangles and makes pixels of the samples.
fn finish(
    frame: &Frame,
    mut drawn: Samples,
    mesh: &Triangles<'_>,
    visible: Option<steps::Visible>,
    pictures: Pictures<'_>,
    mut budget: u64,
) -> Result<Vec<u8>, OverBudget> {
    let stride = drawn.stride();
    if let Some(visible) = &visible {
        visible.ink(&mut drawn.color, stride, mesh);
    }
    pictures.draw(frame, &mut drawn, &mut budget)?;
    if let Some(visible) = visible.filter(|_| pictures.layering == Layering::Outlines) {
        for at in 0..drawn.color.len() {
            if visible.edge(at, stride, mesh, &drawn.depth) {
                drawn.color[at] = pictures::LINE;
            }
        }
    }
    let [width, height] = [&drawn.columns, &drawn.rows].map(|side| side.end - side.start);
    Ok(resolve(&drawn.color, width, height))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "averages of a few nonnegative color samples"
)]
fn resolve(samples: &[[f32; 4]], width: u32, height: u32) -> Vec<u8> {
    let sw = width * SUPERSAMPLE;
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
                        // Only a picture beside the bodies lets some of the background through.
                        let share = sample[3] / 255.0;
                        covered += share;
                        for (total, value) in sum.iter_mut().zip(sample) {
                            *total = share.mul_add(value, *total);
                        }
                    }
                }
            }
            for total in sum {
                let shown = if covered > 0.0 { total / covered } else { 0.0 };
                pixels.push(shown.round() as u8);
            }
            pixels.push((covered / count * 255.0).round() as u8);
        }
    }
    pixels
}
