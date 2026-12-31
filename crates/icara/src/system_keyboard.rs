//! The system's on-screen keyboard for text fields a finger focused, on
//! platforms where iced opens none (the web).
//!
//! The platform installs a [`Keyboard`] with [`install`]. A text field
//! wrapped in [`system_keyboard`] shows it while the field has focus and
//! the last pointer was a finger, takes over every edit it makes and
//! unfocuses the field when the user dismisses it. A finger focuses the
//! field when it lifts in place, so a drag that starts on it scrolls the
//! list around it.

use crate::one_line::{one_line, one_line_event, one_line_range, OneLine};
use iced::advanced::input_method;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{operation::Focusable, tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::widget::text_editor;
use iced::widget::text_input::{self, Value};
use iced::{touch, window, Element, Event, Length, Rectangle, Size, Vector};
use std::borrow::Cow;
use std::cell::RefCell;
use std::ops::Range;

use crate::paragraph_field::{Paragraph, ParagraphEdit};

/// What the user did with the system keyboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// The field now holds `value`, with `selection` as byte offsets into it.
    Text {
        value: String,
        selection: Range<usize>,
        /// The user typed it, which edits the field also when the text stays the same.
        typed: bool,
    },
    /// The user closed the keyboard.
    Dismissed,
}

/// A platform's on-screen keyboard.
pub trait Keyboard {
    /// A finger went down on a field at `bounds` in window coordinates and focuses it if it
    /// lifts in place, or with `None`, it won't.
    fn prepare(&self, _bounds: Option<Rectangle>) {}
    /// The app is about to focus a field, so the finger lifting now opens the keyboard.
    fn expect(&self) {}
    /// Opens the keyboard for a field at `bounds` in window coordinates, dropping edits made
    /// before.
    fn show(&self, bounds: Rectangle);
    /// Gives the keyboard the field's `value` and `selection`, as byte offsets.
    fn sync(&self, value: &str, selection: Range<usize>);
    /// Like [`Self::sync`] for a password. Only keyboards that keep it private receive it.
    fn sync_password(&self, _value: &str, _selection: Range<usize>) {}
    /// Closes the keyboard, dropping the edits it made.
    fn hide(&self);
    /// Drops a password field, even when it opened and closed in one event.
    fn hide_password(&self) {
        self.hide();
    }
    /// The edit the keyboard made since the last call.
    fn take(&self) -> Option<Edit>;
    /// The keyboard for a field of several lines, on which Enter starts a new line, where that
    /// is another one.
    fn lines(&self) -> Option<&dyn Keyboard> {
        None
    }
}

const ENTER: &str = texts::untranslated("Enter");
const UP: &str = texts::untranslated("ArrowUp");
const DOWN: &str = texts::untranslated("ArrowDown");
/// Keys the app hears of from any field.
const FOR_APP: [&str; 5] = [
    texts::untranslated("Escape"),
    texts::untranslated("Tab"),
    texts::untranslated("Shift"),
    texts::untranslated("Control"),
    texts::untranslated("Meta"),
];

/// Whether a keyboard passes the key a browser calls `key` on to the app, `command` with Ctrl or
/// Cmd held. All others edit the text it holds, `lines` when that has several. `arrows` asks for
/// Up and Down too.
#[must_use]
pub fn is_for_app(key: &str, command: bool, lines: bool, arrows: bool) -> bool {
    match key {
        ENTER => !lines || command,
        // Where the keyboard wraps the lines, the app does not.
        UP | DOWN => lines || arrows,
        // The app hears of the modifiers of a key only after the key.
        _ => FOR_APP.contains(&key),
    }
}

thread_local! {
    static KEYBOARD: RefCell<Option<Box<dyn Keyboard>>> = const { RefCell::new(None) };
}

/// Makes text fields a finger focuses use `keyboard`.
pub fn install(keyboard: impl Keyboard + 'static) {
    KEYBOARD.with(|k| *k.borrow_mut() = Some(Box::new(keyboard)));
}

/// Focuses the text input `id` like [`iced::widget::operation::focus`], opening the system
/// keyboard with the tap that asked for it.
pub fn focus<T>(id: impl Into<iced::widget::Id>) -> iced::Task<T> {
    with_keyboard(false, |k| k.expect());
    iced::widget::operation::focus(id)
}

