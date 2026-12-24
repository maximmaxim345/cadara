//! The lesson card: the offer, the step on screen and the end, in the form the window has room for.

use super::text::{texts, LessonText, StepText, Words};
use super::{lesson, Goal, Guide, LessonMessage, Shown, Step, CARD_ID, FIRST};
use crate::layout::{Page, SizeClass, SHEET_FRAME};
use crate::{App, Message};
use icara::theme;
use iced::widget::{column, container, row, space};
use iced::{Element, Length};
use modeling_workspace::viewport::navigation::view_cube::VIEW_CUBE_MARGIN;
use std::borrow::Cow;
use workspace::{DialogPlace, Facts};
use workspace_kit::view_frame::{below_cube, FLOAT_MARGIN, MARGIN};

/// Width of the card where the window has room for it.
const WIDTH: f32 = 260.0;
/// The narrowest the card gets beside a floating dialog.
const LEAST_WIDTH: f32 = 180.0;
/// The least height the card keeps above the suggestion bar or a sheet.
const LEAST_HEIGHT: f32 = 96.0;
/// Gap between the card and what lies beside, above or below it.
const GAP: f32 = 8.0;

/// How much of itself the card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Form {
    /// The lesson with a mark for each step.
    Full,
    /// The step alone, while a dialog or a sketch needs the room.
    Short,
    /// The title alone, on a phone.
    Line,
}

/// Where the card lies in the window.
struct Place {
    at: iced::Point,
    width: f32,
    /// Most height, which keeps the card clear of the suggestion bar and a sheet.
    height: f32,
}

impl Place {
    /// On a phone at the left under the sketch's chip, elsewhere at the right under the view
    /// cube, `above_bar` px of the window's bottom left to the suggestion bar.
    fn of(page: Page, dialog: Option<DialogPlace>, sheet: f32, above_bar: f32) -> Self {
        let cube = page.layout().cube + VIEW_CUBE_MARGIN + GAP;
        let (left, top, width) = if page.class == SizeClass::Phone {
            let left = match dialog {
                Some(DialogPlace::Side { width, .. }) => width + FLOAT_MARGIN,
                _ => FLOAT_MARGIN,
            };
            let chip = match dialog {
                Some(DialogPlace::Chip { .. }) => icara::floating::FLOATING_HEIGHT + GAP,
                _ => 0.0,
            };
            let room = page.window.width - left - cube;
            (left, page.top() + chip, room.min(WIDTH))
        } else {
            let beside = match dialog {
                Some(DialogPlace::Float { at, width }) => at.x + width + GAP,
                Some(DialogPlace::Side { width, .. }) => width + GAP,
                _ => 0.0,
            };
            let room = page.window.width - VIEW_CUBE_MARGIN - beside;
            let width = room.clamp(LEAST_WIDTH, WIDTH);
            let left = page.window.width - VIEW_CUBE_MARGIN - width;
            (left, below_cube(&page.layout()) + MARGIN, width)
        };
        let below = above_bar + GAP + sheet;
        Self {
            at: iced::Point::new(left, top),
            width,
            height: (page.window.height - below - top).max(LEAST_HEIGHT),
        }
    }
}

