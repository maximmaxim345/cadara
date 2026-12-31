//! The card of the open goal, in the corner of the lesson card.

use super::{texts, First, Goal, GoalMessage};
use crate::layout::Page;
use crate::lessons::around::Room;
use crate::lessons::card::{framed, step_title, Place, CARD_ID};
use crate::{App, Message};
use icara::theme;
use iced::widget::{column, container, row};
use iced::{Element, Length};

/// Width of the number before a step.
const NUMBER: f32 = 14.0;
/// The least height of the card that shows a step beside the line for a missing name.
const STEP_AND_MISSING: f32 = 200.0;

/// A line whose names draw the ring, on a `small` page in its own words.
fn line<'a>(text: &'static super::Text, small: bool) -> Element<'a, Message> {
    icara::guide_links(&text.now(small), |name| {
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

/// The line for `first`, the numbered steps and the line `last`.
fn body<'a>(
    goal: &'static Goal,
    first: Option<First>,
    small: bool,
    last: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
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
        .push(first.map(|first| note(line(first.text(), small))))
        .push(column(steps).spacing(8))
        .push(last)
        .spacing(8)
        .into()
}

fn close<'a>() -> Element<'a, Message> {
    icara::icon_button(icara::Icon::Close, Some(Message::Goal(GoalMessage::Close))).into()
}

impl App {
    /// The card of the open goal in its corner of the document page, in the `room` left to it and
    /// under every dialog and menu.
    pub(crate) fn goal_layer(&self, page: Page, room: &Room) -> Option<Element<'_, Message>> {
        let goal = self.goals.open.filter(|_| !page.history)?;
        let foldable = page.folds_card();
        let place = Place::of(page, room);
        let folded = foldable && (!self.goals.unfolded || place.cramped);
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
            let title: Element<'_, Message> = if foldable {
                icara::tap_area(title).on_press(unfold(false)).into()
            } else {
                title.into()
            };
            let head = row![title, close()]
                .spacing(2)
                .align_y(iced::Alignment::Center);
            let missing = self.goals.said_missing().map(|control| {
                note(icara::guide_text(
                    &texts().missing.replace("{name}", control),
                ))
            });
            // Under the steps, so the name just pressed stays under the pointer, and in sight
            // unless no step would show beside it.
            let (last, below) = if place.height < STEP_AND_MISSING {
                (missing, None)
            } else {
                (None, missing)
            };
            let body = body(goal, self.goals.first, !page.tabs(), last);
            let mut parts: Vec<Element<'_, Message>> = vec![
                container(head).padding(iced::Padding::ZERO.left(8)).into(),
                icara::scrollable(container(body).padding([4, 8]))
                    .spacing(0.0)
                    .into(),
            ];
            parts.extend(below.map(|line| container(line).padding([4, 8]).into()));
            container(framed(icara::share_column(
                parts,
                1,
                0.0,
                f32::INFINITY,
                0.0,
            )))
            .width(place.width)
            .max_height(place.height)
        };
        // The names in the card are not the controls the ring looks for.
        let card = container(card.id(icara::NO_CONTROL)).id(CARD_ID);
        let covers = !foldable;
        let key = (folded, covers, place.key());
        let measured = move |size| {
            Message::Goal(GoalMessage::Measured {
                card: place.bounds(size),
                covers,
            })
        };
        let card = iced::widget::sensor(icara::shield(card))
            .key(key)
            .on_show(measured)
            .on_resize(measured);
        let card: Element<'_, Message> = if foldable && !folded {
            icara::press_outside(card, move |_| unfold(false))
        } else {
            card.into()
        };
        Some(place.put(card))
    }
}
