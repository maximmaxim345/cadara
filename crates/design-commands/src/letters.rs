//! Which characters a person sees. A text that holds others can say more than anybody reads in it.

use super::hidden;

/// Draws the character before it in color, as in ❤️.
const COLORED: char = '\u{fe0f}';
/// Makes one picture of the emoji around it, as in 👩‍🔧.
const JOINER: char = '\u{200d}';
/// The key around the digit before it, as in 1️⃣.
const KEY: char = '\u{20e3}';

/// Whether `c` shows as nothing or changes how the characters around it show.
pub const fn unseen(c: char) -> bool {
    hidden(c)
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// Whether each character of `text` shows, besides line breaks and tabs. An emoji keeps what it is
/// made of, but not the letters nobody sees that the flag of a region holds.
#[must_use]
pub fn shows(text: &str) -> bool {
    let all: Vec<char> = text.chars().collect();
    all.iter().enumerate().all(|(at, c)| match *c {
        '\n' | '\t' => true,
        COLORED => colors(&all, at),
        JOINER => joins_emoji(&all, at),
        // A blank pattern of Braille, and the overlaps of a shorthand.
        '\u{2800}' | '\u{1bca0}'..='\u{1bca3}' => false,
        c => !unseen(c),
    })
}

/// Whether `text` has one line of characters that all show.
#[must_use]
pub fn shows_in_line(text: &str) -> bool {
    shows(text) && !text.contains(['\n', '\t'])
}

/// Whether the character at `at` belongs to an emoji or a digit on a key.
fn colors(all: &[char], at: usize) -> bool {
    match all[..at].last() {
        Some('0'..='9' | '#' | '*') => all.get(at + 1) == Some(&KEY),
        before => before.is_some_and(|c| picture(*c)),
    }
}

/// Whether the character at `at` joins two emoji.
pub fn joins_emoji(all: &[char], at: usize) -> bool {
    if all[at] != JOINER {
        return false;
    }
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
