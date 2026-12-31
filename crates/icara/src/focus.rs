//! The ring: the control the keyboard acts on, moved with Tab and pressed with Space or Enter.
//!
//! A control that can have the ring is a [`stop()`], which every named [`crate::Button`],
//! check box and number field is. Stops are reached inside an [`area()`], like a dialog, and
//! [`step`] walks the topmost one on screen in the order it draws them. A row of choices whose
//! segments touch is one stop with arrow keys inside, and so is a list of rows.
//!
//! Space presses the control with the ring. Enter does too, except in an [`accepting()`] dialog,
//! where the page accepts the dialog with it.
//!
//! The page itself has [`part`]s, like the toolbar and the suggestion bar. Without a dialog Tab
//! goes from one to the next, and [`jump`] does so at any time. Arrow keys move inside a part,
//! which remembers its place.
//!
//! A menu opened while the ring shows takes it to its first entry, and gives it back to the
//! control it came from when it closes, as a dialog over the page does.
//!
//! The ring only comes from the keyboard. [`root()`] wraps a whole page, takes a shown ring away
//! on any press of a mouse or finger, and moves it with the arrow keys. The ring belongs to the
//! name of its control, so it never slides onto another one a rebuilt view puts in its place.
//!
//! The names, roles and places of the controls also tell a screen reader the page, as [`Seen`],
//! once [`Root::on_seen_maybe`] asks for them. [`ask`] does what it wants with one of them.

mod announce;
mod area;
mod root;
mod stop;
mod walk;

pub(crate) use area::menu;
pub use area::{accepting, alert, area, dropdown, field, part, part_with_esc, said, unreachable};
pub(crate) use area::{beside, EndOfTip, EndOfUnreachable, Help, Tip, Unreachable};
pub use root::{root, Root};
pub use stop::{stop, Stop};
pub(crate) use stop::{EndOfStop, Mark};
pub use walk::{Seen, Shows, Walk};

use iced::advanced::widget::operation::{
    then, Focusable, Operation, Outcome, Scrollable, TextInput,
};
use iced::advanced::widget::{operate, Id};
use iced::keyboard::{self, Key, Modifiers};
use iced::{Event, Rectangle, Task, Vector};
use std::any::Any;
use std::cell::{Cell, RefCell};

/// What a control with the ring does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A press does what its label says.
    Button,
    /// One choice of a row, which a press chooses and the arrow keys pass.
    Choice,
    /// A press checks or unchecks it.
    Check,
    /// Space opens it with its text selected, a digit replaces its text.
    Number,
    /// One row of a list, which Enter opens, Space opens the menu of and the arrow keys pass.
    Row,
    /// A text field without a ring, which Tab gives the caret.
    Text,
    /// Left and Right move it.
    Slider,
}

/// A part of the page, in the order [`jump`] visits them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Toolbar,
    /// The document's title box.
    Title,
    /// A panel under the title box, counted from the top.
    Panel(usize),
    /// What a workspace shows above the suggestion bar.
    Controls,
    Suggestions,
    /// The card of a lesson in its corner.
    Card,
    /// The buttons over the view and the notices.
    View,
    /// The tabs of the open documents.
    Tabs,
    /// The button beside the tabs for those who work along.
    Share,
}

/// A part of the window the ring stays in, the topmost one last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Area {
    /// A part of the page under every dialog, where the arrow keys move the ring.
    Part(Part),
    /// The dialog of a step or tool, beside which the rest of the page stays usable.
    Dialog,
    /// A dialog that covers the page.
    Modal,
    /// Something opened over the page like the tool gallery, where the arrow keys move the ring.
    Popover,
    /// A menu, or its open submenu beside it, where the ring moves with Up and Down.
    Menu,
}

/// Where [`step`] moves the ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// To the next stop, as Tab does.
    Forward,
    /// To the stop before, as Shift+Tab does.
    Back,
}

/// The control that has the ring.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub name: String,
    pub role: Role,
    pub area: Area,
    /// Enter accepts the dialog it is in, see [`accepting()`].
    pub enter_accepts: bool,
    /// Where it lies in the window.
    pub bounds: Rectangle,
    /// The key its area was marked with.
    pub(crate) key: u64,
}

