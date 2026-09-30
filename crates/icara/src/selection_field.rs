//! Dialog input filled by picking in the viewport.

use crate::theme::{
    ghost_button_style, ACCENT, DANGER, DISABLED_INK, INK, OUTLINE, PANEL, RADIUS_MD, TEXT_BODY,
    TEXT_CAPTION, TEXT_SMALL,
};
use iced::widget::{button, column, container, row, text};
use iced::{Background, Border, Element, Length};

/// Width of the chip showing what is picked.
const CHIP_WIDTH: f32 = 180.0;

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
        || text(placeholder).size(TEXT_BODY).color(DISABLED_INK),
        |s| text(s).size(TEXT_BODY).color(INK),
    );
    let mut chip = row![button(summary)
        .style(ghost_button_style)
        .padding([2, 6])
        .width(Length::Fill)
        .on_press(on_activate)]
    .align_y(iced::Alignment::Center);
    if picked {
        chip = chip.push(
            button(text("\u{2715}").size(TEXT_CAPTION))
                .style(ghost_button_style)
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
                radius: RADIUS_MD.into(),
            },
            ..container::Style::default()
        })
        .padding(1)
        .width(CHIP_WIDTH);
    let line = row![text(label).size(TEXT_SMALL).width(Length::Fill), chip]
        .spacing(4)
        .align_y(iced::Alignment::Center);
    column![line]
        .push(error.map(|hint| text(hint).size(TEXT_CAPTION).color(DANGER)))
        .spacing(2)
        .into()
}
