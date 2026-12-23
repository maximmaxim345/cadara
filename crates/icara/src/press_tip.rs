//! A tip that a press opens for a few seconds, such as why a greyed tool is greyed.

use crate::pointer::Tracker;
use crate::theme::{panel_style, TEXT_SMALL};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::time::{Duration, Instant};
use iced::widget::{container, text};
use iced::{touch, window, Element, Event, Length, Padding, Point, Rectangle, Size, Vector};
use std::cell::Cell;

/// How long a press keeps the tip open.
const SHOWN_FOR: Duration = Duration::from_secs(3);
/// Space between the content and the tip below it.
const GAP: f32 = 4.0;

thread_local! {
    /// The tip a press opened last, 0 once it closed, and the last number given to one.
    static OPEN: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// Closes the tip a press opened, if one shows, and tells whether it did.
pub fn close_open() -> bool {
    let (open, last) = OPEN.get();
    OPEN.set((0, last));
    open != 0
}

/// Shows `tip` below `content` for three seconds after a press on it, or until another press in
/// the window or another tip.
pub fn press_tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    opened_by(content, tip, None)
}

/// A [`press_tip`] that only a finger tapping within `reach` around `content` opens, so a mouse
/// keeps the hover tip and a scroll or a long press starting there opens nothing.
pub fn finger_tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
    reach: Padding,
) -> Element<'a, Message> {
    opened_by(content, tip, Some(reach))
}

fn opened_by<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
    reach: Option<Padding>,
) -> Element<'a, Message> {
    Element::new(PressTip {
        reach,
        content: content.into(),
        tip: container(text(tip).size(TEXT_SMALL))
            .style(panel_style)
            .padding([4, 8])
            .into(),
    })
}

struct PressTip<'a, Message> {
    /// How far around the content a finger's tap opens the tip, `None` where any press on it does.
    reach: Option<Padding>,
    content: Element<'a, Message>,
    tip: Element<'a, Message>,
}

#[derive(Default)]
struct State {
    until: Option<Instant>,
    /// The number its tip was opened under.
    number: u64,
    /// Whether the cursor has left the content since it appeared, which the hover tip waits for.
    left: bool,
    tracker: Tracker,
}

impl State {
    fn open(&mut self, until: Instant) {
        self.number = OPEN.get().1 + 1;
        OPEN.set((self.number, self.number));
        self.until = Some(until);
    }

    /// Whether the tip shows, neither closed by its time nor by another press or tip.
    fn shown(&self) -> bool {
        self.until.is_some() && OPEN.get().0 == self.number
    }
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
        let state = tree.state.downcast_mut::<State>();
        if !cursor.is_over(layout.bounds()) {
            state.left = true;
        }
        let opened = match self.reach {
            Some(reach) => state
                .tracker
                .update(
                    event,
                    cursor,
                    layout.bounds().expand(reach),
                    (true, false),
                    shell,
                )
                .is_some(),
            None => {
                matches!(
                    event,
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                        | Event::Touch(touch::Event::FingerPressed { .. })
                ) && cursor.is_over(layout.bounds())
            }
        };
        match event {
            _ if opened => {
                let until = Instant::now() + SHOWN_FOR;
                state.open(until);
                shell.request_redraw_at(until);
                shell.invalidate_layout();
            }
            Event::Window(window::Event::RedrawRequested(now))
                if state
                    .until
                    .is_some_and(|until| until <= *now || !state.shown()) =>
            {
                if state.shown() {
                    close_open();
                }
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
        let content_cursor = if state.shown() || !state.left {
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
        let shown = tree.state.downcast_ref::<State>().shown();
        let [content_tree, tip_tree] = tree.children.as_mut_slice() else {
            return None;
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
        node.move_to(Point::new(x, self.anchor.y + self.anchor.height + GAP))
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
