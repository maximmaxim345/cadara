//! Names of the project inside a sentence of the app. Somebody else may have written them, so none
//! may read as if the app said it.

use crate::hidden;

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
pub fn sentence<'a>(message: &str, names: impl IntoIterator<Item = &'a str>) -> String {
    let mut names: Vec<&str> = names
        .into_iter()
        .filter(|name| !name.is_empty() && message.contains(name))
        .collect();
    // The name of one step can start with that of another.
    names.sort_unstable_by_key(|name| std::cmp::Reverse(name.len()));
    let mut says = String::with_capacity(message.len());
    let (mut rest, mut before) = (message, None);
    while let Some(c) = rest.chars().next() {
        let word = before.is_some_and(char::is_alphanumeric);
        let whole = |name: &&&str| {
            let after = rest.strip_prefix(**name);
            !word && after.is_some_and(|after| !after.starts_with(char::is_alphanumeric))
        };
        let taken = if let Some(name) = names.iter().find(whole) {
            says.push_str(&quoted(name));
            name.len()
        } else {
            says.extend(line(c.encode_utf8(&mut [0; 4])));
            c.len_utf8()
        };
        before = rest[..taken].chars().next_back();
        rest = &rest[taken..];
    }
    says
}
