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
mod named;
mod names;
pub mod part_edit;
pub mod sketch_edit;

pub use batch::{Operation, Place, Selection, SelectionKind, StepTarget, MAX_OPERATIONS};
pub use exposure::Exposure;
pub use geometry::{GeometryFilter, GeometryType};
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

/// True for non-printing characters forbidden in single-line labels.
#[must_use]
pub const fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Bound text from a project before returning it as untrusted design data.
#[must_use]
pub fn text(s: &str) -> String {
    s.chars()
        .take(MAX_TEXT)
        .map(|c| {
            if hidden(c) && !matches!(c, '\n' | '\t') {
                '�'
            } else {
                c
            }
        })
        .collect()
}

#[cfg(feature = "schema")]
pub mod schema;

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
    #[error("{}", texts::untranslated("The model could not be built."))]
    Failed,
    #[error("{0}")]
    Design(String),
    #[error("{source}")]
    Sample { index: usize, source: Box<Self> },
}
