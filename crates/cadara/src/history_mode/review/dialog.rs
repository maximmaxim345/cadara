//! The dialog of the review: the switch between the states, what the merge brings and the items
//! by document.

use super::{MergeReview, Place, ReviewMessage, State, KEY};
use crate::{App, Message};
use icara::theme::{
    button_style, ACTIVE_FILL, DIMMED_INK, HOVER_FILL, RADIUS_SM, SEPARATOR, TEXT_BODY, TEXT_ROW,
    TEXT_SMALL, TEXT_TITLE,
};
use icara::StatusLine;
use iced::time::Duration;
use iced::widget::text::Wrapping;
use iced::widget::{column, container, row, text};
use iced::Length::Fill;
use merge_review::{About, Group, Item};

/// How long working out a merge takes before the dialog says so.
const SLOW: Duration = Duration::from_millis(300);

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
        let [into, from] = &review.names;
        let merge = review.can_merge().then_some(press(ReviewMessage::Merge));
        let content = icara::Dialog::new(format!("Merge {from} into {into}"), review.body())
            .pinned(review.states())
            .list()
            .hint(review.hint(page.small() && page.sheet_collapsed))
            .actions(
                ("Cancel", Some(press(ReviewMessage::Cancel))),
                ("Merge", merge),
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
    fn body(&self) -> iced::Element<'_, Message> {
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
            .extend(groups.map(|group| self.group(group)))
            .spacing(10)
            .width(Fill)
            .into()
    }

    fn group<'a>(&'a self, group: &'a Group) -> iced::Element<'a, Message> {
        let name = icara::heading(heading(group)).size(TEXT_TITLE);
        let items = group.items.iter().map(|item| self.item(group, item));
        column![name, icara::hairline(SEPARATOR)]
            .extend(items)
            .spacing(4)
            .into()
    }

    /// An item, which a press shows and selects in the view.
    fn item<'a>(&'a self, group: &'a Group, item: &'a Item) -> iced::Element<'a, Message> {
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
        let content = column![
            text(name)
                .size(TEXT_ROW)
                .font(semibold())
                .wrapping(Wrapping::WordOrGlyph),
            line(item.text.as_str()),
        ]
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

    /// How many items there are.
    fn count(&self) -> String {
        let review = self.listed.iter().map(|listed| &listed.review);
        let items = review.flat_map(merge_review::Review::items).count();
        match items {
            0 if self.progress.is_some() => "Nothing to look at so far.".into(),
            0 => "Nothing needs a look.".into(),
            1 => "1 thing to look at.".into(),
            _ => format!("{items} things to look at."),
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
