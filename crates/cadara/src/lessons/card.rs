//! The lesson card: the offer, the step on screen and the end, in the form the window has room for.

use super::around::Room;
use super::text::{texts, LessonText, StepText, Words};
pub use super::CARD_ID;
use super::{lesson, Goal, Guide, LessonMessage, Shown, Step, FIRST};
use crate::goals::GoalMessage;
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
pub(super) const GAP: f32 = 8.0;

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

/// Where a card of `size` lies under the view cube of the `window`.
pub fn corner(layout: &workspace::Layout, window: iced::Size, size: iced::Size) -> iced::Rectangle {
    let left = window.width - VIEW_CUBE_MARGIN - size.width;
    iced::Rectangle::new(iced::Point::new(left, below_cube(layout) + MARGIN), size)
}

/// Where the card lies in the window.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub at: iced::Point,
    pub width: f32,
    /// Most height, which keeps the card clear of the suggestion bar, a sheet and the hints there.
    pub height: f32,
    /// A hint below leaves an open card no room, so where it folds it shows its line until that
    /// goes.
    pub cramped: bool,
    /// The card keeps to the right end of `width`, as its line is narrower.
    right: bool,
}

impl Place {
    /// On a phone at the left under the sketch's chip and its prompt, elsewhere at the right
    /// under the view cube or in a low window beside it, ending above whatever `room` holds
    /// below it.
    pub fn of(page: Page, room: &Room) -> Self {
        let dialog = room.dialog;
        let cube = page.layout().cube + VIEW_CUBE_MARGIN + GAP;
        let (left, top, width) = if page.class == SizeClass::Phone {
            let left = match dialog {
                Some(DialogPlace::Side { width, .. }) => width + FLOAT_MARGIN,
                _ => FLOAT_MARGIN,
            };
            let chip = match dialog {
                Some(DialogPlace::Chip { .. }) => {
                    icara::floating::FLOATING_HEIGHT + room.prompt + GAP
                }
                _ => 0.0,
            };
            let beside = page.window.width - left - cube;
            (left, page.top() + chip, beside.min(WIDTH))
        } else {
            let beside = match dialog {
                Some(DialogPlace::Float { at, width }) => at.x + width + GAP,
                Some(DialogPlace::Side { width, .. }) => width + GAP,
                _ => 0.0,
            };
            let right = page.window.width - if page.low() { cube } else { VIEW_CUBE_MARGIN };
            let width = (right - beside).clamp(LEAST_WIDTH, WIDTH);
            if page.low() {
                (right - width, page.top(), width)
            } else {
                let size = iced::Size::new(width, 0.0);
                let at = corner(&page.layout(), page.window, size);
                (at.x, at.y, width)
            }
        };
        let right = page.class != SizeClass::Phone;
        let at = iced::Point::new(left, top);
        let (end, hint_ends_it) = room.end_below(at, width);
        Self {
            at,
            width,
            height: (end - top).max(LEAST_HEIGHT),
            cramped: hint_ends_it && end - top < LEAST_HEIGHT,
            right,
        }
    }

    /// The card's bounds once it is `size` large.
    pub fn bounds(&self, size: iced::Size) -> iced::Rectangle {
        let beside = if self.right {
            self.width - size.width
        } else {
            0.0
        };
        iced::Rectangle::new(self.at + iced::Vector::new(beside, 0.0), size)
    }

