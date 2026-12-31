//! Scales an image down row by row, so that takes little more memory than the image it makes.

use image::{ColorType, ImageDecoder, ImageResult};

use super::buffer::Buffer;

/// The bytes one strip of an image takes as a texture.
pub(super) const STRIP_BYTES: usize = 16 << 20;

/// An image of 8 bits per channel, its rows from the top.
#[derive(Debug)]
pub(super) struct Pixels {
    pub(super) width: u32,
    pub(super) height: u32,
    /// One for gray, three for color, and one more for transparency.
    pub(super) channels: usize,
    pub(super) bytes: Buffer,
}

/// The rows of a strip of an image `width` across.
pub(super) const fn strip_rows(width: u32) -> usize {
    let rows = STRIP_BYTES / (4 * width as usize);
    if rows == 0 {
        1
    } else {
        rows
    }
}

impl Pixels {
    /// The image `decoder` reads.
    pub(super) fn read(decoder: impl ImageDecoder) -> ImageResult<Self> {
        let (width, height) = decoder.dimensions();
        let color = decoder.color_type();
        let len = width as usize * height as usize * usize::from(color.bytes_per_pixel());
        let mut bytes = Buffer::new(len);
        decoder.read_image(&mut bytes)?;
        if matches!(
            color,
            ColorType::L16 | ColorType::La16 | ColorType::Rgb16 | ColorType::Rgba16
        ) {
            for at in 0..len / 2 {
                let value = u16::from_ne_bytes([bytes[2 * at], bytes[2 * at + 1]]);
                #[allow(clippy::cast_possible_truncation, reason = "65535 / 257 is 255")]
                let rounded = ((u32::from(value) + 128) / 257) as u8;
                bytes[at] = rounded;
            }
        }
        Ok(Self {
            width,
            height,
            channels: color.channel_count().into(),
            bytes,
        })
    }

    /// The bytes of one row.
    const fn row(&self) -> usize {
        self.width as usize * self.channels
    }

    /// The image in strips of [`strip_rows`].
    pub(super) fn strips(&self) -> impl Iterator<Item = &[u8]> {
        self.bytes[..self.height as usize * self.row()].chunks(strip_rows(self.width) * self.row())
    }

    /// This image with `width` x `height` pixels, the same as `image::imageops::resize` makes with
    /// its `Triangle` filter, which holds all rows as floats in between.
    pub(super) fn scaled(&self, width: u32, height: u32) -> Self {
        let across = taps(self.width, width);
        let row = width as usize * self.channels;
        let mut bytes = Buffer::new(height as usize * row);
        let mut sums = vec![0.0; self.row()];
        for (tap, out) in taps(self.height, height).iter().zip(bytes.chunks_mut(row)) {
            sums.fill(0.0);
            let rows = self.bytes.chunks(self.row()).skip(tap.first);
            for (from, weight) in rows.zip(&tap.weights) {
                for (sum, value) in sums.iter_mut().zip(from) {
                    *sum += f32::from(*value) * weight;
                }
            }
            match self.channels {
                1 => narrow::<1>(&sums, &across, out),
                2 => narrow::<2>(&sums, &across, out),
                3 => narrow::<3>(&sums, &across, out),
                _ => narrow::<4>(&sums, &across, out),
            }
        }
        Self {
            width,
            height,
            channels: self.channels,
            bytes,
        }
    }
}

/// The pixels one scaled pixel is made of along one side, and how much each counts.
struct Tap {
    first: usize,
    weights: Vec<f32>,
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "as the image crate rounds, with sides that a float holds exactly"
)]
fn taps(old: u32, new: u32) -> Vec<Tap> {
    let ratio = old as f32 / new as f32;
    let reach = ratio.max(1.0);
    let tap = |at: u32| {
        let center = (at as f32 + 0.5) * ratio;
        let first = ((center - reach).floor() as i64).clamp(0, i64::from(old) - 1);
        let end = ((center + reach).ceil() as i64).clamp(first + 1, i64::from(old));
        let center = center - 0.5;
        let mut weights: Vec<f32> = (first..end)
            .map(|from| (1.0 - ((from as f32 - center) / reach).abs()).max(0.0))
            .collect();
        let sum: f32 = weights.iter().sum();
        for weight in &mut weights {
            *weight /= sum;
        }
        Tap {
            first: first as usize,
            weights,
        }
    };
    (0..new).map(tap).collect()
}

/// Writes the row that `taps` makes of `row` to `out`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to a byte"
)]
fn narrow<const CHANNELS: usize>(row: &[f32], taps: &[Tap], out: &mut [u8]) {
    let (pixels, _) = row.as_chunks::<CHANNELS>();
    for (tap, out) in taps.iter().zip(out.as_chunks_mut::<CHANNELS>().0) {
        let mut sums = [0.0_f32; CHANNELS];
        for (pixel, weight) in pixels[tap.first..].iter().zip(&tap.weights) {
            for (sum, value) in sums.iter_mut().zip(pixel) {
                *sum += value * weight;
            }
        }
        *out = sums.map(|sum| sum.clamp(0.0, 255.0).round() as u8);
    }
}

/// The pixels `strip` of `channels` each with red, green, blue and alpha.
pub(super) fn rgba(strip: Buffer, channels: usize) -> Buffer {
    fn spread<const CHANNELS: usize>(
        strip: &[u8],
        pixel: impl Fn([u8; CHANNELS]) -> [u8; 4],
    ) -> Buffer {
        let (pixels, _) = strip.as_chunks();
        let mut out = Buffer::new(4 * pixels.len());
        for (spread, narrow) in out.as_chunks_mut().0.iter_mut().zip(pixels) {
            *spread = pixel(*narrow);
        }
        out
    }
    match channels {
        1 => spread(&strip, |[l]| [l, l, l, 255]),
        2 => spread(&strip, |[l, a]| [l, l, l, a]),
        3 => spread(&strip, |[r, g, b]| [r, g, b, 255]),
        _ => strip,
    }
}
