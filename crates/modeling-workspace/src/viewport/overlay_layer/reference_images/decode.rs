//! Decodes an image file away from the thread that draws: on a native thread, or in a Web Worker
//! that ends with the file, which frees the memory decoding took. The page holds the levels until
//! they are uploaded, the first of them the full size image unless no texture can be that large.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use image::{ImageReader, RgbaImage};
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
use native::Job;
#[cfg(target_arch = "wasm32")]
use web::Job;

use scale::{rgba, Pixels};

/// The image no larger than a texture can be, then each half as large down to one pixel.
pub(super) type Levels = Vec<RgbaImage>;

/// The files that decode and that a view waits for.
static AWAITED: AtomicUsize = AtomicUsize::new(0);

/// Whether an image file a view shows still decodes. Once it landed the next frame takes it.
#[cfg(debug_driver)]
pub fn decoding() -> bool {
    AWAITED.load(Ordering::SeqCst) > 0
}

/// Counts a file until it lands or no view waits for it any more, whichever comes first.
#[derive(Debug)]
struct Awaited(AtomicBool);

impl Awaited {
    fn start() -> Arc<Self> {
        AWAITED.fetch_add(1, Ordering::SeqCst);
        Arc::new(Self(AtomicBool::new(true)))
    }

    fn end(&self) {
        if self.0.swap(false, Ordering::SeqCst) {
            AWAITED.fetch_sub(1, Ordering::SeqCst);
        }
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
fn levels(bytes: &[u8], max_size: u32, most_pixels: u64) -> Result<Levels, String> {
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
    Ok(levels.into_iter().map(whole).collect())
}

fn whole(level: Pixels) -> RgbaImage {
    let pixels = rgba(level.bytes, level.channels).to_vec();
    RgbaImage::from_raw(level.width, level.height, pixels).expect("four bytes for each pixel")
}

/// The size of the level after one of size `(w, h)`.
fn half((w, h): (u32, u32)) -> (u32, u32) {
    ((w / 2).max(1), (h / 2).max(1))
}
