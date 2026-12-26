//! Help on the options of a dialog: what a row or one of its choices does, and why one is greyed.

use crate::density::{self, TOUCH_TARGET};
use crate::focus::{has_ring, EndOfStop, Help, Mark, Role};
use crate::help_tip::GROWS_AFTER;
use crate::icon::Drawing;
use crate::pointer::{Gesture, Kind, Tracker};
use crate::theme::{panel_style, DIMMED_INK, INK, OUTLINE, RADIUS_SM, TEXT_BODY, TEXT_SMALL};
use iced::advanced::layout::{self, Layout};
use iced::advanced::text::Renderer as _;
use iced::advanced::widget::operation::{Focusable, Scrollable, TextInput};
use iced::advanced::widget::{tree, Id, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell, Widget};
use iced::time::Instant;
use iced::widget::{column, container, row, text};
use iced::{keyboard, touch, window, Element, Event, Length, Point, Rectangle, Size, Vector};
use std::any::Any;

/// Side of a drawing of the row or choice a card is about.
const DRAWING: f32 = 72.0;
/// Side of a choice's drawing in the card of its row.
const SMALL_DRAWING: f32 = 44.0;
/// Width of the text of a card.
const WIDTH: f32 = 200.0;
/// Width of the text of a card that lists choices.
const LIST_WIDTH: f32 = 264.0;
/// Space between a card and the rows it opens beside, which spans the edge of their dialog.
const BESIDE: f32 = 18.0;
/// Space between a card and what it opens above or below.
const GAP: f32 = 6.0;
/// Side of the `?` after a label.
const MARK: f32 = 16.0;
/// Space between a label and its `?`.
const MARK_GAP: f32 = 6.0;
/// How far a `?` may leave the column of its label, less than the space before the control there.
const MARK_OUT: f32 = 3.0;
/// Room around a `?` that takes a click of the mouse too.
const CLICK_ROOM: f32 = 4.0;
/// Where the label of a check box starts, right of its box.
const CHECK_LABEL: f32 = 14.0 + 8.0;

/// What the row `label` of a dialog is for, and what each of its choices does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OptionHelp {
    /// The label of the row, as the dialog shows it.
    pub label: &'static str,
    /// What the row sets, empty where its choices say it all.
    pub text: &'static str,
    pub frames: &'static [Drawing],
    pub choices: &'static [ChoiceHelp],
}

/// What one choice of a row does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChoiceHelp {
    /// The label of the choice, as the dialog shows it.
    pub name: &'static str,
    pub text: &'static str,
    pub frame: Option<Drawing>,
}

impl OptionHelp {
    #[must_use]
    pub const fn new(label: &'static str, text: &'static str) -> Self {
        Self {
            label,
            text,
            frames: &[],
            choices: &[],
        }
    }

    /// The help of a row that only its choices explain.
    #[must_use]
    pub const fn of_choices(label: &'static str, choices: &'static [ChoiceHelp]) -> Self {
        Self::new(label, "").choices(choices)
    }

    #[must_use]
    pub const fn frames(mut self, frames: &'static [Drawing]) -> Self {
        self.frames = frames;
        self
    }

    #[must_use]
    pub const fn choices(mut self, choices: &'static [ChoiceHelp]) -> Self {
        self.choices = choices;
        self
    }
}

impl ChoiceHelp {
    #[must_use]
    pub const fn new(name: &'static str, text: &'static str) -> Self {
        Self {
            name,
            text,
            frame: None,
        }
    }

    #[must_use]
    pub const fn frame(mut self, frame: Drawing) -> Self {
        self.frame = Some(frame);
        self
    }
}

/// Explains the rows of a dialog's `content` with the entries of `help` that have their labels.
///
/// The card of a row or a choice opens once the pointer rested on the label, the choice or the
/// check box, once the keyboard's ring rested there, and on a long press. A click or a tap on the
/// `?` after the label opens the card of the row with all of its choices and keeps it open. The `?`
/// is drawn in the free room after the label, so it takes none in the layout and the ring passes it.
pub fn option_help<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    help: &'static [OptionHelp],
) -> Explained<'a, Message> {
    Explained {
        content: content.into(),
        table: Table {
            help,
            reasons: Vec::new(),
        },
    }
}

