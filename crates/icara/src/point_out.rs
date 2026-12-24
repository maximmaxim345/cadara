//! Finds a control by its label, scrolls it into view and draws a ring around it.

use crate::side_scroll::Scrolled;
use crate::theme::{ACCENT, RADIUS_MD};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, Scrollable};
use iced::advanced::widget::{Id, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{touch, window, Element, Event, Length, Point, Rectangle, Size, Vector};
use std::collections::BTreeSet;

/// Space between the control and the ring around it.
const GAP: f32 = 3.0;
const LINE: f32 = 2.5;
/// A box this much larger than its label both ways is the control, not a line of its content.
const PADDING: f32 = 6.0;
/// A box taller than its label by more than this holds more than the control.
const TALLEST: f32 = 64.0;
/// The most a button is wider than its content.
const MARGINS: f32 = 32.0;

/// Marks a container whose text is a name, such as a tab's, and no control to look for.
pub const NO_CONTROL: Id = Id::new("icara-no-control");
/// Marks a container holding names the user gives, where a control is looked for last.
pub const USER_NAMES: Id = Id::new("icara-user-names");

/// Which controls of a page to look for.
pub struct PointOut {
    pub labels: Vec<String>,
    /// Which of the labels on the page to take, starting over after the last one.
    pub turn: usize,
    /// Labels the page may keep in a menu, with the container of the button opening it, which is
    /// taken while the label doesn't show.
    pub behind: Vec<(String, Id)>,
    /// Draws the ring, scrolling the control into view once for each `turn`.
    pub ring: bool,
}

/// What a [`point_out`] tells the app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pointed {
    /// Where the control lies in the window, sent when it changes.
    Found(Option<Rectangle>),
    /// The user pressed somewhere while the ring was drawn.
    Pressed,
}

/// Wraps the page `content`, sending `on_event` for what happens to the `wanted` control.
pub fn point_out<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    wanted: PointOut,
    on_event: impl Fn(Pointed) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(PointsOut {
        content: content.into(),
        wanted,
        on_event: Box::new(on_event),
    })
}

/// A scrolling widget around the control: its place in the order an operation meets them and the
/// control's bounds before it scrolled.
#[derive(Debug, Clone, Copy)]
struct Scroll {
    at: usize,
    bounds: Rectangle,
    offset: Vector,
}

/// A label found on the page.
#[derive(Debug, Clone)]
struct Hit {
    /// Which of the wanted labels it is.
    label: usize,
    /// The control's bounds in the window.
    bounds: Rectangle,
    /// The part of it no scroll cuts off.
    seen: Option<Rectangle>,
    /// Enough of it shows.
    shown: bool,
    /// It lies among the names the user gives.
    user_named: bool,
    /// It opens the menu with the control.
    opens: bool,
    scrolls: Vec<Scroll>,
}

/// What a container's text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Controls,
    NoControl,
    UserNames,
}

struct Find<'w> {
    wanted: &'w PointOut,
    scrolls: Vec<Scroll>,
    /// Scrolls met so far.
    met: usize,
    /// The scroll whose content comes next.
    next: Option<Scroll>,
    /// The boxes around what is visited.
    boxes: Vec<Rectangle>,
    last: Option<(Rectangle, Mark)>,
    /// What is visited lies among the names the user gives.
    user_names: bool,
    hits: Vec<Hit>,
}

impl<'w> Find<'w> {
    /// The control the page shows for `wanted`: one the app names before one the user does, the
    /// control itself before the button of its menu, one in view before one scrolled out of it,
    /// and the topmost of those.
    fn on(content: &mut dyn FnMut(&mut dyn Operation), wanted: &'w PointOut) -> Option<Hit> {
        let mut find = Self {
            wanted,
            scrolls: Vec::new(),
            met: 0,
            next: None,
            boxes: Vec::new(),
            last: None,
            user_names: false,
            hits: Vec::new(),
        };
        content(&mut find);
        let labels: BTreeSet<_> = find.hits.iter().map(|hit| hit.label).collect();
        let turn = wanted.turn.checked_rem(labels.len())?;
        let label = labels.into_iter().nth(turn)?;
        let hits = find.hits.into_iter().filter(|hit| hit.label == label);
        hits.max_by_key(|hit| (!hit.user_named, !hit.opens, hit.shown))
    }