/// [`focus`] for the [`text_area`](crate::text_area()) `id`.
pub fn focus_lines<T>(id: impl Into<iced::widget::Id>) -> iced::Task<T> {
    with_keyboard(true, |k| k.expect());
    iced::widget::operation::focus(id)
}

fn with_keyboard<T>(lines: bool, f: impl FnOnce(&dyn Keyboard) -> T) -> Option<T> {
    KEYBOARD.with(|k| {
        k.borrow()
            .as_deref()
            .map(|keyboard| f(keyboard.lines().filter(|_| lines).unwrap_or(keyboard)))
    })
}

/// Wraps `input`, a text input holding `value` or a widget around one, so
/// focusing it after a touch opens the system keyboard where iced opens none. What is typed or
/// pasted reaches the input as [`one_line`].
pub fn system_keyboard<'a, Message: 'a>(
    input: impl Into<Element<'a, Message>>,
    value: &str,
) -> Element<'a, Message> {
    crate::hit_area(Element::new(SystemKeyboard {
        content: input.into(),
        value: one_line(value).into_owned(),
        field: Field::Line,
    }))
}

/// Like [`system_keyboard`] for a masked field. Never gives its contents to [`Keyboard::sync`].
pub fn password<'a, Message: 'a>(
    input: impl Into<Element<'a, Message>>,
    value: &str,
) -> Element<'a, Message> {
    crate::hit_area(Element::new(SystemKeyboard {
        content: input.into(),
        value: one_line(value).into_owned(),
        field: Field::Password,
    }))
}

/// Like [`system_keyboard`] for the `editor` of `paragraph`, whose edits by the keyboard go
/// through `on_edit`.
pub(crate) fn paragraph_keyboard<'a, Message: 'a>(
    editor: impl Into<Element<'a, Message>>,
    paragraph: &Paragraph,
    on_edit: impl Fn(ParagraphEdit) -> Message + 'a,
) -> Element<'a, Message> {
    crate::hit_area(Element::new(SystemKeyboard {
        content: editor.into(),
        value: paragraph.text(),
        field: Field::Paragraph {
            selection: paragraph.selection(),
            on_edit: Box::new(on_edit),
        },
    }))
}

/// [`system_keyboard`] for `editor`, a text editor holding the lines of `value` with `selection` as
/// byte offsets, which sends `on_edit` with both after an edit on the keyboard.
pub(crate) fn system_keyboard_lines<'a, Message: 'a>(
    editor: impl Into<Element<'a, Message>>,
    value: String,
    selection: Range<usize>,
    on_edit: impl Fn(String, Range<usize>) -> Message + 'a,
) -> Element<'a, Message> {
    crate::hit_area(Element::new(SystemKeyboard {
        content: editor.into(),
        value,
        field: Field::Lines {
            selection,
            on_edit: Box::new(on_edit),
        },
    }))
}

/// Wraps `input`, a text input holding the name `value` of something, as [`system_keyboard`] does,
/// and calls it Name to a screen reader.
pub fn name_field<'a, Message: 'a>(
    input: impl Into<Element<'a, Message>>,
    value: &str,
) -> Element<'a, Message> {
    crate::focus::field(
        crate::words::controls_name(),
        value,
        system_keyboard(input, value),
    )
}

struct SystemKeyboard<'a, Message> {
    content: Element<'a, Message>,
    value: String,
    field: Field<'a, Message>,
}

/// The kind of text field wrapped.
enum Field<'a, Message> {
    /// A text input, which holds its own caret and selection.
    Line,
    Password,
    /// A text editor of one paragraph, whose text, caret and `selection` the app holds.
    Paragraph {
        selection: Range<usize>,
        on_edit: Box<dyn Fn(ParagraphEdit) -> Message + 'a>,
    },
    /// A text editor of several lines, whose text, caret and `selection` the app holds.
    Lines {
        selection: Range<usize>,
        on_edit: Box<dyn Fn(String, Range<usize>) -> Message + 'a>,
    },
}