/// The text of a step for the part's `facts`, and the lines above it. The page shows a control
/// it names while `named`.
fn words<'a>(
    step: &Step,
    said: &'a StepText,
    facts: &Facts,
    again: bool,
    page: Page,
    named: bool,
) -> (Vec<&'a Words>, &'a Words) {
    let guide = step.guide;
    let solid = guide == Guide::Hole && facts.solids > 0;
    let other = other_dialog(step, facts);
    let case = case(guide, facts, other.is_none());
    // Nothing is left to do in this step, so no line points anywhere.
    let idle = case == "unread";
    let on_phone = || match case {
        "" => said.when.get("phone"),
        case => said.when.get(&format!("{case}-phone")),
    };
    let text = (page.class == SizeClass::Phone)
        .then(on_phone)
        .flatten()
        .or_else(|| said.when.get(case))
        .unwrap_or(&said.words);
    let drawn = matches!(guide, Guide::Outline | Guide::Hole | Guide::Dimension) && !solid;
    let sketched = matches!(guide, Guide::Solid | Guide::Repeat) || solid;
    let reopens = drawn && facts.sketches > 0 && !facts.sketching;
    let designs = reopens || guide == Guide::Resize && !facts.sketching;
    let designs =
        designs || guide == Guide::Repeat && facts.cut.is_some() && facts.dialog.is_none();
    let parameters = matches!(guide, Guide::Parameter | Guide::Retune);
    let controls = controls(text.now());
    let hidden = controls
        .iter()
        .any(|label| facts.deselected.contains(label));
    let hints = [
        (again && !idle, "again"),
        (other.is_some(), "other-dialog"),
        (hidden && !named, "deselect"),
        (reopens, "reopen-sketch"),
        (guide == Guide::Outline && facts.loose_curves, "gap"),
        (sketched && facts.sketching, "leave-sketch"),
        (
            (designs || parameters) && !page.panels && !idle,
            match (page.small(), parameters) {
                (true, false) => "panel-bottom",
                (false, false) => "panel-top",
                (true, true) => "parameters-bottom",
                (false, true) => "parameters-top",
            },
        ),
    ];
    let hints = hints
        .into_iter()
        .filter(|(shows, _)| *shows)
        .filter_map(|(_, hint)| texts().hints.get(hint))
        .collect();
    (hints, text)
}

/// The open dialog that keeps the user from `step`, which its text doesn't lead through.
fn other_dialog(step: &Step, facts: &Facts) -> Option<&'static str> {
    let anyway = matches!(step.goal, Goal::LookAround)
        || matches!(step.guide, Guide::Parameter | Guide::Retune);
    let led = match step.guide {
        Guide::Hole => facts.solids > 0,
        Guide::OnFace => facts.unused_on_face,
        _ => true,
    };
    let own = step.dialog.filter(|_| led);
    facts.dialog.filter(|open| !anyway && own != Some(*open))
}

/// Which of a step's texts fits the part, the key of `when`, empty for the step's own. An open
/// dialog is the step's `own` or one to cancel first.
fn case(guide: Guide, facts: &Facts, own: bool) -> &'static str {
    let finished = facts.sketches > 0 && !facts.sketching;
    let dialog = facts.dialog.is_some() && own;
    match guide {
        Guide::Hole if facts.solids > 0 => "solid",
        Guide::Extrude if finished && dialog => "dialog",
        Guide::Extrude if finished => "finished",
        Guide::Resize => match (facts.sketching, facts.size_number.is_some()) {
            (false, true) => "",
            (false, false) => "free",
            (true, true) => "open",
            (true, false) => "open-free",
        },
        Guide::Retune if facts.parameter.as_ref().is_none_or(|p| p.sizes == 0) => "unread",
        Guide::Repeat if facts.cut.is_none() => "no-hole",
        Guide::OnFace if facts.sketching => "open",
        Guide::OnFace if facts.unused_on_face && dialog => "dialog",
        Guide::OnFace if facts.unused_on_face => "finished",
        _ => "",
    }
}

/// The controls `text` names.
fn controls(text: &str) -> Vec<String> {
    let pieces = icara::guide_pieces(text).into_iter();
    pieces
        .filter_map(|piece| match piece {
            icara::GuidePiece::Control(label) => Some(label.to_owned()),
            icara::GuidePiece::Words(_) => None,
        })
        .collect()
}

/// `words` with the names and numbers of the part: `{sketch}`, its `{size}` and a larger one
/// `{wider}`, the `{parameter}` with its `{value}`, twice that `{double}`, the
/// `{hole}` and the open `{dialog}`.
fn filled<'a>(words: &'a Words, facts: &Facts) -> Cow<'a, str> {
    let text = words.now();
    if !text.contains('{') {
        return text.into();
    }
    let times = |number: &str, by: f64| {
        let size = number.parse::<f64>();
        size.map_or_else(|_| String::new(), |size| (size * by).ceil().to_string())
    };
    let side = facts.size_number.as_deref().unwrap_or_default();
    let named = facts.parameter.as_ref();
    let number = named.map_or("", |p| p.number.as_str());
    text.replace("{sketch}", facts.sketch.as_deref().unwrap_or("Sketch"))
        .replace("{size}", side)
        .replace("{wider}", &times(side, 4.0 / 3.0))
        .replace("{parameter}", named.map_or("thickness", |p| &p.name))
        .replace("{value}", number)
        .replace("{double}", &times(number, 2.0))
        .replace("{dialog}", facts.dialog.unwrap_or_default())
        .replace("{hole}", facts.cut.as_deref().unwrap_or("Hole"))
        .into()
}

