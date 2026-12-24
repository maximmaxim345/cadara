//! Decodes an image file away from the thread that draws: on a native thread, or in a Web Worker
//! that ends with the file, which frees the memory decoding took. The page holds the levels until
//! they are uploaded, the first of them the full size image unless no texture can be that large.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use image::imageops::{resize, FilterType};
use image::RgbaImage;
use project::Attachment;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
use native::Job;
#[cfg(target_arch = "wasm32")]
use web::Job;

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

/// An image file, shared with the project or the draft it was picked for.
#[derive(Debug, Clone)]
pub(super) enum File {
    Stored(Arc<Attachment>),
    Picked(Arc<[u8]>),
}

impl File {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Stored(file) => file,
            Self::Picked(bytes) => bytes,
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
    pub(super) fn start(file: File, max_size: u32) -> Self {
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

fn levels(bytes: &[u8], max_size: u32) -> Result<Levels, String> {
    let mut base = image::load_from_memory(bytes)
        .map_err(|e| e.to_string())?
        .into_rgba8();
    let (w, h) = base.dimensions();
    if w.max(h) > max_size {
        let scale = f64::from(max_size) / f64::from(w.max(h));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "scaled down within the limit"
        )]
        let size = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
        base = resize(&base, size(w), size(h), FilterType::Triangle);
    }
    let mut levels = vec![base];
    loop {
        let last = levels.last().expect("starts with the base level");
        if last.dimensions() == (1, 1) {
            return Ok(levels);
        }
        let (w, h) = half(last.dimensions());
        let next = resize(last, w, h, FilterType::Triangle);
        levels.push(next);
    }
}

/// The size of the level after one of size `(w, h)`.
fn half((w, h): (u32, u32)) -> (u32, u32) {
    ((w / 2).max(1), (h / 2).max(1))
}