    /// The box of the control whose label lies at `label`.
    fn control(&self, label: Rectangle) -> Rectangle {
        let boxes = || self.boxes.iter().rev().copied();
        let wider = |around: &Rectangle| around.width >= label.width + PADDING;
        let taller = PADDING..=TALLEST;
        let found = boxes()
            .position(|around| wider(&around) && taller.contains(&(around.height - label.height)))
            // The label of a dialog's button is as tall as the button.
            .or_else(|| boxes().position(|around| wider(&around)))
            .and_then(|at| Some((at, boxes().nth(at)?)))
            .filter(|(_, around)| around.height - label.height <= TALLEST);
        let Some((at, content)) = found else {
            return label;
        };
        // An icon beside the label makes a box of its own inside the button.
        let near = |a: Point, b: Point| (a.x - b.x).abs() <= 1.0 && (a.y - b.y).abs() <= 1.0;
        boxes()
            .skip(at + 1)
            .take_while(|around| {
                near(around.center(), content.center())
                    && around.width - content.width <= MARGINS
                    && around.height - label.height <= TALLEST
            })
            .last()
            .unwrap_or(content)
    }

    /// Notes `control` for the wanted label `text`, where `opens` a menu with it.
    fn hit(&mut self, text: &str, control: Rectangle, opens: bool) {
        let Some(label) = self.wanted.labels.iter().position(|label| label == text) else {
            return;
        };
        let (mut at, mut seen) = (control, Some(control));
        for scroll in self.scrolls.iter().rev() {
            at = at - scroll.offset;
            seen = seen
                .map(|seen| seen - scroll.offset)
                .and_then(|seen| seen.intersection(&scroll.bounds));
        }
        self.hits.push(Hit {
            label,
            bounds: at,
            seen,
            shown: seen.is_some_and(|seen| seen.area() >= control.area() * 0.9),
            user_named: self.user_names,
            opens,
            scrolls: self.scrolls.clone(),
        });
    }

    const fn scroll(&mut self, bounds: Rectangle, offset: Vector) {
        self.next = Some(Scroll {
            at: self.met,
            bounds,
            offset,
        });
        self.met += 1;
    }
}

impl Operation for Find<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let inner = self.next.take();
        let around = self.last.take();
        let mark = around.map(|(_, mark)| mark);
        if mark == Some(Mark::NoControl) {
            return;
        }
        let user_names = self.user_names;
        self.user_names |= mark == Some(Mark::UserNames);
        self.scrolls.extend(inner);
        self.boxes.extend(around.map(|(bounds, _)| bounds));
        operate(self);
        self.user_names = user_names;
        if around.is_some() {
            self.boxes.pop();
        }
        if inner.is_some() {
            self.scrolls.pop();
        }
        self.last = None;
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        let mark = match id {
            Some(id) if *id == NO_CONTROL => Mark::NoControl,
            Some(id) if *id == USER_NAMES => Mark::UserNames,
            _ => Mark::Controls,
        };
        self.last = Some((bounds, mark));
        let behind = self.wanted.behind.iter();
        for (label, _) in behind.filter(|(_, opens)| Some(opens) == id) {
            self.hit(label, bounds, true);
        }
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        _content: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.scroll(bounds, translation);
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn std::any::Any) {
        if let Some(scrolled) = state.downcast_ref::<Scrolled>() {
            self.scroll(bounds, Vector::new(scrolled.offset, 0.0));
        }
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.hit(text, self.control(bounds), false);
    }
}

/// Scrolls the control of a [`Hit`] into view.
struct Reveal {
    hit: Hit,
    met: usize,
}