/// What the card says, whatever its form.
struct Said<'a> {
    /// The lesson's name.
    lesson: &'a str,
    /// The step's title, after its number while the lesson runs.
    title: String,
    count: String,
    marks: Vec<icara::GuideMark>,
    hints: Vec<Cow<'a, str>>,
    text: Cow<'a, str>,
    /// The button at the end: Skip, or Done at the end of the lesson.
    end: (&'a str, LessonMessage),
}

impl Said<'_> {
    /// What the running lesson `shown` says, `None` for the offer.
    fn of(shown: &Shown, page: Page, named: bool) -> Option<Self> {
        let written = |id: &str| -> Option<&'static LessonText> { texts().lessons.get(id) };
        match shown {
            Shown::Offer => None,
            Shown::Step {
                lesson: id,
                at,
                done,
                again,
                facts,
            } => {
                let step = lesson(id)?.steps.get(*at)?;
                let lesson = written(id)?;
                let said = lesson.steps.get(step.id)?;
                let (hints, text) = words(step, said, facts, *again, page, named);
                let count = format!("{}/{}", at + 1, done.len());
                Some(Said {
                    lesson: &lesson.title,
                    title: said.title.clone(),
                    marks: done
                        .iter()
                        .enumerate()
                        .map(|(n, done)| match (*done, n == *at) {
                            (true, _) => icara::GuideMark::Done,
                            (false, true) => icara::GuideMark::Current,
                            (false, false) => icara::GuideMark::Open,
                        })
                        .collect(),
                    count,
                    hints: hints.into_iter().map(|hint| filled(hint, facts)).collect(),
                    text: filled(text, facts),
                    end: (&texts().skip, LessonMessage::Skip),
                })
            }
            Shown::End { lesson: id, done } => {
                let lesson = written(id)?;
                let words = page
                    .small()
                    .then(|| lesson.end.when.get("small"))
                    .flatten()
                    .unwrap_or(&lesson.end.words);
                Some(Said {
                    lesson: &lesson.title,
                    title: lesson.end.title.clone(),
                    marks: done
                        .iter()
                        .map(|done| {
                            if *done {
                                icara::GuideMark::Done
                            } else {
                                icara::GuideMark::Open
                            }
                        })
                        .collect(),
                    count: format!(
                        "{}/{}",
                        done.iter().filter(|done| **done).count(),
                        done.len()
                    ),
                    hints: Vec::new(),
                    text: words.now().into(),
                    end: (&texts().done, LessonMessage::Done),
                })
            }
        }
    }
}

fn step_title<'a>(title: String) -> iced::widget::Text<'a> {
    iced::widget::text(title)
        .size(theme::TEXT_ROW)
        .font(icara::fonts::SANS_SEMIBOLD)
        .color(theme::INK)
}

fn close<'a>() -> Element<'a, Message> {
    icara::icon_button(
        icara::Icon::Close,
        Some(Message::Lesson(LessonMessage::Hide)),
    )
    .name("Close")
    .into()
}

/// The lines above the text, then the text.
fn body<'a>(said: &Said<'_>) -> iced::widget::Column<'a, Message> {
    let hints = said.hints.iter().map(|hint| {
        container(icara::guide_text(hint))
            .style(|_theme| container::Style {
                background: Some(theme::HOVER_FILL.into()),
                border: iced::Border::default().rounded(theme::RADIUS_SM),
                ..container::Style::default()
            })
            .padding([4, 6])
            .into()
    });
    iced::widget::Column::with_children(hints)
        .push(icara::guide_text(&said.text))
        .spacing(6)
}

