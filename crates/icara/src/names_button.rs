//! The `fx` at the end of a number field being typed into, which lists the names it takes.

use crate::system_keyboard::{input_state, select, selection};
use crate::theme::{DIMMED_INK, HOVER_FILL, INK, RADIUS_XS, TEXT_CAPTION, TEXT_SMALL};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::{Operation, Outcome};
use iced::advanced::widget::{tree, Id, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::keyboard::{self, key::Named, Key};
use iced::widget::{container, text};
use iced::{Background, Border, Element, Event, Length, Point, Rectangle, Size, Vector};
use std::any::Any;
use std::ops::Range;

texts::area!(words, "controls");

/// Width of the button.
const WIDTH: f32 = 18.0;
/// Gap between the text, the button and the unit.
const GAP: f32 = 2.0;
/// The padding of the text input left and right of its text, with its caret.
const TEXT_FRAME: f32 = 10.0;

/// What the button of a field sends: the text before the caret to list the names there, `None` to
/// close the list.
pub type OnNames<'a, Message> = Box<dyn Fn(Option<String>) -> Message + 'a>;

/// The line inside the box of a number field: `input` holding `value`, the button while `input` is
/// being typed into, and `unit`.
///
/// The button never cuts the text. Where the text needs its room, a formula keeps the button in
/// place of the unit, which stands beside the field with its value, and a number keeps the unit.
pub fn names_line<'a, Message: 'a>(
    input: Element<'a, Message>,
    value: &str,
    unit: &'a str,
    open: bool,
    on_names: OnNames<'a, Message>,
) -> Element<'a, Message> {
    let button = container(
        text("fx")
            .size(TEXT_CAPTION)
            .font(crate::fonts::SANS_ITALIC),
    )
    .center_x(WIDTH)
    .center_y(crate::density::line(TEXT_SMALL) + 2.0);
    Element::new(NamesLine {
        children: [
            input,
            // The keyboard types a name, so neither it nor a screen reader comes to the button.
            crate::focus::unreachable(crate::tooltip(button, words::controls_use_parameter())),
            text(unit)
                .size(TEXT_SMALL)
                .color(crate::theme::DISABLED_INK)
                .into(),
        ],
        value: crate::one_line(value).into_owned(),
        open,
        on_names,
    })
}

/// Changes the text of the field being typed into without ending the typing.
///
/// `edit` makes the new text and its caret of the text and its selection, all in bytes. Only
/// fields with a button of this module take it. Yields the new text for the app to store.
pub fn type_in_place(
    edit: impl Fn(&str, Range<usize>) -> (String, usize) + Send + 'static,
) -> impl Operation<String> {
    struct TypeInPlace<F> {
        edit: F,
        typed: Option<String>,
    }

    impl<F: Fn(&str, Range<usize>) -> (String, usize) + Send> Operation<String> for TypeInPlace<F> {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<String>)) {
            operate(self);
        }

        fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Any) {
            if let Some(typing) = state.downcast_mut::<Typing>() {
                let (text, caret) = (self.edit)(&typing.text, typing.selection.clone());
                typing.changed = Some((text.clone(), caret));
                self.typed = Some(text);
            }
        }

        fn finish(&self) -> Outcome<String> {
            self.typed.clone().map_or(Outcome::None, Outcome::Some)
        }
    }

    TypeInPlace { edit, typed: None }
}

/// The text of the field being typed into, as [`type_in_place`] changes it.
struct Typing {
    text: String,
    selection: Range<usize>,
    /// The new text and its caret.
    changed: Option<(String, usize)>,
}

struct NamesLine<'a, Message> {
    /// The text input, the button and the unit.
    children: [Element<'a, Message>; 3],
    value: String,
    /// The list of names shows.
    open: bool,
    on_names: OnNames<'a, Message>,
}

#[derive(Default)]
struct State {
    /// The input has the focus.
    typing: bool,
}

/// The width of the button and of the unit `unit` wide in a line `width` wide, 0 for one that makes
/// room for `value`.
fn ends(value: &str, width: f32, unit: f32) -> (f32, f32) {
    let taken = |end: f32| if end > 0.0 { end + GAP } else { 0.0 };
    let needed = crate::text_width(value, TEXT_SMALL) + TEXT_FRAME;
    if needed <= width - taken(WIDTH) - taken(unit) {
        (WIDTH, unit)
    } else if value.contains(|c: char| c.is_alphabetic() || "+*/()=".contains(c)) {
        (WIDTH, 0.0)
    } else {
        (0.0, unit)
    }
}

