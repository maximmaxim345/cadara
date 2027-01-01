//! Controls a finger hits from farther than they are drawn.

use crate::density::TOUCH_TARGET;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Vector};

/// Wraps `content` so under touch density a press within a [`TOUCH_TARGET`]
/// square around it hits it, while it keeps its size and drawing.
pub fn hit_area<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    laid_out(content, Size::ZERO)
}

/// Like [`hit_area`], but a press outside `content` goes on to what lies below where `nearer`
/// says that something else lies closer. It gets the point of the press and how far `content` lies
/// from it.
pub fn hit_area_unless<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    nearer: impl Fn(Point, f32) -> bool + 'a,
) -> Element<'a, Message> {
    let content = content.into();
    if crate::density::touch() {
        Element::new(HitArea {
            content,
            min: Size::ZERO,
            over_label: false,
            nearer: Some(Box::new(nearer)),
        })
    } else {
        content
    }
}

/// Wraps `content` so under touch density it takes at least a [`TOUCH_TARGET`] square of the
/// layout, drawn as it is in the middle, and a press anywhere in the square hits it.
///
/// For a small control right beside others, whose reaches would overlap under [`hit_area`].
pub fn touch_target<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    laid_out(content, Size::new(TOUCH_TARGET, TOUCH_TARGET))
}

/// Like [`touch_target`], but takes only the height of the layout, so what follows `content` stays
/// where it is, for a control beside a label that takes no press itself. It reaches over the label
/// for what the edge of a panel's content cuts off its other side.
pub(crate) fn touch_tall<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let content = content.into();
    if crate::density::touch() {
        Element::new(HitArea {
            content,
            min: Size::new(0.0, TOUCH_TARGET),
            over_label: true,
            nearer: None,
        })
    } else {
        content
    }
}

/// The content of a button padded by `padding` on each side, wide enough under touch density for
/// the button to be [`TOUCH_TARGET`] wide.
pub(crate) fn touch_wide<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    padding: f32,
) -> Element<'a, Message> {
    laid_out(
        content,
        Size::new(2.0f32.mul_add(-padding, TOUCH_TARGET), 0.0),
    )
}

fn laid_out<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    min: Size,
) -> Element<'a, Message> {
    let content = content.into();
    if crate::density::touch() {
        Element::new(HitArea {
            content,
            min,
            over_label: false,
            nearer: None,
        })
    } else {
        content
    }
}

struct HitArea<'a, Message> {
    content: Element<'a, Message>,
    /// The least the layout gives the content, which sits in the middle of it.
    min: Size,
    /// Whether a label that takes no press follows the content.
    over_label: bool,
    /// Whether something else lies closer to a point than the content, which lies this far from it.
    nearer: Option<Box<dyn Fn(Point, f32) -> bool + 'a>>,
}

fn content_of(layout: Layout<'_>) -> Layout<'_> {
    layout
        .children()
        .next()
        .expect("a hit area lays out its content as its one child")
}

impl<Message> HitArea<'_, Message> {
    /// The cursor the content sees: a cursor in the reach of the hit area at `layout` but outside
    /// its content moves onto the content's nearest point, by the returned shift.
    fn reach(&self, cursor: mouse::Cursor, layout: Layout<'_>) -> (mouse::Cursor, Vector) {
        let Some(at) = cursor.position() else {
            return (cursor, Vector::ZERO);
        };
        let grow = |side: f32| ((TOUCH_TARGET - side) / 2.0).max(0.0);
        let (outer, bounds) = (layout.bounds(), content_of(layout).bounds());
        let mut around = iced::Padding::from([grow(outer.height), grow(outer.width)]);
        if self.over_label {
            let left = around.left.min(crate::panel::CONTENT_INSET);
            around.right = (TOUCH_TARGET - outer.width - left).max(0.0);
        }
        let reach = outer.expand(around);
        let squeezed = bounds.width < 1.0 || bounds.height < 1.0;
        if squeezed || bounds.contains(at) || !reach.contains(at) {
            return (cursor, Vector::ZERO);
        }
        let nearer = self.nearer.as_ref();
        if nearer.is_some_and(|nearer| nearer(at, bounds.distance(at))) {
            return (cursor, Vector::ZERO);
        }
        let inner = bounds.shrink(0.5);
        let near = Point::new(
            at.x.clamp(inner.x, inner.x + inner.width),
            at.y.clamp(inner.y, inner.y + inner.height),
        );
        (mouse::Cursor::Available(near), near - at)
    }
}

fn shifted(event: &Event, shift: Vector) -> Event {
    use touch::Event::{FingerLifted, FingerLost, FingerMoved, FingerPressed};
    match *event {
        Event::Touch(FingerPressed { id, position }) => Event::Touch(FingerPressed {
            id,
            position: position + shift,
        }),
        Event::Touch(FingerMoved { id, position }) => Event::Touch(FingerMoved {
            id,
            position: position + shift,
        }),
        Event::Touch(FingerLifted { id, position }) => Event::Touch(FingerLifted {
            id,
            position: position + shift,
        }),
        Event::Touch(FingerLost { id, position }) => Event::Touch(FingerLost {
            id,
            position: position + shift,
        }),
        _ => event.clone(),
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for HitArea<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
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
        let content = self.content.as_widget_mut().layout(tree, renderer, limits);
        let size = content.size();
        let outer = size.max(self.min);
        let at = Point::new(
            (outer.width - size.width) / 2.0,
            (outer.height - size.height) / 2.0,
        );
        layout::Node::with_children(outer, vec![content.move_to(at)])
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
        let (cursor, _) = self.reach(cursor, layout);
        self.content.as_widget().draw(
            tree,
            renderer,
            theme,
            style,
            content_of(layout),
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
            .operate(tree, content_of(layout), renderer, operation);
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
        // A neighbor that took the event already keeps the overlap of both reaches.
        let (cursor, shift) = if shell.is_event_captured() {
            (cursor, Vector::ZERO)
        } else {
            self.reach(cursor, layout)
        };
        let event = shifted(event, shift);
        self.content.as_widget_mut().update(
            tree,
            &event,
            content_of(layout),
            cursor,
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
        let (cursor, _) = self.reach(cursor, layout);
        self.content.as_widget().mouse_interaction(
            tree,
            content_of(layout),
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
            tree,
            content_of(layout),
            renderer,
            viewport,
            translation,
        )
    }
}