/// The rows of a dialog with their help, built with [`option_help`].
pub struct Explained<'a, Message> {
    content: Element<'a, Message>,
    table: Table,
}

impl<Message> Explained<'_, Message> {
    /// Says `reason` on the control `name`, or on every one in the row `name`, while it is greyed.
    #[must_use]
    pub fn greyed(mut self, name: &'static str, reason: impl Into<Option<&'static str>>) -> Self {
        if let Some(reason) = reason.into() {
            self.table.reasons.push((name, reason));
        }
        self
    }
}

/// What an operation gets for each `?` after a label, with where that lies.
pub struct HelpMark;

struct Table {
    help: &'static [OptionHelp],
    /// Why controls are greyed, by their names.
    reasons: Vec<(&'static str, &'static str)>,
}

/// What a card is about: a row, one of its choices or a greyed control, by their places in the [`Table`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct About {
    row: Option<usize>,
    choice: Option<usize>,
    reason: Option<usize>,
}

impl Table {
    /// What the control `mark` in the row `label` has a card for.
    fn of(&self, mark: &Mark, label: &str) -> Option<About> {
        let reason = mark
            .greyed
            .then(|| {
                let named = |(name, _): &(&str, &str)| *name == mark.name || *name == label;
                self.reasons.iter().position(named)
            })
            .flatten();
        let own = self.help.iter().position(|help| help.label == mark.name);
        let choice = || {
            let row = self.help.iter().position(|help| help.label == label)?;
            let choices = self.help[row].choices;
            Some((row, choices.iter().position(|c| c.name == mark.name)?))
        };
        let (row, choice) = match (own, mark.role) {
            (Some(row), Role::Check | Role::Number | Role::Button) => (Some(row), None),
            _ => choice().map_or((own, None), |(row, choice)| (Some(row), Some(choice))),
        };
        (row.is_some() || reason.is_some()).then_some(About {
            row,
            choice,
            reason,
        })
    }

    /// What a screen reader is told of `about`.
    fn told(&self, about: About) -> String {
        let row = about.row.map(|row| &self.help[row]);
        let text = match (row, about.choice) {
            (Some(row), Some(choice)) => row.choices[choice].text,
            (Some(row), None) => row.text,
            (None, _) => "",
        };
        let reason = about.reason.map(|reason| self.reasons[reason].1);
        match reason {
            Some(reason) if text.is_empty() => reason.to_owned(),
            Some(reason) => format!("{reason}. {text}"),
            None => text.to_owned(),
        }
    }

    fn card<'a, Message: 'a>(&self, about: About) -> Element<'a, Message> {
        let heading =
            |name: &'static str| text(name).size(TEXT_BODY).font(crate::fonts::SANS_SEMIBOLD);
        let row = about.row.map(|row| &self.help[row]);
        let reason = about.reason.map(|reason| self.reasons[reason].1);
        // Under the reason why an option is greyed, what it would do steps back.
        let ink = if reason.is_some() { DIMMED_INK } else { INK };
        let reason = reason.map(|reason| match row {
            Some(_) => text(format!("{reason}.")).size(TEXT_SMALL),
            None => text(reason).size(TEXT_SMALL),
        });
        let mut lines = column![].spacing(6).max_width(WIDTH);
        match (row, about.choice) {
            (Some(row), Some(choice)) => {
                let choice = &row.choices[choice];
                lines = lines
                    .push(heading(choice.name))
                    .push(reason)
                    .push(choice.frame.map(|frame| framed(frame, DRAWING)))
                    .push(text(choice.text).size(TEXT_SMALL).color(ink));
            }
            (Some(help), None) => {
                lines = lines.push(heading(help.label)).push(reason);
                if !help.frames.is_empty() {
                    let frames = help.frames.iter().map(|frame| framed(*frame, DRAWING));
                    lines = lines.push(iced::widget::Row::with_children(frames).spacing(8));
                }
                if !help.text.is_empty() {
                    lines = lines.push(text(help.text).size(TEXT_SMALL).color(ink));
                }
                for choice in help.choices {
                    let words = column![
                        text(choice.name)
                            .size(TEXT_SMALL)
                            .font(crate::fonts::SANS_SEMIBOLD),
                        text(choice.text).size(TEXT_SMALL),
                    ];
                    let frame = choice.frame.map(|frame| framed(frame, SMALL_DRAWING));
                    lines = lines.push(
                        row![]
                            .push(frame)
                            .push(words)
                            .spacing(8)
                            .align_y(iced::Alignment::Center),
                    );
                }
                if !help.choices.is_empty() {
                    lines = lines.max_width(LIST_WIDTH);
                }
            }
            (None, _) => lines = lines.push(reason),
        }
        container(lines).style(panel_style).padding(8).into()
    }
}

