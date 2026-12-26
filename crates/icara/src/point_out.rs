//! Finds a control by its label, scrolls it into view and draws a ring around it.
//!
//! A control that shows an icon alone lies in a container with its name as the id.

use crate::theme::{ACCENT, RADIUS_MD};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, Scrollable};
use iced::advanced::widget::{Id, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{touch, window, Element, Event, Length, Point, Rectangle, Size, Vector};
use std::collections::BTreeSet;

const LINE: f32 = 2.5;
/// How far the ring reaches out of its control. The rest of it lies on the control's own outline,
/// so the two are one, and it stays clear of the button beside it and of the frame around both.
const OUT: f32 = 2.0;
/// A box this much wider than its label is the control, not a line of its content.
const PADDING: f32 = 6.0;
/// The same for its height, which a link in a panel's header has the least of.
const PADDING_HIGH: f32 = 3.0;
/// A box taller than its label by more than this holds more than the control.
const TALLEST: f32 = 64.0;
/// The most a button is wider than its content.
const MARGINS: f32 = 32.0;

/// Marks a container that is a control, for one as flat as its label.
pub const CONTROL: Id = Id::new("icara-control");
/// Marks a container whose text is a name, such as a tab's, and no control to look for.
pub const NO_CONTROL: Id = Id::new("icara-no-control");
/// Marks the label of a button that does nothing yet, which is shown while nothing else is there.
pub const GREYED: Id = Id::new("icara-greyed");
/// Marks a container holding names the user gives, where a control is looked for last.
pub const USER_NAMES: Id = Id::new("icara-user-names");

/// Marks a container of tools, where [`PointOut::tools`] looks.
pub const TOOLS: Id = Id::new("icara-tools");

/// Marks a container repeating controls the page has elsewhere, such as the suggestion bar, whose
/// controls are taken only when no other shows.
pub const REPEATS: Id = Id::new("icara-repeats");

/// Which controls of a page to look for.
#[derive(Default)]
pub struct PointOut {
    pub labels: Vec<String>,
    /// Which of the labels on the page to take, starting over after the last one.
    pub turn: usize,
    /// Labels the page may keep in a menu, with the container of the button opening it, which is
    /// taken while the label doesn't show.
    pub behind: Vec<(String, Id)>,
    /// Draws the ring, scrolling the control into view once for each `turn`.
    pub ring: bool,
    /// The labels are tools, looked for only in the containers marked [`TOOLS`], as a dialog may
    /// call a field the same.
    pub tools: bool,
    /// Containers the user presses one after the other to bring the control up. While the page
    /// doesn't show it the ring lies around the last of them that is there, and a press on that
    /// one takes the ring on.
    pub way: Vec<Id>,
}

/// What a [`point_out`] tells the app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pointed {
    /// Where the control lies in the window, sent when it changes.
    Found(Option<Rectangle>),
    /// The page shows none of the controls the ring was asked for and nothing on the way to
    /// them, sent once for a ring.
    Missing,
    /// The user pressed somewhere while the ring was drawn, except on the way to the control.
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

/// What a [`Hit`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    Control,
    /// The button of the menu with the control.
    Opener,
    /// It is not the control, but on the way to it.
    Stop,
}

/// A label found on the page.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
struct Hit {
    /// Which of the wanted labels it is, or of the containers on the way.
    label: usize,
    is: Is,
    /// The control's bounds in the window.
    bounds: Rectangle,
    /// The part of it no scroll cuts off.
    seen: Option<Rectangle>,
    /// Enough of it shows.
    shown: bool,
    /// It lies among the names the user gives.
    user_named: bool,
    /// It does nothing yet.
    greyed: bool,
    /// It lies among controls the page has elsewhere too.
    repeated: bool,
    scrolls: Vec<Scroll>,
    /// The boxes around it that are smaller than the page, by their place among those met.
    panels: Vec<usize>,
}

impl Hit {
    /// Whether one panel holds both, such as a dialog.
    fn shares_panel(&self, other: &Self) -> bool {
        self.panels.iter().any(|panel| other.panels.contains(panel))
    }
}

/// What a container's text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Controls,
    Control,
    NoControl,
    UserNames,
    Greyed,
    Tools,
    Repeats,
}

