//! A row that scrolls sideways when it is wider than its room, fading the cut content at an edge with more.

use crate::theme::PANEL;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Id, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::gradient::Linear;
use iced::{touch, Color, Element, Event, Length, Radians, Rectangle, Size, Vector};

/// Width of the fade over the content cut at an edge.
const FADE: f32 = 28.0;
/// Pixels a wheel line scrolls.
const LINE: f32 = 40.0;

const ARMED: Id = Id::new("icara-armed-tool");

/// `tool` marked as the armed tool, which a side scroll around it brings into view when it arms.
pub fn armed<'a, Message: 'a>(tool: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    iced::widget::container(tool).id(ARMED).into()
}

/// Shows `content` at its natural width, or as wide as there is room and
/// scrolling sideways by the wheel, a touchpad or a finger drag.
pub fn side_scroll<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    SideScroll::element(content, "", false)
}

/// A [`side_scroll`] for tools named `name`, starting at its beginning when others take its place.
pub(crate) fn side_scroll_of<'a, Message: 'a>(
    name: &str,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    SideScroll::element(content, name, false)
}

/// Fills the width it gets and lays `content` out within it, scrolling
/// sideways when `content` still grows wider.
///
/// It starts at its beginning when content of another `name` takes its place.
pub fn side_scroll_fill<'a, Message: 'a>(
    name: &str,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    SideScroll::element(content, name, true)
}

struct SideScroll<'a, Message> {
    content: Element<'a, Message>,
    /// What it scrolls, so its scroll never carries over to something else in its place.
    name: String,
    fill: bool,
}

impl<'a, Message: 'a> SideScroll<'a, Message> {
    fn element(
        content: impl Into<Element<'a, Message>>,
        name: &str,
        fill: bool,
    ) -> Element<'a, Message> {
        Element::new(Self {
            content: content.into(),
            name: name.to_owned(),
            fill,
        })
    }
}

#[derive(Default)]
struct State {
    /// The name of the content the rest is about.
    name: String,
    offset: f32,
    /// The finger dragging the content and the window x it last moved to, once it left the tap slop.
    finger: Option<(touch::Finger, f32, bool)>,
    /// Where the armed tool last lay in the content.
    armed_at: Option<f32>,
    /// Where the control with the keyboard's ring last lay in the content.
    ring_at: Option<f32>,
}

impl State {
    fn scroll_by(&mut self, dx: f32, hidden: f32) -> bool {
        let offset = (self.offset + dx).clamp(0.0, hidden.max(0.0));
        let moved = (offset - self.offset).abs() > f32::EPSILON;
        self.offset = offset;
        moved
    }

    /// Scrolls `tool` into the `width` shown when less than `least` of its width shows.
    fn reveal(&mut self, tool: Rectangle, least: f32, width: f32, hidden: f32) {
        let shown = (tool.x + tool.width).min(self.offset + width) - tool.x.max(self.offset);
        if shown < least {
            let offset = if tool.x < self.offset {
                tool.x - FADE
            } else {
                tool.x + tool.width + FADE - width
            };
            self.offset = offset.clamp(0.0, hidden.max(0.0));
        }
    }
}

/// The offset and content width a side scroll reports to operations on its content, which may
/// change the offset.
pub struct Scrolled {
    pub offset: f32,
    width: f32,
}

/// What a side scroll brings into view.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sought {
    Armed,
    /// The control with the keyboard's ring.
    Ring,
}

/// Finds where the sought control shows in a content, through the side scrolls inside it.
struct Find {
    sought: Sought,
    scrolls: Vec<(Rectangle, f32, f32)>,
    found: Option<Rectangle>,
}

impl Find {
    const fn new(sought: Sought) -> Self {
        Self {
            sought,
            scrolls: Vec::new(),
            found: None,
        }
    }

    /// The control at `bounds` is the sought one.
    fn at(&mut self, bounds: Rectangle) {
        let inner = self
            .scrolls
            .iter()
            .rev()
            .find(|(view, _, width)| bounds.x >= view.x && bounds.x < view.x + width);
        self.found = Some(inner.map_or(bounds, |(view, offset, _)| {
            let shown = Rectangle {
                x: bounds.x - offset,
                ..bounds
            };
            shown.intersection(view).unwrap_or(shown)
        }));
    }
}