fn framed<'a, Message: 'a>(frame: Drawing, side: f32) -> Element<'a, Message> {
    container(crate::icon::drawing(frame, side, INK))
        .style(|_theme| container::Style {
            border: iced::Border {
                color: OUTLINE,
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            ..container::Style::default()
        })
        .padding(4)
        .into()
}

/// The text outside every control an operation saw last, which names the row of the next ones.
#[derive(Default)]
struct RowLabel {
    label: String,
    inside: bool,
}

/// The name of a row in its `label`, which may say more after a comma, as "Fit, for metric screws".
fn row_name(label: &str) -> &str {
    label.split_once(',').map_or(label, |(name, _)| name)
}

impl RowLabel {
    fn read(&mut self, text: &str) {
        if !self.inside && !text.trim().is_empty() {
            row_name(text).clone_into(&mut self.label);
        }
    }

    fn visit(&mut self, state: &dyn Any) {
        if state.is::<Mark>() {
            self.inside = true;
        } else if state.is::<EndOfStop>() {
            self.inside = false;
        }
    }
}

/// A part of the rows the pointer can rest on.
#[derive(Debug, Clone, Copy)]
struct Place {
    bounds: Rectangle,
    /// `None` for a control that explains nothing.
    about: Option<About>,
}

/// Where the rows and controls lie, relative to the content.
#[derive(Debug, Default)]
struct Places {
    controls: Vec<Place>,
    labels: Vec<Place>,
    /// Each `?`, with what a press on it explains.
    marks: Vec<Place>,
    ring: Option<Place>,
}

struct Find<'t> {
    table: &'t Table,
    origin: Vector,
    row: RowLabel,
    found: Places,
    /// The check box being visited explains the row of this place.
    check: Option<About>,
    /// The label of the row being visited, by its place among the labels.
    line: Option<usize>,
}

impl Find<'_> {
    /// Gives the label of row `line` the `reason` its controls are greyed for, when it is that of the whole row.
    fn explain(&mut self, line: usize, reason: Option<usize>) {
        let whole = |reason: &usize| self.table.reasons[*reason].0 == self.row.label;
        let Some(reason) = reason.filter(whole) else {
            return;
        };
        for place in [&mut self.found.labels[line], &mut self.found.marks[line]] {
            if let Some(about) = &mut place.about {
                about.reason = Some(reason);
            }
        }
    }

    fn label(&mut self, bounds: Rectangle, start: f32, about: About, text: &str) {
        let room = bounds.width - start;
        let width = crate::text_width(text, TEXT_SMALL).min(room);
        // In a narrow dialog a label can nearly fill its column, so its `?` comes closer.
        let gap = if room > width + 1.0 {
            (room + MARK_OUT - MARK - width).clamp(0.0, MARK_GAP)
        } else {
            MARK_GAP
        };
        let bounds = Rectangle {
            x: bounds.x + start,
            width,
            ..bounds
        } - self.origin;
        self.found.labels.push(Place {
            bounds,
            about: Some(about),
        });
        self.found.marks.push(Place {
            bounds: Rectangle {
                x: bounds.x + bounds.width + gap,
                y: bounds.center_y() - MARK / 2.0,
                width: MARK,
                height: MARK,
            },
            about: Some(about),
        });
    }
}

