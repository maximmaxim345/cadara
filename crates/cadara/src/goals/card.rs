//! The card of the open goal, in the corner of the lesson card.

use super::{texts, First, Goal, GoalMessage};
use crate::layout::{Page, SizeClass};
use crate::lessons::card::{framed, step_title, Place, CARD_ID};
use crate::{App, Message};
use icara::theme;
use iced::widget::{column, container, row};
use iced::{Element, Length};
use workspace::DialogPlace;

/// Width of the number before a step.
const NUMBER: f32 = 14.0;

/// A line whose names draw the ring, on a `small` page without the tab strip and its `Projects`.
fn line<'a>(text: &'static super::Text, small: bool) -> Element<'a, Message> {
    let mut said = text.now().into_owned();
    if small {
        said = said.replace("[Projects]", "Projects");
    }
    icara::guide_links(&said, |name| {
        let name = text.names().find(|own| *own == name);
        Message::Goal(GoalMessage::Point(name.unwrap_or_default()))
    })
}

/// A line set apart from the steps.
fn note(line: Element<'_, Message>) -> Element<'_, Message> {
    container(line)
        .style(|_theme| container::Style {
            background: Some(theme::HOVER_FILL.into()),
            border: iced::Border::default().rounded(theme::RADIUS_SM),
            ..container::Style::default()
        })
        .padding([4, 6])
        .into()
}

/// The line for `first` and the numbered steps.
fn body<'a>(
    goal: &'static Goal,
    first: Option<First>,
    missing: Option<&str>,
    small: bool,
) -> Element<'a, Message> {
    let missing = missing.map(|control| {
        let line = texts().missing.replace("{name}", control);
        note(icara::guide_text(&line))
    });
    let steps = goal.steps.iter().zip(1..).map(|(step, number): (_, u32)| {
        let number = container(
            iced::widget::text(number.to_string())
                .size(theme::TEXT_BODY)
                .color(theme::DIMMED_INK),
        )
        .width(NUMBER)
        .padding([if icara::density::touch() { 5 } else { 1 }, 0]);
        row![number, line(step, small)].spacing(4).into()
    });
    column![]
        .push(missing)
        .push(first.map(|first| note(line(first.text(), small))))
        .push(column(steps).spacing(8))
        .spacing(8)
        .into()
}

fn close<'a>() -> Element<'a, Message> {
    icara::icon_button(icara::Icon::Close, Some(Message::Goal(GoalMessage::Close))).into()
}

impl App {
    /// The card of the open goal in its corner of the document page, under every dialog and menu,
    /// ending above the open `dialog` and `above_bar` px of the window's bottom.
    pub(crate) fn goal_layer(
        &self,
        page: Page,
        dialog: Option<DialogPlace>,
        above_bar: f32,
    ) -> Option<Element<'_, Message>> {
        let goal = self.goals.open.filter(|_| !page.history)?;
        let phone = page.class == SizeClass::Phone;
        let place = Place::of(page, dialog, self.sheet_height(page, dialog), above_bar);
        let folded = phone && !self.goals.unfolded;
        let unfold = |unfolded| Message::Goal(GoalMessage::Unfold(unfolded));
        let card = if folded {
            container(icara::floating_button(
                iced::widget::text(goal.title.as_str())
                    .size(theme::TEXT_BODY)
                    .wrapping(iced::widget::text::Wrapping::None),
                false,
                Some(unfold(true)),
            ))
            .max_width(place.width)
        } else {
            let title = container(step_title(goal.title.clone())).width(Length::Fill);
            let title: Element<'_, Message> = if phone {
                icara::tap_area(title).on_press(unfold(false)).into()
            } else {
                title.into()
            };
            let head = row![title, close()]
                .spacing(2)
                .align_y(iced::Alignment::Center);
            let body = body(
                goal,
                self.goals.first,
                self.goals.said_missing(),
                !page.tabs(),
            );
            container(framed(column![
                container(head).padding(iced::Padding::ZERO.left(8)),
                iced::widget::scrollable(container(body).padding([4, 8])).spacing(0.0),
            ]))
            .width(place.width)
            .max_height(place.height)
        };
        // The names in the card are not the controls the ring looks for.
        let card = container(card.id(icara::NO_CONTROL)).id(CARD_ID);
        let covers = !phone;
        let measured = move |size| Message::Goal(GoalMessage::Measured(covers.then_some(size)));
        let card = iced::widget::sensor(icara::shield(card))
            .key((folded, covers))
            .on_show(measured)
            .on_resize(measured);
        let card: Element<'_, Message> = if phone && !folded {
            icara::press_outside(card, move |_| unfold(false))
        } else {
            card.into()
        };
        Some(
            container(card)
                .padding(iced::Padding::ZERO.top(place.at.y).left(place.at.x))
                .into(),
        )
    }
}