#[allow(clippy::struct_excessive_bools)]
struct Find<'w> {
    wanted: &'w PointOut,
    scrolls: Vec<Scroll>,
    /// Scrolls met so far.
    met: usize,
    /// The scroll whose content comes next.
    next: Option<Scroll>,
    /// The boxes around what is visited.
    boxes: Vec<Rectangle>,
    /// Those of them smaller than the page, by their place among the boxes met.
    panels: Vec<usize>,
    boxes_met: usize,
    /// The size of the page, which its layers have too.
    page: Option<Size>,
    /// What is visited lies in this marked control.
    marked: Option<Rectangle>,
    last: Option<(Rectangle, Mark)>,
    /// What is visited lies among the names the user gives.
    user_names: bool,
    /// What is visited lies in a greyed button.
    greyed: bool,
    /// What is visited lies among controls the page has elsewhere too.
    repeats: bool,
    /// What is visited lies among the tools.
    tools: bool,
    hits: Vec<Hit>,
}

impl<'w> Find<'w> {
    /// The control the page shows for `wanted`: one the app names before one the user does, the
    /// control itself before the button of its menu, one in view before one scrolled out of it,
    /// one that repeats no other, and the topmost of those, where a button comes before a field
    /// named like it in the same dialog. A greyed button is taken only while the page has nothing
    /// else. Without one, the last container on the way to it.
    fn on(content: &mut dyn FnMut(&mut dyn Operation), wanted: &'w PointOut) -> Option<Hit> {
        let mut find = Self {
            wanted,
            scrolls: Vec::new(),
            met: 0,
            next: None,
            boxes: Vec::new(),
            panels: Vec::new(),
            boxes_met: 0,
            page: None,
            marked: None,
            last: None,
            user_names: false,
            greyed: false,
            repeats: false,
            tools: false,
            hits: Vec::new(),
        };
        content(&mut find);
        let on_the_way = find.hits.extract_if(.., |hit| hit.is == Is::Stop);
        let stop = on_the_way.max_by_key(|hit| hit.label);
        let works = find.hits.iter().any(|hit| !hit.greyed);
        find.hits.retain(|hit| !(works && hit.greyed));
        let labels: BTreeSet<_> = find.hits.iter().map(|hit| hit.label).collect();
        let Some(turn) = wanted.turn.checked_rem(labels.len()) else {
            return stop;
        };
        let label = labels.into_iter().nth(turn)?;
        let hits = || find.hits.iter().filter(|hit| hit.label == label);
        let rank = |hit: &&Hit| {
            (
                !hit.user_named,
                hit.is != Is::Opener,
                hit.shown,
                !hit.repeated,
            )
        };
        let topmost = hits().max_by_key(rank)?;
        let beside = |hit: &&Hit| rank(hit) == rank(&topmost) && hit.shares_panel(topmost);
        Some(hits().find(beside).unwrap_or(topmost).clone())
    }