impl Operation for Find<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        if let Some(about) = self.check.take() {
            self.label(bounds, CHECK_LABEL, about, text);
            return;
        }
        let name = row_name(text);
        let row = self.table.help.iter().position(|help| help.label == name);
        if let Some(row) = row.filter(|_| !self.row.inside) {
            let about = About {
                row: Some(row),
                choice: None,
                reason: None,
            };
            self.line = Some(self.found.labels.len());
            self.label(bounds, 0.0, about, text);
        } else if !self.row.inside && !text.trim().is_empty() {
            self.line = None;
        }
        self.row.read(text);
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        if let Some(mark) = state.downcast_ref::<Mark>() {
            let about = self.table.of(mark, &self.row.label);
            let place = Place {
                bounds: bounds - self.origin,
                about,
            };
            if has_ring(mark) {
                self.found.ring = Some(place);
            }
            if let Some(line) = self.line {
                self.explain(line, about.and_then(|about| about.reason));
            }
            // The box of a number and the chip of a pick take presses, so only their label
            // explains them while they do.
            let silent = matches!(mark.role, Role::Number | Role::Button)
                && about.is_some_and(|about| about.reason.is_none() && about.choice.is_none());
            self.found.controls.push(Place {
                about: about.filter(|_| !silent),
                ..place
            });
            self.check = about.filter(|about| mark.role == Role::Check && about.row.is_some());
        }
        self.row.visit(state);
    }
}

impl Places {
    /// What the pointer at `at` rests on.
    fn at(&self, at: Point) -> Option<Place> {
        self.under(at).filter(|place| place.about.is_some())
    }

    /// Where the control or the label at `at` lies.
    fn area(&self, at: Point) -> Option<Rectangle> {
        self.under(at).map(|place| place.bounds)
    }

    fn under(&self, at: Point) -> Option<Place> {
        let under = |places: &[Place]| places.iter().rev().find(|p| p.bounds.contains(at)).copied();
        under(&self.controls).or_else(|| under(&self.labels))
    }

    /// The `?` at `at` by its place among the marks and the labels, which takes nothing from the
    /// controls of the rows around it. With `touch` it is as large as a finger needs.
    fn mark_at(&self, at: Point, touch: bool) -> Option<usize> {
        let room = if touch {
            (TOUCH_TARGET - MARK) / 2.0
        } else {
            CLICK_ROOM
        };
        let reach = |mark: &Place| {
            let square = mark.bounds.expand(room);
            // A check box has its `?` on itself, and its label keeps checking it.
            let on = |control: &&Place| control.bounds.contains(mark.bounds.center());
            let on = self.controls.iter().find(on).map(|control| control.bounds);
            let label = self.labels.iter().find(|label| {
                let apart = label.bounds.center_y() - mark.bounds.center_y();
                label.about == mark.about && apart.abs() < 1.0
            });
            let label = label.filter(|_| touch && on.is_none());
            let hit = label.map_or(square, |label| {
                let line = Rectangle {
                    y: square.y,
                    height: square.height,
                    ..label.bounds
                };
                square.union(&line)
            });
            let taken = (self.controls.iter())
                .any(|control| Some(control.bounds) != on && control.bounds.contains(at));
            hit.contains(at) && !taken
        };
        let from = |line: &usize| self.marks[*line].bounds.center().distance(at);
        (0..self.marks.len())
            .filter(|line| reach(&self.marks[*line]))
            .min_by(|a, b| from(a).total_cmp(&from(b)))
    }
}

/// Tells what the rows it visits explain to a screen reader.
struct Telling<'o, 't> {
    inner: &'o mut dyn Operation,
    table: &'t Table,
    row: &'o mut RowLabel,
}

impl Operation for Telling<'_, '_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let Self { inner, table, row } = self;
        inner.traverse(&mut |inner| operate(&mut Telling { inner, table, row }));
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        self.inner.container(id, bounds);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        self.inner
            .scrollable(id, bounds, content_bounds, translation, state);
    }

    fn focusable(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        self.inner.focusable(id, bounds, state);
    }

    fn text_input(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn TextInput) {
        self.inner.text_input(id, bounds, state);
    }

    fn text(&mut self, id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.row.read(text);
        self.inner.text(id, bounds, text);
    }

    fn custom(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        let about = state
            .downcast_ref::<Mark>()
            .and_then(|mark| self.table.of(mark, &self.row.label));
        if let Some(about) = about {
            let mut help = Help(self.table.told(about));
            self.inner.custom(None, bounds, &mut help);
        }
        self.row.visit(state);
        self.inner.custom(id, bounds, state);
    }
}

