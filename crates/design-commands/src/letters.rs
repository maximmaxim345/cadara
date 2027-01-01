//! Which characters a person sees. A text that holds others can say more than anybody reads in it,
//! so they stand only where a word or an emoji needs them.

use super::hidden;

/// Draws the character before it in color, as in ❤️.
const COLORED: char = '\u{fe0f}';
/// Makes one picture of the emoji around it, as in 👩‍🔧.
const JOINER: char = '\u{200d}';
/// Keeps two letters apart, as in می‌خواهم.
const APART: char = '\u{200c}';
/// Parts the last vowel of a Mongolian word from it.
const VOWEL: char = '\u{180e}';
/// The key around the digit before it, as in 1️⃣.
const KEY: char = '\u{20e3}';

/// Whether `c` shows as nothing or changes how the characters around it show.
pub const fn unseen(c: char) -> bool {
    hidden(c)
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// Whether each character of `text` shows, besides line breaks and tabs.
///
/// A word keeps the marks its script needs and an emoji what it is made of, but not the letters
/// nobody sees that the flag of a region holds.
#[must_use]
pub fn shows(text: &str) -> bool {
    let all: Vec<char> = text.chars().collect();
    all.iter().enumerate().all(|(at, c)| match *c {
        '\n' | '\t' => true,
        // A blank pattern of Braille, what joins hieroglyphs, and the overlaps of a shorthand.
        '\u{2800}' | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}' => false,
        c => !unseen(c) || belongs(&all, at),
    })
}

/// Whether `text` has one line of characters that all show.
#[must_use]
pub fn shows_in_line(text: &str) -> bool {
    shows(text) && !text.contains(['\n', '\t'])
}

/// Whether the character at `at`, which shows as nothing, belongs to what stands around it.
pub fn belongs(all: &[char], at: usize) -> bool {
    let before = at.checked_sub(1).map(|at| all[at]);
    let after = all.get(at + 1).copied();
    let (left, right) = (before.and_then(script), after.and_then(script));
    let inside = left.is_some() && left == right;
    match all[at] {
        // The older way to write the last letter of a word in Malayalam.
        JOINER if before == Some('\u{d4d}') && after.is_none_or(|c| !unseen(c)) => true,
        JOINER if joins_emoji(all, at) => true,
        JOINER | APART => inside,
        VOWEL => inside && left == Some(MONGOLIAN),
        '\u{180b}'..='\u{180d}' | '\u{180f}' => left == Some(MONGOLIAN),
        COLORED if colors(all, at) => true,
        '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}' => before.is_some_and(han),
        _ => false,
    }
}

const MONGOLIAN: u32 = 0x1820;

/// The script of `c` when it is a letter, or a mark on one, of a script that joins its letters or
/// keeps them apart inside ordinary words.
fn script(c: char) -> Option<u32> {
    let code = u32::from(c);
    match c {
        '\u{600}'..='\u{6ff}' | '\u{750}'..='\u{77f}' | '\u{870}'..='\u{8ff}' => {
            c.is_alphabetic().then_some(0x600)
        }
        // The blocks from Devanagari to Sinhala have their letters and marks in the same places,
        // before the digits.
        '\u{900}'..='\u{dff}' => {
            (code % 0x80 < 0x64 || c.is_alphabetic()).then_some(code - code % 0x80)
        }
        '\u{1780}'..='\u{17b3}' | '\u{17b6}'..='\u{17d3}' => Some(0x1780),
        '\u{1820}'..='\u{18aa}' => c.is_alphabetic().then_some(MONGOLIAN),
        _ => None,
    }
}

const fn han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

/// Whether the character at `at` belongs to an emoji or a digit on a key.
fn colors(all: &[char], at: usize) -> bool {
    match all[..at].last() {
        Some('0'..='9' | '#' | '*') => all.get(at + 1) == Some(&KEY),
        before => before.is_some_and(|c| picture(*c)),
    }
}

/// Whether the character at `at` joins two emoji.
fn joins_emoji(all: &[char], at: usize) -> bool {
    let before = match &all[..at] {
        [.., before, COLORED] | [.., before] => *before,
        [] => return false,
    };
    picture(before) && all.get(at + 1).is_some_and(|after| picture(*after))
}

/// Whether `c` lies in a block of characters that can be an emoji, tones of skin among them.
const fn picture(c: char) -> bool {
    matches!(c,
        '\u{a9}' | '\u{ae}' | '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}'
        | '\u{2190}'..='\u{21ff}' | '\u{2300}'..='\u{23ff}' | '\u{24c2}' | '\u{25a0}'..='\u{27bf}'
        | '\u{2934}' | '\u{2935}' | '\u{2b00}'..='\u{2bff}' | '\u{3030}' | '\u{303d}' | '\u{3297}'
        | '\u{3299}' | '\u{1f000}'..='\u{1faff}')
}
