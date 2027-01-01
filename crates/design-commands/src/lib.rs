#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Editing requests shared by frontends. These types describe intent. They
//! neither open a project nor confer access to it. Resolve names in order,
//! check selections on the current model and validate commands before use.
//! An optional schema lets clients discover the same inputs without loading
//! a window, geometry kernel or transport.

pub mod assembly_edit;
mod batch;
pub mod datum;
pub mod drawing_edit;
mod exposure;
mod geometry;
mod letters;
mod named;
mod names;
pub mod part_edit;
pub mod sketch_edit;

pub use batch::{Operation, Place, Selection, SelectionKind, StepTarget, MAX_OPERATIONS};
pub use exposure::Exposure;
pub use geometry::{GeometryFilter, GeometryType};
pub use letters::{shows, shows_in_line};
pub use names::{quoted, sentence};
/// The most characters [`text`] keeps.
pub const MAX_TEXT: usize = 1024;
const MAX_VALUE: f64 = 1_000_000.0;

// A field advertised as a string must not accept Serde's alternative
// representation of a unit variant as a one-entry map.
fn string_enum<'de, D, T>(input: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    let name = <String as serde::Deserialize>::deserialize(input)?;
    T::deserialize(serde::de::value::StringDeserializer::<D::Error>::new(name))
}

// Whether exactly one of two inputs that replace each other is there.
const fn one_of(first: bool, second: bool) -> bool {
    first != second
}

// An optional input is left out or has a value. An explicit null is neither.
fn given<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

// [`given`] for a field advertised as a string, as [`string_enum`].
fn given_name<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    string_enum(input).map(Some)
}

/// A positive model length in millimeters, including the endpoints.
#[must_use]
pub fn valid_distance_mm(value: f64) -> bool {
    (0.001..=MAX_VALUE).contains(&value)
}

/// True for characters no text of the project is returned with. A command takes fewer, see [`shows`].
#[must_use]
pub const fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Bound text from a project before returning it as untrusted design data.
#[must_use]
pub fn text(s: &str) -> String {
    let all: Vec<char> = s.chars().take(MAX_TEXT).collect();
    let shown = all.iter().enumerate().map(|(at, c)| {
        let kept = matches!(c, '\n' | '\t') || letters::joins_emoji(&all, at);
        if hidden(*c) && !kept {
            '�'
        } else {
            *c
        }
    });
    shown.collect()
}

#[cfg(feature = "schema")]
pub mod schema;

use uuid::Uuid;

/// Maximum number of rows in one page of design data.
pub const PAGE_SIZE: usize = 32;

/// Refusals of a document of another kind than the command works on.
pub const NO_PART: &str =
    texts::untranslated("This document is no Part. Find the kind of each with documents.");
pub const NO_ASSEMBLY: &str =
    texts::untranslated("This document is no Assembly. Find the kind of each with documents.");
pub const NO_DRAWING: &str =
    texts::untranslated("This document is no Drawing. Find the kind of each with documents.");

/// Refusals of the names a batch gives its outputs.
pub const NAME_TAKEN: &str =
    texts::untranslated("Two operations name their output the same. Give each its own as.");
pub const NAME_UNKNOWN: &str = texts::untranslated("The operation refers to a name no earlier operation of this batch on the same document and inline_part gives. Set it there with as, and refer to it with ref.");
pub const PART_UNKNOWN: &str = texts::untranslated("The inline_part is a name no earlier operation of this batch gives a part modeled in this Assembly. Set it there with as, or take the ID from inspect assembly.");

/// A limit a request goes over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limit {
    /// What is counted, with its unit, at the start of a sentence.
    pub what: &'static str,
    pub most: u64,
    /// How much the request needs, `None` when the count stopped at `most`.
    pub needs: Option<u64>,
    /// The step of the design that needs it. The step an operation adds has no ID to name yet.
    pub step: Option<Uuid>,
}

impl Limit {
    #[must_use]
    pub const fn new(what: &'static str, most: u64, needs: u64) -> Self {
        Self {
            what,
            most,
            needs: Some(needs),
            step: None,
        }
    }

    /// A limit whose count stopped as soon as it went over `most`.
    #[must_use]
    pub const fn over(what: &'static str, most: u64) -> Self {
        Self {
            what,
            most,
            needs: None,
            step: None,
        }
    }

    #[must_use]
    pub const fn at(mut self, step: Option<Uuid>) -> Self {
        self.step = step;
        self
    }
}

impl std::fmt::Display for Limit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            what, most, needs, ..
        } = self;
        if let Some(needs) = needs {
            let limit = texts::untranslated("the limit is");
            write!(f, "{what}: {needs}, {limit} {most}.")?;
        } else {
            let limit = texts::untranslated("more than the limit of");
            write!(f, "{what}: {limit} {most}.")?;
        }
        self.step.map_or(Ok(()), |step| {
            let at = texts::untranslated("This is at step");
            write!(f, " {at} {step}.")
        })
    }
}

/// A failure to prepare a design change or inspect its inputs.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("{}", texts::untranslated("The command has invalid inputs."))]
    Invalid,
    /// [`PlanError::Invalid`] that names the field and what it takes.
    #[error("{0}")]
    Input(String),
    /// The design already is as the command asks, so it has nothing to write.
    #[error("{0}")]
    Unchanged(&'static str),
    #[error("{}", texts::untranslated("The design or a selected item changed."))]
    Stale,
    #[error("{}", texts::untranslated("The request exceeds a design limit."))]
    TooLarge,
    #[error("{0}")]
    Limit(Limit),
    #[error("{}", texts::untranslated("The model could not be built."))]
    Failed,
    #[error("{0}")]
    Design(String),
    #[error("{source}")]
    Sample { index: usize, source: Box<Self> },
}

impl PlanError {
    /// Whether the request is too large, with or without a [`Limit`] to name.
    #[must_use]
    pub fn is_too_large(&self) -> bool {
        match self {
            Self::TooLarge | Self::Limit(_) => true,
            Self::Sample { source, .. } => source.is_too_large(),
            _ => false,
        }
    }
}

impl From<Limit> for PlanError {
    fn from(limit: Limit) -> Self {
        Self::Limit(limit)
    }
}
