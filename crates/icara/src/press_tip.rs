//! Tips a press opens for a few seconds, such as why a greyed tool is greyed, and tips under the
//! keyboard's ring.

use crate::focus::{EndOfTip, Tip};
use crate::theme::{panel_style, TEXT_SMALL};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::time::{Duration, Instant};
use iced::widget::{container, text};
use iced::{touch, window, Element, Event, Length, Point, Rectangle, Size, Vector};

/// How long a press keeps the tip open.
const SHOWN_FOR: Duration = Duration::from_secs(3);
/// Space between the content and the tip below it.
const GAP: f32 = 4.0;

/// Shows `tip` below `content` for three seconds after a press on it.
pub fn press_tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    Element::new(PressTip {
        content: content.into(),
        tip: tip_panel(tip),
        opens: Opens::Press,
        told: None,
    })
}

/// Shows `tip` below `content`, or above it at the bottom of the window, while a control of the
/// page in it has the keyboard's ring.
pub fn ring_tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    let tip = tip.into_fragment();
    Element::new(PressTip {
        content: content.into(),
        told: Some(Tip(tip.to_string())),
        tip: tip_panel(tip),
        opens: Opens::Ring,
    })
}

fn tip_panel<'a, Message: 'a>(tip: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    container(text(tip).size(TEXT_SMALL))
        .style(panel_style)
        .padding([4, 8])
        .into()
}

/// What opens the tip.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opens {
    Press,
    Ring,
}

struct PressTip<'a, Message> {
    content: Element<'a, Message>,
    tip: Element<'a, Message>,
    opens: Opens,
    /// What a screen reader is told of the tip.
    told: Option<Tip>,
}

/// Finds whether a control in a content has the ring.
#[derive(Default)]
struct HasRing(bool);

impl Operation for HasRing {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn custom(
        &mut self,
        _id: Option<&iced::advanced::widget::Id>,
        _bounds: Rectangle,
        state: &mut dyn std::any::Any,
    ) {
        self.0 |= crate::focus::has_ring(state);
    }
}

#[derive(Default)]
struct State {
    until: Option<Instant>,
    /// Whether the cursor has left the content since it appeared, which the hover tip waits for.
    left: bool,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for PressTip<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content), Tree::new(&self.tip)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content, &self.tip]);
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(tip) = &mut self.told {
            operation.custom(None, layout.bounds(), tip);
        }
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
        if self.told.is_some() {
            operation.custom(None, layout.bounds(), &mut EndOfTip);
        }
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
        if self.opens == Opens::Ring {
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
            return;
        }
        let state = tree.state.downcast_mut::<State>();
        if !cursor.is_over(layout.bounds()) {
            state.left = true;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if cursor.is_over(layout.bounds()) =>
            {
                let until = Instant::now() + SHOWN_FOR;
                state.until = Some(until);
                shell.request_redraw_at(until);
                shell.invalidate_layout();
            }
            Event::Window(window::Event::RedrawRequested(now))
                if state.until.is_some_and(|until| until <= *now) =>
            {
                state.until = None;
                shell.invalidate_layout();
                shell.request_redraw();
            }
            _ => {
                if let Some(until) = state.until {
                    shell.request_redraw_at(until);
                }
            }
        }
        // The content's own hover tip stays closed while the pressed one shows.
        let content_cursor = if state.until.is_some() || !state.left {
            cursor.levitate()
        } else {
            cursor
        };
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            content_cursor,
            renderer,
            clipboard,
            shell,
            viewport,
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
        let pressed = tree.state.downcast_ref::<State>().until.is_some();
        let [content_tree, tip_tree] = tree.children.as_mut_slice() else {
            return None;
        };
        let in_page = || {
            crate::focus::shown()
                .is_some_and(|ring| matches!(ring.area, crate::focus::Area::Part(_)))
        };
        let shown = match self.opens {
            Opens::Press => pressed,
            Opens::Ring => {
                in_page() && {
                    let mut ring = HasRing::default();
                    self.content
                        .as_widget_mut()
                        .operate(content_tree, layout, renderer, &mut ring);
                    ring.0
                }
            }
        };
        let content = self.content.as_widget_mut().overlay(
            content_tree,
            layout,
            renderer,
            viewport,
            translation,
        );
        let tip = shown.then(|| {
            overlay::Element::new(Box::new(TipOverlay {
                tip: &mut self.tip,
                tree: tip_tree,
                anchor: layout.bounds() + translation,
            }))
        });
        if content.is_none() && tip.is_none() {
            return None;
        }
        Some(overlay::Group::with_children(content.into_iter().chain(tip).collect()).overlay())
    }
}

struct TipOverlay<'a, 'b, Message> {
    tip: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    anchor: Rectangle,
}

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer>
    for TipOverlay<'_, '_, Message>
{
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let node = self.tip.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        let size = node.size();
        let centered = self.anchor.center_x() - size.width / 2.0;
        let x = centered.clamp(0.0, (bounds.width - size.width).max(0.0));
        let below = self.anchor.y + self.anchor.height + GAP;
        let y = if below + size.height > bounds.height {
            (self.anchor.y - GAP - size.height).max(0.0)
        } else {
            below
        };
        node.move_to(Point::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.tip.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &Rectangle::with_size(Size::INFINITE),
        );
    }
}
