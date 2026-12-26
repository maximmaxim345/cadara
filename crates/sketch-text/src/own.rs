//! Fonts read from a file.

use crate::work::shapes_in_time;
use crate::{capital, lay, Line};
use skrifa::raw::tables::os2::Os2;
use skrifa::raw::TableProvider;
use skrifa::{FontRef, MetadataProvider};

/// The most bytes a font file may have. Fonts of all Chinese letters take about 20 MB.
pub const LARGEST_FILE: u64 = 50_000_000;

/// Why a file can't be used as a font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FontError {
    #[error("It is larger than 50 MB.")]
    TooLarge,
    #[error("It is no TrueType or OpenType font.")]
    NoFont,
    #[error("Its letters are pictures, not outlines.")]
    NoOutlines,
    /// Its rules or its capital H would keep the app busy for a long time.
    #[error("Its letters are damaged or take too long to work out.")]
    TooMuch,
}

/// What the maker of a font allows for files that carry it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sharing {
    Allowed,
    /// Others may view and print the file, not edit it, as a project is.
    ViewOnly,
    Forbidden,
}

/// What a font file says of itself, checked once per file.
///
/// It stands without the bytes, which the caller keeps and gives again to [`OwnFont::set`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnFont {
    capital: f64,
    sharing: Sharing,
}

impl OwnFont {
    /// Reads the font file `bytes`, the first font of a collection.
    ///
    /// # Errors
    /// Returns a [`FontError`] when `bytes` hold no font with outlines, or one that is too much to read.
    pub fn read(bytes: &[u8]) -> Result<Self, FontError> {
        if bytes.len() as u64 > LARGEST_FILE {
            return Err(FontError::TooLarge);
        }
        let file = open(bytes)?;
        if file.outline_glyphs().format().is_none() {
            return Err(FontError::NoOutlines);
        }
        if !shapes_in_time(&file) {
            return Err(FontError::TooMuch);
        }
        let units = file.head().map_err(|_| FontError::NoFont)?.units_per_em();
        let os2 = file.os2().ok();
        let named = os2.as_ref().and_then(Os2::s_cap_height);
        // A font of symbols has no capital letters, they are about seven tenths of the size in others.
        let capital = capital(&file)?
            .or_else(|| named.map(f64::from).filter(|height| *height > 0.0))
            .unwrap_or_else(|| f64::from(units) * 0.7);
        if capital <= 0.0 {
            return Err(FontError::NoFont);
        }
        Ok(Self {
            capital,
            sharing: os2.map_or(Sharing::Allowed, |os2| Sharing::of(os2.fs_type())),
        })
    }

    /// Whether its maker lets it be saved in a file others get and edit.
    #[must_use]
    pub const fn sharing(&self) -> Sharing {
        self.sharing
    }

    /// The letters of `content` in this font, whose file is `bytes`, like [`crate::set`].
    #[must_use]
    pub fn set(&self, bytes: &[u8], content: &str) -> Line {
        open(bytes).map_or_else(
            |_| Line::default(),
            |file| lay(&file, self.capital, content),
        )
    }
}

fn open(bytes: &[u8]) -> Result<FontRef<'_>, FontError> {
    FontRef::from_index(bytes, 0).map_err(|_| FontError::NoFont)
}

impl Sharing {
    /// Reads `fsType` of the `OS/2` table, whose most generous note counts.
    const fn of(kind: u16) -> Self {
        const RESTRICTED: u16 = 0x2;
        const PREVIEW: u16 = 0x4;
        const EDITABLE: u16 = 0x8;
        const PICTURES_ONLY: u16 = 0x200;
        if kind & PICTURES_ONLY != 0 {
            Self::Forbidden
        } else if kind & EDITABLE != 0 {
            Self::Allowed
        } else if kind & PREVIEW != 0 {
            Self::ViewOnly
        } else if kind & RESTRICTED != 0 {
            Self::Forbidden
        } else {
            Self::Allowed
        }
    }
}