impl<Message> NamesLine<'_, Message> {
    /// Where the button takes a press, as tall as the line.
    fn button(layout: Layout<'_>) -> Option<Rectangle> {
        let bounds = layout.children().nth(1)?.bounds();
        (bounds.width > 0.0).then(|| Rectangle {
            y: layout.bounds().y,
            height: layout.bounds().height,
            ..bounds
        })
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for NamesLine<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let typing = tree.state.downcast_ref::<State>().typing;
        let [input, button, unit] = &mut self.children;
        let mut lay = |child: &mut Element<'_, Message>, at: usize, width: f32| {
            let limits = layout::Limits::new(Size::ZERO, Size::new(width, limits.max().height));
            child
                .as_widget_mut()
                .layout(&mut tree.children[at], renderer, &limits)
        };
        let unit_width = lay(unit, 2, width).size().width;
        let (button_width, unit_width) = if typing {
            ends(&self.value, width, unit_width)
        } else {
            (0.0, unit_width)
        };
        let gap = |width: f32| if width > 0.0 { GAP } else { 0.0 };
        // The gap before an empty unit too, as in a line without a button.
        let unit_gap = if button_width > 0.0 {
            gap(unit_width)
        } else {
            GAP
        };
        let left = width - unit_width - unit_gap - button_width - gap(button_width);
        let nodes = [
            lay(input, 0, left.max(0.0)),
            lay(button, 1, button_width),
            lay(unit, 2, unit_width),
        ];
        let height = nodes
            .iter()
            .map(|node| node.size().height)
            .fold(0.0, f32::max);
        let starts = [0.0, left + gap(button_width), width - unit_width];
        let nodes = nodes
            .into_iter()
            .zip(starts)
            .map(|(node, x)| {
                let y = (height - node.size().height) / 2.0;
                node.move_to(Point::new(x, y))
            })
            .collect();
        layout::Node::with_children(Size::new(width, height), nodes)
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

        let hovered = Self::button(layout).is_some_and(|button| cursor.is_over(button));
        let lit = hovered || self.open;
        let children = self.children.iter().zip(&tree.children);
        for (at, ((child, tree), layout)) in children.zip(layout.children()).enumerate() {
            let bounds = layout.bounds();
            if bounds.width <= 0.0 {
                continue;
            }
            let mut style = *style;
            if at == 1 {
                style.text_color = if lit { INK } else { DIMMED_INK };
                if lit {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds,
                            border: Border {
                                radius: RADIUS_XS.into(),
                                ..Border::default()
                            },
                            ..renderer::Quad::default()
                        },
                        Background::Color(HOVER_FILL),
                    );
                }
            }
            child
                .as_widget()
                .draw(tree, renderer, theme, &style, layout, cursor, viewport);
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let children = self.children.iter_mut().zip(&mut tree.children);
        for (at, ((child, tree), layout)) in children.zip(layout.children()).enumerate() {
            if at != 1 || layout.bounds().width > 0.0 {
                child
                    .as_widget_mut()
                    .operate(tree, layout, renderer, operation);
            }
        }
        let Some(state) = input_state(&mut tree.children[0]).filter(|input| input.is_focused())
        else {
            return;
        };
        let mut typing = Typing {
            text: self.value.clone(),
            selection: selection(state, &self.value),
            changed: None,
        };
        operation.custom(None, layout.bounds(), &mut typing);
        if let Some((text, caret)) = typing.changed {
            select(state, &text, &(caret..caret));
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
        let over = Self::button(layout).is_some_and(|button| cursor.is_over(button));
        let escape = matches!(
            event,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            })
        );
        let pressed = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        );
        let input = input_state(&mut tree.children[0]).filter(|input| input.is_focused());
        if let Some(input) = input.filter(|_| !shell.is_event_captured()) {
            // The input never sees the press, which would end its typing.
            let sent = if self.open && (escape || (pressed && over)) {
                Some(None)
            } else if pressed && over {
                let before = selection(input, &self.value).start;
                Some(Some(self.value[..before].to_owned()))
            } else {
                None
            };
            if let Some(sent) = sent {
                shell.publish((self.on_names)(sent));
                shell.capture_event();
                return;
            }
        }
        let children = self.children.iter_mut().zip(&mut tree.children);
        for ((child, tree), layout) in children.zip(layout.children()) {
            child.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
        if matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. })) {
            shell.request_redraw();
        }
        let typing = input_state(&mut tree.children[0]).is_some_and(|input| input.is_focused());
        let state = tree.state.downcast_mut::<State>();
        if state.typing != typing {
            state.typing = typing;
            shell.invalidate_layout();
            shell.request_redraw();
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
        if Self::button(layout).is_some_and(|button| cursor.is_over(button)) {
            return mouse::Interaction::Pointer;
        }
        let input = layout.children().next().expect("the line has an input");
        self.children[0].as_widget().mouse_interaction(
            &tree.children[0],
            input,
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
        overlay::from_children(
            &mut self.children,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
