//! The dialog of the review: the switch between the states, what the merge brings and the items
//! by document with the inputs to choose from.

use super::{MergeReview, Place, ReviewMessage, State, KEY};
use crate::{App, Message};
use icara::theme::{
    button_style, ink_style, ACTIVE_FILL, DIMMED_INK, HOVER_FILL, RADIUS_MD, RADIUS_SM, SEPARATOR,
    TEXT_BODY, TEXT_ROW, TEXT_SMALL, TEXT_TITLE,
};
use icara::StatusLine;
use iced::time::Duration;
use iced::widget::text::Wrapping;
use iced::widget::{column, container, row, text};
use iced::Length::Fill;
use merge_review::{About, Field, Group, Input, Item};
use project::MergeSide;

/// How long working out a merge takes before the dialog says so.
const SLOW: Duration = Duration::from_millis(300);
/// Room the dialog leaves at the sides of its items.
const SIDES: f32 = 32.0;
/// Gap between two inputs.
const BETWEEN: f32 = 8.0;
/// Room an input's button leaves at the sides of its texts.
const BUTTON_SIDES: f32 = 24.0;
/// Room above and below the texts of an input's button.
const BUTTON_ENDS: f32 = 5.0;

const fn press(message: ReviewMessage) -> Message {
    Message::Review(message)
}

const fn semibold() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Semibold,
        ..iced::Font::DEFAULT
    }
}

impl App {
    /// The open review as the dialog of the page.
    pub(crate) fn review_dialog(&self) -> Option<workspace::Dialog<'_, Message>> {
        let review = self.shown_history()?.review()?;
        let page = self.page();
        let width = match page.layout().dialog {
            workspace::DialogPlace::Float { width, .. }
            | workspace::DialogPlace::Side { width, .. } => width,
            _ => page.window.width,
        } - SIDES;
        let [into, from] = &review.names;
        let merge = review.can_merge().then_some(press(ReviewMessage::Merge));
        let content = icara::Dialog::new(format!("Merge {from} into {into}"), review.body(width))
            .pinned(review.states())
            .list()
            .hint(review.hint(page.small() && page.sheet_collapsed))
            .actions(
                ("Cancel", Some(press(ReviewMessage::Cancel))),
                (&review.action, merge),
            );
        Some(workspace::Dialog {
            key: icara::dialog::key_of(&KEY),
            resized: Some(Box::new(|size| press(ReviewMessage::Measured(size.height)))),
            ..workspace::Dialog::unmeasured(content)
        })
    }
}

