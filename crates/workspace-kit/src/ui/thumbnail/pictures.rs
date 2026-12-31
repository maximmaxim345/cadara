//! Pictures lying in the model, such as reference images, drawn once its triangles are.
use super::{Frame, OverBudget, SUPERSAMPLE};
use std::ops::Range;

/// One size of a picture, its RGBA rows from the top.
#[derive(Clone, Copy, Debug)]
pub struct Level<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

/// Where a picture comes from. It is asked only for one that reaches the drawn part and shows, and
/// each before the next, so a source need not hold them all.
pub trait Source {
    /// Calls `draw` with the picture, then each half as large, or not at all when there is none.
    fn read(&self, draw: &mut dyn FnMut(&[Level<'_>]));
}

impl Source for Vec<Level<'_>> {
    fn read(&self, draw: &mut dyn FnMut(&[Level<'_>])) {
        draw(self);
    }
}

/// A picture on a plane, in camera coordinates.
#[derive(Clone)]
pub struct Picture<'a> {
    pub source: &'a dyn Source,
    pub top_left: [f64; 3],
    /// From the top left corner to the top right one.
    pub right: [f64; 3],
    /// From the top left corner to the bottom left one.
    pub down: [f64; 3],
    /// From 0 to 1, opaque at 1.
    pub opacity: f32,
}

/// How pictures and bodies cover each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layering {
    /// By their distance to the eye, like in the viewport.
    #[default]
    Depth,
    /// The pictures lie over the bodies.
    Over,
    /// The pictures lie over the bodies, whose edges are drawn on top.
    Outlines,
}

/// Pictures in the order they are drawn.
#[derive(Clone, Copy, Default)]
pub struct Pictures<'a> {
    pub list: &'a [Picture<'a>],
    pub layering: Layering,
}

/// Magenta, which no shaded body and few photos have.
pub(super) const LINE: [f32; 4] = [225.0, 0.0, 150.0, 255.0];

/// The supersamples of a tile and where they lie in the frame.
pub(super) struct Samples {
    pub color: Vec<[f32; 4]>,
    /// The least number where nothing is drawn.
    pub depth: Vec<f64>,
    pub columns: Range<u32>,
    pub rows: Range<u32>,
}

impl Samples {
    pub(super) const fn stride(&self) -> usize {
        (self.columns.end - self.columns.start) as usize * SUPERSAMPLE as usize
    }
}

impl Level<'_> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped into the picture"
    )]
    fn sample(&self, u: f64, v: f64) -> [f32; 4] {
        let split = |at: f64, side: u32| {
            let at = at.mul_add(f64::from(side), -0.5);
            let at = at.clamp(0.0, f64::from(side - 1));
            let low = at as u32;
            (low, (low + 1).min(side - 1), (at - at.floor()) as f32)
        };
        let ((x0, x1, fx), (y0, y1, fy)) = (split(u, self.width), split(v, self.height));
        let texel = |x: u32, y: u32| {
            let at = (y as usize * self.width as usize + x as usize) * 4;
            [0, 1, 2, 3].map(|i| f32::from(self.rgba[at + i]))
        };
        let (upper, lower) = (
            [x0, x1].map(|x| texel(x, y0)),
            [x0, x1].map(|x| texel(x, y1)),
        );
        [0, 1, 2, 3].map(|i| {
            let along = |[from, to]: [[f32; 4]; 2]| (to[i] - from[i]).mul_add(fx, from[i]);
            let (top, bottom) = (along(upper), along(lower));
            (bottom - top).mul_add(fy, top)
        })
    }
}

/// Lays `color` with its alpha over `sample`.
fn cover(sample: &mut [f32; 4], color: [f32; 4], opacity: f32) {
    let alpha = color[3] / 255.0 * opacity;
    let below = sample[3] / 255.0 * (1.0 - alpha);
    let total = alpha + below;
    if total > 0.0 {
        for (held, over) in sample.iter_mut().zip(color).take(3) {
            *held = over.mul_add(alpha, *held * below) / total;
        }
        sample[3] = total * 255.0;
    }
}