/// What [`step`] arrived at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
    /// The number field with the ring, else the one its control [opens](Stop::opens_maybe), else the
    /// next one after it, which digits go to.
    pub number: Option<Id>,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static TOOK_ESC: Cell<bool> = const { Cell::new(false) };
    static COVERED: Cell<bool> = const { Cell::new(false) };
}

/// The control that has the ring, as [`root()`] last saw it.
#[must_use]
pub fn shown() -> Option<Shown> {
    SHOWN.with_borrow(Clone::clone)
}

/// Whether a key typing `text` starts a number: a digit, `.` or `-`.
fn starts_number(text: &str) -> bool {
    let mut chars = text.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if c.is_ascii_digit() || c == '.' || c == '-')
}

/// Whether `key` pressed with `modifiers` types the start of a number, which Shift does on some keyboards.
fn types_number(key: &Key, modifiers: Modifiers) -> bool {
    matches!(key, Key::Character(c) if starts_number(c))
        && (modifiers - Modifiers::SHIFT).is_empty()
}

/// The key press as the text it types: with Shift the sign on the key, like `(` for Shift+9, else
/// `key`, which shortcuts are bound to.
#[must_use]
pub fn typed_key(key: &Key, modified_key: &Key, modifiers: Modifiers) -> Key {
    match modified_key {
        Key::Character(c)
            if modifiers == Modifiers::SHIFT && !c.chars().any(char::is_alphabetic) =>
        {
            modified_key.clone()
        }
        _ => key.clone(),
    }
}

/// Whether a key typing `text` starts a formula rather than a number: a letter, `_`, `(` or `=`.
#[must_use]
pub fn starts_formula(text: &str) -> bool {
    let mut chars = text.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if c.is_alphabetic() || "_(=".contains(c))
}

/// What the key press of `event` types, by [`typed_key()`], and its modifiers.
fn typed(event: &Event) -> Option<(Key, Modifiers)> {
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modified_key,
            modifiers,
            ..
        }) => Some((typed_key(key, modified_key, *modifiers), *modifiers)),
        _ => None,
    }
}

/// Whether the key press of `event` starts typing into a number that has the ring.
fn types_into_number(event: &Event) -> bool {
    typed(event).is_some_and(|(key, modifiers)| {
        types_number(&key, modifiers)
            || (types_formula(&key, modifiers)
                && shown().is_some_and(|ring| ring.area == Area::Dialog))
    })
}

/// Whether `key` pressed with `modifiers` types the start of a formula.
fn types_formula(key: &Key, modifiers: Modifiers) -> bool {
    matches!(key, Key::Character(c) if starts_formula(c))
        && (modifiers - Modifiers::SHIFT).is_empty()
}

/// Whether a menu or a dialog that covers the page was open at the last key press, so what it
/// typed isn't meant for a number under it.
#[must_use]
pub fn covered() -> bool {
    COVERED.get()
}

/// Whether the last Esc only took the ring away or went to [`on_escape`](crate::on_escape), for an
/// app that hears of every key. Asking again says no.
#[must_use]
pub fn took_esc() -> bool {
    TOOK_ESC.take()
}

/// Notes that a widget took the Esc of now.
pub(crate) fn take_esc() {
    TOOK_ESC.set(true);
}

/// Whether `state`, which an operation got from a widget, is a control with the ring.
pub(crate) fn has_ring(state: &dyn Any) -> bool {
    state
        .downcast_ref::<stop::Mark>()
        .is_some_and(|mark| mark.ring)
}

fn note_shown(shown: Option<Shown>) {
    SHOWN.set(shown);
}

/// Moves the ring one stop on in the topmost area, around its end, and scrolls it into view.
///
/// Without a ring it starts from the text field with the caret, else from where the ring last
/// was, else from the number field `from`, else from the area's edge. A text field beside the area
/// keeps its caret, and nothing moves, unless `leave` is set, as for a number's box in the view or
/// a field that is a stop of the page itself.
pub fn step(direction: Direction, from: Option<Id>, leave: bool) -> Task<Reached> {
    let step = Step {
        walk: Walk::default(),
        direction,
        from,
        leave,
    };
    // One operation, so the caret a digit typed right after gives its field stays there.
    operate(then(step, |step| {
        step.walk
            .step(step.direction, step.from.as_ref(), step.leave)
    }))
}

