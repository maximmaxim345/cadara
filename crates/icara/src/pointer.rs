//! Pointer events from the mouse and from fingers, and how a finger press
//! turns into a tap, a long press or a scroll.
//!
//! Widgets read [`Pointer`] in place of mouse events. Mouse input keeps the
//! desktop rules (act on press, right press for menus). A finger acts on a
//! [`Gesture`] that the [`Tracker`] reports: a tap on release, a long press
//! after [`LONG_PRESS`] in place. A finger that travels past [`TAP_SLOP`]
//! scrolls the list under it, so rows never capture finger presses or moves.

use iced::advanced::{mouse, Shell};
use iced::time::{Duration, Instant};
use iced::{touch, window, Event, Point, Rectangle};
use std::cell::Cell;

/// Travel in logical pixels within which a finger press stays a tap.
pub const TAP_SLOP: f32 = 10.0;
/// Travel in logical pixels within which a mouse press stays a click.
pub const MOUSE_SLOP: f32 = 4.0;
/// Longest press that still counts as a tap.
pub const TAP_TIME: Duration = Duration::from_millis(500);
/// How long a finger held in place takes to become a long press.
pub const LONG_PRESS: Duration = Duration::from_millis(500);
/// Longest gap between the taps of a double tap.
pub const DOUBLE_TAP: Duration = Duration::from_millis(300);

thread_local! {
    /// Where the mouse is in the window.
    static MOUSE: Cell<Point> = const { Cell::new(Point::ORIGIN) };
    /// The window area of the widget the mouse pressed last, until the mouse leaves it.
    static PRESSED: Cell<Option<Rectangle>> = const { Cell::new(None) };
}

/// A press of the left mouse button or of a finger, where it is in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NotedPress {
    kind: Kind,
    at: Point,
    /// When the mouse pressed, or when the finger lifted once it did.
    when: Instant,
}

impl NotedPress {
    pub(crate) const fn kind(&self) -> Kind {
        self.kind
    }

    /// Whether `next` makes this press the first one of a double click.
    pub(crate) fn doubled_by(&self, next: &Self) -> bool {
        self.kind == next.kind
            && next.when.saturating_duration_since(self.when) <= DOUBLE_TAP
            && self.at.distance(next.at) <= self.kind.slop()
    }
}

thread_local! {
    static LAST_PRESS: Cell<Option<NotedPress>> = const { Cell::new(None) };
}

/// The press `event` is, once [`note_mouse`] followed the mouse to it.
pub(crate) fn press_of(event: &Event) -> Option<NotedPress> {
    let (kind, at) = match *event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
            (Kind::Mouse, MOUSE.get())
        }
        Event::Touch(touch::Event::FingerPressed { position, .. }) => (Kind::Touch, position),
        _ => return None,
    };
    Some(NotedPress {
        kind,
        at,
        when: Instant::now(),
    })
}

/// Follows the presses anywhere in the window for [`last_press`].
pub(crate) fn note_press(event: &Event) {
    if let Some(press) = press_of(event) {
        LAST_PRESS.set(Some(press));
    }
    if matches!(event, Event::Touch(touch::Event::FingerLifted { .. })) {
        let lifted = LAST_PRESS.get().map(|press| NotedPress {
            when: Instant::now(),
            ..press
        });
        LAST_PRESS.set(lifted);
    }
}

/// The last press anywhere in the window, as [`crate::touch_hover()`] records it.
pub(crate) fn last_press() -> Option<NotedPress> {
    LAST_PRESS.get()
}

/// Follows the mouse over the window, which ends what [`note_press_on`] noted once it leaves.
pub(crate) fn note_mouse(event: &Event) {
    match *event {
        Event::Mouse(mouse::Event::CursorMoved { position }) => {
            MOUSE.set(position);
            PRESSED.set(PRESSED.get().filter(|area| area.contains(position)));
        }
        Event::Mouse(mouse::Event::CursorLeft) => PRESSED.set(None),
        _ => {}
    }
}

/// Notes that the mouse pressed the widget with `bounds`, at `at` in the same coordinates.
pub(crate) fn note_press_on(bounds: Rectangle, at: Point) {
    PRESSED.set(Some(bounds + (MOUSE.get() - at)));
}

/// Whether the mouse still rests on what it pressed last, where no tip opens. The press may have
/// replaced that widget or put another one there.
pub(crate) fn rests_after_press() -> bool {
    last_kind() == Kind::Mouse && PRESSED.get().is_some()
}

