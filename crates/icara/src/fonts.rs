//! The fonts of the `CADara` design language, which the app brings along.

use iced::advanced::graphics::text::{cosmic_text::fontdb::Source, font_system};
use iced::font::{Font, Style, Weight};

/// The Semibold of Source Serif 4 calls itself a family of its own in its file.
const FAMILIES: [&str; 3] = [
    texts::untranslated("Fira Sans"),
    texts::untranslated("Source Serif 4"),
    texts::untranslated("Source Serif 4 Semibold"),
];

/// Body text.
pub const SANS: Font = Font::with_name(FAMILIES[0]);
/// Titles of cards and dialogs, and typed values.
pub const SANS_SEMIBOLD: Font = Font {
    weight: Weight::Semibold,
    ..SANS
};
/// Names of drafts.
pub const SANS_ITALIC: Font = Font {
    style: Style::Italic,
    ..SANS
};
/// The wordmark.
pub const SERIF: Font = Font::with_name(FAMILIES[1]);
/// Headings of panels and page sections.
pub const SERIF_SEMIBOLD: Font = Font {
    weight: Weight::Semibold,
    ..Font::with_name(FAMILIES[2])
};

/// The files of [`SANS`] (next to its Regular, which iced bundles) and [`SERIF`], and `DejaVu Sans`
/// cut down to symbols they lack, like the diameter sign.
const FILES: [&[u8]; 5] = [
    sketch_text::FIRA_SANS_SEMIBOLD,
    include_bytes!("../fonts/FiraSans-Italic.ttf"),
    include_bytes!("../fonts/SourceSerif4-Regular.ttf"),
    sketch_text::SOURCE_SERIF_SEMIBOLD,
    include_bytes!("../fonts/DejaVuSans-Symbols.ttf"),
];

/// Loads the fonts above in place of installed ones of the same families, which would win as the
/// ones loaded first. Call it before the first text is laid out.
///
/// # Panics
///
/// Panics if a thread panicked while it held the font system.
pub fn load() {
    let mut fonts = font_system()
        .write()
        .expect("no thread panics while it holds the fonts");
    let faces = fonts.raw().db_mut();
    let installed: Vec<_> = faces
        .faces()
        .filter(|face| !matches!(face.source, Source::Binary(_)))
        .filter(|face| {
            face.families
                .iter()
                .any(|(name, _)| FAMILIES.contains(&name.as_str()))
        })
        .map(|face| face.id)
        .collect();
    for id in installed {
        faces.remove_face(id);
    }
    for file in FILES {
        fonts.load_font(file.into());
    }
}
