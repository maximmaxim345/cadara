//! Names of the project inside a sentence of the app. Somebody else may have written them, so none
//! may read as if the app said it.

use crate::hidden;
use std::ops::Range;

/// How much of a name a sentence repeats.
const NAME: usize = 60;

/// Whether `c` shows as nothing or changes how the characters around it show.
const fn unseen(c: char) -> bool {
    hidden(c)
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// `text` on one line, without what does not show.
fn line(text: &str) -> impl Iterator<Item = char> + '_ {
    let shown = |c: char| match c {
        c if c.is_whitespace() => Some(' '),
        c if unseen(c) => None,
        c => Some(c),
    };
    text.chars().filter_map(shown)
}

/// A name, label or other text of the project for a sentence of the app: a JSON string of one
/// line, which no quote in it can end, cut to 60 characters.
#[must_use]
pub fn quoted(name: &str) -> String {
    let mut shown = line(name);
    let mut quoted = String::from('"');
    for c in shown.by_ref().take(NAME) {
        if matches!(c, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    if shown.next().is_some() {
        quoted.push('\u{2026}');
    }
    quoted.push('"');
    quoted
}

/// `message` of the model on one line, with each of `names` it repeats as [`quoted`] writes it.
///
/// Names that overlap or touch there stand in one quote, so none takes a part of another away. A
/// word that the app itself never writes is quoted without being in `names`.
pub fn sentence<'a>(message: &str, names: impl IntoIterator<Item = &'a str>) -> String {
    let mut found: Vec<Range<usize>> = foreign_words(message);
    for name in names {
        // A name that reads like all of the message says nothing the app doesn't say here.
        if !name.is_empty() && name != message {
            found.extend(places(message, name));
        }
    }
    found.sort_unstable_by_key(|place| place.start);
    let mut says = String::with_capacity(message.len());
    let mut done = 0;
    let mut found = found.into_iter().peekable();
    while let Some(mut place) = found.next() {
        while let Some(next) = found.next_if(|next| next.start <= place.end) {
            place.end = place.end.max(next.end);
        }
        says.extend(line(&message[done..place.start]));
        says.push_str(&quoted(&message[place.clone()]));
        done = place.end;
    }
    says.extend(line(&message[done..]));
    says
}

/// Where `message` repeats `name` as whole words, also where two of them overlap.
fn places<'a>(message: &'a str, name: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
    message.char_indices().filter_map(move |(start, _)| {
        let after = message[start..].strip_prefix(name)?;
        let inside = message[..start].ends_with(char::is_alphanumeric)
            || after.starts_with(char::is_alphanumeric);
        (!inside).then(|| start..start + name.len())
    })
}

/// The words of `message` that are longer than a sentence repeats a name or have letters outside
/// of ASCII. Some scripts write a sentence without spaces, so one such word can be a whole one.
fn foreign_words(message: &str) -> Vec<Range<usize>> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let foreign = |c: char| c.is_alphabetic() && !c.is_ascii();
    let words = message.split(|c| !word(c));
    words
        .filter(|word| word.chars().nth(NAME).is_some() || word.contains(foreign))
        .map(|word| {
            let start = word.as_ptr() as usize - message.as_ptr() as usize;
            start..start + word.len()
        })
        .collect()
}
