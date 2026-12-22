//! Dialog input filled by picking in the viewport.

use crate::button::button;
use crate::theme::{
    ghost_button_style, ACCENT, DANGER, DIMMED_INK, DISABLED_INK, INK, OUTLINE, PANEL, RADIUS_MD,
    TEXT_BODY, TEXT_CAPTION, TEXT_SMALL,
};
use iced::widget::{column, container, row, text};
use iced::{Background, Border, Element, Length};

/// Width of the chip showing what is picked.
const CHIP_WIDTH: f32 = 180.0;

/// A labelled chip showing what a dialog input holds, built with [`selection_field`].
pub struct SelectionField<'a, Message> {
    label: text::Fragment<'a>,
    summary: Option<String>,
    placeholder: &'a str,
    active: bool,
    on_activate: Option<Message>,
    on_clear: Option<Message>,
    error: Option<&'a str>,
    hint: Option<std::borrow::Cow<'a, str>>,
}

/// A field showing `summary`, or `placeholder` while nothing is picked.
#[must_use]
pub fn selection_field<'a, Message>(
    label: impl text::IntoFragment<'a>,
    summary: Option<String>,
    placeholder: &'a str,
) -> SelectionField<'a, Message> {
    SelectionField {
        label: label.into_fragment(),
        summary,
        placeholder,
        active: false,
        on_activate: None,
        on_clear: None,
        error: None,
        hint: None,
    }
}

impl<'a, Message> SelectionField<'a, Message> {
    /// Outlines the chip in [`ACCENT`] while viewport picks go into it.
    #[must_use]
    pub const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Sends `message` when the chip is pressed to pick into it.
    #[must_use]
    pub fn on_activate(mut self, message: Message) -> Self {
        self.on_activate = Some(message);
        self
    }

    /// Shows a clear button while something is picked.
    #[must_use]
    pub fn on_clear(mut self, message: Message) -> Self {
        self.on_clear = Some(message);
        self
    }

    /// Outlines the chip in [`DANGER`] with `hint` below it, for a pick that broke.
    #[must_use]
    pub const fn error(mut self, hint: Option<&'a str>) -> Self {
        self.error = hint;
        self
    }

    /// Shows `hint` below the chip while no error does.
    #[must_use]
    pub fn hint(mut self, hint: Option<std::borrow::Cow<'a, str>>) -> Self {
        self.hint = hint;
        self
    }
}

impl<'a, Message: Clone + 'a> From<SelectionField<'a, Message>> for Element<'a, Message> {
    fn from(field: SelectionField<'a, Message>) -> Self {
        let SelectionField {
            label,
            summary,
            placeholder,
            active,
            on_activate,
            on_clear,
            error,
            hint,
        } = field;
        let picked = summary.is_some();
        let summary = summary.map_or_else(
            || text(placeholder).size(TEXT_BODY).color(DISABLED_INK),
            |s| text(s).size(TEXT_BODY).color(INK),
        );
        let mut chip = row![button(summary)
            .style(ghost_button_style)
            .padding([
                crate::density::padding(2.0, crate::density::line(TEXT_BODY) + 2.0),
                6.0,
            ])
            .width(Length::Fill)
            .on_press_maybe(on_activate)]
        .align_y(iced::Alignment::Center);
        if let Some(on_clear) = on_clear.filter(|_| picked) {
            chip = chip.push(crate::hit_area(
                button(crate::icon(crate::Icon::Close, 12.0, INK))
                    .style(ghost_button_style)
                    .padding([
                        crate::density::padding(0.0, 12.0 + 2.0),
                        crate::density::padding(4.0, 12.0),
                    ])
                    .on_press(on_clear),
            ));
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
        crate::first_input::input(
            column![line]
                .push(
                    error
                        .map(|error| text(error).size(TEXT_CAPTION).color(DANGER))
                        .or_else(|| {
                            hint.map(|hint| text(hint).size(TEXT_CAPTION).color(DIMMED_INK))
                        }),
                )
                .spacing(2),
        )
    }
}
