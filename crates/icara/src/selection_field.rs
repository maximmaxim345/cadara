//! Dialog input filled by picking in the viewport.

use crate::theme::{ACCENT, DANGER, DISABLED_INK, HOVER_FILL, INK, OUTLINE, PANEL};
use iced::widget::{button, column, container, row, text};
use iced::{Background, Border, Element, Length, Shadow};

/// Width of the chip showing what is picked.
const CHIP_WIDTH: f32 = 180.0;

/// Borderless chip button filled on hover.
fn chip_button_style(status: button::Status) -> button::Style {
    button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then_some(Background::Color(HOVER_FILL)),
        text_color: INK,
        border: Border {
            radius: 6.0.into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

/// A labelled chip showing what a dialog input holds, pressed to pick into it,
/// outlined in [`DANGER`] with `error` below while what it holds is broken.
pub fn selection_field<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    summary: Option<String>,
    placeholder: &'a str,
    active: bool,
    on_activate: Message,
    on_clear: Message,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    let picked = summary.is_some();
    let summary = summary.map_or_else(
        || text(placeholder).size(13).color(DISABLED_INK),
        |s| text(s).size(13).color(INK),
    );
    let mut chip = row![button(summary)
        .style(|_theme, status| chip_button_style(status))
        .padding([2, 6])
        .width(Length::Fill)
        .on_press(on_activate)]
    .align_y(iced::Alignment::Center);
    if picked {
        chip = chip.push(
            button(text("\u{2715}").size(11))
                .style(|_theme, status| chip_button_style(status))
                .padding([0, 4])
                .on_press(on_clear),
        );
    }
    let invalid = error.is_some();
    let chip = container(chip)
        .style(move |_theme| container::Style {
            background: Some(Background::Color(PANEL)),
            border: Border {
                color: if active {
                    ACCENT
                } else if invalid {
                    DANGER
                } else {
                    OUTLINE
                },
                width: if active {
                    2.0
                } else if invalid {
                    1.5
                } else {
                    1.2
                },
                radius: 8.0.into(),
            },
            ..container::Style::default()
        })
        .padding(1)
        .width(CHIP_WIDTH);
    let line = row![text(label).size(12).width(Length::Fill), chip]
        .spacing(4)
        .align_y(iced::Alignment::Center);
    column![line]
        .push(error.map(|hint| text(hint).size(11).color(DANGER)))
        .spacing(2)
        .into()
}