impl MergeReview {
    /// The switch between the states of the merge.
    fn states(&self) -> iced::Element<'_, Message> {
        let [into, from] = &self.names;
        let ready = self.listed.is_some();
        let button = |(state, label): (State, &str)| {
            let show = ready.then_some(press(ReviewMessage::Show(state)));
            let label = icara::cut_to_width(label, TEXT_BODY, STATE_NAME);
            let active = ready && self.state == state;
            let ends = icara::density::padding(4.0, icara::density::line(TEXT_BODY));
            icara::button::button(text(label).size(TEXT_BODY).width(Fill).center())
                .style(move |_theme, status| button_style(status, active, 1.2, 0.0))
                .padding([ends, 10.0])
                .width(Fill)
                .on_press_maybe(show)
                .into()
        };
        let labels = [into, from, "Result"];
        row(State::ALL.into_iter().zip(labels).map(button)).into()
    }

    /// How much the merge brings and the items under the names of their documents.
    fn body(&self, width: f32) -> iced::Element<'_, Message> {
        let Some(listed) = &self.listed else {
            let retry = icara::pill_button("Try again", Some(press(ReviewMessage::Retry)));
            return column![].push(self.failed.then_some(retry)).into();
        };
        let brings = text(&listed.brings).size(TEXT_BODY).color(DIMMED_INK);
        let retry = self
            .failed
            .then(|| icara::pill_button("Try again", Some(press(ReviewMessage::Retry))));
        let nothing = (listed.review.groups.is_empty() && self.progress.is_none())
            .then(|| text("Nothing needs a look.").size(TEXT_BODY));
        let groups = listed.review.groups.iter();
        column![brings]
            .push(retry)
            .push(nothing)
            .extend(groups.map(|group| self.group(group, width)))
            .spacing(10)
            .width(Fill)
            .into()
    }

    fn group<'a>(&'a self, group: &'a Group, width: f32) -> iced::Element<'a, Message> {
        let name = icara::heading(heading(group)).size(TEXT_TITLE);
        let items = group.items.iter().map(|item| self.item(group, item, width));
        column![name, icara::hairline(SEPARATOR)]
            .extend(items)
            .spacing(4)
            .into()
    }

    /// An item, which a press shows and selects in the view.
    fn item<'a>(
        &'a self,
        group: &'a Group,
        item: &'a Item,
        width: f32,
    ) -> iced::Element<'a, Message> {
        let field = match &item.about {
            About::Field(field) => Some(&**field),
            _ => None,
        };
        let parts = item.name.as_ref().into_iter();
        let parts: Vec<&str> = parts
            .chain(field.map(|field| &field.label))
            .map(String::as_str)
            .collect();
        let name = if parts.is_empty() {
            heading(group).to_owned()
        } else {
            parts.join(" · ")
        };
        let line = |line| text(line).size(TEXT_BODY).wrapping(Wrapping::WordOrGlyph);
        let refused = field.and_then(|field| {
            let refused = self.refused.as_ref();
            refused.filter(|(item, _)| item.is_same_as(&field.item))
        });
        let content = column![
            text(name)
                .size(TEXT_ROW)
                .font(semibold())
                .wrapping(Wrapping::WordOrGlyph),
            line(item.text.as_str()),
        ]
        .push(field.map(|field| self.inputs(field, width)))
        .push(refused.map(|(_, reason)| icara::status_block([StatusLine::error(reason.as_str())])))
        .spacing(4)
        .width(Fill);
        let content = container(content).padding([4, 6]);
        let Some(place) = place(group, item) else {
            return content.into();
        };
        let selected = self.selected.as_ref() == Some(&place);
        icara::tap_area(content)
            .on_click(press(ReviewMessage::Select(place)))
            .interaction(iced::mouse::Interaction::Pointer)
            .style(move |hovered| container::Style {
                background: match (selected, hovered) {
                    (true, _) => Some(ACTIVE_FILL.into()),
                    (false, true) => Some(HOVER_FILL.into()),
                    (false, false) => None,
                },
                border: iced::Border::default().rounded(RADIUS_SM),
                ..container::Style::default()
            })
            .into()
    }

    /// The inputs of `field` side by side where two of them fit, else one below the other.
    fn inputs<'a>(&'a self, field: &'a Field, width: f32) -> iced::Element<'a, Message> {
        let half = (width - BETWEEN) / 2.0 - BUTTON_SIDES;
        let fits = |input: &Input| {
            let side = self.side_of(field, input).unwrap_or_default();
            icara::text_width(&input.text, TEXT_BODY) <= half
                && icara::text_width(side, TEXT_SMALL) <= half
        };
        let button = |input: &'a Input| self.input(field, input);
        if field.inputs.len() <= 2 && field.inputs.iter().all(fits) {
            row(field.inputs.iter().map(button)).spacing(BETWEEN).into()
        } else {
            column(field.inputs.iter().map(button))
                .spacing(BETWEEN)
                .into()
        }
    }

    /// The button that chooses `input`, filled once it is chosen.
    fn input<'a>(&'a self, field: &'a Field, input: &'a Input) -> iced::Element<'a, Message> {
        let chosen = self.chosen(field) == Some(&input.value);
        let side = self.side_of(field, input).map(|side| {
            text(side)
                .size(TEXT_SMALL)
                .color_maybe((!chosen).then_some(DIMMED_INK))
        });
        let value = text(&input.text)
            .size(TEXT_BODY)
            .wrapping(Wrapping::WordOrGlyph)
            .center();
        let label = column![].push(side).push(value).width(Fill);
        let choice = Box::new((field.item.clone(), input.value.clone()));
        let tall = icara::density::line(TEXT_SMALL) + icara::density::line(TEXT_BODY);
        icara::button::button(label.align_x(iced::Alignment::Center))
            .style(move |_theme, status| {
                if chosen {
                    ink_style(status, RADIUS_MD)
                } else {
                    button_style(status, false, 1.2, RADIUS_MD)
                }
            })
            .padding([icara::density::padding(BUTTON_ENDS, tall), 10.0])
            .width(Fill)
            .on_press_maybe((!self.failed).then_some(press(ReviewMessage::Choose(choice))))
            .into()
    }

    /// The branch that set `input`, `None` where its text says so already.
    fn side_of<'a>(&'a self, field: &'a Field, input: &Input) -> Option<&'a str> {
        let side = match input.side? {
            MergeSide::Into => &self.names[0],
            MergeSide::From => field.from.as_deref()?,
            MergeSide::Both => "Both",
        };
        let said = input
            .text
            .to_lowercase()
            .ends_with(&format!("as on {}", side.to_lowercase()));
        (!said).then_some(side)
    }

    /// The line above the footer: what goes on or is missing, on a collapsed sheet how many items
    /// there are.
    fn hint(&self, collapsed: bool) -> Option<iced::Element<'_, Message>> {
        let quiet = |line: String| {
            text(line)
                .size(TEXT_SMALL)
                .color(DIMMED_INK)
                .wrapping(Wrapping::WordOrGlyph)
                .into()
        };
        if self.failed {
            let failed = "Working out the merge failed. Nothing was changed.";
            return Some(icara::status_block([StatusLine::error(failed)]));
        }
        let slow = self.worker.busy() && self.working_since.elapsed() >= SLOW;
        if slow || self.listed.is_none() {
            return slow.then(|| quiet("Working out the merge…".into()));
        }
        let mut lines: Vec<iced::Element<'_, Message>> = Vec::new();
        if collapsed {
            lines.push(quiet(self.count()));
        }
        if let Some(progress) = self.progress {
            lines.push(quiet(format!(
                "Checking the models, {} of {}.",
                progress.checked, progress.total
            )));
        }
        let unbuilt = (!self.unbuilt.is_empty()).then(|| {
            let names = self.unbuilt.join(", ");
            let them = if self.unbuilt.len() == 1 {
                "it"
            } else {
                "them"
            };
            format!("{names} did not build, so problems in {them} may be missing here.")
        });
        let notes = self.notes.iter().cloned().chain(unbuilt);
        let warnings: Vec<_> = notes.map(StatusLine::warning).collect();
        if !warnings.is_empty() {
            lines.push(icara::status_block(warnings));
        }
        (!lines.is_empty()).then(|| column(lines).spacing(4).into())
    }

    /// How many items there are, and how many of them wait for a choice.
    fn count(&self) -> String {
        let review = self.listed.iter().map(|listed| &listed.review);
        let items = review.flat_map(merge_review::Review::items).count();
        let things = match items {
            0 if self.progress.is_some() => return "Nothing to look at so far.".into(),
            0 => return "Nothing needs a look.".into(),
            1 => "1 thing to look at".to_owned(),
            _ => format!("{items} things to look at"),
        };
        match self.left() {
            0 => format!("{things}."),
            1 => format!("{things}, 1 waits for a choice."),
            left => format!("{things}, {left} wait for a choice."),
        }
    }
}

/// Most width of a branch's name in the switch between the states.
const STATE_NAME: f32 = 90.0;

/// What the list calls `group`: its document with the folders it lies in.
pub(super) fn heading(group: &Group) -> &str {
    if group.document.is_some() {
        group.name.trim_start_matches('/')
    } else {
        "Folders"
    }
}

/// What `item` of `group` is about, `None` for folders, which no view shows.
pub(super) fn place(group: &Group, item: &Item) -> Option<Place> {
    Some(Place {
        data: item.data?,
        document: heading(group).rsplit('/').next()?.to_owned(),
        object: item.object.clone(),
        name: item.name.clone(),
    })
}