#[derive(Default)]
struct State {
    /// How far the window's coordinates lie from the field's, measured by
    /// the last finger press on it.
    offset: Vector,
    /// The keyboard is open for this field, with the value and selection it was last given.
    shown: Option<(String, Range<usize>)>,
    /// A finger down on the field, which focuses it once it lifts in place.
    press: crate::pointer::HeldPress,
    /// Only a tap changes focus, whether the finger started on this field or beside it.
    tap: crate::tap_outside::Tap,
    /// The field has several lines.
    lines: bool,
    password: bool,
    canvas: crate::canvas_clipboard::Field,
}

impl State {
    fn hide(&mut self) {
        with_keyboard(self.lines, |k| {
            if self.password {
                k.hide_password();
            } else {
                k.hide();
            }
        });
        self.shown = None;
    }
}

impl Drop for State {
    fn drop(&mut self) {
        if self.shown.is_some() {
            self.hide();
        }
    }
}

type InputState = text_input::State<<iced::Renderer as iced::advanced::text::Renderer>::Paragraph>;

/// The text input in `tree`.
pub(crate) fn input(tree: &Tree) -> Option<&InputState> {
    if tree.tag == tree::Tag::of::<InputState>() {
        Some(tree.state.downcast_ref::<InputState>())
    } else {
        tree.children.iter().find_map(input)
    }
}

pub(crate) fn input_state(tree: &mut Tree) -> Option<&mut InputState> {
    if tree.tag == tree::Tag::of::<InputState>() {
        Some(tree.state.downcast_mut::<InputState>())
    } else {
        tree.children.iter_mut().find_map(input_state)
    }
}

type EditorState = text_editor::State<iced::advanced::text::highlighter::PlainText>;

/// The focus of the text input or text editor in `tree`.
fn focusable(tree: &mut Tree) -> Option<&mut dyn Focusable> {
    if tree.tag == tree::Tag::of::<InputState>() {
        Some(tree.state.downcast_mut::<InputState>())
    } else if tree.tag == tree::Tag::of::<EditorState>() {
        Some(tree.state.downcast_mut::<EditorState>())
    } else {
        tree.children.iter_mut().find_map(focusable)
    }
}

fn byte_offset(value: &Value, index: usize) -> usize {
    value.until(index).to_string().len()
}

fn grapheme_index(value: &str, offset: usize) -> usize {
    let mut offset = offset.min(value.len());
    while !value.is_char_boundary(offset) {
        offset -= 1;
    }
    Value::new(&value[..offset]).len()
}

pub(crate) fn selection(state: &InputState, value: &str) -> Range<usize> {
    let graphemes = Value::new(value);
    let (start, end) = match state.cursor().state(&graphemes) {
        text_input::cursor::State::Index(index) => (index, index),
        text_input::cursor::State::Selection { start, end } => (start.min(end), start.max(end)),
    };
    byte_offset(&graphemes, start)..byte_offset(&graphemes, end)
}

/// Puts the caret or selection of `input`, holding `value`, at the byte offsets `selection`.
pub(crate) fn select(input: &mut InputState, value: &str, selection: &Range<usize>) {
    let (start, end) = (
        grapheme_index(value, selection.start),
        grapheme_index(value, selection.end),
    );
    if start == end {
        input.move_cursor_to(start);
    } else {
        input.select_range(start, end);
    }
}

