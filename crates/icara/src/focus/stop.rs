//! A control that can have the ring.

use super::{shown, types_number, Area, Role};
use crate::theme::{FOCUS, INVERSE_INK, RADIUS_SM};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::{Focusable, TextInput};
use iced::advanced::widget::{tree, Id, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell, Widget};
use iced::border::Radius;
use iced::keyboard::{self, key::Named, Key, Modifiers};
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Size, Theme, Vector};
use std::borrow::Cow;

/// Width of the ring.
const RING: f32 = 2.0;
/// Most distance of a menu from the left edge of its control.
const MENU_INSET: f32 = 24.0;
/// Width of the light line inside the ring, which sets it off from a dark or blue button.
const HALO: f32 = 1.0;

/// Wraps `content` as the control `name`, greyed until it gets a message.
///
/// The ring stays with `name`, so it must tell the control from the others around it and stay
/// the same while the control does the same thing. Without a name the keyboard can't reach it.
pub fn stop<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    name: impl Into<Cow<'a, str>>,
    role: Role,
) -> Stop<'a, Message> {
    Stop {
        content: content.into(),
        name: name.into(),
        role,
        active: false,
        enabled: false,
        greyed_too: false,
        spoken: false,
        takes_enter: false,
        leaves_keys: false,
        press: None,
        on_ring: None,
        on_choose: None,
        on_key: None,
        on_menu: None,
        opens: None,
        radius: Box::new(|_| RADIUS_SM.into()),
        outset: 0.0,
    }
}

/// What a control does on a key of its own, `None` for one it leaves to the page.
type OnKey<'a, Message> = Box<dyn Fn(&Key) -> Option<Message> + 'a>;

/// Opens the menu of a control at a place in the window.
type OnMenu<'a, Message> = Box<dyn Fn(Point) -> Message + 'a>;

/// A control the keyboard reaches, built with [`stop`].
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about one control"
)]
pub struct Stop<'a, Message> {
    content: Element<'a, Message>,
    name: Cow<'a, str>,
    role: Role,
    active: bool,
    enabled: bool,
    greyed_too: bool,
    spoken: bool,
    takes_enter: bool,
    leaves_keys: bool,
    press: Option<Box<dyn Fn() -> Message + 'a>>,
    on_ring: Option<Box<dyn Fn() -> Message + 'a>>,
    on_choose: Option<Box<dyn Fn() -> Message + 'a>>,
    on_key: Option<OnKey<'a, Message>>,
    on_menu: Option<OnMenu<'a, Message>>,
    opens: Option<Id>,
    radius: Box<dyn Fn(&Theme) -> Radius + 'a>,
    outset: f32,
}

impl<'a, Message> Stop<'a, Message> {
    /// Sends what `press` makes when pressed, greyed when `None`.
    #[must_use]
    pub fn on_press_maybe(mut self, press: Option<impl Fn() -> Message + 'a>) -> Self {
        self.enabled = press.is_some();
        self.press = press.map(|press| Box::new(press) as Box<_>);
        self
    }

    /// Sends what `on_ring` makes when it gets the ring.
    #[must_use]
    pub fn on_ring_maybe(mut self, on_ring: Option<impl Fn() -> Message + 'a>) -> Self {
        self.on_ring = on_ring.map(|on_ring| Box::new(on_ring) as Box<_>);
        self
    }

    /// Sends what `on_choose` makes once an arrow key moves the ring to it or a key acts on it,
    /// not while Tab or F6 passes it on the page. In a dialog the ring itself chooses it.
    #[must_use]
    pub fn on_choose_maybe(mut self, on_choose: Option<impl Fn() -> Message + 'a>) -> Self {
        self.on_choose = on_choose.map(|on_choose| Box::new(on_choose) as Box<_>);
        self
    }

    /// Sends the message for being chosen, once for as long as it has the ring.
    fn choose(&self, mark: &mut Mark, shell: &mut Shell<'_, Message>) {
        if let Some(on_choose) = self.on_choose.as_ref().filter(|_| !mark.chosen) {
            shell.publish(on_choose());
        }
        mark.chosen = true;
    }

    /// Sends what `on_key` makes of a key pressed with the ring on it, such as F2 or Delete.
    #[must_use]
    pub fn on_key(mut self, on_key: impl Fn(&Key) -> Option<Message> + 'a) -> Self {
        self.on_key = Some(Box::new(on_key));
        self
    }

    /// Sends what `on_menu` makes of a place at the control on Shift+F10 and the Menu key, for a
    /// [`Role::Row`] on Space too.
    #[must_use]
    pub fn on_menu_maybe(mut self, on_menu: Option<impl Fn(Point) -> Message + 'a>) -> Self {
        self.on_menu = on_menu.map(|on_menu| Box::new(on_menu) as Box<_>);
        self
    }