impl Operation for Find {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        if self.found.is_none() {
            operate(self);
        }
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if self.sought == Sought::Armed && id == Some(&ARMED) && self.found.is_none() {
            self.at(bounds);
        }
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn std::any::Any) {
        if let Some(scrolled) = state.downcast_ref::<Scrolled>() {
            self.scrolls.push((bounds, scrolled.offset, scrolled.width));
        } else if self.sought == Sought::Ring && crate::focus::has_ring(state) {
            self.at(bounds);
        }
    }
}

fn hidden(layout: Layout<'_>) -> f32 {
    content(layout).bounds().width - layout.bounds().width
}

/// The cursor in the content's coordinates, unavailable outside the row so content scrolled out of it never takes it.
fn shifted(cursor: mouse::Cursor, bounds: Rectangle, offset: f32) -> mouse::Cursor {
    if cursor.land().is_over(bounds) {
        cursor + Vector::new(offset, 0.0)
    } else {
        mouse::Cursor::Unavailable
    }
}

/// `event` with a finger's position in the content's coordinates.
fn shifted_touch(event: &Event, shift: Vector) -> Event {
    match *event {
        Event::Touch(touch::Event::FingerPressed { id, position }) => {
            Event::Touch(touch::Event::FingerPressed {
                id,
                position: position + shift,
            })
        }
        Event::Touch(touch::Event::FingerMoved { id, position }) => {
            Event::Touch(touch::Event::FingerMoved {
                id,
                position: position + shift,
            })
        }
        Event::Touch(touch::Event::FingerLifted { id, position }) => {
            Event::Touch(touch::Event::FingerLifted {
                id,
                position: position + shift,
            })
        }
        Event::Touch(touch::Event::FingerLost { id, position }) => {
            Event::Touch(touch::Event::FingerLost {
                id,
                position: position + shift,
            })
        }
        _ => event.clone(),
    }
}

