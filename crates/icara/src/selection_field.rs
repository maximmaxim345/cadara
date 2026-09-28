//! Dialog input filled by picking in the viewport.

use crate::theme::{ACCENT, DISABLED_INK, HOVER_FILL, INK, OUTLINE, PANEL};
use iced::widget::{button, row, space, text};
use iced::{Background, Border, Element, Length, Shadow};

/// Width of the chip showing what is picked.
const CHIP_WIDTH: f32 = 180.0;

/// A labelled chip summarizing the picks of one dialog input.
///
/// `summary` is what is picked ("2 profiles"), `None` shows `placeholder`
/// greyed. An `active` field is outlined in the accent color and receives
/// the viewport picks. Pressing the chip sends `on_activate`, the clear
/// button sends `on_clear` and only shows while something is picked.
pub fn selection_field<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    summary: Option<String>,
    placeholder: &'a str,
    active: bool,
    on_activate: Message,
    on_clear: Message,
) -> Element<'a, Message> {
    let picked = summary.is_some();
    let mut chip = row![summary.map_or_else(
        || text(placeholder).size(13).color(DISABLED_INK),
        |s| text(s).size(13).color(INK)
    )]
    .align_y(iced::Alignment::Center);
    if picked {
        chip = chip.push(space().width(Length::Fill)).push(
            button(text("\u{2715}").size(11))
                .style(|_theme, status| button::Style {
                    background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                        .then_some(Background::Color(HOVER_FILL)),
                    text_color: INK,
                    border: Border {
                        radius: 6.0.into(),
                        ..Border::default()
                    },
                    shadow: Shadow::default(),
                    snap: false,
                })
                .padding([0, 4])
                .on_press(on_clear),
        );
    }
    let chip = button(chip)
        .style(move |_theme, status| button::Style {
            background: Some(Background::Color(
                if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                    HOVER_FILL
                } else {
                    PANEL
                },
            )),
            text_color: INK,
            border: Border {
                color: if active { ACCENT } else { OUTLINE },
                width: if active { 2.0 } else { 1.2 },
                radius: 8.0.into(),
            },
            shadow: Shadow::default(),
            snap: false,
        })
        .padding([3, 8])
        .width(CHIP_WIDTH)
        .on_press(on_activate);
    row![text(label).size(12).width(Length::Fill), chip]
        .spacing(4)
        .align_y(iced::Alignment::Center)
        .into()
}
