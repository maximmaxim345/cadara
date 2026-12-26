//! The text of numbers in fields, and which key leaves one.

pub use modeling_module::number_text::*;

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
