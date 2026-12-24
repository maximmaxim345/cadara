//! A slider between two ends.

use crate::theme::{ACCENT, ACTIVE_FILL, DISABLED_OUTLINE, OUTLINE, PANEL};
use iced::widget::slider::{Handle, HandleShape, Rail, Status, Style};
use iced::{Background, Border, Element};
use std::ops::RangeInclusive;

/// Height of the slider for a mouse.
const HEIGHT: f32 = 24.0;
/// Radius of the handle for a mouse and for a finger.
const RADII: (f32, f32) = (8.0, 13.0);
/// Thickness of the line the handle moves on.
const RAIL: f32 = 4.0;

/// A handle at `value` between the ends of `range`, as wide as its parent leaves room.
pub fn slider<'a, Message: Clone + 'a>(
    range: RangeInclusive<u16>,
    value: u16,
    on_change: impl Fn(u16) -> Message + 'a,
) -> Element<'a, Message> {
    let radius = if crate::density::touch() {
        RADII.1
    } else {
        RADII.0
    };
    iced::widget::slider(range, value, on_change)
        .height(crate::density::height(HEIGHT))
        .style(move |_theme, status| style(status, radius))
        .into()
}

fn style(status: Status, radius: f32) -> Style {
    let held = matches!(status, Status::Dragged);
    Style {
        rail: Rail {
            backgrounds: (ACCENT.into(), DISABLED_OUTLINE.into()),
            width: RAIL,
            border: Border::default().rounded(RAIL / 2.0),
        },
        handle: Handle {
            shape: HandleShape::Circle { radius },
            background: Background::Color(if held { ACTIVE_FILL } else { PANEL }),
            border_width: 1.5,
            border_color: if matches!(status, Status::Active) {
                OUTLINE
            } else {
                ACCENT
            },
        },
    }
}
