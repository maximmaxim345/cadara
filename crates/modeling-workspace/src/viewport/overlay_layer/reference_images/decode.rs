//! Decodes an image file away from the thread that draws: on a native thread, or in a Web Worker
//! that ends with the file, which frees the memory decoding took. The page holds the levels in
//! strips and lets go of each once it is uploaded, the first level the full size image unless no
//! texture can be that large.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use image::ImageReader;
use project::Attachment;
use texts::untranslated;

mod buffer;
#[cfg(not(target_arch = "wasm32"))]
mod kept;
#[cfg(not(target_arch = "wasm32"))]
mod native;
mod scale;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
pub use kept::{KeptImage, KeptImages};
#[cfg(not(target_arch = "wasm32"))]
use native::{Job, Strip};
#[cfg(target_arch = "wasm32")]
use web::{Job, Strip};

use buffer::Buffer;
use scale::{rgba, strip_rows, Pixels, STRIP_BYTES};

/// Some rows of one size of an image.
#[derive(Debug)]
pub(super) struct Part {
    pub(super) level: u32,
    /// The first row.
    pub(super) y: u32,
    pub(super) width: u32,
    pub(super) rows: u32,
}

/// The image no larger than a texture can be, then each half as large down to one pixel, in the
/// parts not uploaded yet.
#[derive(Debug)]
pub(super) struct Levels {
    /// Width and height of the first and how many there are.
    pub(super) size: (u32, u32, u32),
    channels: usize,
    parts: VecDeque<(Part, Strip)>,
}

impl Levels {
    /// The levels of an image of `size` from `strips` in order, `None` when they aren't its.
    fn new((width, height): (u32, u32), channels: usize, strips: Vec<Strip>) -> Option<Self> {
        let levels = width.max(height).bit_width();
        let mut parts = Vec::new();
        let (mut w, mut h) = (width, height);
        for level in 0..levels {
            #[allow(clippy::cast_possible_truncation, reason = "at most 4 million rows")]
            let step = strip_rows(w) as u32;
            parts.extend((0..h).step_by(step as usize).map(|y| Part {
                level,
                y,
                width: w,
                rows: step.min(h - y),
            }));
            (w, h) = half((w, h));
        }
        let fits = |(part, strip): (&Part, &Strip)| {
            strip.len() == part.width as usize * part.rows as usize * channels
        };
        (parts.len() == strips.len() && parts.iter().zip(&strips).all(fits)).then(|| Self {
            size: (width, height, levels),
            channels,
            parts: parts.into_iter().zip(strips).collect(),
        })
    }

    /// The next parts with their pixels as red, green, blue and alpha, no more than one frame has
    /// the time to upload. None once all are out.
    pub(super) fn next_parts(&mut self) -> Vec<(Part, Buffer)> {
        let mut bytes = 0;
        let mut next = Vec::new();
        while let Some((part, strip)) = self.parts.pop_front_if(|(part, _)| {
            bytes += 4 * part.width as usize * part.rows as usize;
            bytes <= STRIP_BYTES || next.is_empty()
        }) {
            next.push((part, rgba(strip.into_bytes(), self.channels)));
        }
        next
    }

