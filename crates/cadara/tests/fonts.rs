use iced::advanced::graphics::text::cosmic_text::{self, fontdb};
use iced::advanced::graphics::text::{font_system, to_attributes};
use iced::Font;

/// The name of the face `font` draws in, and whether its data is built into the app.
fn drawn_in(fonts: &mut cosmic_text::FontSystem, font: Font) -> (String, bool) {
    let mut buffer = cosmic_text::Buffer::new(fonts, cosmic_text::Metrics::new(14.0, 18.0));
    buffer.set_text(
        fonts,
        "Design",
        &to_attributes(font),
        cosmic_text::Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(fonts, false);
    let glyph = buffer
        .layout_runs()
        .flat_map(|run| run.glyphs)
        .next()
        .expect("the text has glyphs");
    let face = fonts
        .db()
        .face(glyph.font_id)
        .expect("a drawn face is loaded");
    let built_in = matches!(face.source, fontdb::Source::Binary(_));
    (face.post_script_name.clone(), built_in)
}

/// Adds a face like one installed on the system: `family` at `weight` and `style`, read from a file.
fn install(db: &mut fontdb::Database, family: &str, weight: u16, style: fontdb::Style) {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../icara/fonts/DejaVuSans-Symbols.ttf"
    );
    db.push_face_info(fontdb::FaceInfo {
        id: fontdb::ID::dummy(),
        source: fontdb::Source::File(file.into()),
        index: 0,
        families: vec![(family.to_owned(), fontdb::Language::English_UnitedStates)],
        post_script_name: "Installed".to_owned(),
        style,
        weight: fontdb::Weight(weight),
        stretch: fontdb::Stretch::Normal,
        monospaced: false,
    });
}

#[test]
fn every_font_of_the_app_draws_in_the_file_it_ships() {
    {
        let mut fonts = font_system().write().expect("the font system is free");
        let db = fonts.raw().db_mut();
        for family in ["Fira Sans", "Source Serif 4", "Source Serif 4 Semibold"] {
            for weight in [400, 600] {
                install(db, family, weight, fontdb::Style::Normal);
                install(db, family, weight, fontdb::Style::Italic);
            }
        }
    }
    icara::fonts::load();
    let mut fonts = font_system().write().expect("the font system is free");
    let drawn = [
        icara::fonts::SANS,
        icara::fonts::SANS_SEMIBOLD,
        icara::fonts::SANS_ITALIC,
        icara::fonts::SERIF,
        icara::fonts::SERIF_SEMIBOLD,
    ]
    .map(|font| drawn_in(fonts.raw(), font));
    let shipped = [
        "FiraSans-Regular",
        "FiraSans-SemiBold",
        "FiraSans-Italic",
        "SourceSerif4-Regular",
        "SourceSerif4-Semibold",
    ]
    .map(|name| (name.to_owned(), true));
    assert_eq!(drawn, shipped);
}
