use std::sync::{Arc, Mutex, PoisonError, Weak};

use image::RgbaImage;
use project::Attachment;

use super::native::TURN;
use super::{levels, MOST_WITHOUT_VIEW};

/// A decoded image file or why it is none, for pictures drawn without a view.
#[derive(Debug)]
pub struct KeptImage(pub Result<Vec<RgbaImage>, String>);

impl KeptImage {
    /// The longest side kept. A phone takes 4000 pixels, and a picture is up to 1536 wide.
    pub const MAX_SIDE: u32 = 2048;

    fn bytes(&self) -> usize {
        self.0.iter().flatten().map(|level| level.len()).sum()
    }
}

/// The images decoded last, which only make the next picture of them faster.
#[derive(Debug)]
pub struct KeptImages {
    most_bytes: usize,
    /// The one asked for last at the end.
    kept: Mutex<Vec<(Weak<Attachment>, Arc<KeptImage>)>>,
}

impl KeptImages {
    /// Keeps up to `most_bytes` of pixels.
    #[must_use]
    pub const fn new(most_bytes: usize) -> Self {
        Self {
            most_bytes,
            kept: Mutex::new(Vec::new()),
        }
    }

    /// The image of `file`, decoded unless it is kept. Only one file of the app decodes at a time.
    pub fn of(&self, file: &Arc<Attachment>) -> Arc<KeptImage> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        // A file no open project holds any more takes its image along.
        kept.retain(|(file, _)| file.strong_count() > 0);
        let known = kept
            .iter()
            .position(|(held, _)| std::ptr::eq(held.as_ptr(), Arc::as_ptr(file)));
        let entry = known.map_or_else(
            || {
                let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
                let image = KeptImage(levels(file, KeptImage::MAX_SIDE, MOST_WITHOUT_VIEW));
                drop(turn);
                (Arc::downgrade(file), Arc::new(image))
            },
            |at| kept.remove(at),
        );
        let image = Arc::clone(&entry.1);
        kept.push(entry);
        let mut bytes = held(&kept);
        while bytes > self.most_bytes {
            bytes -= kept.remove(0).1.bytes();
        }
        drop(kept);
        image
    }

    /// The bytes of pixels it holds now.
    pub fn bytes(&self) -> usize {
        held(&self.kept.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn held(kept: &[(Weak<Attachment>, Arc<KeptImage>)]) -> usize {
    kept.iter().map(|(_, image)| image.bytes()).sum()
}