/// The device a [`Pointer`] event came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mouse,
    Touch,
}

impl Kind {
    /// Travel within which a press of this kind stays a click or tap.
    #[must_use]
    pub const fn slop(self) -> f32 {
        match self {
            Self::Mouse => MOUSE_SLOP,
            Self::Touch => TAP_SLOP,
        }
    }
}

/// What a [`Pointer`] event does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Press,
    Move,
    Release,
    /// The platform took the finger away, for a system gesture.
    Cancel,
}

/// One pointer event made from a mouse or a touch event.
///
/// A mouse event's position is the cursor's, in the coordinates the widget
/// lays out in. A finger's position is where it is in the window, so its
/// travel stays true while the list under it scrolls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    pub phase: Phase,
    pub position: Point,
    pub kind: Kind,
    /// The finger, `None` for the mouse.
    pub finger: Option<touch::Finger>,
    /// The mouse button of a press or release.
    pub button: Option<mouse::Button>,
}

impl Pointer {
    /// The pointer event `event` stands for, given the widget's `cursor`.
    #[must_use]
    pub fn from_event(event: &Event, cursor: mouse::Cursor) -> Option<Self> {
        let mouse = |phase, button| {
            cursor.land().position().map(|position| Self {
                phase,
                position,
                kind: Kind::Mouse,
                finger: None,
                button,
            })
        };
        let finger = |phase, id, position| {
            Some(Self {
                phase,
                position,
                kind: Kind::Touch,
                finger: Some(id),
                button: None,
            })
        };
        match *event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => mouse(Phase::Press, Some(button)),
            Event::Mouse(mouse::Event::ButtonReleased(button)) => {
                mouse(Phase::Release, Some(button))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => mouse(Phase::Move, None),
            Event::Touch(touch::Event::FingerPressed { id, position }) => {
                finger(Phase::Press, id, position)
            }
            Event::Touch(touch::Event::FingerMoved { id, position }) => {
                finger(Phase::Move, id, position)
            }
            Event::Touch(touch::Event::FingerLifted { id, position }) => {
                finger(Phase::Release, id, position)
            }
            Event::Touch(touch::Event::FingerLost { id, position }) => {
                finger(Phase::Cancel, id, position)
            }
            _ => None,
        }
    }

    /// Whether this is a press of the left mouse button or of a finger.
    #[must_use]
    pub fn is_primary_press(&self) -> bool {
        self.phase == Phase::Press
            && (self.kind == Kind::Touch || self.button == Some(mouse::Button::Left))
    }
}

/// The finger `event` puts down on a widget with `bounds`, and where it is in the window.
///
/// The widget's `cursor` says whether the finger reaches it: the finger's own position also lies
/// in the bounds of a widget under another one and of one scrolled out of view.
#[must_use]
pub fn finger_down(
    event: &Event,
    cursor: mouse::Cursor,
    bounds: Rectangle,
) -> Option<(touch::Finger, Point)> {
    match *event {
        Event::Touch(touch::Event::FingerPressed { id, position }) if cursor.is_over(bounds) => {
            Some((id, position))
        }
        _ => None,
    }
}

/// What a finger did on a widget, reported by [`Tracker::update`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gesture {
    /// A press and release in place, `double` for the second of two quick taps.
    Tap { position: Point, double: bool },
    /// A finger held in place, at its window position.
    LongPress(Point),
}

/// A finger press followed until it becomes a tap, a long press or a scroll.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    pub finger: touch::Finger,
    /// Where the finger went down, in window coordinates.
    pub start: Point,
    pub at: Instant,
    /// The press became a long press.
    pub held: bool,
}

impl Press {
    /// When this press becomes a long press.
    #[must_use]
    pub fn long_press_at(&self) -> Instant {
        self.at + LONG_PRESS
    }

    /// Whether the finger at `position` is still within the tap slop.
    #[must_use]
    pub fn in_place(&self, position: Point) -> bool {
        self.start.distance(position) <= TAP_SLOP
    }
}

thread_local! {
    /// The finger press whose long press a widget already reported.
    static CLAIMED: Cell<Option<(touch::Finger, Point)>> = const { Cell::new(None) };
}

/// Claims the long press of `press` for one widget, so the widgets around it skip it.
fn claim(press: &Press) -> bool {
    CLAIMED.with(|claimed| {
        let key = (press.finger, press.start);
        if claimed.get() == Some(key) {
            false
        } else {
            claimed.set(Some(key));
            true
        }
    })
}