impl Reveal {
    /// The scroll met now with the control's bounds in its content, when it holds the control.
    fn meet(&mut self) -> Option<(Scroll, Rectangle)> {
        let at = self.met;
        self.met += 1;
        let depth = self.hit.scrolls.iter().position(|scroll| scroll.at == at)?;
        let outer = self.hit.scrolls[..=depth].iter();
        let offset = outer.fold(Vector::ZERO, |sum, scroll| sum + scroll.offset);
        Some((self.hit.scrolls[depth], self.hit.bounds + offset))
    }
}

/// The offset that brings `low` to `high` of a content into the `room` shown from `offset` on.
fn brought(offset: f32, room: f32, low: f32, high: f32) -> f32 {
    const EDGE: f32 = 32.0;
    if low < offset {
        low - EDGE
    } else if high > offset + room {
        high - room + EDGE
    } else {
        offset
    }
    .max(0.0)
}

impl Operation for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        _content: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if let Some((_, control)) = self.meet() {
            let low = control.y - bounds.y;
            let y = brought(translation.y, bounds.height, low, low + control.height);
            state.scroll_to(AbsoluteOffset {
                x: None,
                y: Some(y),
            });
        }
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn std::any::Any) {
        if let Some(scrolled) = state.downcast_mut::<Scrolled>() {
            if let Some((_, control)) = self.meet() {
                let low = control.x - bounds.x;
                scrolled.offset = brought(scrolled.offset, bounds.width, low, low + control.width);
            }
        }
    }
}

struct PointsOut<'a, Message> {
    content: Element<'a, Message>,
    wanted: PointOut,
    on_event: Box<dyn Fn(Pointed) -> Message + 'a>,
}

#[derive(Default)]
struct State {
    /// Where the control lies, as the last layout found it.
    found: Option<Rectangle>,
    /// The part of it no scroll cuts off.
    seen: Option<Rectangle>,
    /// The turn the control was scrolled into view for, `None` without a ring.
    revealed: Option<usize>,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for PointsOut<'_, Message> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(State::default())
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
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
        use iced::advanced::Renderer as _;
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let seen = tree.state.downcast_ref::<State>().seen;
        if let Some(control) = seen.filter(|_| self.wanted.ring) {
            let ring = control.expand(GAP + LINE);
            renderer.with_layer(*viewport, |renderer| {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: ring.intersection(viewport).unwrap_or(ring),
                        border: iced::Border {
                            color: ACCENT,
                            width: LINE,
                            radius: (RADIUS_MD + GAP).into(),
                        },
                        ..renderer::Quad::default()
                    },
                    iced::Color::TRANSPARENT,
                );
            });
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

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
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let state = tree.state.downcast_mut::<State>();
        if !self.wanted.ring {
            state.revealed = None;
        }
        match event {
            Event::Window(window::Event::RedrawRequested(_)) => {}
            Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if self.wanted.ring =>
            {
                shell.publish((self.on_event)(Pointed::Pressed));
                return;
            }
            _ => return,
        }
        let mut hit = None;
        if !self.wanted.labels.is_empty() {
            let content = self.content.as_widget_mut();
            let mut run = |operation: &mut dyn Operation| {
                content.operate(&mut tree.children[0], layout, renderer, operation);
            };
            hit = Find::on(&mut run, &self.wanted);
            let turn = Some(self.wanted.turn);
            // Afterwards the user may scroll it away again.
            if self.wanted.ring && hit.is_some() && state.revealed != turn {
                state.revealed = turn;
                // Each pass brings it into one more of the scrolls around it.
                for _ in 0..2 {
                    let Some(hidden) = hit.take_if(|hit| !hit.shown) else {
                        break;
                    };
                    run(&mut Reveal {
                        hit: hidden,
                        met: 0,
                    });
                    hit = Find::on(&mut run, &self.wanted);
                    shell.request_redraw();
                }
            }
        }
        state.seen = hit.as_ref().and_then(|hit| hit.seen);
        let found = hit.map(|hit| hit.bounds);
        if state.found != found {
            state.found = found;
            shell.publish((self.on_event)(Pointed::Found(found)));
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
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
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
