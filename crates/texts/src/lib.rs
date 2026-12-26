#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The texts the user sees, in the language in use (`docs/specs/texts.md`).
//!
//! The words are in `texts/<language>/<area>.ftl` at the top of the repository. [`area!`] makes a
//! module of an area with one function per text, checked while compiling. A text without gaps is
//! a `&'static str`, one with gaps takes them in the order of its note and is a `String`:
//!
//! ```
//! texts::area!(words, "common");
//!
//! assert_eq!(words::common_close(), "Close");
//! ```
//!
//! A table holds the function, never its result, since the language can change.

// `area!` names this crate by its name, also in here.
extern crate self as texts;

pub use texts_macros::area;

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, PoisonError, RwLock};

area!(pub common, "common");

/// A language the app can speak.
#[derive(Debug, Clone, Copy)]
pub struct Language {
    code: &'static str,
    plural: fn(u64) -> Plural,
}

/// The form of a word after a number. Which numbers take which form is up to the language, as
/// <https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html> lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plural {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl Language {
    /// The language whose texts are in the folder `code`, with the form its words take after a
    /// number.
    #[must_use]
    pub const fn new(code: &'static str, plural: fn(u64) -> Plural) -> Self {
        Self { code, plural }
    }

    #[must_use]
    pub const fn code(self) -> &'static str {
        self.code
    }

    #[must_use]
    pub fn plural(self, count: u64) -> Plural {
        (self.plural)(count)
    }
}

impl PartialEq for Language {
    fn eq(&self, other: &Self) -> bool {
        self.code == other.code
    }
}

impl Eq for Language {}

const fn one_or_other(count: u64) -> Plural {
    if count == 1 {
        Plural::One
    } else {
        Plural::Other
    }
}

/// What a text shows in where a language lacks it.
pub const ENGLISH: Language = Language::new("en", one_or_other);
/// English with accents and more letters, to find a text that is cut off or not in the catalog.
pub const TEST: Language = Language::new("test", one_or_other);
/// Whether this build holds the words of [`TEST`], as every build with the debug driver does.
pub const HAS_TEST_LANGUAGE: bool = cfg!(debug_driver);

static IN_USE: RwLock<Language> = RwLock::new(ENGLISH);

/// The language the texts are in.
#[must_use]
pub fn language() -> Language {
    *IN_USE.read().unwrap_or_else(PoisonError::into_inner)
}

/// Lets every text made from now on be in `language`.
pub fn set_language(language: Language) {
    *IN_USE.write().unwrap_or_else(PoisonError::into_inner) = language;
}

/// The function of a text without gaps. A table holds it in place of the words, which change with the
/// language.
pub type Text = fn() -> &'static str;

/// The words of a text that is a list with commas, such as what else a tool is found by.
#[must_use]
pub fn list(words: &'static str) -> &'static [&'static str] {
    static LISTS: Mutex<BTreeMap<&str, &[&str]>> = Mutex::new(BTreeMap::new());
    let mut lists = LISTS.lock().unwrap_or_else(PoisonError::into_inner);
    // Each text of the catalog is split once, so what is kept for good stays small.
    lists
        .entry(words)
        .or_insert_with(|| Vec::leak(words.split(',').map(str::trim).collect()))
}

/// Marks words in code that are no text of the catalog, as the name of a font: no user sees them,
/// or they are the same in every language.
#[must_use]
pub const fn untranslated(words: &'static str) -> &'static str {
    words
}

static FINGER: OnceLock<fn() -> bool> = OnceLock::new();

/// Lets `is_finger` say whether the words are for a finger, as in tap for click. The first call
/// counts for the whole run.
pub fn ask_for_finger(is_finger: fn() -> bool) {
    let _ = FINGER.set(is_finger);
}

/// Whether the words are for a finger, never without [`ask_for_finger`].
#[must_use]
pub fn for_finger() -> bool {
    FINGER.get().is_some_and(|is_finger| is_finger())
}

/// A number that can choose the form of a text.
pub trait Count {
    fn count(self) -> u64;
}

macro_rules! counts {
    ($($number:ty),*) => {
        $(impl Count for $number {
            fn count(self) -> u64 {
                self.into()
            }
        })*
    };
}
counts!(u8, u16, u32, u64);

impl Count for usize {
    fn count(self) -> u64 {
        self as u64
    }
}