    /// `card` at its place on the page.
    pub fn put<'a>(&self, card: Element<'a, Message>) -> Element<'a, Message> {
        let side = if self.right {
            iced::alignment::Horizontal::Right
        } else {
            iced::alignment::Horizontal::Left
        };
        container(container(card).width(self.width).align_x(side))
            .padding(iced::Padding::ZERO.top(self.at.y).left(self.at.x))
            .into()
    }

    /// Changes when the card moves.
    pub const fn key(&self) -> (u32, u32) {
        (self.at.x.to_bits(), self.at.y.to_bits())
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
    // The tools the bar shows need no way through More.
    let slots = page.bar_place(0.0, false).0.slots;
    let in_bar = |words: &&Words| {
        let shown = &facts.offered[..slots.min(facts.offered.len())];
        controls(&words.now())
            .iter()
            .any(|name| shown.contains(name))
    };
    let on_phone = || match case {
        "" => said.when.get("phone"),
        case => (said.when.get(&format!("{case}-bar")).filter(in_bar))
            .or_else(|| said.when.get(&format!("{case}-phone"))),
    };
    let text = (page.class == SizeClass::Phone)
        .then(on_phone)
        .flatten()
        .or_else(|| {
            (page.small() && case.is_empty())
                .then(|| said.when.get("small"))
                .flatten()
        })
        .or_else(|| said.when.get(case))
        .unwrap_or(&said.words);
    let drawn = matches!(guide, Guide::Outline | Guide::Hole | Guide::Dimension) && !solid;
    let sketched = matches!(guide, Guide::Solid | Guide::Repeat) || solid;
    let reopens = drawn && facts.sketches > 0 && !facts.sketching;
    let designs = reopens || guide == Guide::Resize && !facts.sketching;
    let designs =
        designs || guide == Guide::Repeat && facts.cut.is_some() && facts.dialog.is_none();
    let parameters = matches!(guide, Guide::Parameter | Guide::Retune);
    let joints = case == "stiff";
    let gone = guide == Guide::Place && facts.gone.is_some() && facts.dialog.is_none();
    let controls = controls(&text.now());
    let hidden = controls
        .iter()
        .any(|label| facts.deselected.contains(label));
    let hints = [
        (again && !idle, "again"),
        (other.is_some(), "other-dialog"),
        (gone, "gone"),
        (hidden && !named && !gone, "deselect"),
        (reopens, "reopen-sketch"),
        (guide == Guide::Outline && facts.loose_curves, "gap"),
        (sketched && facts.sketching, "leave-sketch"),
        (
            (designs || parameters || joints || gone) && !page.panels && !idle,
            match page.small() {
                true if parameters => "parameters-bottom",
                true if joints => "joints-bottom",
                true if gone => "parts-bottom",
                true => "panel-bottom",
                false if parameters => "parameters-top",
                false if joints => "joints-top",
                false if gone => "parts-top",
                false => "panel-top",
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
        Guide::Join if dialog && facts.stiff_joint.is_some() => "stiff-dialog",
        Guide::Place | Guide::Join | Guide::Hold if dialog => "dialog",
        Guide::Join if facts.instances < 2 => "alone",
        Guide::Hold if facts.instances < 3 => "alone",
        Guide::Join if facts.stiff_joint.is_some() => "stiff",
        Guide::Swing if facts.turn.is_none() => "no-joint",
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
/// `{wider}`, the `{parameter}` with its `{value}`, twice that `{double}`, the `{hole}`,
/// the open `{dialog}`, the `{joint}` that lets nothing turn and the row whose part is `{gone}`.
fn filled<'a>(words: &'a Words, facts: &Facts) -> Cow<'a, str> {
    let text = words.now();
    if !text.contains('{') {
        return text;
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
        .replace("{gone}", facts.gone.as_deref().unwrap_or_default())
        .replace("{joint}", facts.stiff_joint.as_deref().unwrap_or("Rigid"))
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
                let end = if done.iter().all(|done| *done) {
                    &lesson.end
                } else {
                    &texts().incomplete
                };
                let words = page
                    .small()
                    .then(|| end.when.get("small"))
                    .flatten()
                    .unwrap_or(&end.words);
                Some(Said {
                    lesson: &lesson.title,
                    title: end.title.clone(),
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
                    text: words.now(),
                    end: (&texts().done, LessonMessage::Done),
                })
            }
        }
    }
}

pub fn step_title<'a>(title: String) -> iced::widget::Text<'a> {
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
            icara::scrollable(container(below).padding(8)).spacing(0.0),
        ]
        .spacing(2),
    )
}

/// The card without the lesson's name and marks, whose title folds it on a small page. The number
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
        icara::scrollable(container(body(said)).padding([4, 8])).spacing(0.0),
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

