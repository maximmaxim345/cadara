//! Fonts read from a file: what they give, and which files are no font or may not be passed on.

use sketch_text::{
    set, BuiltInFont, FontError, OwnFont, Sharing, FIRA_SANS_SEMIBOLD, LARGEST_FILE,
};

/// Where the entry of table `tag` lies in the directory of `font`.
fn entry(font: &[u8], tag: &[u8; 4]) -> usize {
    (12..)
        .step_by(16)
        .find(|at| &font[*at..*at + 4] == tag)
        .expect("the font has the table")
}

/// Fira Sans with `usage` as its note on who may pass it on.
fn noted(usage: u16) -> Vec<u8> {
    let mut font = FIRA_SANS_SEMIBOLD.to_vec();
    let entry = entry(&font, b"OS/2");
    let table = u32::from_be_bytes(font[entry + 8..entry + 12].try_into().expect("four bytes"));
    let at = table as usize + 8;
    font[at..at + 2].copy_from_slice(&usage.to_be_bytes());
    font
}

#[test]
fn a_file_gives_the_letters_of_its_font() {
    let font = OwnFont::read(FIRA_SANS_SEMIBOLD).expect("it is a font");
    let text = "Größe Ø5 & fi ☃";
    assert_eq!(
        font.set(FIRA_SANS_SEMIBOLD, text),
        set(BuiltInFont::Sans, text)
    );
}

#[test]
fn the_middle_of_a_letter_lies_in_the_room_it_takes() {
    let line = set(BuiltInFont::Mono, "HHH");
    let advance = line.width / 3.0;
    for (letter, n) in line.letters.iter().zip([0.5, 1.5, 2.5]) {
        assert!((letter.middle - n * advance).abs() < 1e-9);
    }
}

#[test]
fn a_font_that_may_not_stay_in_a_project_says_so() {
    for (usage, sharing) in [
        (0, Sharing::Allowed),
        (0x8, Sharing::Allowed),
        (0xc, Sharing::Allowed),
        (0x108, Sharing::Allowed),
        (0x4, Sharing::ViewOnly),
        (0x6, Sharing::ViewOnly),
        (0x2, Sharing::Forbidden),
        (0x200, Sharing::Forbidden),
        (0x208, Sharing::Forbidden),
    ] {
        let font = OwnFont::read(&noted(usage)).expect("it is a font");
        assert_eq!(font.sharing(), sharing, "{usage:#x}");
    }
}

#[test]
fn a_file_over_the_limit_is_refused() {
    let mut font = FIRA_SANS_SEMIBOLD.to_vec();
    font.resize(usize::try_from(LARGEST_FILE).expect("it fits"), 0);
    assert!(OwnFont::read(&font).is_ok());
    font.push(0);
    assert_eq!(OwnFont::read(&font), Err(FontError::TooLarge));
}

#[test]
fn what_is_no_font_with_outlines_is_refused() {
    assert_eq!(OwnFont::read(b""), Err(FontError::NoFont));
    assert_eq!(
        OwnFont::read(b"solid cube\nendsolid"),
        Err(FontError::NoFont)
    );
    let mut pictures = FIRA_SANS_SEMIBOLD.to_vec();
    let at = entry(&pictures, b"glyf");
    pictures[at..at + 4].copy_from_slice(b"xxxx");
    assert_eq!(OwnFont::read(&pictures), Err(FontError::NoOutlines));
}

#[test]
fn a_damaged_file_never_crashes() {
    let whole = FIRA_SANS_SEMIBOLD;
    for part in 1..64 {
        let cut = &whole[..whole.len() * part / 64];
        if let Ok(font) = OwnFont::read(cut) {
            let _ = font.set(cut, "Damaged Ø");
        }
    }
    for n in 0..64_usize {
        let mut changed = whole.to_vec();
        for (i, byte) in changed.iter_mut().skip(300 + n).step_by(977).enumerate() {
            *byte ^= u8::try_from((i * 31 + n) % 256).expect("below 256");
        }
        if let Ok(font) = OwnFont::read(&changed) {
            let _ = font.set(&changed, "Damaged Ø");
        }
    }
}
