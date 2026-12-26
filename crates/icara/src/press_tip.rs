//! Tips a press opens for a few seconds, such as why a greyed tool is greyed, and tips under the
//! keyboard's ring.

use crate::focus::{EndOfTip, Tip};
use crate::pointer::Tracker;
use crate::theme::{panel_style, TEXT_SMALL};
use crate::tip_overlay::{Place, TipOverlay};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::time::{Duration, Instant};
use iced::widget::{container, text};
use iced::{touch, window, Element, Event, Length, Padding, Rectangle, Size, Vector};
use std::cell::Cell;

/// How long a press keeps the tip open.
const SHOWN_FOR: Duration = Duration::from_secs(3);

thread_local! {
    /// The tip a press opened last, 0 once it closed, and the last number given to one.
    static OPEN: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    /// The number of the last tip a [`finger_tip`] opened.
    static TAPPED: Cell<u64> = const { Cell::new(0) };
}

/// Whether the tip that shows is one a [`finger_tip`] opened.
pub fn tapped_open() -> bool {
    let (open, _) = OPEN.get();
    open != 0 && open == TAPPED.get()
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
        tip: tip_panel(tip),
        place: Place::Below,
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
    ring_card(content, tip.to_string(), tip_panel(tip), Place::Below)
}

/// A [`ring_tip`] of any `card` at `place`, which a screen reader is told as `told`. Beside its
/// content it also shows for a ring in a menu.
pub fn ring_card<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    told: String,
    card: Element<'a, Message>,
    place: Place,
) -> Element<'a, Message> {
    Element::new(PressTip {
        content: content.into(),
        told: Some(Tip(told)),
        tip: card,
        place,
        opens: Opens::Ring,
        reach: None,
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
    /// How far around the content a finger's tap opens the tip, `None` where any press on it does.
    reach: Option<Padding>,
    content: Element<'a, Message>,
    tip: Element<'a, Message>,
    place: Place,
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
                if self.reach.is_some() {
                    TAPPED.set(state.number);
                }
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
        // The content's own hover tip stays closed while the pressed one shows. A finger opens it
        // with a long press.
        let hovers = crate::pointer::last_kind() != crate::pointer::Kind::Touch;
        let content_cursor = if hovers && (state.shown() || !state.left) {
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
        let pressed = tree.state.downcast_ref::<State>().shown();
        let [content_tree, tip_tree] = tree.children.as_mut_slice() else {
            return None;
        };
        let place = self.place;
        let in_page = || {
            crate::focus::shown().is_some_and(|ring| match ring.area {
                crate::focus::Area::Part(_) => true,
                crate::focus::Area::Menu => place == Place::Beside,
                _ => false,
            })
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
        let tip = (shown && content.is_none()).then(|| {
            overlay::Element::new(Box::new(TipOverlay {
                place,
                tip: &mut self.tip,
                tree: tip_tree,
                anchor: layout.bounds() + translation,
            }))
        });
        content.or(tip)
    }
}