pub fn framed<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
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
    /// The document `page` with a ring around the control the lesson or the goal names, once
    /// asked for.
    pub(crate) fn with_ring<'a>(&'a self, page: Element<'a, Message>) -> Element<'a, Message> {
        if self.goals.is_open() {
            let looked_for = self.goals.looked_for();
            let wanted = icara::PointOut {
                labels: looked_for
                    .map(|(name, _)| name.to_owned())
                    .into_iter()
                    .collect(),
                turn: 0,
                behind: Vec::new(),
                ring: looked_for.is_some_and(|(_, ring)| ring),
                tools: looked_for.is_some_and(|(name, _)| crate::goals::is_tool(name)),
                way: looked_for.map_or_else(Vec::new, |(name, _)| crate::goals::way(name)),
            };
            return icara::point_out(page, wanted, |pointed| match pointed {
                icara::Pointed::Found(at) => Message::Goal(GoalMessage::Found(at)),
                icara::Pointed::Missing => Message::Goal(GoalMessage::Missing),
                icara::Pointed::Pressed => Message::Goal(GoalMessage::Pressed),
            });
        }
        let shown = self.lessons.shown.as_ref();
        let named = self.lessons.control.is_some();
        let text = shown.and_then(|shown| shown_text(shown, self.page(), named));
        let labels = text.map_or_else(Vec::new, |text| controls(&text));
        let groups = if labels.is_empty() {
            Vec::new()
        } else {
            self.toolbar_groups(false)
        };
        let behind = groups.into_iter().flat_map(|group| {
            let more = icara::more_id(&group.caption);
            let tools = group.tools.into_iter();
            tools.flat_map(move |tool| {
                [more.clone(), icara::STRIP_MORE].map(|more| (tool.label.clone(), more))
            })
        });
        let wanted = icara::PointOut {
            labels,
            turn: self.lessons.asked.saturating_sub(1),
            behind: behind.collect(),
            ring: self.lessons.ringed,
            tools: false,
            way: Vec::new(),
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
            .filter(|_| lies_in_drawer(page) && !self.goals.is_open())?;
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

    /// The height an open bottom sheet takes above the window's bottom.
    pub(crate) fn sheet_height(&self, page: Page, dialog: Option<DialogPlace>) -> f32 {
        match dialog {
            Some(DialogPlace::Bottom { .. }) => self.sheet.inputs(page) + SHEET_FRAME,
            _ => 0.0,
        }
    }

    /// The card in its corner of the document page, in the `room` left to it and under every
    /// dialog and menu.
    pub(crate) fn lesson_layer(&self, page: Page, room: &Room) -> Option<Element<'_, Message>> {
        let shown = self
            .lessons
            .shown
            .as_ref()
            .filter(|_| !lies_in_drawer(page))?;
        let dialog = room.dialog;
        let place = Place::of(page, room);
        let foldable = page.folds_card();
        let form = match shown {
            _ if foldable && self.lessons.unfolded && !place.cramped => Form::Short,
            Shown::Offer => Form::Short,
            _ if foldable => Form::Line,
            Shown::Step { facts, .. } if dialog.is_some() || facts.sketching => Form::Short,
            Shown::End { .. } if dialog.is_some() => Form::Short,
            _ => Form::Full,
        };
        let named = self.lessons.control.is_some();
        let card = Said::of(shown, page, named).map_or_else(offer, |said| match form {
            Form::Full => full(&said, named),
            Form::Short => short(&said, foldable, named),
            Form::Line => line(&said, place.width),
        });
        let card = container(card).id(CARD_ID);
        let card = if form == Form::Line {
            card
        } else {
            card.width(place.width).max_height(place.height)
        };
        let sketching = matches!(shown, Shown::Step { facts, .. } if facts.sketching);
        let covers = !foldable && !sketching;
        let key = (form, covers, place.key());
        let measured = move |size| {
            Message::Lesson(LessonMessage::Measured {
                card: place.bounds(size),
                covers,
            })
        };
        let card = iced::widget::sensor(icara::shield(card))
            .key(key)
            .on_show(measured)
            .on_resize(measured);
        let folds = foldable && form == Form::Short && !matches!(shown, Shown::Offer);
        let card: Element<'_, Message> = if folds {
            icara::press_outside(card, |_| Message::Lesson(LessonMessage::Unfold(false)))
        } else {
            card.into()
        };
        let hide = !matches!(shown, Shown::Offer);
        let card = self.page_card(card, hide.then_some(Message::Lesson(LessonMessage::Hide)));
        Some(place.put(card))
    }
}
