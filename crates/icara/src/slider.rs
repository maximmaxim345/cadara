//! A slider between two ends.

use crate::focus::{said, stop, Role};
use crate::theme::{ACCENT, ACTIVE_FILL, DISABLED_OUTLINE, OUTLINE, PANEL, RADIUS_SM};
use iced::keyboard::{key::Named, Key};
use iced::widget::slider::{Handle, HandleShape, Rail, Status, Style};
use iced::{Background, Border, Element};
use std::ops::RangeInclusive;
use std::rc::Rc;

/// Height of the slider for a mouse.
const HEIGHT: f32 = 24.0;
/// Radius of the handle for a mouse and for a finger.
const RADII: (f32, f32) = (8.0, 13.0);
/// Thickness of the line the handle moves on.
const RAIL: f32 = 4.0;
/// How many presses of an arrow key lead from one end to the other.
const KEY_STEPS: u16 = 20;

/// The control `name`, a handle at `value` between the ends of `range`, as wide as its parent
/// leaves room. Left and Right move it a step.
pub fn slider<'a, Message: Clone + 'a>(
    name: &'a str,
    range: RangeInclusive<u16>,
    value: u16,
    on_change: impl Fn(u16) -> Message + 'a,
) -> Element<'a, Message> {
    let radius = if crate::density::touch() {
        RADII.1
    } else {
        RADII.0
    };
    let (start, end) = (*range.start(), *range.end());
    let on_change = Rc::new(on_change);
    let on_key = {
        let on_change = Rc::clone(&on_change);
        let step = ((end - start) / KEY_STEPS).max(1);
        move |key: &Key| match key {
            Key::Named(Named::ArrowLeft) => Some(on_change(value.saturating_sub(step).max(start))),
            Key::Named(Named::ArrowRight) => Some(on_change(value.saturating_add(step).min(end))),
            _ => None,
        }
    };
    let percent = u32::from(value - start) * 100 / u32::from((end - start).max(1));
    let slider = iced::widget::slider(range, value, move |to| on_change(to))
        .height(crate::density::height(HEIGHT))
        .style(move |_theme, status| style(status, radius));
    stop(said(format!("{percent} %"), slider), name, Role::Slider)
        .enabled(true)
        .on_key(on_key)
        .radius(|_theme| RADIUS_SM.into())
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
