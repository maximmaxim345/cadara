//! In-place text editing.

use crate::focus::Direction;
use crate::theme::{OUTLINE, PANEL, RADIUS_SM, TEXT_ROW};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{operation::focusable, tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::widget::text_input;
use iced::{Background, Border, Element, Event, Length, Point, Rectangle, Size, Vector};

/// The most bytes a name typed in place takes.
pub const MAX_NAME: usize = 1 << 10;

/// The most bytes any other text field takes.
pub const MAX_INPUT: usize = 64 << 10;

/// `on_input` with what is typed or pasted into a field holding `value` cut to at most `max` bytes.
/// A field that is full, or held more before, takes nothing in rather than lose its end.
pub(crate) fn cut_to<'a, Message: 'a>(
    max: usize,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
) -> impl Fn(String) -> Message + 'a {
    let full = (value.len() >= max).then(|| value.to_owned());
    move |mut text| {
        match &full {
            Some(full) if text.len() > full.len() => text.clone_from(full),
            Some(_) => {}
            None => text.truncate(text.floor_char_boundary(max)),
        }
        on_input(text)
    }
}

/// A borderless text field for renaming in place, which takes [`MAX_NAME`] bytes.
pub fn inline_text<'a, Message: Clone + 'a>(
    id: impl Into<iced::widget::Id>,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
    on_submit: Message,
) -> text_input::TextInput<'a, Message> {
    inline_text_hint("", MAX_NAME, id, value, on_input, on_submit)
}

/// An [`inline_text`] showing `placeholder` while it is empty, which takes `max` bytes.
pub fn inline_text_hint<'a, Message: Clone + 'a>(
    placeholder: &str,
    max: usize,
    id: impl Into<iced::widget::Id>,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
    on_submit: Message,
) -> text_input::TextInput<'a, Message> {
    crate::one_line::line_input(placeholder, value)
        .id(id)
        .on_input(cut_to(max, value, on_input))
        .on_submit(on_submit)
        .size(TEXT_ROW)
        .padding([
            crate::density::padding(2.0, crate::density::line(TEXT_ROW)),
            6.0,
        ])
        .style(|theme, status| {
            let mut style = text_input::default(theme, status);
            style.background = Background::Color(PANEL);
            style.border = Border {
                color: OUTLINE,
                width: 1.0,
                radius: RADIUS_SM.into(),
            };
            style
        })
}

/// Wraps an inline editor so a mouse press or tap outside it sends `on_commit` and Esc sends `on_cancel`.
pub fn commit_outside<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_commit: Message,
    on_cancel: Message,
) -> Element<'a, Message> {
    let editor = Element::new(CommitOutside {
        content: content.into(),
        outside: Outside::Mouse(on_commit.clone()),
        on_cancel: Some(on_cancel),
        tab_leaves: &[],
    });
    crate::tap_outside::finger_tap_outside(editor, on_commit)
}

/// Wraps `content` so Esc, also from a field in it, sends `on_escape`. An app that hears of every
/// key asks [`took_esc`](crate::focus::took_esc) first.
pub fn on_escape<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_escape: Message,
) -> Element<'a, Message> {
    Element::new(CommitOutside {
        content: content.into(),
        outside: Outside::None,
        on_cancel: Some(on_escape),
        tab_leaves: &[],
    })
}

/// Wraps `content` so Tab in one of `directions` takes the focus from the field in it at once. The
/// app hears of the key only after every other one of the same frame, which the field would take
/// as well.
pub(crate) fn leave_on_tab<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    directions: &'static [Direction],
) -> Element<'a, Message> {
    Element::new(CommitOutside {
        content: content.into(),
        outside: Outside::None,
        on_cancel: None,
        tab_leaves: directions,
    })
}

/// Wraps `content` so a press or finger press outside it sends `on_press` with where it is.
pub fn press_outside<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_press: impl Fn(Point) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(CommitOutside {
        content: content.into(),
        outside: Outside::Press(Box::new(on_press)),
        on_cancel: None,
        tab_leaves: &[],
    })
}

enum Outside<'a, Message> {
    None,
    Mouse(Message),
    Press(Box<dyn Fn(Point) -> Message + 'a>),
}

struct CommitOutside<'a, Message> {
    content: Element<'a, Message>,
    outside: Outside<'a, Message>,
    on_cancel: Option<Message>,
    /// The directions in which Tab takes the focus from the fields of `content`.
    tab_leaves: &'static [Direction],
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for CommitOutside<'_, Message> {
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

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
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
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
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
            .operate(tree, layout, renderer, operation);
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
        if let (
            Some(on_cancel),
            Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                ..
            }),
        ) = (&self.on_cancel, event)
        {
            // The page itself may cancel an editor, on the message sent here.
            if matches!(self.outside, Outside::None) {
                crate::focus::take_esc();
            }
            shell.publish(on_cancel.clone());
            shell.capture_event();
            return;
        }
        if let Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab),
            modifiers,
            ..
        }) = event
        {
            if crate::modifiers::tab_direction(*modifiers)
                .is_some_and(|direction| self.tab_leaves.contains(&direction))
            {
                self.content.as_widget_mut().operate(
                    tree,
                    layout,
                    renderer,
                    &mut focusable::unfocus(),
                );
            }
        }
        let press = crate::pointer::Pointer::from_event(event, cursor)
            .filter(|p| p.phase == crate::pointer::Phase::Press);
        if let Some(press) = press.filter(|_| !cursor.is_over(layout.bounds())) {
            match &self.outside {
                Outside::Mouse(message) if press.kind == crate::pointer::Kind::Mouse => {
                    shell.publish(message.clone());
                }
                Outside::Press(on_press) => shell.publish(on_press(press.position)),
                Outside::None | Outside::Mouse(_) => {}
            }
        }
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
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
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}