    /// The box of the control whose label lies at `label`.
    fn control(&self, label: Rectangle) -> Rectangle {
        let boxes = || self.boxes.iter().rev().copied();
        let wider = |around: &Rectangle| around.width >= label.width + PADDING;
        let taller = PADDING_HIGH..=TALLEST;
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

    /// Keeps what `is` for the wanted label or the stop at `label`, whose content bounds are
    /// `control`.
    fn hit(&mut self, label: usize, is: Is, control: Rectangle) {
        let (mut at, mut seen) = (control, Some(control));
        for scroll in self.scrolls.iter().rev() {
            at = at - scroll.offset;
            seen = seen
                .map(|seen| seen - scroll.offset)
                .and_then(|seen| seen.intersection(&scroll.bounds));
        }
        self.hits.push(Hit {
            label,
            is,
            bounds: at,
            seen,
            shown: seen.is_some_and(|seen| seen.area() >= control.area() * 0.9),
            user_named: self.user_names,
            greyed: self.greyed,
            repeated: self.repeats,
            scrolls: self.scrolls.clone(),
            panels: self.panels.clone(),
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
        let before = (self.user_names, self.greyed, self.repeats, self.tools);
        self.greyed |= mark == Some(Mark::Greyed);
        self.user_names |= mark == Some(Mark::UserNames);
        self.repeats |= mark == Some(Mark::Repeats);
        self.tools |= mark == Some(Mark::Tools);
        let marked = self.marked;
        if mark == Some(Mark::Control) {
            self.marked = around.map(|(bounds, _)| bounds);
        }
        self.scrolls.extend(inner);
        let panels = self.panels.len();
        if let Some((bounds, _)) = around {
            self.boxes.push(bounds);
            self.boxes_met += 1;
            let size = bounds.size();
            if *self.page.get_or_insert(size) != size {
                self.panels.push(self.boxes_met);
            }
        }
        operate(self);
        self.panels.truncate(panels);
        (self.user_names, self.greyed, self.repeats, self.tools) = before;
        self.marked = marked;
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
            Some(id) if *id == CONTROL => Mark::Control,
            Some(id) if *id == NO_CONTROL => Mark::NoControl,
            Some(id) if *id == USER_NAMES => Mark::UserNames,
            Some(id) if *id == GREYED => Mark::Greyed,
            Some(id) if *id == REPEATS => Mark::Repeats,
            Some(id) if *id == TOOLS => Mark::Tools,
            _ => Mark::Controls,
        };
        if let Some(id) = id {
            let named = |label: &String| *id == Id::from(label.clone());
            if let Some(label) = self.wanted.labels.iter().position(named) {
                self.hit(label, Is::Control, bounds);
            } else if let Some(stop) = self.wanted.way.iter().position(|stop| stop == id) {
                self.hit(stop, Is::Stop, bounds);
            }
        }
        self.last = Some((bounds, mark));
        let behind = self.wanted.behind.iter();
        for (behind, _) in behind.filter(|(_, opens)| Some(opens) == id) {
            if let Some(label) = self.wanted.labels.iter().position(|label| label == behind) {
                self.hit(label, Is::Opener, bounds);
            }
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

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        if self.wanted.tools && !self.tools {
            return;
        }
        let Some(label) = self.wanted.labels.iter().position(|label| label == text) else {
            return;
        };
        let control = self.marked.unwrap_or_else(|| self.control(bounds));
        self.hit(label, Is::Control, control);
    }
}

/// Scrolls the control of a [`Hit`] into view.
struct Reveal {
    hit: Hit,
    met: usize,
    /// The content comes next that [`Find`] passes by, whose scrolls it didn't count.
    skips: bool,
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
        if !std::mem::take(&mut self.skips) {
            operate(self);
        }
    }

    fn container(&mut self, id: Option<&Id>, _bounds: Rectangle) {
        self.skips = id == Some(&NO_CONTROL);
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
    /// The turn the control was scrolled into view for, with the container on the way to it, if
    /// it was one. `None` without a ring.
    revealed: Option<(usize, Option<usize>)>,
    /// The ring lies on the way to the control.
    on_the_way: bool,
    /// The app was told that there is nothing to draw the ring around.
    missing: bool,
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
            let ring = control.expand(OUT);
            renderer.with_layer(*viewport, |renderer| {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: ring.intersection(viewport).unwrap_or(ring),
                        border: iced::Border {
                            color: ACCENT,
                            width: LINE,
                            radius: (RADIUS_MD + OUT).into(),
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
            state.missing = false;
        }
        let pressed = match event {
            Event::Window(window::Event::RedrawRequested(_)) => None,
            Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(cursor.position()),
            Event::Touch(touch::Event::FingerPressed { position, .. }) => Some(Some(*position)),
            _ => return,
        };
        if let Some(at) = pressed {
            let stop = state.seen.filter(|_| state.on_the_way);
            let goes_on = at.zip(stop).is_some_and(|(at, stop)| stop.contains(at));
            if self.wanted.ring && !goes_on {
                shell.publish((self.on_event)(Pointed::Pressed));
            }
            return;
        }
        let mut hit = None;
        if !self.wanted.labels.is_empty() {
            let content = self.content.as_widget_mut();
            let mut run = |operation: &mut dyn Operation| {
                content.operate(&mut tree.children[0], layout, renderer, operation);
            };
            hit = Find::on(&mut run, &self.wanted);
            let turn = hit
                .as_ref()
                .map(|hit| (self.wanted.turn, (hit.is == Is::Stop).then_some(hit.label)));
            // Afterwards the user may scroll it away again.
            if self.wanted.ring && turn.is_some() && state.revealed != turn {
                state.revealed = turn;
                // Each pass brings it into one more of the scrolls around it.
                for _ in 0..2 {
                    let Some(hidden) = hit.take_if(|hit| !hit.shown) else {
                        break;
                    };
                    run(&mut Reveal {
                        hit: hidden,
                        met: 0,
                        skips: false,
                    });
                    hit = Find::on(&mut run, &self.wanted);
                    shell.request_redraw();
                }
            }
        }
        state.seen = hit.as_ref().and_then(|hit| hit.seen);
        state.on_the_way = hit.as_ref().is_some_and(|hit| hit.is == Is::Stop);
        let found = hit.map(|hit| hit.bounds);
        if self.wanted.ring && found.is_none() && !state.missing {
            shell.publish((self.on_event)(Pointed::Missing));
        }
        state.missing = self.wanted.ring && found.is_none();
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