    /// Leaves a digit pressed with the ring on it to the page, which opens the number field `id` for it.
    #[must_use]
    pub fn opens_maybe(mut self, id: Option<Id>) -> Self {
        self.opens = id;
        self
    }

    /// Whether the keyboard reaches a control that sends nothing itself, like a text field.
    #[must_use]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Keeps the control in reach while greyed, for one whose place in the order matters more.
    #[must_use]
    pub const fn greyed_too(mut self, greyed_too: bool) -> Self {
        self.greyed_too = greyed_too;
        self
    }

    /// Keeps the control from the keyboard, which has another way, and names it to a screen reader.
    #[must_use]
    pub const fn spoken(mut self, spoken: bool) -> Self {
        self.spoken = spoken;
        self
    }

    /// Lets Enter press the control also in a dialog Enter accepts.
    #[must_use]
    pub const fn takes_enter(mut self, takes_enter: bool) -> Self {
        self.takes_enter = takes_enter;
        self
    }

    /// Leaves the keys of a [`Role::Row`] it doesn't take itself to the page, which acts on the row
    /// that is selected. Others keep them, since the page would act on another row.
    #[must_use]
    pub const fn leaves_keys(mut self, leaves_keys: bool) -> Self {
        self.leaves_keys = leaves_keys;
        self
    }

    /// The chosen one of a row of choices, where Tab enters the row.
    #[must_use]
    pub const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Rounds the ring like the corners of the control.
    #[must_use]
    pub fn radius(mut self, radius: impl Fn(&Theme) -> Radius + 'a) -> Self {
        self.radius = Box::new(radius);
        self
    }

    /// Draws the ring `outset` px outside the content, for a control without an edge of its own.
    #[must_use]
    pub const fn outset(mut self, outset: f32) -> Self {
        self.outset = outset;
        self
    }
}

impl<'a, Message: 'a> From<Stop<'a, Message>> for Element<'a, Message> {
    fn from(stop: Stop<'a, Message>) -> Self {
        Self::new(stop)
    }
}

/// The control a stop is, and whether it has the ring.
#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about one control"
)]
pub struct Mark {
    pub name: String,
    pub role: Role,
    pub active: bool,
    pub enabled: bool,
    /// It takes no press, also where the ring reaches it.
    pub greyed: bool,
    /// Only a screen reader is told of it.
    pub spoken: bool,
    pub ring: bool,
    /// Its message for having the ring was sent.
    told: bool,
    /// An arrow key brought the ring, rather than Tab or F6 passing by.
    pub came_along: bool,
    /// Its message for being chosen was sent.
    chosen: bool,
    /// A screen reader pressed it.
    pub asked: bool,
    /// The number field the page opens for a digit.
    pub opens: Option<Id>,
}

/// What an operation gets after the content of a stop.
pub struct EndOfStop;

impl Focusable for Mark {
    fn is_focused(&self) -> bool {
        self.ring
    }

    fn focus(&mut self) {
        self.ring = self.enabled;
    }

    fn unfocus(&mut self) {
        self.ring = false;
    }
}

/// Puts the caret into a field, then with `select` selects its text, which taking the focus undoes.
struct OpenField {
    select: bool,
}

impl Operation for OpenField {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text_input(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn TextInput) {
        if self.select {
            state.select_all();
        }
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        if !self.select {
            state.focus();
        }
    }
}

/// Whether `key` renames, deletes or hides the row it is meant for.
fn of_rows(key: &Key) -> bool {
    match key {
        Key::Named(named) => matches!(named, Named::F2 | Named::Delete | Named::Backspace),
        Key::Character(c) => c.eq_ignore_ascii_case("h"),
        Key::Unidentified => false,
    }
}

/// Whether the ring is in a part of the page, whose rows Tab and F6 only pass.
fn passed_on_the_page() -> bool {
    shown().is_none_or(|ring| matches!(ring.area, Area::Part(_)))
}

/// Where the menu of the control with the ring opens, under the start of its label.
fn menu_place() -> Option<Point> {
    let bounds = shown()?.bounds;
    let inset = MENU_INSET.min(bounds.width);
    Some(bounds.position() + Vector::new(inset, bounds.height))
}