impl Pictures<'_> {
    /// Draws every picture unless the samples they reach go over `budget`.
    pub(super) fn draw(
        &self,
        frame: &Frame,
        samples: &mut Samples,
        budget: &mut u64,
    ) -> Result<(), OverBudget> {
        for picture in self.list {
            picture.draw(frame, samples, self.layering, budget)?;
        }
        Ok(())
    }
}

impl Picture<'_> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clipped to the frame"
    )]
    fn draw(
        &self,
        frame: &Frame,
        samples: &mut Samples,
        layering: Layering,
        budget: &mut u64,
    ) -> Result<(), OverBudget> {
        if self.opacity <= 0.0 {
            return Ok(());
        }
        let to_screen = frame.screen();
        let corner = |right: f64, down: f64| {
            to_screen([0, 1, 2].map(|i| {
                self.right[i].mul_add(right, self.down[i].mul_add(down, self.top_left[i]))
            }))
        };
        let corners = [
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(0.0, 1.0),
            corner(1.0, 1.0),
        ];
        let [origin, right, down, _] = corners;
        let across = [0, 1, 2].map(|i| right[i] - origin[i]);
        let along = [0, 1, 2].map(|i| down[i] - origin[i]);
        let area = across[0].mul_add(along[1], -across[1] * along[0]);
        // Seen from its edge.
        if area.abs() < 1e-6 {
            return Ok(());
        }
        let reach = |axis: usize, side: &Range<u32>| {
            let at = corners.map(|corner| corner[axis]);
            let low = at.into_iter().fold(f64::MAX, f64::min);
            let high = at.into_iter().fold(f64::MIN, f64::max);
            let end = (high.ceil() as u32).min(side.end * SUPERSAMPLE);
            (low.floor() as u32).max(side.start * SUPERSAMPLE)..end
        };
        let (xs, ys) = (reach(0, &samples.columns), reach(1, &samples.rows));
        let reached = xs.len() as u64 * ys.len() as u64;
        if reached == 0 {
            return Ok(());
        }
        *budget = budget.checked_sub(reached).ok_or(OverBudget::Pictures)?;
        let shape = ([origin, across, along], area);
        self.source.read(&mut |levels| {
            self.paint(levels, shape, [&xs, &ys], samples, layering);
        });
        Ok(())
    }

    /// Lays `levels` over the samples in `xs` and `ys`. `shape` is its top left corner on the
    /// screen, the ways along its sides and their area.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clipped to the frame"
    )]
    fn paint(
        &self,
        levels: &[Level<'_>],
        ([origin, across, along], area): ([[f64; 3]; 3], f64),
        [xs, ys]: [&Range<u32>; 2],
        samples: &mut Samples,
        layering: Layering,
    ) {
        let Some(full) = levels.first() else {
            return;
        };
        // How many of its pixels lie between two samples, along the axis with more of them.
        let (w, h) = (f64::from(full.width), f64::from(full.height));
        let step = |axis: usize| (along[axis] * w).hypot(across[axis] * h) / area.abs();
        let level = step(0).max(step(1)).log2().max(0.0) as usize;
        let level = levels[level.min(levels.len() - 1)];
        let left = samples.columns.start * SUPERSAMPLE;
        let top = samples.rows.start * SUPERSAMPLE;
        let stride = samples.stride();
        for y in ys.clone() {
            let dy = f64::from(y) + 0.5 - origin[1];
            for x in xs.clone() {
                let dx = f64::from(x) + 0.5 - origin[0];
                let u = dx.mul_add(along[1], -dy * along[0]) / area;
                let v = across[0].mul_add(dy, -across[1] * dx) / area;
                if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                    continue;
                }
                let at = (y - top) as usize * stride + (x - left) as usize;
                // A picture on a face covers it.
                let here = across[2].mul_add(u, along[2].mul_add(v, origin[2]));
                let bias = (here.abs() * 1e-9).max(1e-6);
                if layering != Layering::Depth || here + bias >= samples.depth[at] {
                    cover(&mut samples.color[at], level.sample(u, v), self.opacity);
                }
            }
        }
    }
}
