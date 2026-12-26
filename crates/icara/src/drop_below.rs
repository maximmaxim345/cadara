//! A list that drops down over what lies below its field, or opens above floating buttons, so nothing
//! around them moves.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::keyboard::{self, key::Named};
use iced::{touch, Element, Event, Length, Padding, Point, Rectangle, Size, Vector};

/// Space between the field and the list below it.
const GAP: f32 = 2.0;
/// Space between floating buttons and the list above them.
const ABOVE_GAP: f32 = 8.0;
/// Height the list takes past its field's, so it covers a row as tall as the field up to 8 px
/// below it rather than leaving that row's edge showing.
const COVER: f32 = 9.0 - GAP;

/// `field` with `list` floating under it at its width, or above it where the window ends below.
pub fn drop_below<'a, Message: 'a>(
    field: impl Into<Element<'a, Message>>,
    list: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(DropBelow {
        field: field.into(),
        list,
        on_outside: None,
        on_step: None,
        opens: Opens::Below,
    })
}

/// `buttons` with `list` open above them from their left edge, wherever the page lays them out.
///
/// It opens below them where the window has more room there, keeps `margin` free to the window's
/// edges, and every press beside it only sends `on_outside`.
pub fn open_above<'a, Message: Clone + 'a>(
    buttons: impl Into<Element<'a, Message>>,
    list: Option<Element<'a, Message>>,
    margin: Padding,
    on_outside: Message,
) -> Element<'a, Message> {
    Element::new(DropBelow {
        field: buttons.into(),
        list,
        on_outside: Some(Box::new(move || on_outside.clone())),
        on_step: None,
        opens: Opens::Above { margin },
    })
}

/// A [`drop_below`] whose open list takes every press beside it and `field`, sending `on_outside`.
/// With the ring on the control `name` of the field Up and Down send the `steps`.
pub fn drop_down<'a, Message: Clone + 'a>(
    field: impl Into<Element<'a, Message>>,
    name: &'a str,
    list: Option<Element<'a, Message>>,
    on_outside: Message,
    steps: [Option<Message>; 2],
) -> Element<'a, Message> {
    Element::new(DropBelow {
        field: field.into(),
        list,
        on_outside: Some(Box::new(move || on_outside.clone())),
        on_step: Some(Box::new(move |down| {
            let ringed = crate::focus::shown().is_some_and(|ring| ring.name == name);
            steps[usize::from(down)].clone().filter(|_| ringed)
        })),
        opens: Opens::Below,
    })
}

/// Where the list opens.
#[derive(Clone, Copy)]
enum Opens {
    /// Under the field at its width.
    Below,
    /// Above the field at a width of its own, `margin` away from the window's edges.
    Above { margin: Padding },
}

