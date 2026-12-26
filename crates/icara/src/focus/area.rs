//! Marks the parts of the window the ring stays in, and those it can't reach.

use super::{Area, Part};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::keyboard::{self, key::Named, Key, Modifiers};
use iced::{Element, Event, Length, Rectangle, Size, Vector};

/// Marks `content` as an area, whose stops Tab walks while nothing above it is one.
///
/// A ring in it goes away once `key` changes, for telling one dialog from the next.
pub fn area<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    area: Area,
    key: u64,
) -> Element<'a, Message> {
    Element::new(Marked {
        content: content.into(),
        bounds: Bounds::Area(AreaMark {
            area,
            key,
            enter_accepts: false,
        }),
        on_key: None,
    })
}

/// Marks `content` as the area of a dialog the page accepts on Enter.
///
/// With the ring in it Enter is left to the page, and only presses a control that
/// [takes it](super::Stop::takes_enter), like Cancel.
pub fn accepting<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    key: u64,
) -> Element<'a, Message> {
    Element::new(Marked {
        content: content.into(),
        bounds: Bounds::Area(AreaMark {
            area: Area::Dialog,
            key,
            enter_accepts: true,
        }),
        on_key: None,
    })
}

/// Marks `content` as the `part` of the page `page` identifies, like that of one document.
///
/// Several contents may share a part, and one inside another part is a part of its own.
pub fn part<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    part: Part,
    page: u64,
) -> Element<'a, Message> {
    let key = crate::dialog::key_of(&(part, page));
    area(content, Area::Part(part), key)
}

/// A [`part()`] that Esc closes with `on_esc` while the ring is in it.
pub fn part_with_esc<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    part: Part,
    page: u64,
    on_esc: Message,
) -> Element<'a, Message> {
    let answer = move |key: &Key, modifiers: Modifiers| {
        let esc = *key == Key::Named(Named::Escape) && modifiers.is_empty();
        let inside = || super::shown().is_some_and(|ring| ring.area == Area::Part(part));
        (esc && inside()).then(|| Answer::Take(Some(on_esc.clone())))
    };
    Element::new(Marked {
        content: content.into(),
        bounds: Bounds::Area(AreaMark {
            area: Area::Part(part),
            key: crate::dialog::key_of(&(part, page)),
            enter_accepts: false,
        }),
        on_key: Some(Box::new(answer)),
    })
}

/// Marks `content` as a menu, whose keys `on_key` answers when none of its entries takes them.
///
/// Tab sends `on_dismiss` and goes on in the page. Left and Right never reach it.
pub fn menu<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    key: u64,
    on_dismiss: Message,
    on_key: impl Fn(&Key, Modifiers) -> Option<Message> + 'a,
) -> Element<'a, Message> {
    let answer = move |key: &Key, modifiers: Modifiers| {
        if let Some(message) = on_key(key, modifiers) {
            return Some(Answer::Take(Some(message)));
        }
        match key {
            Key::Named(Named::Tab) if modifiers.is_empty() || modifiers == Modifiers::SHIFT => {
                Some(Answer::Pass(on_dismiss.clone()))
            }
            Key::Named(Named::ArrowLeft | Named::ArrowRight) => Some(Answer::Take(None)),
            _ => None,
        }
    };
    Element::new(Marked {
        content: content.into(),
        bounds: Bounds::Area(AreaMark {
            area: Area::Menu,
            key,
            enter_accepts: false,
        }),
        on_key: Some(Box::new(answer)),
    })
}

/// Marks `content` as a list dropping over the page, which takes the keys of a menu and closes with
/// `on_dismiss` on Tab.
pub fn dropdown<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    key: u64,
    on_dismiss: Message,
) -> Element<'a, Message> {
    menu(content, key, on_dismiss, |_, _| None)
}

/// What a menu does on a key.
enum Answer<Message> {
    /// Takes the key and sends the message, if any.
    Take(Option<Message>),
    /// Sends the message and leaves the key to the page.
    Pass(Message),
}

/// `content` with none of its stops and areas in reach of the keyboard, as under a drawer.
pub fn unreachable<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Marked {
        content: content.into(),
        bounds: Bounds::Unreachable,
        on_key: None,
    })
}