#[derive(Default)]
struct State {
    places: Places,
    /// What the pointer or the ring rests on, since when once a frame was drawn.
    on: Option<Place>,
    since: Option<Instant>,
    /// A press or a key closed its card until something else is rested on.
    closed: bool,
    /// A click on a `?` opened the card, which stays until the next click.
    pinned: bool,
    /// What the card shows, with where that lies.
    open: Option<Place>,
    /// The `?` or greyed control a finger is down on, or what a long press explains.
    pressed: Option<Place>,
    /// The finger down opened the card with a long press.
    held: bool,
    tracker: Tracker,
    /// The laid out texts of the card, which a frame draws without a new layout.
    card: Option<Tree>,
}

impl State {
    /// Follows what the pointer or the ring is on now.
    fn rest(&mut self, on: Option<Place>, now: Option<Instant>) {
        if on.map(|place| (place.about, place.bounds))
            != self.on.map(|place| (place.about, place.bounds))
        {
            // A reason shows at once, and an open card goes on to what comes next.
            let at_once = |place: &Place| {
                self.open.is_some() || place.about.is_some_and(|about| about.reason.is_some())
            };
            self.open = on.filter(at_once);
            self.on = on;
            self.since = None;
            self.closed = false;
        }
        if let Some(now) = now {
            let since = *self.since.get_or_insert(now);
            if !self.closed && now.duration_since(since) >= GROWS_AFTER {
                self.open = self.on;
            }
        }
    }

