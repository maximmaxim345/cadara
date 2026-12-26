//! The text of numbers in fields, and which key leaves one.

pub use modeling_module::number_text::*;

/// The character a key press types into a formula, `None` for a named key or one held with more
/// than Shift.
#[must_use]
pub fn typed_character(
    key: &iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
) -> Option<String> {
    let iced::keyboard::Key::Character(text) = key else {
        return None;
    };
    let mut chars = text.chars();
    let one = matches!((chars.next(), chars.next()), (Some(c), None) if !c.is_control());
    if !one || crate::modifiers::primary_held(modifiers) || modifiers.alt() {
        None
    } else if modifiers.shift() {
        Some(text.to_uppercase())
    } else {
        Some(text.to_string())
    }
}

/// The formula in the `text` of a number field, without the `=` some start one with.
#[must_use]
pub fn formula_text(text: String) -> String {
    let formula = text.trim_start().strip_prefix('=').map(str::trim_start);
    formula.map(ToString::to_string).unwrap_or(text)
}

/// Whether Tab leaves a number, the one with the ring or the one typing goes to without a ring.
///
/// With the ring on another control digits already go to the next number.
#[must_use]
pub fn tab_leaves_number() -> bool {
    icara::focus::shown().is_none_or(|ring| ring.role == icara::focus::Role::Number)
}

/// `bytes` in B, KB, MB or GB, whichever stays under 1000.
#[must_use]
pub fn file_size(bytes: usize) -> String {
    #[allow(clippy::cast_precision_loss)]
    let mut size = bytes as f64;
    for unit in ["B", "KB", "MB"] {
        if size.round() < 1000.0 {
            return format!("{size:.0} {unit}");
        }
        size /= 1000.0;
    }
    format!("{size:.1} GB")
}