/// `content` at the end of a control, whose texts a screen reader is told with that control and
/// whose own stops nothing reaches.
pub fn beside<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Marked {
        content: content.into(),
        bounds: Bounds::Beside,
        on_key: None,
    })
}

/// `content`, such as an icon, with the `word` a screen reader is told for it.
pub fn said<'a, Message: 'a>(
    word: impl Into<String>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Marked {
        content: content.into(),
        bounds: Bounds::Said(Said(word.into())),
        on_key: None,
    })
}

/// `content` holding the text field `name` with the text `value`, which a screen reader is told.
pub fn field<'a, Message: 'a>(
    name: impl Into<String>,
    value: impl Into<String>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Marked {
        content: content.into(),
        bounds: Bounds::Field(Field {
            name: name.into(),
            value: value.into(),
        }),
        on_key: None,
    })
}

/// `content` holding a notice or an error, which a screen reader says once as it appears, though not
/// while something is dragged or typed.
pub fn alert<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Marked {
        content: content.into(),
        bounds: Bounds::Alert,
        on_key: None,
    })
}

/// What an operation gets before the content of an area.
#[derive(Clone, Copy)]
pub struct AreaMark {
    pub area: Area,
    pub key: u64,
    pub enter_accepts: bool,
}

/// What an operation gets after the content of an area.
pub struct EndOfArea;

/// What an operation gets before content the ring can't reach.
pub struct Unreachable {
    /// Its texts are told.
    pub told: bool,
}

/// What an operation gets after content the ring can't reach.
pub struct EndOfUnreachable {
    pub told: bool,
}

/// What an operation gets before what a screen reader is told a word for.
pub struct Said(pub String);

/// What an operation gets before a control whose [option is explained](crate::option_help()).
pub struct Help(pub String);

/// What an operation gets before content with a tip.
pub struct Tip(pub String);

/// What an operation gets after content with a tip.
pub struct EndOfTip;

/// What an operation gets before a notice or an error.
pub struct Alert;

/// What an operation gets after a notice or an error.
pub struct EndOfAlert;

/// What an operation gets before a text field with a name.
#[derive(Clone)]
pub struct Field {
    pub name: String,
    pub value: String,
}

enum Bounds {
    Area(AreaMark),
    Unreachable,
    Beside,
    Alert,
    Said(Said),
    Field(Field),
}

type OnKey<'a, Message> = Box<dyn Fn(&Key, Modifiers) -> Option<Answer<Message>> + 'a>;

struct Marked<'a, Message> {
    content: Element<'a, Message>,
    bounds: Bounds,
    on_key: Option<OnKey<'a, Message>>,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Marked<'_, Message> {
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
        let bounds = layout.bounds();
        match &mut self.bounds {
            Bounds::Area(mark) => operation.custom(None, bounds, mark),
            Bounds::Unreachable => {
                operation.custom(None, bounds, &mut Unreachable { told: false });
            }
            Bounds::Beside => operation.custom(None, bounds, &mut Unreachable { told: true }),
            Bounds::Alert => operation.custom(None, bounds, &mut Alert),
            Bounds::Said(word) => operation.custom(None, bounds, word),
            Bounds::Field(field) => operation.custom(None, bounds, field),
        }
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
        match &self.bounds {
            Bounds::Area(_) => operation.custom(None, bounds, &mut EndOfArea),
            Bounds::Unreachable => {
                operation.custom(None, bounds, &mut EndOfUnreachable { told: false });
            }
            Bounds::Beside => {
                operation.custom(None, bounds, &mut EndOfUnreachable { told: true });
            }
            Bounds::Alert => operation.custom(None, bounds, &mut EndOfAlert),
            Bounds::Said(_) | Bounds::Field(_) => {}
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
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        let (Some(on_key), Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })) =
            (&self.on_key, event)
        else {
            return;
        };
        if shell.is_event_captured() {
            return;
        }
        match on_key(key, *modifiers) {
            Some(Answer::Take(message)) => {
                if let Some(message) = message {
                    shell.publish(message);
                }
                shell.capture_event();
            }
            Some(Answer::Pass(message)) => shell.publish(message),
            None => {}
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
