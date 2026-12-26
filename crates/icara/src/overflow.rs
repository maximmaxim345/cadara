//! Layouts that fall back to a more compact form when space runs out.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// Shows `wide` when its natural width fits, else `narrow`.
pub fn overflow<'a, Message: 'a>(
    wide: impl Into<Element<'a, Message>>,
    narrow: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Overflow {
        children: [wide.into(), narrow.into()],
        shown: 0,
    })
}

struct Overflow<'a, Message> {
    children: [Element<'a, Message>; 2],
    shown: usize,
}

/// The tree `wide` is measured in, kept so its text stays shaped between layouts.
struct Scratch(Option<Tree>);

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Overflow<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Scratch>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Scratch(None))
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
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
        let unbounded =
            layout::Limits::new(limits.min(), Size::new(f32::INFINITY, limits.max().height));
        // Measures in a scratch tree, since text shaped against unbounded width keeps its offsets.
        let scratch = crate::share::scratch_tree(
            &mut tree.state.downcast_mut::<Scratch>().0,
            &self.children[0],
        );
        let natural = self.children[0]
            .as_widget_mut()
            .layout(scratch, renderer, &unbounded)
            .size();
        self.shown = usize::from(natural.width > limits.max().width);
        let node = self.children[self.shown].as_widget_mut().layout(
            &mut tree.children[self.shown],
            renderer,
            limits,
        );
        layout::Node::with_children(node.size(), vec![node])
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
        self.children[self.shown].as_widget().draw(
            &tree.children[self.shown],
            renderer,
            theme,
            style,
            child(layout),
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
        self.children[self.shown].as_widget_mut().operate(
            &mut tree.children[self.shown],
            child(layout),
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
        self.children[self.shown].as_widget_mut().update(
            &mut tree.children[self.shown],
            event,
            child(layout),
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
        self.children[self.shown].as_widget().mouse_interaction(
            &tree.children[self.shown],
            child(layout),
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
        self.children[self.shown].as_widget_mut().overlay(
            &mut tree.children[self.shown],
            child(layout),
            renderer,
            viewport,
            translation,
        )
    }
}

fn child(layout: Layout<'_>) -> Layout<'_> {
    layout
        .children()
        .next()
        .expect("overflow lays out exactly one child")
}

/// Sends `on_press` with the bottom-left corner of `content` in window
/// coordinates when it is pressed, also in place of what `content` sends for a key, so a
/// dropdown can open right below it.
pub fn anchored<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    on_press: impl Fn(Point) -> Message + 'a,
) -> Anchored<'a, Message> {
    Anchored {
        content: content.into(),
        on_press: Box::new(on_press),
        below: None,
    }
}

const TOOLBAR: crate::focus::Area = crate::focus::Area::Part(crate::focus::Part::Toolbar);

/// An area from [`anchored`].
pub struct Anchored<'a, Message> {
    content: Element<'a, Message>,
    on_press: Box<dyn Fn(Point) -> Message + 'a>,
    /// The tool whose Down key does what a press does.
    below: Option<String>,
}

impl<Message> Anchored<'_, Message> {
    /// Also acts on Down while the tool `name` of the toolbar has the keyboard's ring.
    #[must_use]
    pub fn below(mut self, name: String) -> Self {
        self.below = Some(name);
        self
    }

    /// `event` is Down pressed on the control it opens under.
    fn opened_by(&self, event: &Event) -> bool {
        use iced::keyboard::{key::Named, Event::KeyPressed, Key};
        let Event::Keyboard(KeyPressed { key, modifiers, .. }) = event else {
            return false;
        };
        *key == Key::Named(Named::ArrowDown)
            && modifiers.is_empty()
            && self.below.is_some()
            && crate::focus::shown()
                .is_some_and(|ring| ring.area == TOOLBAR && Some(ring.name) == self.below)
    }
}

impl<'a, Message: 'a> From<Anchored<'a, Message>> for Element<'a, Message> {
    fn from(anchored: Anchored<'a, Message>) -> Self {
        Self::new(anchored)
    }
}

/// How far scrolling moved the content from where it is laid out.
#[derive(Default)]
struct Translation(Vector);

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Anchored<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Translation>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Translation::default())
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
        let Translation(translation) = *tree.state.downcast_ref::<Translation>();
        let below = Point::new(bounds.x, bounds.y + bounds.height) + translation;
        let pressed = crate::pointer::Pointer::from_event(event, cursor)
            .is_some_and(|p| p.is_primary_press())
            && cursor.is_over(bounds);
        if pressed || (!shell.is_event_captured() && self.opened_by(event)) {
            shell.publish((self.on_press)(below));
            shell.capture_event();
            return;
        }
        let mut sent = Vec::new();
        let mut inner = Shell::new(&mut sent);
        if shell.is_event_captured() {
            inner.capture_event();
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            &mut inner,
            viewport,
        );
        // The keyboard and a screen reader press the content itself, which can't tell where it lies.
        shell.merge(inner, |_| (self.on_press)(below));
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        // Widgets see the scroll translation only here, which runs before every update.
        *tree.state.downcast_mut::<Translation>() = Translation(translation);
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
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
}
