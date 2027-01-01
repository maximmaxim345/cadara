//! Dialog input filled by picking in the viewport.

use crate::button::button;
use crate::theme::{
    ghost_button_style, ACCENT, DANGER, DIMMED_INK, INK, OUTLINE, PANEL, RADIUS_MD, TEXT_BODY,
    TEXT_CAPTION, TEXT_SMALL,
};
use iced::widget::{column, container, row, text};
use iced::{Background, Border, Element, Length};

/// Width of the chip showing what is picked.
pub(crate) const CHIP_WIDTH: f32 = 180.0;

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
    kept_end: usize,
    mark: Option<PickMark>,
    dropdown: bool,
}

/// The dot in a field that says how the view marks its picks, where a dialog tells two sets apart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickMark {
    pub color: iced::Color,
    /// A filled dot, else a ring, so the two also differ without their color.
    pub filled: bool,
}

/// Diameter of a [`PickMark`].
const MARK: f32 = 10.0;

impl PickMark {
    fn dot<'a, Message: 'a>(self) -> Element<'a, Message> {
        let side = iced::widget::Space::new().width(MARK).height(MARK);
        container(side)
            .style(move |_theme| container::Style {
                background: self.filled.then_some(Background::Color(self.color)),
                border: Border {
                    color: self.color,
                    width: 2.0,
                    radius: (MARK / 2.0).into(),
                },
                ..container::Style::default()
            })
            .into()
    }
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
        kept_end: 0,
        mark: None,
        dropdown: false,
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

    /// Keeps the last `bytes` of a summary too long for its chip whole and cuts the text before
    /// them, in place of its middle.
    #[must_use]
    pub const fn kept_end(mut self, bytes: usize) -> Self {
        self.kept_end = bytes;
        self
    }

    /// Shows `mark` before the summary while something is picked.
    #[must_use]
    pub const fn mark(mut self, mark: Option<PickMark>) -> Self {
        self.mark = mark;
        self
    }

    /// Shows a trailing down chevron, like other dropdown fields.
    #[must_use]
    pub const fn dropdown(mut self) -> Self {
        self.dropdown = true;
        self
    }
}

fn chip_style(active: bool, invalid: bool) -> container::Style {
    container::Style {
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
            kept_end,
            mark,
            dropdown,
        } = field;
        let picked = summary.is_some();
        // One line, cut in its middle or before its kept end, so a long pick moves no row below it.
        let summary: Element<'a, Message> = summary.map_or_else(
            || {
                text(placeholder)
                    .size(TEXT_BODY)
                    .color(DIMMED_INK)
                    .wrapping(text::Wrapping::None)
                    .into()
            },
            |s| crate::ellipsized_before(s, TEXT_BODY, kept_end),
        );
        let mark = mark.filter(|_| picked).map(PickMark::dot);
        let summary = row![]
            .push(mark)
            .push(summary)
            .spacing(6)
            .align_y(iced::Alignment::Center);
        let summary: Element<'a, Message> = if dropdown {
            row![
                container(summary).width(Length::Fill).clip(true),
                crate::inline_icon(crate::Icon::ChevronDown, 10.0),
            ]
            .spacing(4)
            .align_y(iced::Alignment::Center)
            .into()
        } else {
            summary.into()
        };
        let mut chip = row![button(summary)
            .name(label.clone())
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
                    .name(crate::words::controls_clear_field(&label))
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
            .style(move |_theme| chip_style(active, invalid))
            .padding(1)
            .width(Length::FillPortion(7));
        // A share of the row and not its own width, so the chips of a dialog start on one line. A
        // label is short enough to fit it, about as wide as "Neutral plane".
        let label = text(label).size(TEXT_SMALL).width(Length::FillPortion(3));
        let line = row![label, chip]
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
