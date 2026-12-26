//! Draws the sheet without a graphics card, stroke for stroke by the rules of `sheet.wgsl`,
//! which a test compares it with.

#![expect(
    clippy::suboptimal_flops,
    reason = "`mul_add` is a slow call per pixel on wasm"
)]

use super::{strokes_of, SheetPrimitive, Stroke, Strokes, CHAIN, DASHES};

/// Pixels blended so far, their color already multiplied by how much they cover.
struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<[f32; 4]>,
}

impl SheetPrimitive {
    /// The RGBA pixels of a view of `width` times `height`, row by row and clear where nothing is
    /// drawn.
    pub(in crate::sheet_view) fn pixels(&self, width: u32, height: u32) -> Vec<u8> {
        let mut canvas = Canvas {
            width,
            height,
            pixels: vec![[0.0; 4]; width as usize * height as usize],
        };
        for (origin, strokes) in &self.layers {
            let mut draw = |stroke: Stroke| canvas.draw(*origin, self.zoom, stroke);
            match strokes {
                Strokes::Made(strokes) => strokes.iter().copied().for_each(&mut draw),
                Strokes::Kept(picture) => strokes_of(picture, self.paper).for_each(&mut draw),
            }
        }
        canvas.pixels.into_iter().flat_map(bytes).collect()
    }
}

/// `pixel` with a color of its own again.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a share of 255"
)]
fn bytes([red, green, blue, alpha]: [f32; 4]) -> [u8; 4] {
    let own = |color: f32| if alpha > 0.0 { color / alpha } else { 0.0 };
    [own(red), own(green), own(blue), alpha].map(|share| (share * 255.0).round() as u8)
}

impl Canvas {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "pixels of a small picture, cut off at its edges"
    )]
    fn draw(&mut self, origin: iced::Point, zoom: f32, stroke: Stroke) {
        let on_screen = |[x, y]: [f32; 2]| [origin.x + x * zoom, origin.y - y * zoom];
        let (a, b) = (on_screen(stroke.a), on_screen(stroke.b));
        let along = [b[0] - a[0], b[1] - a[1]];
        let length = along[0].hypot(along[1]);
        let dir = if length > 1e-6 {
            along.map(|side| side / length)
        } else {
            [1.0, 0.0]
        };
        let wide = if stroke.width < 0.0 {
            -stroke.width
        } else {
            stroke.width * zoom
        };
        let line = Line {
            half_length: length / 2.0,
            half_width: wide.max(1.0) / 2.0,
            square: stroke.square > 0.5,
            run: stroke.run * zoom + length / 2.0,
            dashes: (stroke.run >= 0.0).then(|| {
                let [dash, space] = DASHES;
                let chain = stroke.chain > 0.5;
                let sides = if chain {
                    CHAIN
                } else {
                    [dash, space, dash, space]
                };
                sides.map(|side| side as f32 * zoom)
            }),
        };
        let middle = [0, 1].map(|axis| f32::midpoint(a[axis], b[axis]));
        // One pixel more on each side for the soft edge.
        let (long, thick) = (
            line.half_length + line.half_width + 1.0,
            line.half_width + 1.0,
        );
        let reach = [
            dir[0].abs() * long + dir[1].abs() * thick,
            dir[1].abs() * long + dir[0].abs() * thick,
        ];
        // Casting cuts off what lies left of the picture or above it.
        let span = |axis: usize, end: u32| {
            let first = (middle[axis] - reach[axis]).floor() as u32;
            first..((middle[axis] + reach[axis]).ceil() as u32).min(end)
        };
        for y in span(1, self.height) {
            for x in span(0, self.width) {
                let from = [x as f32 + 0.5 - middle[0], y as f32 + 0.5 - middle[1]];
                let covered = line.covers([
                    from[0] * dir[0] + from[1] * dir[1],
                    from[1] * dir[0] - from[0] * dir[1],
                ]);
                let [red, green, blue, alpha] = stroke.color;
                let alpha = alpha * covered;
                let pixel = &mut self.pixels[(y * self.width + x) as usize];
                for (below, over) in pixel.iter_mut().zip([red, green, blue, 1.0]) {
                    *below = over * alpha + *below * (1.0 - alpha);
                }
            }
        }
    }
}

/// A stroke in pixels around its middle, as the vertex shader hands it to the fragment shader.
struct Line {
    half_length: f32,
    half_width: f32,
    square: bool,
    /// From the start of a dash to the middle of the stroke.
    run: f32,
    /// Two dashes, each with the space after it, `None` for a solid line.
    dashes: Option<[f32; 4]>,
}

impl Line {
    /// The share of the pixel at `at`, along the stroke and across it, that it covers.
    fn covers(&self, at: [f32; 2]) -> f32 {
        let past = at[0].abs() - self.half_length;
        let outside = if self.square {
            past.max(at[1].abs() - self.half_width)
        } else {
            past.max(0.0).hypot(at[1]) - self.half_width
        };
        let covered = (0.5 - outside).clamp(0.0, 1.0);
        let Some([first, gap, second, end]) = self.dashes else {
            return covered;
        };
        let period = first + gap + second + end;
        let drawn = |along: f32| {
            let whole = (along / period).floor();
            let at = along - whole * period;
            let more = (at - first - gap).clamp(0.0, second);
            whole * (first + second) + at.min(first) + more
        };
        let at = (self.run + at[0]).rem_euclid(period);
        covered * (drawn(at + 0.5) - drawn(at - 0.5))
    }
}