impl<Message> Stop<'_, Message> {
    /// Whether the ring can be on the control.
    const fn reached(&self) -> bool {
        self.enabled || self.greyed_too
    }

    /// Whether Enter is left to the page, which accepts the dialog with it.
    fn leaves_enter(&self) -> bool {
        (!self.takes_enter || self.press.is_none())
            && shown().is_some_and(|ring| ring.enter_accepts)
    }

    /// Gives the number field in the stop the caret, its text selected.
    fn open_field(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer) {
        for select in [false, true] {
            self.content
                .as_widget_mut()
                .operate(tree, layout, renderer, &mut OpenField { select });
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Stop<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Mark>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Mark {
            name: self.name.to_string(),
            role: self.role,
            active: self.active,
            enabled: self.reached(),
            greyed: !self.enabled,
            spoken: self.spoken,
            ring: false,
            told: false,
            came_along: false,
            chosen: false,
            asked: false,
            opens: self.opens.clone(),
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let mark = tree.state.downcast_mut::<Mark>();
        if mark.name != self.name || mark.role != self.role {
            mark.name = self.name.to_string();
            mark.role = self.role;
            mark.ring = false;
            mark.asked = false;
        }
        mark.active = self.active;
        mark.enabled = self.reached();
        mark.greyed = !self.enabled;
        mark.spoken = self.spoken;
        mark.opens.clone_from(&self.opens);
        mark.ring &= mark.enabled;
        mark.asked &= self.enabled;
        tree.diff_children(std::slice::from_ref(&self.content));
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
        if tree.state.downcast_ref::<Mark>().ring {
            let radius = (self.radius)(theme);
            let mut line = |inset: f32, width: f32, color: Color| {
                let within = |corner: f32| {
                    if corner > 0.0 {
                        (corner - inset).max(0.0)
                    } else {
                        0.0
                    }
                };
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: layout.bounds().expand(self.outset).shrink(inset),
                        border: Border {
                            color,
                            width,
                            radius: Radius {
                                top_left: within(radius.top_left),
                                top_right: within(radius.top_right),
                                bottom_right: within(radius.bottom_right),
                                bottom_left: within(radius.bottom_left),
                            },
                        },
                        ..renderer::Quad::default()
                    },
                    Color::TRANSPARENT,
                );
            };
            line(RING, HALO, INVERSE_INK);
            line(0.0, RING, FOCUS);
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let bounds = layout.bounds();
        let mark = tree.state.downcast_mut::<Mark>();
        operation.focusable(None, bounds, mark);
        operation.custom(None, bounds, mark);
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
        operation.custom(None, bounds, &mut EndOfStop);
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
        let mark = tree.state.downcast_mut::<Mark>();
        if std::mem::take(&mut mark.asked) {
            if self.role == Role::Number {
                self.open_field(&mut tree.children[0], layout, renderer);
                shell.request_redraw();
            } else if let Some(press) = &self.press {
                shell.publish(press());
            }
        }
        let mark = tree.state.downcast_mut::<Mark>();
        if let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event {
            let ring = mark.ring && !shell.is_event_captured();
            let plain = ring && modifiers.is_empty();
            let own = self.on_key.as_ref().filter(|_| plain);
            if let Some(message) = own.and_then(|on_key| on_key(key)) {
                self.choose(mark, shell);
                shell.publish(message);
                shell.capture_event();
                return;
            }
            if plain && self.role == Role::Row && of_rows(key) {
                if self.leaves_keys {
                    self.choose(mark, shell);
                } else {
                    shell.capture_event();
                    return;
                }
            }
            let menu = ring
                && match key {
                    Key::Named(Named::ContextMenu) => plain,
                    Key::Named(Named::F10) => *modifiers == Modifiers::SHIFT,
                    Key::Named(Named::Space) => plain && self.role == Role::Row,
                    _ => false,
                };
            if let Some(on_menu) = self.on_menu.as_ref().filter(|_| menu) {
                self.choose(mark, shell);
                if let Some(at) = menu_place() {
                    shell.publish(on_menu(at));
                }
                shell.capture_event();
                return;
            }
            match key.as_ref() {
                Key::Named(Named::Space) if plain && self.role == Role::Number => {
                    mark.ring = false;
                    self.open_field(&mut tree.children[0], layout, renderer);
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
                Key::Named(named @ (Named::Space | Named::Enter))
                    if plain
                        && self.role != Role::Number
                        && !(named == Named::Enter && self.leaves_enter()) =>
                {
                    if let Some(press) = &self.press {
                        self.choose(mark, shell);
                        shell.publish(press());
                    }
                    shell.capture_event();
                    return;
                }
                // Deleting the digits of a number isn't meant for what the page has selected.
                Key::Named(Named::Backspace | Named::Delete)
                    if plain && self.role == Role::Number =>
                {
                    shell.capture_event();
                    return;
                }
                // The field itself takes the digit, in place of its text.
                _ if ring && self.role == Role::Number && types_number(key, *modifiers) => {
                    mark.ring = false;
                    self.open_field(&mut tree.children[0], layout, renderer);
                }
                _ => {}
            }
        }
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
        let mark = tree.state.downcast_mut::<Mark>();
        if mark.ring && !mark.told {
            if let Some(on_ring) = &self.on_ring {
                shell.publish(on_ring());
            }
        }
        mark.told = mark.ring;
        if !mark.ring {
            mark.came_along = false;
            mark.chosen = false;
        } else if mark.came_along || !passed_on_the_page() {
            self.choose(mark, shell);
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
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
