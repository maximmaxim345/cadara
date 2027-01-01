//! Dialog rows that choose one of a few values, lined up with the pick fields of a dialog.

use crate::button::button;
use crate::selection_field::CHIP_WIDTH;
use crate::theme::{
    button_style, panel_style, DIMMED_INK, INK, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_SMALL,
};
use iced::widget::{column, container, row, text};
use iced::{Element, Length};

/// Least width of the labels in the menu of a [`menu_row`], which lines up their details.
const LABEL_WIDTH: f32 = 52.0;
/// Space a longer label keeps from its detail.
const DETAIL_GAP: f32 = 12.0;

/// One of the values a [`choice_row`] or a [`menu_row`] offers.
pub struct RowChoice<'a, Message> {
    pub label: &'a str,
    /// What it is for, beside its label in a menu.
    pub detail: Option<&'a str>,
    pub active: bool,
    /// `None` greys it.
    pub on_press: Option<Message>,
}

/// `label` with `value` at the right end of the row.
fn value_row<'a, Message: 'a>(
    label: &'a str,
    value: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    row![
        text(label).size(TEXT_SMALL).width(Length::Fill),
        container(value).width(CHIP_WIDTH)
    ]
    .spacing(4)
    .align_y(iced::Alignment::Center)
    .into()
}

fn padding(vertical: f32, horizontal: f32) -> [f32; 2] {
    [
        crate::density::padding(vertical, crate::density::line(TEXT_BODY)),
        horizontal,
    ]
}

/// A row showing every choice side by side, wider ones for longer labels.
pub fn choice_row<'a, Message: Clone + 'a>(
    label: &'a str,
    choices: impl IntoIterator<Item = RowChoice<'a, Message>>,
) -> Element<'a, Message> {
    let segments = choices.into_iter().map(|choice| {
        let letters = u16::try_from(choice.label.chars().count()).unwrap_or(u16::MAX);
        let label = text(choice.label)
            .size(TEXT_BODY)
            .width(Length::Fill)
            .align_x(iced::Alignment::Center);
        button(label)
            .name(choice.label)
            .choice(choice.active)
            .style(move |_theme, status| button_style(status, choice.active, 1.2, 0.0))
            .padding(padding(3.0, 0.0))
            .width(Length::FillPortion(letters.saturating_add(4)))
            .on_press_maybe(choice.on_press)
            .into()
    });
    value_row(label, row(segments))
}

/// A row showing the active one of `choices`. While `open` all of them drop down below it at the
/// row's width, and `on_toggle` opens and closes them unless every choice is grey.
///
/// With the keyboard's ring on it Up and Down press the choice before or after the active one.
pub fn menu_row<'a, Message: Clone + 'a>(
    label: &'a str,
    choices: Vec<RowChoice<'a, Message>>,
    open: bool,
    on_toggle: Message,
) -> Element<'a, Message> {
    menu_row_with(label, choices, None, open, on_toggle)
}

/// A [`menu_row`] whose list ends in `other`, which asks for a value the list doesn't have, so the
/// arrow keys never press it.
pub fn menu_row_with<'a, Message: Clone + 'a>(
    label: &'a str,
    choices: Vec<RowChoice<'a, Message>>,
    other: Option<RowChoice<'a, Message>>,
    open: bool,
    on_toggle: Message,
) -> Element<'a, Message> {
    let at = choices.iter().position(|choice| choice.active);
    let press = |at: usize| choices.get(at)?.on_press.clone();
    let steps = [
        at.and_then(|at| press(at.checked_sub(1)?)),
        at.and_then(|at| press(at + 1)),
    ];
    let value = at.map(|at| &choices[at]);
    let live = choices.iter().any(|choice| choice.on_press.is_some());
    let chip = button(
        row![
            container(crate::ellipsized(
                value.map_or("", |choice| choice.label),
                TEXT_BODY,
                f32::INFINITY
            ))
            .width(Length::Fill)
            .clip(true),
            crate::inline_icon(crate::Icon::ChevronDown, 10.0)
        ]
        .align_y(iced::Alignment::Center),
    )
    .name(label)
    .style(move |_theme, status| button_style(status, open, 1.2, RADIUS_MD))
    .padding(padding(3.0, 8.0))
    .width(Length::Fill)
    .on_press_maybe(live.then(|| on_toggle.clone()));
    let list = open.then(|| {
        let choices = choices.into_iter().chain(other);
        let choices: Vec<_> = choices.collect();
        let labels = (choices.iter())
            .filter(|choice| choice.detail.is_some())
            .map(|choice| crate::text_width(choice.label, TEXT_BODY).ceil() + DETAIL_GAP)
            .fold(LABEL_WIDTH, f32::max);
        let rows = choices.into_iter().map(move |choice| {
            let detail = choice
                .detail
                .map(|detail| text(detail).size(TEXT_SMALL).color(DIMMED_INK));
            let label: Element<'_, Message> = if detail.is_some() {
                text(choice.label)
                    .size(TEXT_BODY)
                    .color(INK)
                    .width(labels)
                    .into()
            } else {
                // Alone in its row, so a long name of a program takes all of it.
                container(crate::ellipsized(choice.label, TEXT_BODY, f32::INFINITY))
                    .width(Length::Fill)
                    .clip(true)
                    .into()
            };
            let content = row![label].push(detail).align_y(iced::Alignment::Center);
            button(content)
                .style(move |_theme, status| button_style(status, choice.active, 0.0, RADIUS_SM))
                .padding(padding(6.0, 8.0))
                .width(Length::Fill)
                .on_press_maybe(choice.on_press)
                .into()
        });
        let rows = crate::scrollable(column(rows));
        container(rows).style(panel_style).padding(4).into()
    });
    crate::drop_below::drop_down(value_row(label, chip), label, list, on_toggle, steps)
}