fn content(layout: Layout<'_>) -> Layout<'_> {
    layout
        .children()
        .next()
        .expect("side scroll lays out exactly one child")
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for SideScroll<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            name: self.name.clone(),
            ..State::default()
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        if tree.state.downcast_ref::<State>().name != self.name {
            tree.state = self.state();
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(
            if self.fill {
                Length::Fill
            } else {
                Length::Shrink
            },
            Length::Shrink,
        )
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = if self.fill {
            limits.max().width
        } else {
            f32::INFINITY
        };
        let content_limits = layout::Limits::new(
            Size::new(0.0, limits.min().height),
            Size::new(width, limits.max().height),
        );
        let node =
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &content_limits);
        let size = limits.resolve(self.size().width, Length::Shrink, node.size());
        let mut find = Find::new(Sought::Armed);
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            Layout::new(&node),
            renderer,
            &mut find,
        );
        let hidden = node.size().width - size.width;
        let state = tree.state.downcast_mut::<State>();
        state.offset = state.offset.clamp(0.0, hidden.max(0.0));
        match find.found {
            Some(tool) if state.armed_at.is_none_or(|x| (x - tool.x).abs() > 0.5) => {
                state.armed_at = Some(tool.x);
                state.reveal(tool, tool.width / 2.0, size.width, hidden);
            }
            Some(_) => {}
            None => state.armed_at = None,
        }
        layout::Node::with_children(size, vec![node])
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
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        let offset = tree.state.downcast_ref::<State>().offset;
        let shift = Vector::new(offset, 0.0);
        renderer.with_layer(clip, |renderer| {
            renderer.with_translation(-shift, |renderer| {
                self.content.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    content(layout),
                    shifted(cursor, clip, offset),
                    &Rectangle {
                        x: clip.x + offset,
                        ..clip
                    },
                );
            });
            let transparent = Color { a: 0.0, ..PANEL };
            let fade = |x: f32, angle: f32| {
                (
                    renderer::Quad {
                        bounds: Rectangle {
                            x,
                            width: FADE,
                            ..bounds
                        },
                        ..renderer::Quad::default()
                    },
                    iced::Background::Gradient(
                        Linear::new(Radians(angle))
                            .add_stop(0.0, transparent)
                            .add_stop(1.0, PANEL)
                            .into(),
                    ),
                )
            };
            // A layer of their own puts the fades over the content's text and icons too.
            renderer.with_layer(clip, |renderer| {
                if offset > 0.5 {
                    let (quad, background) = fade(bounds.x, -std::f32::consts::FRAC_PI_2);
                    renderer.fill_quad(quad, background);
                }
                if hidden(layout) - offset > 0.5 {
                    let (quad, background) =
                        fade(bounds.x + bounds.width - FADE, std::f32::consts::FRAC_PI_2);
                    renderer.fill_quad(quad, background);
                }
            });
        });
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let mut scrolled = Scrolled {
            offset: state.offset,
            width: content(layout).bounds().width,
        };
        operation.custom(None, layout.bounds(), &mut scrolled);
        state.offset = scrolled.offset.clamp(0.0, hidden(layout).max(0.0));
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                content(layout),
                renderer,
                operation,
            );
        });
        let mut find = Find::new(Sought::Ring);
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            content(layout),
            renderer,
            &mut find,
        );
        let start = content(layout).bounds().x;
        let state = tree.state.downcast_mut::<State>();
        let ring = find.found.map(|ring| Rectangle {
            x: ring.x - start,
            ..ring
        });
        if let Some(ring) = ring {
            if state.ring_at.is_none_or(|x| (x - ring.x).abs() > 0.5) {
                state.reveal(
                    ring,
                    ring.width - 0.5,
                    layout.bounds().width,
                    hidden(layout),
                );
            }
        }
        state.ring_at = ring.map(|ring| ring.x);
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
        let bounds = layout.bounds();
        let hidden = hidden(layout);
        if let Event::Touch(touch::Event::FingerPressed { id, position }) = *event {
            if bounds.contains(position) && hidden > 0.0 {
                tree.state.downcast_mut::<State>().finger = Some((id, position.x, false));
            }
        }
        let shift = Vector::new(tree.state.downcast_ref::<State>().offset, 0.0);
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            &shifted_touch(event, shift),
            content(layout),
            shifted(
                cursor,
                bounds.intersection(viewport).unwrap_or_default(),
                shift.x,
            ),
            renderer,
            clipboard,
            shell,
            &Rectangle {
                x: viewport.x + shift.x,
                ..*viewport
            },
        );
        let state = tree.state.downcast_mut::<State>();
        if let Event::Touch(
            touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
        ) = *event
        {
            state.finger.take_if(|(finger, ..)| *finger == id);
        }
        // Content that scrolls takes the wheel and the finger first, so a nested row scrolls before this one.
        let captured = shell.is_event_captured();
        match *event {
            Event::Mouse(mouse::Event::WheelScrolled { delta })
                if !captured && cursor.is_over(bounds) =>
            {
                let dx = match delta {
                    mouse::ScrollDelta::Lines { x, y } => -(x + y) * LINE,
                    mouse::ScrollDelta::Pixels { x, y } => -if x.abs() > y.abs() { x } else { y },
                };
                if state.scroll_by(dx, hidden) {
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Touch(touch::Event::FingerMoved { id, position }) => {
                if let Some((finger, x, dragging)) = state.finger.as_mut() {
                    if *finger == id
                        && (*dragging || (position.x - *x).abs() > crate::pointer::TAP_SLOP)
                    {
                        *dragging = true;
                        let dx = *x - position.x;
                        *x = position.x;
                        if !captured && state.scroll_by(dx, hidden) {
                            shell.capture_event();
                            shell.request_redraw();
                        }
                    }
                }
            }
            _ => {}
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
        if !cursor.is_over(layout.bounds()) {
            return mouse::Interaction::None;
        }
        let shift = Vector::new(tree.state.downcast_ref::<State>().offset, 0.0);
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            content(layout),
            cursor + shift,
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
        let offset = tree.state.downcast_ref::<State>().offset;
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            content(layout),
            renderer,
            viewport,
            translation - Vector::new(offset, 0.0),
        )
    }
}