/// Whether a widget took the long press of `finger`.
pub(crate) fn claimed(finger: touch::Finger) -> bool {
    CLAIMED.with(|claimed| claimed.get().is_some_and(|(claimed, _)| claimed == finger))
}

/// Ends the claim of the press of `finger`, which lifted.
pub(crate) fn release_claim(finger: touch::Finger) {
    CLAIMED.with(|claimed| {
        if claimed.get().is_some_and(|(claimed, _)| claimed == finger) {
            claimed.set(None);
        }
    });
}

thread_local! {
    /// The finger press a [`HeldPress`] keeps from its widget.
    static KEPT: Cell<Option<Press>> = const { Cell::new(None) };
}

/// The finger press the widgets under the finger don't see yet, since it may still scroll them.
pub(crate) fn kept() -> Option<Press> {
    KEPT.with(Cell::get)
}

/// Ends the kept press of `finger`, which lifted, moved on or was lost.
pub(crate) fn release_kept(finger: touch::Finger) {
    KEPT.with(|kept| kept.set(kept.get().filter(|press| press.finger != finger)));
}

thread_local! {
    /// `None` before the first pointer event.
    static LAST_KIND: Cell<Option<Kind>> = const { Cell::new(None) };
}

/// The device of the last pointer event the window saw, as [`crate::touch_hover()`] records it.
#[must_use]
pub fn last_kind() -> Kind {
    noted_kind().unwrap_or(Kind::Mouse)
}

pub(crate) fn noted_kind() -> Option<Kind> {
    LAST_KIND.with(Cell::get)
}

/// Whether the words of the app are for a finger: the last pointer event came from one, or none
/// came yet and the window is at touch density, as on a phone that just opened the app.
#[must_use]
pub fn words_for_finger() -> bool {
    noted_kind().map_or_else(crate::density::touch, |kind| kind == Kind::Touch)
}

thread_local! {
    static TOUCHING: Cell<bool> = const { Cell::new(false) };
}

/// Whether a finger is on the window, as [`crate::touch_hover()`] records it.
#[must_use]
pub fn touching() -> bool {
    TOUCHING.with(Cell::get)
}

pub(crate) fn note_touching(touching: bool) {
    TOUCHING.with(|now| now.set(touching));
}

/// `text`, written for a mouse and a keyboard, in the words for a finger while
/// [`words_for_finger`]: tap for click, and the key that ends typing on a keyboard on screen.
#[must_use]
pub fn tap_word(text: &str) -> std::borrow::Cow<'_, str> {
    const WORDS: [(&str, &str); 4] = [
        ("Click", "Tap"),
        ("click", "tap"),
        ("Press Enter", "Tap Done on the keyboard"),
        ("press Enter", "tap Done on the keyboard"),
    ];
    if words_for_finger() {
        let said = WORDS.into_iter();
        said.fold(text.to_owned(), |text, (mouse, finger)| {
            text.replace(mouse, finger)
        })
        .into()
    } else {
        text.into()
    }
}

/// The key that ends typing, named as a keyboard on screen labels it while [`words_for_finger`].
#[must_use]
pub fn enter_word() -> &'static str {
    if words_for_finger() {
        "Done"
    } else {
        "Enter"
    }
}

/// Starts a session no pointer event came in yet.
pub fn start() {
    LAST_KIND.with(|last| last.set(None));
}

/// Records the device of a pointer event that reaches the app outside the widget tree.
pub fn note_kind(kind: Kind) {
    LAST_KIND.with(|last| last.set(Some(kind)));
}

/// Turns the finger presses on one widget into [`Gesture`]s.
#[derive(Debug, Default)]
pub struct Tracker {
    press: Option<Press>,
    last_tap: Option<(Point, Instant)>,
}

impl Tracker {
    /// The finger press being followed.
    #[must_use]
    pub const fn press(&self) -> Option<&Press> {
        self.press.as_ref()
    }

    /// Follows `press`, which a [`HeldPress`] keeps from the widget, as if the widget had seen it.
    pub(crate) const fn follow(&mut self, press: Press) {
        self.press = Some(press);
    }