    const fn close(&mut self) {
        self.open = None;
        self.pinned = false;
        self.closed = true;
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Explained<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let mut find = Find {
            table: &self.table,
            origin: Vector::ZERO,
            row: RowLabel::default(),
            found: Places::default(),
            check: None,
            line: None,
        };
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            Layout::new(&node),
            renderer,
            &mut find,
        );
        let places = find.found;
        let state = tree.state.downcast_mut::<State>();
        // A row that went or a control that is no longer greyed takes its card along.
        let still = |place: &Place| {
            let same = |p: &&Place| p.about == place.about;
            let mut all = places.controls.iter().chain(&places.labels);
            all.find(same).copied()
        };
        state.open = state.open.as_ref().and_then(still);
        state.pinned &= state.open.is_some();
        state.places = places;
        node
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let state = tree.state.downcast_ref::<State>();
        for mark in &state.places.marks {
            let bounds = mark.bounds + (layout.position() - Point::ORIGIN);
            let lit = state.open.is_some_and(|open| open.about == mark.about);
            let color = if lit { INK } else { DIMMED_INK };
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: iced::Border {
                        color,
                        width: 1.0,
                        radius: (MARK / 2.0).into(),
                    },
                    ..renderer::Quad::default()
                },
                iced::Color::TRANSPARENT,
            );
            renderer.fill_text(
                iced::advanced::Text {
                    content: "?".into(),
                    bounds: bounds.size(),
                    size: crate::theme::TEXT_CAPTION.into(),
                    line_height: text::LineHeight::default(),
                    font: crate::fonts::SANS_SEMIBOLD,
                    align_x: text::Alignment::Center,
                    align_y: iced::alignment::Vertical::Center,
                    shaping: text::Shaping::Basic,
                    wrapping: text::Wrapping::None,
                },
                bounds.center(),
                color,
                *viewport,
            );
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            layout,
            renderer,
            &mut Telling {
                inner: operation,
                table: &self.table,
                row: &mut RowLabel::default(),
            },
        );
        let origin = layout.position() - Point::ORIGIN;
        for mark in &tree.state.downcast_ref::<State>().places.marks {
            operation.custom(None, mark.bounds + origin, &mut HelpMark);
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per kind of event")]
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let origin = layout.position() - Point::ORIGIN;
        let touch = crate::pointer::last_kind() == Kind::Touch;
        let redrawn = match event {
            Event::Window(window::Event::RedrawRequested(now)) => Some(*now),
            _ => None,
        };
        // The ring is read from the controls, which also tell apart two of one name.
        let ring = (redrawn.is_some() && !touch && crate::focus::shown().is_some())
            .then(|| {
                let mut find = Find {
                    table: &self.table,
                    origin,
                    row: RowLabel::default(),
                    found: Places::default(),
                    check: None,
                    line: None,
                };
                self.content.as_widget_mut().operate(
                    &mut tree.children[0],
                    layout,
                    renderer,
                    &mut find,
                );
                find.found.ring.filter(|place| place.about.is_some())
            })
            .flatten();
        let state = tree.state.downcast_mut::<State>();
        let before = state.open.map(|place| place.about);
        let at = cursor.position_over(bounds).map(|at| at - origin);
        crate::pointer::note_mouse(event);
        // A press may put another option under the mouse, whose card stays closed too.
        let pressed_here = crate::pointer::rests_after_press()
            && at.is_some_and(|at| state.places.at(at).is_some());
        let mark = at.and_then(|at| state.places.mark_at(at, density::touch()));
        let mut held_lift = None;
        match *event {
            Event::Touch(touch::Event::FingerPressed { .. }) => {
                let was = state.open.take();
                state.held = false;
                state.pinned = false;
                let mark = mark.map(|line| state.places.marks[line]);
                state.pressed = mark.or_else(|| at.and_then(|at| state.places.at(at)));
                state
                    .tracker
                    .update(event, cursor, bounds, (false, true), shell);
                if was.is_some() {
                    shell.invalidate_layout();
                    shell.request_redraw();
                }
                if mark.is_some() {
                    // A second tap on the `?` of an open card only closes it.
                    if was.map(|place| place.about) == mark.map(|place| place.about) {
                        state.pressed = None;
                    }
                    return;
                }
            }
            Event::Touch(touch::Event::FingerLifted { id, position }) if state.held => {
                held_lift = Some(Event::Touch(touch::Event::FingerLost { id, position }));
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if !touch => {
                if let Some(line) = mark {
                    let mark = state.places.marks[line];
                    // A second click on the `?` of the card it opened only closes that.
                    let again = state.pinned && before == Some(mark.about);
                    state.close();
                    if !again {
                        state.open = Some(mark);
                        state.pinned = true;
                    }
                    state.on = Some(state.places.labels[line]);
                    state.since = None;
                    shell.capture_event();
                    shell.invalidate_layout();
                    shell.request_redraw();
                    return;
                }
                let greyed = at
                    .and_then(|at| state.places.at(at))
                    .filter(|place| place.about.is_some_and(|about| about.reason.is_some()));
                state.close();
                state.open = greyed;
                if let Some((at, area)) = at.and_then(|at| Some((at, state.places.area(at)?))) {
                    crate::pointer::note_press_on(area, at);
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(_)) if state.pinned => state.close(),
            Event::Keyboard(keyboard::Event::KeyPressed { .. })
                if state.on.is_some() || state.pinned =>
            {
                state.close();
            }
            _ if touch || pressed_here || state.pinned => {}
            _ => {
                let hovered = mark
                    .map(|line| state.places.labels[line])
                    .or_else(|| at.and_then(|at| state.places.at(at)));
                // Between two frames the ring stays where it was read last.
                let on = match (hovered, redrawn) {
                    (Some(hovered), _) => Some(hovered),
                    (None, Some(_)) => ring,
                    (None, None) => state.on.filter(|_| crate::focus::shown().is_some()),
                };
                state.rest(on, redrawn);
                if let (Some(_), Some(since), None) = (state.on, state.since, state.open) {
                    if !state.closed {
                        shell.request_redraw_at(since + GROWS_AFTER);
                    }
                } else if state.on.is_some() && state.since.is_none() {
                    shell.request_redraw();
                }
            }
        }
        if before != state.open.map(|place| place.about) {
            shell.invalidate_layout();
            shell.request_redraw();
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            held_lift.as_ref().unwrap_or(event),
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if matches!(event, Event::Touch(touch::Event::FingerPressed { .. })) {
            return;
        }
        let state = tree.state.downcast_mut::<State>();
        let taps = state.pressed.is_some_and(|place| {
            let on_control = state
                .places
                .controls
                .iter()
                .any(|control| control.bounds == place.bounds);
            !on_control || place.about.is_some_and(|about| about.reason.is_some())
        });
        let gesture = state
            .tracker
            .update(event, cursor, bounds, (taps, true), shell);
        match gesture {
            Some(Gesture::Tap { .. }) => state.open = state.pressed.take(),
            Some(Gesture::LongPress(_)) if state.pressed.is_some() => {
                state.open = state.pressed.take();
                state.held = true;
            }
            _ => return,
        }
        shell.invalidate_layout();
        shell.request_redraw();
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let places = &tree.state.downcast_ref::<State>().places;
        let at = cursor.position_over(layout.bounds());
        let at = at.map(|at| at - (layout.position() - Point::ORIGIN));
        if at.is_some_and(|at| places.mark_at(at, density::touch()).is_some()) {
            return mouse::Interaction::Pointer;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let Tree {
            state, children, ..
        } = tree;
        let state = state.downcast_mut::<State>();
        let rows = layout.bounds() + translation;
        let origin = layout.position() - Point::ORIGIN + translation;
        let content = self.content.as_widget_mut().overlay(
            &mut children[0],
            layout,
            renderer,
            viewport,
            translation,
        );
        // An open list or tip inside the rows goes first.
        if content.is_some() {
            return content;
        }
        let place = state.open?;
        let card: Element<'b, Message> = self.table.card(place.about?);
        let tree = state.card.get_or_insert_with(|| Tree::new(&card));
        tree.diff(&card);
        Some(overlay::Element::new(Box::new(Card {
            tree,
            content: card,
            open: &mut state.open,
            pinned: &mut state.pinned,
            rows,
            anchor: place.bounds + origin,
        })))
    }
}

impl<'a, Message: 'a> From<Explained<'a, Message>> for Element<'a, Message> {
    fn from(explained: Explained<'a, Message>) -> Self {
        Element::new(explained)
    }
}

/// The card of one row or choice right of its dialog, or above or below what it explains where
/// the window has no room there. A tap on it only closes it, and so does a click on one a click
/// opened. The mouse goes through one it opened by resting.
struct Card<'a, Message> {
    content: Element<'a, Message>,
    /// What the rows show the card of.
    open: &'a mut Option<Place>,
    pinned: &'a mut bool,
    tree: &'a mut Tree,
    rows: Rectangle,
    anchor: Rectangle,
}

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer> for Card<'_, Message> {
    fn layout(&mut self, renderer: &iced::Renderer, window: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, window);
        let node = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let size = node.size();
        let free = Size::new(
            (window.width - size.width).max(0.0),
            (window.height - size.height).max(0.0),
        );
        // A little off the edges of the window, unless the card is as large as that.
        let inside = |at: f32, free: f32| {
            let off = GAP.min(free / 2.0);
            at.clamp(off, free - off)
        };
        let right = self.rows.x + self.rows.width + BESIDE;
        let at = if right <= free.width {
            Point::new(right, inside(self.anchor.y - GAP, free.height))
        } else {
            let above = self.anchor.y - GAP - size.height;
            let y = if above >= 0.0 {
                above
            } else {
                inside(self.anchor.y + self.anchor.height + GAP, free.height)
            };
            Point::new(
                inside(self.anchor.center_x() - size.width / 2.0, free.width),
                y,
            )
        };
        node.move_to(at)
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let pressed = match event {
            Event::Touch(touch::Event::FingerPressed { position, .. }) => {
                layout.bounds().contains(*position)
            }
            Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                *self.pinned && cursor.is_over(layout.bounds())
            }
            _ => false,
        };
        if pressed {
            *self.open = None;
            *self.pinned = false;
            shell.capture_event();
            shell.invalidate_layout();
            shell.request_redraw();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if *self.pinned && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            mouse::Interaction::None
        }
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.content.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &layout.bounds(),
        );
    }
}