/// Moves the ring to the next part of the page or the dialog beside it, to where it last was
/// there, and scrolls it into view. Without a ring it goes to the part it was in last.
///
/// Nothing moves under a dialog that covers the page or a menu.
pub fn jump(direction: Direction) -> Task<Reached> {
    let step = Step {
        walk: Walk::default(),
        direction,
        from: None,
        leave: true,
    };
    operate(then(step, |step| step.walk.jump(step.direction)))
}

/// Gives the control a screen reader knows as `id` the ring and with `press` presses it, if it can
/// be used now.
pub fn ask(id: u64, press: bool) -> Task<Reached> {
    operate(walk::Ask::new(id, press))
}

/// Takes the ring away and finds whether a text field has the caret, which stays.
pub fn drop_ring() -> Task<bool> {
    operate(DropRing::default())
}

/// Finds every stop, then where a step from the one with the ring leads.
#[derive(Clone)]
struct Step {
    walk: Walk,
    direction: Direction,
    from: Option<Id>,
    leave: bool,
}

impl Operation<Self> for Step {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Self>)) {
        self.walk.traverse(operate);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        Operation::<Self>::container(&mut self.walk, id, bounds);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        Operation::<Self>::scrollable(
            &mut self.walk,
            id,
            bounds,
            content_bounds,
            translation,
            state,
        );
    }

    fn focusable(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        Operation::<Self>::focusable(&mut self.walk, id, bounds, state);
    }

    fn text_input(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn TextInput) {
        Operation::<Self>::text_input(&mut self.walk, id, bounds, state);
    }

    fn custom(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        Operation::<Self>::custom(&mut self.walk, id, bounds, state);
    }

    fn finish(&self) -> Outcome<Self> {
        Outcome::Some(self.clone())
    }
}

/// Takes the ring from every stop and leaves the caret of a text field.
#[derive(Default)]
struct DropRing {
    /// The text field visited now has yet to say whether it has the caret.
    text: bool,
    typing: bool,
}

impl Operation<bool> for DropRing {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<bool>)) {
        operate(self);
    }

    fn text_input(&mut self, _id: Option<&Id>, _bounds: Rectangle, _state: &mut dyn TextInput) {
        self.text = true;
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        self.typing |= std::mem::take(&mut self.text) && state.is_focused();
    }

    fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Any) {
        if let Some(mark) = state.downcast_mut::<stop::Mark>() {
            mark.ring = false;
        }
    }

    fn finish(&self) -> Outcome<bool> {
        Outcome::Some(self.typing)
    }
}

/// What the page remembers of the ring.
#[derive(Debug, Clone, Default)]
struct Memory {
    /// Where the ring last was, to go on from there once its control is gone.
    last: Option<Last>,
    /// The controls the ring left for a menu or dialog over them, the last one left last.
    back: Vec<Back>,
    /// Where the ring last was in each part of the page and in the dialog, the last used one last.
    places: Vec<Last>,
}

/// How many places the page remembers, past those of the parts it shows for the tabs left last.
const MOST_PLACES: usize = 24;

impl Memory {
    /// The ring is on `last` now.
    fn note(&mut self, last: Last) {
        self.places.retain(|place| place.area != last.area);
        self.places.push(last.clone());
        if self.places.len() > MOST_PLACES {
            self.places.remove(0);
        }
        self.last = Some(last);
    }
}

/// A control the ring goes back to once the area over it is gone.
#[derive(Debug, Clone)]
struct Back {
    over: (Area, u64),
    area: Area,
    to: Last,
}

#[derive(Debug, Clone)]
struct Last {
    /// The area it was in.
    area: u64,
    /// The names and roles of the stops up to it.
    stops: Vec<(String, Role)>,
    /// How many stops of the area had its name and role.
    alike: usize,
    /// The dialog that was open beside the page.
    dialog: Option<u64>,
    /// It is in a part of the page, not in a dialog or menu.
    part: bool,
}