    /// Follows `event` on a widget with `bounds`, after its children saw it.
    ///
    /// A finger press over the widget that no child captured starts a
    /// press, and a move past the slop drops it. With `tap`, a release in
    /// place reports a tap and captures the release. With `long_press`, a
    /// press held in place reports a long press once, through the redraw it
    /// requests, unless a widget inside reported it first.
    pub fn update<Message>(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        bounds: Rectangle,
        (tap, long_press): (bool, bool),
        shell: &mut Shell<'_, Message>,
    ) -> Option<Gesture> {
        let gesture = match *event {
            Event::Touch(touch::Event::FingerPressed { id, position }) => {
                self.press =
                    (cursor.is_over(bounds) && !shell.is_event_captured()).then(|| Press {
                        finger: id,
                        start: position,
                        at: Instant::now(),
                        held: false,
                    });
                None
            }
            Event::Touch(touch::Event::FingerMoved { id, position }) => {
                if self
                    .press
                    .is_some_and(|p| p.finger == id && !p.held && !p.in_place(position))
                {
                    self.press = None;
                }
                None
            }
            Event::Touch(touch::Event::FingerLifted { id, position }) => {
                release_claim(id);
                let press = self.press.take_if(|p| p.finger == id);
                let now = Instant::now();
                let tap = press.filter(|p| {
                    tap && !p.held
                        && p.in_place(position)
                        && now.duration_since(p.at) <= TAP_TIME
                        && !shell.is_event_captured()
                });
                tap.map(|_| {
                    let double = self.last_tap.take().is_some_and(|(at, when)| {
                        now.duration_since(when) <= DOUBLE_TAP && at.distance(position) <= TAP_SLOP
                    });
                    if !double {
                        self.last_tap = Some((position, now));
                    }
                    shell.capture_event();
                    Gesture::Tap { position, double }
                })
            }
            Event::Touch(touch::Event::FingerLost { id, .. }) => {
                release_claim(id);
                self.press.take_if(|p| p.finger == id);
                None
            }
            Event::Window(window::Event::RedrawRequested(now)) if long_press => {
                match &mut self.press {
                    Some(press) if !press.held && now >= press.long_press_at() => {
                        press.held = true;
                        claim(press).then_some(Gesture::LongPress(press.start))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(press) = self.press.filter(|p| long_press && !p.held) {
            shell.request_redraw_at(press.long_press_at());
        }
        gesture
    }
}

/// What a [`HeldPress`] does with a finger event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Held {
    /// A finger went down on the widget, `offset` from the widget's coordinates to the window's.
    /// The widget doesn't see the press.
    Pressed {
        offset: iced::Vector,
    },
    /// The held finger moved past the tap slop or the platform took it.
    Dropped,
    /// The held finger lifted in place, so the widget takes its press at `position` before the
    /// lift.
    Tap {
        finger: touch::Finger,
        position: Point,
    },
    Pass,
}

/// A finger press kept from a widget until it lifts in place, so a drag that
/// starts on the widget scrolls the list around it.
#[derive(Debug, Default)]
pub struct HeldPress {
    press: Option<(touch::Finger, Point)>,
}

impl HeldPress {
    /// Follows `event` on a widget with `bounds`, before the widget sees it.
    pub fn update<Message>(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        bounds: Rectangle,
        shell: &Shell<'_, Message>,
    ) -> Held {
        match *event {
            Event::Touch(touch::Event::FingerPressed { id, position }) => {
                let Some(over) = cursor
                    .position_over(bounds)
                    .filter(|_| !shell.is_event_captured())
                else {
                    return Held::Pass;
                };
                self.press = Some((id, position));
                KEPT.with(|kept| {
                    kept.set(Some(Press {
                        finger: id,
                        start: position,
                        at: Instant::now(),
                        held: false,
                    }));
                });
                Held::Pressed {
                    offset: position - over,
                }
            }
            Event::Touch(touch::Event::FingerMoved { id, position }) => {
                if self
                    .press
                    .is_some_and(|(finger, at)| finger == id && at.distance(position) > TAP_SLOP)
                {
                    self.press = None;
                    release_kept(id);
                    Held::Dropped
                } else {
                    Held::Pass
                }
            }
            Event::Touch(touch::Event::FingerLifted { id, .. }) => {
                release_kept(id);
                self.press.take_if(|(finger, _)| *finger == id).map_or(
                    Held::Pass,
                    |(finger, position)| Held::Tap { finger, position },
                )
            }
            Event::Touch(touch::Event::FingerLost { id, .. }) => {
                release_kept(id);
                if self.press.take_if(|(finger, _)| *finger == id).is_some() {
                    Held::Dropped
                } else {
                    Held::Pass
                }
            }
            _ => Held::Pass,
        }
    }
}
