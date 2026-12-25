//! The text of numbers in fields, and which key leaves one.

pub use modeling_module::number_text::*;

/// Whether Tab leaves a number, the one with the ring or the one typing goes to without a ring.
///
/// With the ring on another control digits already go to the next number.
#[must_use]
pub fn tab_leaves_number() -> bool {
    icara::focus::shown().is_none_or(|ring| ring.role == icara::focus::Role::Number)
}
