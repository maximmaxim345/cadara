#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Reads the files with the texts of the app (`docs/specs/texts.md`).
//!
//! `texts_macros` makes functions of what [`read_area`] returns while the app compiles, and the
//! tests of the crate `texts` check the notes with it. The app itself doesn't hold this crate.
//!
//! A flaw in an English file is a [`Flaw`] that stops the build. A translation may be half done,
//! so a flaw in it only leaves its text out, and [`Area::untranslated`] says why.

mod file;
mod read;
mod test_language;

pub use file::{Form, Gap, Piece};
pub use read::{read_area, Area, OpenError, Text, Untranslated, Why, Wording};

/// The folder of the language that every text exists in.
pub const ENGLISH: &str = "en";

/// Something wrong at a line of a file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{file}:{line}: {what}")]
pub struct Flaw {
    /// The file below the folder of the catalog.
    pub file: String,
    pub line: usize,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum What {
    #[error("This is no text in the Fluent format: {0}")]
    Syntax(String),
    #[error("The name {id} has to start with {area}-, after its file.")]
    Prefix { id: String, area: String },
    #[error("The name {0} is taken by a text above.")]
    Twice(String),
    #[error("A name has only small letters, digits and hyphens, not {0}.")]
    Letters(String),
    #[error(
        "The gap ${gap} of {id} needs a line in the note above, `# ${gap}: what stands in it`."
    )]
    Unexplained { id: String, gap: String },
    #[error(
        "{id} chooses a form by ${gap}, so its line in the note has to say `${gap} (number):`."
    )]
    NoNumber { id: String, gap: String },
    #[error("{id} chooses the form [{form}]. Only numbers and zero, one, two, few, many and other are known.")]
    Form { id: String, form: String },
    #[error("{id} uses {what}, which the app doesn't know (docs/specs/texts.md).")]
    Unsupported { id: String, what: &'static str },
    #[error("{id} names the text {named}, which doesn't exist.")]
    NoText { id: String, named: String },
    #[error("{id} names the text {named}, which has gaps of its own.")]
    NamedGaps { id: String, named: String },
    #[error("{id} names itself.")]
    Circle { id: String },
}
