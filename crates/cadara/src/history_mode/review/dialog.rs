//! The dialog of the review: the switch between the states, what the merge brings and the items
//! by document with the inputs to choose from. The items left in the open branch have one state
//! and no footer but `Close`.

use super::{words, MergeReview, Place, ReviewMessage, State, KEY};
use crate::layout::SizeClass;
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
use serde_json::Value;
use std::borrow::Cow;
use texts::common::{common_cancel, common_close};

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
        let phone = page.class == SizeClass::Phone;
        let opens = phone && !page.landscape && !page.sheet_full;
        let below = page.sheet_collapsed || opens && self.sheet.more(page);
        let hint = review.hint(page.small() && below);
        let [into, from] = &review.names;
        let merge = review.can_merge().then_some(press(ReviewMessage::Merge));
        let cancel = Some(press(ReviewMessage::Cancel));
        let title = if review.of_left() {
            words::merge_review(into)
        } else {
            words::merge_title(from, into)
        };
        // Keep the full direction of the merge available even when both names are cut.
        let long = icara::text_width(&title, icara::theme::TEXT_HEADING) > width;
        let body = column![review.body(width, phone)]
            .push(long.then(|| {
                text(title.clone())
                    .size(TEXT_BODY)
                    .wrapping(Wrapping::WordOrGlyph)
            }))
            .spacing(10);
        let content = icara::Dialog::new(title, body)
            .limit_title()
            .list()
            .hint(hint);
        let content = if review.of_left() {
            content.action((common_close(), cancel))
        } else {
            content
                .pinned(review.states())
                .actions((common_cancel(), cancel), (&review.action, merge))
        };
        let content = if phone {
            content.opens_short()
        } else {
            content
        };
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
        let labels = [into.as_str(), from.as_str(), words::merge_result()];
        row(State::ALL.into_iter().zip(labels).map(button)).into()
    }

    /// How much the merge brings and the items under the names of their documents. `short` marks
    /// the first item as the end of the sheet that opens.
    fn body(&self, width: f32, short: bool) -> iced::Element<'_, Message> {
        let retry = self
            .failed
            .then(|| icara::pill_button(words::merge_retry(), Some(press(ReviewMessage::Retry))));
        let Some(listed) = &self.listed else {
            return column![].push(retry).into();
        };
        let brings = (!listed.brings.is_empty()).then(|| {
            text(&listed.brings)
                .size(TEXT_BODY)
                .color(DIMMED_INK)
                .wrapping(Wrapping::WordOrGlyph)
        });
        let choices = self.fields().next().map(|_| {
            let [into, _] = &self.names;
            let explanation = if self.of_left() {
                words::merge_choices_now(into)
            } else {
                words::merge_choices(into)
            };
            text(explanation)
                .size(TEXT_BODY)
                .wrapping(Wrapping::WordOrGlyph)
        });
        let nothing = (listed.review.groups.is_empty() && self.progress.is_none())
            .then(|| text(self.nothing()).size(TEXT_BODY));
        let groups = listed.review.groups.iter().enumerate();
        column![]
            .push(brings)
            .push(choices)
            .push(retry)
            .push(nothing)
            .extend(groups.map(|(at, group)| self.group(group, width, short && at == 0)))
            .spacing(10)
            .width(Fill)
            .into()
    }

    /// The items of `group` under its name, the first one marked where the sheet opens to it.
    fn group<'a>(
        &'a self,
        group: &'a Group,
        width: f32,
        marked: bool,
    ) -> iced::Element<'a, Message> {
        let name = icara::heading(heading(group)).size(TEXT_TITLE);
        let items = group.items.iter().enumerate().map(|(at, item)| {
            let item = self.item(group, item, width);
            if marked && at == 0 {
                icara::short_end(item)
            } else {
                item
            }
        });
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
        let fits = |offer: &Offer| {
            icara::text_width(&offer.text, TEXT_BODY) <= half
                && icara::text_width(offer.side.unwrap_or_default(), TEXT_SMALL) <= half
        };
        let offers = self.offers(field);
        let beside = offers.len() <= 2 && offers.iter().all(fits);
        let buttons = offers.into_iter().map(|offer| self.input(field, offer));
        if beside {
            row(buttons).spacing(BETWEEN).into()
        } else {
            column(buttons).spacing(BETWEEN).into()
        }
    }

    /// What the buttons of `field` choose: its inputs, and for an item left the value the field
    /// has now where that is another one.
    pub(super) fn offers<'a>(&'a self, field: &'a Field) -> Vec<Offer<'a>> {
        let inputs = field.inputs.iter().map(|input| Offer {
            text: input.text.as_str().into(),
            side: Self::side_of(input),
            value: &input.value,
        });
        let other = self.of_left() && field.used_input.is_none();
        let now = field.item.current.as_ref().filter(|_| other);
        let keep = now.map(|value| Offer {
            text: field
                .used
                .as_ref()
                .map_or_else(
                    || words::merge_keep_current(&self.names[0]),
                    words::merge_keep,
                )
                .into(),
            side: None,
            value,
        });
        inputs.chain(keep).collect()
    }

    /// The button that chooses `offer`, filled once it is chosen.
    fn input<'a>(&'a self, field: &'a Field, offer: Offer<'a>) -> iced::Element<'a, Message> {
        let chosen = self.chosen(field) == Some(offer.value);
        let side = offer.side.map(|side| {
            text(side)
                .wrapping(Wrapping::WordOrGlyph)
                .size(TEXT_SMALL)
                .color_maybe((!chosen).then_some(DIMMED_INK))
        });
        let value = text(offer.text)
            .size(TEXT_BODY)
            .wrapping(Wrapping::WordOrGlyph)
            .center();
        let label = column![].push(side).push(value).width(Fill);
        let choice = Box::new((field.item.clone(), offer.value.clone()));
        let above = offer.side.map_or(0.0, |_| icara::density::line(TEXT_SMALL));
        let tall = above + icara::density::line(TEXT_BODY);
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
    fn side_of(input: &Input) -> Option<&str> {
        let side = input.branch.as_deref()?;
        // Match the suffix supplied by merge_review::field_item, independent of the UI language.
        let suffix = texts::untranslated("as on ");
        let said = input
            .text
            .to_lowercase()
            .ends_with(&format!("{suffix}{}", side.to_lowercase()));
        (!said).then_some(side)
    }

    /// The line above the footer: what goes on or is missing, and how many items there are on a
    /// sheet with some `below` what it shows.
    fn hint(&self, below: bool) -> Option<iced::Element<'_, Message>> {
        let quiet = |line: String| {
            text(line)
                .size(TEXT_SMALL)
                .color(DIMMED_INK)
                .wrapping(Wrapping::WordOrGlyph)
                .into()
        };
        if self.failed {
            let failed = if self.of_left() {
                words::merge_list_failed()
            } else {
                words::merge_failed()
            };
            return Some(icara::status_block([StatusLine::error(failed)]));
        }
        let slow = self.worker.busy() && self.working_since.elapsed() >= SLOW;
        if slow || self.listed.is_none() {
            let work = if self.of_left() {
                words::merge_listing()
            } else {
                words::merge_working()
            };
            return slow.then(|| quiet(work.into()));
        }
        let mut lines: Vec<iced::Element<'_, Message>> = Vec::new();
        if below {
            lines.push(quiet(self.count()));
        }
        lines.extend(self.settled.clone().map(|(_, line)| quiet(line)));
        if let Some(progress) = self.progress {
            lines.push(quiet(words::merge_checking(
                progress.checked,
                progress.total,
            )));
        }
        let unbuilt = (!self.unbuilt.is_empty())
            .then(|| words::merge_unbuilt(self.unbuilt.join(", "), self.unbuilt.len()));
        let notes = self.notes.iter().cloned().chain(unbuilt);
        let warnings: Vec<_> = notes.map(StatusLine::warning).collect();
        if !warnings.is_empty() {
            lines.push(icara::status_block(warnings));
        }
        (!lines.is_empty()).then(|| column(lines).spacing(4).into())
    }

    /// What the list says when it is empty.
    fn nothing(&self) -> &'static str {
        if self.of_left() {
            words::merge_done()
        } else {
            words::merge_empty()
        }
    }

    /// How many items there are, and how many of them wait for a choice.
    fn count(&self) -> String {
        if self.of_left() {
            return match self.left() {
                0 => self.nothing().into(),
                left => words::merge_left(left),
            };
        }
        let review = self.listed.iter().map(|listed| &listed.review);
        let items = review.flat_map(merge_review::Review::items).count();
        match items {
            0 if self.progress.is_some() => words::merge_empty_so_far().into(),
            0 => self.nothing().into(),
            _ => words::merge_count(items, self.left()),
        }
    }
}

/// A value of a field a press of its button chooses.
pub(super) struct Offer<'a> {
    pub text: Cow<'a, str>,
    /// The branch that set it.
    side: Option<&'a str>,
    pub value: &'a Value,
}

/// How many `items`, like "1 item".
pub fn counted(items: usize) -> String {
    words::merge_items(items)
}

/// Most width of a branch's name in the switch between the states.
const STATE_NAME: f32 = 90.0;

/// What the list calls `group`: its document with the folders it lies in.
pub(super) fn heading(group: &Group) -> &str {
    if group.document.is_some() {
        group.name.trim_start_matches('/')
    } else {
        words::merge_folders()
    }
}

/// The name of the document of `group`.
pub(super) fn document(group: &Group) -> &str {
    heading(group).rsplit('/').next().unwrap_or_default()
}

/// What `item` of `group` is about, `None` for folders, which no view shows.
pub(super) fn place(group: &Group, item: &Item) -> Option<Place> {
    Some(Place {
        data: item.data?,
        document: document(group).to_owned(),
        object: item.object.clone(),
        name: item.name.clone(),
    })
}