/// The link that draws a ring around the control the text names, while it is on the page.
fn show_me<'a>(named: bool) -> Option<Element<'a, Message>> {
    let label = texts().show_me.as_str();
    let ring = Some(Message::Lesson(LessonMessage::ShowMe));
    named.then(|| icara::link_button(label, ring).into())
}

fn end_button<'a>(said: &Said<'a>) -> Element<'a, Message> {
    let (label, message) = &said.end;
    let message = Some(Message::Lesson(message.clone()));
    if matches!(said.end.1, LessonMessage::Done) {
        icara::pill_button(*label, message).into()
    } else {
        icara::link_button(*label, message).into()
    }
}

/// The whole card of a running or finished lesson.
fn full<'a>(said: &Said<'a>, named: bool) -> Element<'a, Message> {
    let head = row![
        container(icara::heading(said.lesson)).padding([2, 8]),
        space().width(Length::Fill),
        close(),
    ]
    .align_y(iced::Alignment::Center);
    let below = column![
        icara::guide_marks(said.marks.iter().copied(), said.count.clone()),
        step_title(said.title.clone()),
        body(said),
        row![]
            .push(show_me(named))
            .push(space().width(Length::Fill))
            .push(end_button(said)),
    ]
    .spacing(6);
    framed(
        column![
            head,
            icara::hairline(theme::OUTLINE),
            iced::widget::scrollable(container(below).padding(8)).spacing(0.0),
        ]
        .spacing(2),
    )
}

/// The card without the lesson's name and marks, whose title folds it on a phone. The number
/// alone leaves room for `Show me`.
fn short<'a>(said: &Said<'a>, folds: bool, named: bool) -> Element<'a, Message> {
    let title = if named {
        said.count.clone()
    } else if matches!(said.end.1, LessonMessage::Done) {
        said.title.clone()
    } else {
        format!("{} {}", said.count, said.title)
    };
    let title = container(step_title(title)).width(Length::Fill);
    let title: Element<'a, Message> = if folds {
        icara::tap_area(title)
            .on_press(Message::Lesson(LessonMessage::Unfold(false)))
            .into()
    } else {
        title.into()
    };
    let head = row![title]
        .push(show_me(named))
        .push(end_button(said))
        .push(close())
        .spacing(2)
        .align_y(iced::Alignment::Center);
    framed(column![
        container(head).padding(iced::Padding::ZERO.left(8)),
        iced::widget::scrollable(container(body(said)).padding([4, 8])).spacing(0.0),
    ])
}

/// The number and title of the step as a button that opens the card.
fn line<'a>(said: &Said<'_>, width: f32) -> Element<'a, Message> {
    let title = if matches!(said.end.1, LessonMessage::Done) {
        said.title.clone()
    } else {
        format!("{} {}", said.count, said.title)
    };
    let button = icara::floating_button(
        iced::widget::text(title.clone())
            .size(theme::TEXT_BODY)
            .wrapping(iced::widget::text::Wrapping::None),
        false,
        Some(Message::Lesson(LessonMessage::Unfold(true))),
    );
    container(button.name(title)).max_width(width).into()
}

fn offer<'a>() -> Element<'a, Message> {
    let said = &texts().offer;
    let button =
        |label: &'static str, message| icara::pill_button(label, Some(Message::Lesson(message)));
    framed(
        column![
            container(icara::heading(said.title.as_str())).padding([2, 8]),
            container(
                column![
                    icara::guide_text(&said.text),
                    row![
                        button(&said.decline, LessonMessage::Decline),
                        space().width(Length::Fill),
                        button(&said.accept, LessonMessage::Start(FIRST.id)),
                    ],
                ]
                .spacing(10),
            )
            .padding(8),
        ]
        .spacing(2),
    )
}

fn framed<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .style(theme::panel_style)
        .padding(4)
        .into()
}

/// The lines and the text the card shows for `shown`.
pub(super) fn shown_text(shown: &Shown, page: Page, named: bool) -> Option<String> {
    let said = Said::of(shown, page, named)?;
    let lines = said.hints.into_iter().chain([said.text]);
    Some(lines.collect::<Vec<_>>().join("\n"))
}

/// Whether the card lies in or beside the open drawer, which on a phone would cover its corner.
fn lies_in_drawer(page: Page) -> bool {
    page.class == SizeClass::Phone && page.panels
}