impl<Message> SystemKeyboard<'_, Message> {
    fn selected(&self, tree: &Tree) -> Range<usize> {
        match &self.field {
            Field::Paragraph { selection, .. } | Field::Lines { selection, .. } => {
                selection.clone()
            }
            Field::Line | Field::Password => {
                input(tree).map_or(0..0, |input| selection(input, &self.value))
            }
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for SystemKeyboard<'_, Message> {
    fn tag(&self) -> tree::Tag {
        // Reusing a text field's tree for a password (or back) must drop
        // the previous keyboard state even when both hold the same value.
        struct Password;
        if matches!(self.field, Field::Password) {
            tree::Tag::of::<Password>()
        } else {
            tree::Tag::of::<State>()
        }
    }

    fn state(&self) -> tree::State {
        let mut state = State::default();
        state.lines = matches!(self.field, Field::Lines { .. });
        state.password = matches!(self.field, Field::Password);
        tree::State::new(state)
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
        if focusable(&mut tree.children[0]).is_none_or(|field| !field.is_focused()) {
            tree.state.downcast_mut::<State>().canvas = crate::canvas_clipboard::Field::default();
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the finger, the focus and the keyboard's edits in event order"
    )]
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
        use crate::pointer::{Held, Kind, Pointer};
        let for_field = crate::modifiers::for_text_fields(event);
        let event = for_field.as_ref().unwrap_or(event);
        // Even if focus changed before the page saw it, never let iced cut
        // or paste through its unavailable browser clipboard.
        #[cfg(target_arch = "wasm32")]
        if let Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key,
            physical_key,
            modifiers,
            ..
        }) = event
        {
            if modifiers.command()
                && !modifiers.alt()
                && matches!(key.to_latin(*physical_key), Some('c' | 'v' | 'x'))
                && focusable(&mut tree.children[0]).is_some_and(|field| field.is_focused())
            {
                shell.capture_event();
                return;
            }
        }
        let lines = matches!(self.field, Field::Lines { .. });
        let mut one_line_clipboard;
        let clipboard: &mut dyn Clipboard = if lines {
            clipboard
        } else {
            one_line_clipboard = OneLine(clipboard);
            &mut one_line_clipboard
        };
        let state = tree.state.downcast_mut::<State>();
        // The keyboard's own focus takes the window's, which would hide the field's caret and
        // selection, also when it opens for a field the app focused.
        let keyboard_focus = matches!(event, Event::Window(window::Event::Unfocused))
            && (state.shown.is_some()
                || (crate::pointer::last_kind() == crate::pointer::Kind::Touch
                    && with_keyboard(lines, |_| ()).is_some()
                    && focusable(&mut tree.children[0]).is_some_and(|f| f.is_focused())));
        let tap = Pointer::from_event(event, cursor)
            .is_some_and(|p| p.kind == Kind::Touch && state.tap.taps(p, true));
        let lifted = match state.press.update(event, cursor, layout.bounds(), shell) {
            Held::Pressed { offset } => {
                state.offset = offset;
                with_keyboard(lines, |k| k.prepare(Some(layout.bounds() + offset)));
                return;
            }
            Held::Tap { finger, position } if tap => {
                let focused = |tree: &mut Tree| input_state(tree).is_some_and(|i| i.is_focused());
                let was_focused = focused(&mut tree.children[0]);
                let button = mouse::Button::Left;
                let (mut replay, cursor) = match self.field {
                    Field::Line | Field::Password => (
                        vec![Event::Touch(touch::Event::FingerPressed {
                            id: finger,
                            position,
                        })],
                        cursor,
                    ),
                    // A text editor knows no fingers.
                    Field::Paragraph { .. } | Field::Lines { .. } => (
                        vec![
                            Event::Mouse(mouse::Event::ButtonPressed(button)),
                            Event::Mouse(mouse::Event::ButtonReleased(button)),
                        ],
                        mouse::Cursor::Available(position - state.offset),
                    ),
                };
                replay.push(event.clone());
                let mut taken = false;
                // A widget skips an event already captured, so the replayed press must not capture the lift.
                for event in &replay {
                    let mut messages = Vec::new();
                    let mut replayed = Shell::new(&mut messages);
                    self.content.as_widget_mut().update(
                        &mut tree.children[0],
                        event,
                        layout,
                        cursor,
                        renderer,
                        clipboard,
                        &mut replayed,
                        viewport,
                    );
                    taken |= replayed.is_event_captured();
                    shell.merge(replayed, std::convert::identity);
                }
                // A finger beside the field in a box around it still means the field.
                if let Some(input) = input_state(&mut tree.children[0]).filter(|_| !taken) {
                    input.focus();
                    if !was_focused {
                        input.select_all();
                    }
                }
                true
            }
            Held::Dropped | Held::Tap { .. } => {
                with_keyboard(lines, |k| k.prepare(None));
                false
            }
            Held::Pass => {
                // iced would unfocus a text input as soon as the finger went down outside.
                if matches!(event, Event::Touch(touch::Event::FingerPressed { .. })) {
                    return;
                }
                if tap {
                    if let Some(field) = focusable(&mut tree.children[0]) {
                        field.unfocus();
                    }
                }
                false
            }
        };
        // A paragraph's field grows with its text, so the wheel scrolls the page around it.
        let wheel = matches!(self.field, Field::Paragraph { .. })
            && matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. }));
        if !keyboard_focus && !lifted && !wheel {
            let event = if lines {
                Cow::Borrowed(event)
            } else {
                one_line_event(event)
            };
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                &event,
                layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        // The keyboard may still hold the text of the field before.
        let mut opened = false;
        let edit = {
            let state = tree.state.downcast_mut::<State>();
            let Some(field) = focusable(&mut tree.children[0]) else {
                return;
            };
            let focused = field.is_focused();
            if !focused || crate::pointer::last_kind() == Kind::Touch {
                state.canvas = crate::canvas_clipboard::Field::default();
            }
            match (&state.shown, focused) {
                (None, true) if crate::pointer::last_kind() != Kind::Touch => {
                    let edit = state.canvas.update(
                        &self.value,
                        || self.selected(&tree.children[0]),
                        state.password,
                        matches!(self.field, Field::Line | Field::Password),
                    );
                    if edit.is_none() {
                        return;
                    }
                    edit
                }
                (None, true) => {
                    if with_keyboard(lines, |k| k.show(layout.bounds() + state.offset)).is_none() {
                        return;
                    }
                    state.shown = Some((String::new(), 0..0));
                    opened = true;
                    with_keyboard(lines, |k| k.take()).flatten()
                }
                (Some(_), false) => {
                    state.hide();
                    return;
                }
                (None, false) => {
                    if lifted {
                        with_keyboard(lines, |k| k.prepare(None));
                    }
                    return;
                }
                (Some(_), true) => with_keyboard(lines, |k| k.take()).flatten(),
            }
        };
        match edit {
            Some(Edit::Text {
                value: edited,
                selection: at,
                typed,
            }) => {
                let (value, selection) = if lines {
                    (edited.clone(), at.clone())
                } else {
                    let value = one_line(&edited).into_owned();
                    (value, one_line_range(&edited, &at))
                };
                if let Field::Paragraph { on_edit, .. } = &self.field {
                    shell.publish(on_edit(ParagraphEdit::Replace {
                        value: value.clone(),
                        selection: selection.clone(),
                    }));
                } else if let Field::Lines {
                    selection: held,
                    on_edit,
                } = &mut self.field
                {
                    if typed || value != self.value || selection != *held {
                        shell.publish(on_edit(value.clone(), selection.clone()));
                        shell.capture_event();
                    }
                    held.clone_from(&selection);
                } else if typed || value != self.value {
                    if let Some(input) = input_state(&mut tree.children[0]) {
                        input.select_all();
                    }
                    self.content.as_widget_mut().update(
                        &mut tree.children[0],
                        &Event::InputMethod(input_method::Event::Commit(value.clone())),
                        layout,
                        cursor,
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                }
                if let Some(input) = input_state(&mut tree.children[0]) {
                    select(input, &value, &selection);
                }
                // The next update gives the keyboard the text on one line where it holds another.
                if let Some(shown) = &mut tree.state.downcast_mut::<State>().shown {
                    *shown = (edited, at);
                }
                self.value = value;
                return;
            }
            Some(Edit::Dismissed) => {
                if let Some(field) = focusable(&mut tree.children[0]) {
                    field.unfocus();
                }
                tree.state.downcast_mut::<State>().shown = None;
                shell.request_redraw();
                return;
            }
            None => {}
        }
        let selected = self.selected(&tree.children[0]);
        let synced = (self.value.clone(), selected);
        let state = tree.state.downcast_mut::<State>();
        if opened || state.shown.as_ref() != Some(&synced) {
            with_keyboard(lines, |k| {
                if matches!(self.field, Field::Password) {
                    k.sync_password(&synced.0, synced.1.clone());
                } else {
                    k.sync(&synced.0, synced.1.clone());
                }
            });
            state.shown = Some(synced);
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