struct DropBelow<'a, Message> {
    field: Element<'a, Message>,
    list: Option<Element<'a, Message>>,
    on_outside: Option<Box<dyn Fn() -> Message + 'a>>,
    /// What Up and, with `true`, Down send.
    on_step: Option<Box<dyn Fn(bool) -> Option<Message> + 'a>>,
    opens: Opens,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for DropBelow<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn children(&self) -> Vec<Tree> {
        std::iter::once(Tree::new(&self.field))
            .chain(self.list.as_ref().map(Tree::new))
            .collect()
    }

    fn diff(&self, tree: &mut Tree) {
        let children: Vec<&Element<'_, Message>> =
            std::iter::once(&self.field).chain(&self.list).collect();
        tree.diff_children(&children);
    }

    fn size(&self) -> Size<Length> {
        self.field.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.field.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.field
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
        self.field.as_widget().draw(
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
        self.field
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
        self.field.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        // A press on the field beside its button, such as on its label, closes the list too.
        if let Some(on_outside) = self.on_outside.as_ref().filter(|_| {
            self.list.is_some()
                && is_press(event)
                && cursor.is_over(layout.bounds())
                && !shell.is_event_captured()
        }) {
            shell.publish(on_outside());
            shell.capture_event();
        }
        if let (Some(on_step), Some(down), false) =
            (&self.on_step, steps_down(event), shell.is_event_captured())
        {
            if let Some(step) = on_step(down) {
                shell.publish(step);
                shell.capture_event();
            }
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
        self.field.as_widget().mouse_interaction(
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
        let (field_tree, list_tree) = match tree.children.as_mut_slice() {
            [field, list] => (field, Some(list)),
            [field] => (field, None),
            _ => return None,
        };
        let field =
            self.field
                .as_widget_mut()
                .overlay(field_tree, layout, renderer, viewport, translation);
        let list = self.list.as_mut().zip(list_tree).map(|(list, tree)| {
            overlay::Element::new(Box::new(ListOverlay {
                list,
                tree,
                anchor: layout.bounds() + translation,
                on_outside: self.on_outside.as_deref(),
                opens: self.opens,
            }))
        });
        if field.is_none() && list.is_none() {
            return None;
        }
        Some(overlay::Group::with_children(field.into_iter().chain(list).collect()).overlay())
    }
}

/// Whether `event` presses Down, `None` when it is neither Down nor Up.
const fn steps_down(event: &Event) -> Option<bool> {
    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };
    match key {
        keyboard::Key::Named(Named::ArrowUp) if modifiers.is_empty() => Some(false),
        keyboard::Key::Named(Named::ArrowDown) if modifiers.is_empty() => Some(true),
        _ => None,
    }
}

const fn is_press(event: &Event) -> bool {
    matches!(
        event,
        Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Touch(touch::Event::FingerPressed { .. })
    )
}

struct ListOverlay<'a, 'b, Message> {
    list: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    anchor: Rectangle,
    on_outside: Option<&'b (dyn Fn() -> Message + 'a)>,
    opens: Opens,
}

impl<Message> ListOverlay<'_, '_, Message> {
    fn layout_above(
        &mut self,
        renderer: &iced::Renderer,
        window: Size,
        margin: Padding,
    ) -> layout::Node {
        let bottom = self.anchor.y + self.anchor.height;
        let above = (self.anchor.y - ABOVE_GAP - margin.top).max(0.0);
        let below = (window.height - margin.bottom - bottom - ABOVE_GAP).max(0.0);
        let width = (window.width - margin.left - margin.right).max(0.0);
        let limits = layout::Limits::new(Size::ZERO, Size::new(width, above.max(below)));
        let node = self
            .list
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let size = node.size();
        let y = if size.height <= above || above >= below {
            self.anchor.y - ABOVE_GAP - size.height
        } else {
            bottom + ABOVE_GAP
        };
        let last = window.width - margin.right - size.width;
        node.move_to(Point::new(self.anchor.x.min(last).max(margin.left), y))
    }
}

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer>
    for ListOverlay<'_, '_, Message>
{
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        if let Opens::Above { margin } = self.opens {
            return self.layout_above(renderer, bounds, margin);
        }
        let width = self.anchor.width;
        let node = self.list.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(
                Size::new(width, self.anchor.height + COVER),
                Size::new(width, bounds.height),
            ),
        );
        let height = node.size().height;
        let below = self.anchor.y + self.anchor.height + GAP;
        let y = if below + height > bounds.height && self.anchor.y - GAP - height >= 0.0 {
            self.anchor.y - GAP - height
        } else {
            below
        };
        node.move_to(Point::new(self.anchor.x, y))
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.list.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &layout.bounds(),
        );
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.list
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        self.list.as_widget_mut().update(
            self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );
        // A press on the list's rim stays on the list rather than reaching the row below.
        if !is_press(event) {
            return;
        }
        if cursor.is_over(layout.bounds()) {
            shell.capture_event();
        } else if let Some(on_outside) = self
            .on_outside
            .filter(|_| matches!(self.opens, Opens::Above { .. }) || !cursor.is_over(self.anchor))
        {
            shell.publish(on_outside());
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let interaction = self.list.as_widget().mouse_interaction(
            self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        );
        // The list's rim is the list too: the widgets below see no cursor there.
        if interaction == mouse::Interaction::None && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            interaction
        }
    }
}
