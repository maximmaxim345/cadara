//! A row that scrolls sideways when it is wider than its room, fading the cut content at an edge with more.

use crate::theme::PANEL;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::gradient::Linear;
use iced::{touch, Color, Element, Event, Length, Radians, Rectangle, Size, Vector};

/// Width of the fade over the content cut at an edge.
const FADE: f32 = 28.0;
/// Pixels a wheel line scrolls.
const LINE: f32 = 40.0;

/// Shows `content` at its natural width, or as wide as there is room and
/// scrolling sideways by the wheel, a touchpad or a finger drag.
pub fn side_scroll<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(SideScroll {
        content: content.into(),
    })
}

struct SideScroll<'a, Message> {
    content: Element<'a, Message>,
}

#[derive(Default)]
struct State {
    offset: f32,
    /// The finger dragging the content and the window x it last moved to, once it left the tap slop.
    finger: Option<(touch::Finger, f32, bool)>,
}

impl State {
    fn scroll_by(&mut self, dx: f32, hidden: f32) -> bool {
        let offset = (self.offset + dx).clamp(0.0, hidden.max(0.0));
        let moved = (offset - self.offset).abs() > f32::EPSILON;
        self.offset = offset;
        moved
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
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let unbounded = layout::Limits::new(
            Size::new(0.0, limits.min().height),
            Size::new(f32::INFINITY, limits.max().height),
        );
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &unbounded);
        let size = limits.resolve(Length::Shrink, Length::Shrink, node.size());
        let state = tree.state.downcast_mut::<State>();
        state.offset = state
            .offset
            .clamp(0.0, (node.size().width - size.width).max(0.0));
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
            content(layout),
            renderer,
            operation,
        );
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
        let state = tree.state.downcast_mut::<State>();
        match *event {
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let dx = match delta {
                    mouse::ScrollDelta::Lines { x, y } => -(x + y) * LINE,
                    mouse::ScrollDelta::Pixels { x, y } => -if x.abs() > y.abs() { x } else { y },
                };
                if state.scroll_by(dx, hidden) {
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
            }
            Event::Touch(touch::Event::FingerPressed { id, position })
                if bounds.contains(position) && hidden > 0.0 =>
            {
                state.finger = Some((id, position.x, false));
            }
            Event::Touch(touch::Event::FingerMoved { id, position }) => {
                if let Some((finger, x, dragging)) = state.finger.as_mut() {
                    if *finger == id
                        && (*dragging || (position.x - *x).abs() > crate::pointer::TAP_SLOP)
                    {
                        *dragging = true;
                        let dx = *x - position.x;
                        *x = position.x;
                        state.scroll_by(dx, hidden);
                        shell.request_redraw();
                    }
                }
            }
            Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) => {
                state.finger.take_if(|(finger, ..)| *finger == id);
            }
            _ => {}
        }
        let shift = Vector::new(state.offset, 0.0);
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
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