    pub(super) fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

/// The files that decode and that a view waits for.
static AWAITED: AtomicUsize = AtomicUsize::new(0);

/// Whether an image file a view shows still decodes. Once it landed the next frame takes it.
#[cfg(debug_driver)]
pub fn decoding() -> bool {
    AWAITED.load(Ordering::SeqCst) > 0
}

/// Keeps image files from decoding until it is dropped, for tests.
#[cfg(all(debug_driver, not(target_arch = "wasm32")))]
pub fn hold_decoding() -> impl Drop {
    native::TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Counts a file until it lands or no view waits for it any more, whichever comes first, and once
/// more while it uploads.
#[derive(Debug)]
pub(super) struct Awaited(AtomicBool);

impl Awaited {
    pub(super) fn start() -> Arc<Self> {
        AWAITED.fetch_add(1, Ordering::SeqCst);
        Arc::new(Self(AtomicBool::new(true)))
    }

    fn end(&self) {
        if self.0.swap(false, Ordering::SeqCst) {
            AWAITED.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for Awaited {
    fn drop(&mut self) {
        self.end();
    }
}

/// A file that decodes. The view is asked for another frame once it landed.
#[derive(Debug)]
pub(super) struct Decode {
    job: Job,
    awaited: Arc<Awaited>,
}

impl Decode {
    /// Starts decoding `file` for textures of at most `max_size` across.
    pub(super) fn start(file: Arc<Attachment>, max_size: u32) -> Self {
        let awaited = Awaited::start();
        Self {
            job: Job::start(file, max_size, Arc::clone(&awaited)),
            awaited,
        }
    }

    /// The decoded image, or why the file is none, `None` while it decodes.
    pub(super) fn landed(&mut self) -> Option<Result<Levels, String>> {
        self.job.landed()
    }
}

impl Drop for Decode {
    fn drop(&mut self) {
        self.awaited.end();
    }
}

/// The most pixels of an image file the view shows, enough to trace a sheet of A0 scanned at 300
/// dots per inch. Its decoded pixels take four bytes each, however few bytes the file has.
const MOST_PIXELS: u64 = 200_000_000;
/// The most for a picture without a view, which shows few of them, since an assistant can ask for
/// one after the other without the person noticing what they take.
#[cfg(not(target_arch = "wasm32"))]
const MOST_WITHOUT_VIEW: u64 = 100_000_000;
/// The longest side, which is also the longest of a JPEG. Scaling a longer strip down takes
/// gigabytes.
const LONGEST_SIDE: u32 = 65_535;

/// Whether an image of `size` is small enough for the view to show it.
#[must_use]
pub fn decodable(size: [u32; 2]) -> bool {
    fits(size, MOST_PIXELS)
}

fn fits([width, height]: [u32; 2], most_pixels: u64) -> bool {
    u64::from(width) * u64::from(height) <= most_pixels && width.max(height) <= LONGEST_SIDE
}

/// Decodes the image file `bytes` with no side longer than `max_size`, unless its header says that
/// it has more than `most_pixels` or is too long. The first is no larger than that, each other half
/// as large as the one before it, down to one pixel.
fn levels(bytes: &[u8], max_size: u32, most_pixels: u64) -> Result<Vec<Pixels>, String> {
    let reader = || {
        ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| e.to_string())
    };
    let (width, height) = reader()?.into_dimensions().map_err(|e| e.to_string())?;
    if !fits([width, height], most_pixels) {
        return Err(format!(
            "{} {width} x {height}. {} {most_pixels}, {} {LONGEST_SIDE}.",
            untranslated("It has too many pixels:"),
            untranslated("The most is"),
            untranslated("and along a side"),
        ));
    }
    // Unlike `decode`, this counts no pixels toward the crate's limit of 512 MiB, which is for less
    // than `most_pixels`.
    let decoder = reader()?.into_decoder().map_err(|e| e.to_string())?;
    let mut base = Pixels::read(decoder).map_err(|e| e.to_string())?;
    let (w, h) = (base.width, base.height);
    if w.max(h) > max_size {
        let scale = f64::from(max_size) / f64::from(w.max(h));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "scaled down within the limit"
        )]
        let size = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
        base = base.scaled(size(w), size(h));
    }
    let mut levels = Vec::new();
    while (base.width, base.height) != (1, 1) {
        let (w, h) = half((base.width, base.height));
        let next = base.scaled(w, h);
        levels.push(std::mem::replace(&mut base, next));
    }
    levels.push(base);
    Ok(levels)
}

/// The size of the level after one of size `(w, h)`.
fn half((w, h): (u32, u32)) -> (u32, u32) {
    ((w / 2).max(1), (h / 2).max(1))
}