impl App {
    /// The document `page` with a ring around the control the lesson names, once asked for.
    pub(crate) fn with_ring<'a>(&'a self, page: Element<'a, Message>) -> Element<'a, Message> {
        let shown = self.lessons.shown.as_ref();
        let named = self.lessons.control.is_some();
        let text = shown.and_then(|shown| shown_text(shown, self.page(), named));
        let labels = text.map_or_else(Vec::new, |text| controls(&text));
        let wanted = icara::PointOut {
            labels,
            turn: self.lessons.asked.saturating_sub(1),
            ring: self.lessons.ringed,
        };
        icara::point_out(page, wanted, |pointed| {
            Message::Lesson(LessonMessage::Pointed(pointed))
        })
    }

    /// The open card for the drawer of a phone, whose lists the step may ask to look through.
    pub(crate) fn lesson_in_drawer(&self, page: Page) -> Option<Element<'_, Message>> {
        let shown = self
            .lessons
            .shown
            .as_ref()
            .filter(|_| lies_in_drawer(page))?;
        let named = self.lessons.control.is_some();
        let card =
            Said::of(shown, page, named).map_or_else(offer, |said| short(&said, false, named));
        let margins = 2.0 * FLOAT_MARGIN;
        let width = if page.landscape {
            (page.window.width - page.drawer_width() - margins).min(WIDTH)
        } else {
            page.drawer_width() - margins
        };
        // The lists keep at least half of the drawer.
        let card = container(card)
            .id(CARD_ID)
            .width(width)
            .max_height(page.window.height / 2.0);
        Some(icara::shield(card))
    }

    /// The card in its corner of the document page, under every dialog and menu. It ends above
    /// the open `dialog` and `above_bar`, the room of the suggestion bar at the window's bottom.
    pub(crate) fn lesson_layer(
        &self,
        page: Page,
        dialog: Option<DialogPlace>,
        above_bar: f32,
    ) -> Option<Element<'_, Message>> {
        let shown = self
            .lessons
            .shown
            .as_ref()
            .filter(|_| !lies_in_drawer(page))?;
        let sheet = match dialog {
            Some(DialogPlace::Bottom { .. }) => self.sheet.inputs(page) + SHEET_FRAME,
            _ => 0.0,
        };
        let place = Place::of(page, dialog, sheet, above_bar);
        let phone = page.class == SizeClass::Phone;
        let form = match shown {
            _ if phone && self.lessons.unfolded => Form::Short,
            Shown::Offer => Form::Short,
            _ if phone => Form::Line,
            Shown::Step { facts, .. } if dialog.is_some() || facts.sketching => Form::Short,
            Shown::End { .. } if dialog.is_some() => Form::Short,
            _ => Form::Full,
        };
        let named = self.lessons.control.is_some();
        let card = Said::of(shown, page, named).map_or_else(offer, |said| match form {
            Form::Full => full(&said, named),
            Form::Short => short(&said, phone, named),
            Form::Line => line(&said, place.width),
        });
        let card = container(card).id(CARD_ID);
        let card = if form == Form::Line {
            card
        } else {
            card.width(place.width).max_height(place.height)
        };
        let sketching = matches!(shown, Shown::Step { facts, .. } if facts.sketching);
        let covers = !phone && !sketching;
        let measured = move |size| Message::Lesson(LessonMessage::Measured(covers.then_some(size)));
        let card = iced::widget::sensor(icara::shield(card))
            .key((form, covers))
            .on_show(measured)
            .on_resize(measured);
        let folds = phone && form == Form::Short && !matches!(shown, Shown::Offer);
        let card: Element<'_, Message> = if folds {
            icara::press_outside(card, |_| Message::Lesson(LessonMessage::Unfold(false)))
        } else {
            card.into()
        };
        let hide = !matches!(shown, Shown::Offer);
        let card = self.page_card(card, hide.then_some(Message::Lesson(LessonMessage::Hide)));
        Some(
            container(card)
                .padding(iced::Padding::ZERO.top(place.at.y).left(place.at.x))
                .into(),
        )
    }
}
