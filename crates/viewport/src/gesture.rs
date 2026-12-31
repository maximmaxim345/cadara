//! Turns raw pointer input into gestures, so the viewport, the view cube
//! and the handles read one kind of input whatever the device.

use iced::keyboard::Modifiers;
use iced::time::{Duration, Instant};
use iced::{mouse, touch, Point, Vector};
use std::f32::consts::{PI, TAU};

/// Travel after which a mouse press drags instead of clicking.
pub const MOUSE_SLOP: f32 = 4.0;
/// Travel after which a finger drags instead of tapping.
pub const TOUCH_SLOP: f32 = 10.0;
/// How long a press stays in place before it counts as a long press.
pub const LONG_PRESS: Duration = Duration::from_millis(500);
/// How long a press on empty space stays in place before a drag from it draws a box.
pub const BOX_HOLD: Duration = Duration::from_millis(400);
/// Longest time between the taps of a double tap.
pub const DOUBLE_TAP: Duration = Duration::from_millis(300);
/// Farthest the second tap of a double tap lands from the first.
const DOUBLE_TAP_PX: f32 = 10.0;
/// A touchpad swipe after this long without scrolling starts a new orbit.
pub const SWIPE_GAP: Duration = Duration::from_millis(200);
/// Midpoint travel of two fingers before they orbit.
const ORBIT_DEAD_PX: f32 = 8.0;
/// Share the distance of two fingers changes before they zoom.
const PINCH_DEAD: f32 = 0.04;
/// Radians two fingers twist before they roll the view.
const TWIST_DEAD: f32 = 0.12;
/// Zoom exponent per wheel line.
const LINE_ZOOM: f32 = 0.15;
/// Zoom exponent per scrolled pixel, of a wheel or a pinch.
pub const PIXEL_ZOOM: f32 = 0.005;
/// Pixels a wheel pixel scroll counts as one notch once it zooms past a wheel line.
const NOTCH_PX: f32 = 100.0;

/// What sent a gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKind {
    Mouse,
    Touch,
}

/// What pixel scroll deltas come from, the setting that overrides the guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ScrollInput {
    /// A mouse wheel until a plain pixel scroll moves along both axes at once, then a touchpad.
    #[default]
    Automatic,
    MouseWheel,
    Touchpad,
}

/// One gesture, at the pointer's position in window coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gesture {
    pub kind: GestureKind,
    pub position: Point,
    pub pointer: PointerKind,
    pub modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GestureKind {
    /// The pointer moved with nothing pressed, or a finger touched down.
    Hover,
    /// A press released in place.
    Tap,
    /// A second tap near the first within [`DOUBLE_TAP`], in place of its `Tap`.
    DoubleTap {
        /// Where the first tap was, which is what the two are on where they open something.
        first: Point,
    },
    /// A press held in place for [`LONG_PRESS`], or a right click, at the press.
    LongPress,
    /// The primary pointer travelled past the slop from `from`. The pointer
    /// may move it, a sketch point or a handle, else the camera.
    DragStart {
        from: Point,
    },
    Drag,
    /// A drag, an orbit or a two-finger gesture ended, or the primary
    /// button came up after a press the viewport never saw.
    DragEnd,
    /// Turns the camera by the pointer's travel. `begins` marks the first
    /// turn of an orbit, at the point it started from.
    Orbit {
        delta: Vector,
        begins: bool,
    },
    /// Moves the scene by the pointer's travel.
    Pan {
        delta: Vector,
    },
    /// Scales the view around the position, below 1 zooms in.
    Zoom {
        factor: f32,
    },
    /// Turns the view about the position by `angle` radians, counterclockwise on screen.
    Roll {
        angle: f32,
    },
    /// A third finger or a lost touch gave up the gesture in progress, so
    /// the camera returns to where it started.
    Cancel,
    /// A second finger took over the one-finger drag in progress, which drops what it drew or moved.
    DragCancel,
    /// Two fingers touched and lifted within [`LONG_PRESS`] without orbiting, zooming or rolling.
    TwoFingerTap,
}

/// Which button or finger a press holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Primary,
    Secondary,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Press {
    held: Held,
    finger: Option<touch::Finger>,
    from: Point,
    /// The first frame after the press, which times its long press.
    since: Option<Instant>,
    dragging: bool,
    /// The long press of this press was reported.
    long: bool,
}

impl Press {
    const fn new(held: Held, finger: Option<touch::Finger>, from: Point) -> Self {
        Self {
            held,
            finger,
            from,
            since: None,
            dragging: false,
            long: false,
        }
    }

    const fn pointer(&self) -> PointerKind {
        if self.finger.is_some() {
            PointerKind::Touch
        } else {
            PointerKind::Mouse
        }
    }

    const fn slop(&self) -> f32 {
        if self.finger.is_some() {
            TOUCH_SLOP
        } else {
            MOUSE_SLOP
        }
    }
}

/// Two fingers on the view, orbiting with their midpoint, zooming with their distance and rolling
/// with their twist.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TwoFingers {
    start_mid: Point,
    start_distance: f32,
    /// How far the fingers twisted counterclockwise since they touched.
    twist: f32,
    mid: Point,
    distance: f32,
    /// The screen angle of the line from the first finger to the second.
    angle: f32,
    orbiting: bool,
    zooming: bool,
    rolling: bool,
    /// The finger that moved since the last update, read once the other one moves too.
    moved: Option<touch::Finger>,
    /// When the second finger touched, `None` once the fingers can no longer tap.
    tap_since: Option<Instant>,
}

/// How a view reads the pointer: what the shell sets of it and where the pointer rests.
#[derive(Debug)]
pub struct Pointer<'a> {
    pub recognizer: &'a mut Recognizer,
    /// Where the pointer rests on the view, `None` while a panel, menu or dialog covers it.
    pub free_at: Option<Point>,
}

/// Raw input in, gestures out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recognizer {
    modifiers: Modifiers,
    cursor: Point,
    press: Option<Press>,
    fingers: Vec<(touch::Finger, Point)>,
    two: Option<TwoFingers>,
    /// Start and midpoint of a possible tap while the last finger is still down.
    pending_tap: Option<(Instant, Point)>,
    /// The fingers gave up their gesture and are ignored until all lift.
    lost: bool,
    last_tap: Option<(Instant, Point)>,
    scroll_input: ScrollInput,
    /// A plain pixel scroll moved along both axes, so `Automatic` reads a touchpad.
    touchpad_seen: bool,
    /// Physical pixels per logical pixel, which pixel scrolls arrive in.
    scale_factor: Option<f32>,
    /// How many times larger than the system asks for the page is drawn, which pixel scrolls
    /// arrive divided by, `None` for as large.
    interface_scale: Option<f32>,
    last_swipe_orbit: Option<Instant>,
}

impl Recognizer {
    /// The gestures `event` makes at `now`, `cursor` being where iced saw the pointer.
    pub fn feed(
        &mut self,
        event: &iced::Event,
        cursor: mouse::Cursor,
        now: Instant,
    ) -> Vec<Gesture> {
        let mut out = Vec::new();
        if let (
            mouse::Cursor::Available(at),
            iced::Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }),
        ) = (cursor, event)
        {
            self.cursor = at;
        }
        match event {
            iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                self.modifiers = *modifiers;
            }
            iced::Event::Window(iced::window::Event::RedrawRequested(now)) => {
                self.tick(*now, &mut out);
            }
            iced::Event::Mouse(event) => self.mouse(event, now, &mut out),
            iced::Event::Touch(event) => self.touch(event, now, &mut out),
            _ => {}
        }
        out
    }

    #[must_use]
    pub const fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// Takes the keys held now, for a view that is not on screen and hears no events.
    pub const fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    /// Whether a button or finger is down.
    #[must_use]
    pub const fn holding(&self) -> bool {
        self.press.is_some() || self.two.is_some()
    }

    /// Whether a press waits for its long press, which needs frames to time it.
    #[must_use]
    pub fn waiting(&self) -> bool {
        self.press
            .is_some_and(|p| p.held == Held::Primary && !p.dragging && !p.long)
    }

    /// The primary press that has not travelled past the slop: where it went
    /// down and its first frame, `None` until it was drawn.
    #[must_use]
    pub fn hold(&self) -> Option<(Point, Option<Instant>)> {
        self.press
            .filter(|p| p.held == Held::Primary && !p.dragging)
            .map(|p| (p.from, p.since))
    }

    /// Forgets the presses in progress, for a view that misses their release.
    pub fn reset(&mut self) {
        self.press = None;
        self.fingers.clear();
        self.pending_tap = None;
        self.two = None;
        self.lost = false;
    }

    /// Sets the scroll input setting, and whether this session already saw a touchpad.
    pub const fn set_scroll_input(&mut self, input: ScrollInput, touchpad_seen: bool) {
        self.scroll_input = input;
        self.touchpad_seen |= touchpad_seen;
    }

    pub const fn set_scale_factor(&mut self, scale_factor: f32) {
        self.scale_factor = Some(scale_factor);
    }

    /// Tells how many times larger than the system asks for the page is drawn, so a pinch and a
    /// wheel zoom as far as in a page of the usual size.
    ///
    /// The pointer rests where it was on the screen, which is another point of the page now.
    pub fn set_interface_scale(&mut self, scale: f32) {
        let old = self.interface_scale.replace(scale).unwrap_or(scale);
        let by = old / scale;
        if (by - 1.0).abs() > f32::EPSILON {
            let on_page = |at: Point| Point::new(at.x * by, at.y * by);
            self.cursor = on_page(self.cursor);
            if let Some(press) = &mut self.press {
                press.from = on_page(press.from);
            }
        }
    }

    /// Whether a plain pixel scroll moved along both axes in this view.
    #[must_use]
    pub const fn touchpad_seen(&self) -> bool {
        self.touchpad_seen
    }

    #[must_use]
    pub const fn scroll_input(&self) -> ScrollInput {
        self.scroll_input
    }

    /// Whether pixel scrolls read as a touchpad's swipes.
    #[must_use]
    pub const fn reads_touchpad(&self) -> bool {
        match self.scroll_input {
            ScrollInput::Automatic => self.touchpad_seen,
            ScrollInput::MouseWheel => false,
            ScrollInput::Touchpad => true,
        }
    }

    const fn gesture(&self, kind: GestureKind, position: Point, pointer: PointerKind) -> Gesture {
        Gesture {
            kind,
            position,
            pointer,
            modifiers: self.modifiers,
        }
    }

    fn tick(&mut self, now: Instant, out: &mut Vec<Gesture>) {
        let Some(press) = &mut self.press else {
            return;
        };
        if press.held != Held::Primary || press.dragging || press.long {
            return;
        }
        if now.duration_since(*press.since.get_or_insert(now)) >= LONG_PRESS {
            press.long = true;
            let press = *press;
            out.push(self.gesture(GestureKind::LongPress, press.from, press.pointer()));
        }
    }

    /// The press moved to `position`, `delta` since its last move.
    fn press_moved(&mut self, position: Point, delta: Vector, out: &mut Vec<Gesture>) {
        let Some(press) = &mut self.press else {
            return;
        };
        let starts = !press.dragging && press.from.distance(position) >= press.slop();
        if !press.dragging && !starts {
            return;
        }
        press.dragging = true;
        let press = *press;
        let delta = if starts { position - press.from } else { delta };
        let (kind, at) = match press.held {
            Held::Primary if starts => (GestureKind::DragStart { from: press.from }, position),
            Held::Primary => (GestureKind::Drag, position),
            Held::Secondary => (
                GestureKind::Orbit {
                    delta,
                    begins: starts,
                },
                if starts { press.from } else { position },
            ),
            Held::Middle => (GestureKind::Pan { delta }, position),
        };
        out.push(self.gesture(kind, at, press.pointer()));
    }

    /// The press came up at `position`: a drag end, a tap, or a right click's long press.
    fn press_released(
        &mut self,
        press: Press,
        position: Point,
        now: Instant,
        out: &mut Vec<Gesture>,
    ) {
        let pointer = press.pointer();
        if press.dragging {
            out.push(self.gesture(GestureKind::DragEnd, position, pointer));
            return;
        }
        match press.held {
            Held::Primary => {
                let first = self
                    .last_tap
                    .filter(|(at, from)| {
                        !press.long
                            && now.duration_since(*at) <= DOUBLE_TAP
                            && from.distance(position) <= DOUBLE_TAP_PX
                    })
                    .map(|(_, first)| first);
                self.last_tap = (first.is_none() && !press.long).then_some((now, position));
                let kind = first.map_or(GestureKind::Tap, |first| GestureKind::DoubleTap { first });
                out.push(self.gesture(kind, position, pointer));
            }
            Held::Secondary => out.push(self.gesture(GestureKind::LongPress, press.from, pointer)),
            Held::Middle => {}
        }
    }

    fn mouse(&mut self, event: &mouse::Event, now: Instant, out: &mut Vec<Gesture>) {
        let held = |button: &mouse::Button| match button {
            mouse::Button::Left => Some(Held::Primary),
            mouse::Button::Right => Some(Held::Secondary),
            mouse::Button::Middle => Some(Held::Middle),
            _ => None,
        };
        match event {
            mouse::Event::CursorMoved { position } => {
                let delta = *position - self.cursor;
                self.cursor = *position;
                if self.press.is_some_and(|p| p.finger.is_none()) {
                    self.press_moved(*position, delta, out);
                } else if self.press.is_none() && self.fingers.is_empty() {
                    out.push(self.gesture(GestureKind::Hover, *position, PointerKind::Mouse));
                }
            }
            mouse::Event::ButtonPressed(button)
                if self.press.is_none() && self.fingers.is_empty() =>
            {
                if let Some(held) = held(button) {
                    self.press = Some(Press::new(held, None, self.cursor));
                }
            }
            mouse::Event::ButtonReleased(button) => {
                let Some(held) = held(button) else {
                    return;
                };
                let Some(press) = self.press.filter(|p| p.held == held && p.finger.is_none())
                else {
                    if self.press.is_none() && held == Held::Primary {
                        out.push(self.gesture(
                            GestureKind::DragEnd,
                            self.cursor,
                            PointerKind::Mouse,
                        ));
                    }
                    return;
                };
                self.press = None;
                self.press_released(press, self.cursor, now, out);
            }
            mouse::Event::WheelScrolled { delta } => self.scroll(*delta, now, out),
            _ => {}
        }
    }

    fn scroll(&mut self, delta: mouse::ScrollDelta, now: Instant, out: &mut Vec<Gesture>) {
        let zoom = |exponent: f32| GestureKind::Zoom {
            factor: (-exponent).exp(),
        };
        let scale = self.scale_factor.unwrap_or(1.0);
        let interface = self.interface_scale.unwrap_or(1.0);
        let kind = match delta {
            mouse::ScrollDelta::Lines { y, .. } => zoom(y * LINE_ZOOM),
            mouse::ScrollDelta::Pixels { y, .. } if self.modifiers.control() => {
                zoom(y * interface / scale * PIXEL_ZOOM)
            }
            mouse::ScrollDelta::Pixels { x, y } => {
                let (x, y) = (x / scale, y / scale);
                // A shifted or tilted wheel scrolls sideways too, only a touchpad moves both ways at once.
                self.touchpad_seen |= self.modifiers.is_empty() && x != 0.0 && y != 0.0;
                if !self.reads_touchpad() {
                    let y = y * interface;
                    // A browser sends a wheel notch, or several merged, as one large pixel scroll.
                    let exponent = y * PIXEL_ZOOM;
                    if exponent.abs() <= LINE_ZOOM {
                        zoom(exponent)
                    } else {
                        zoom((y.abs() / NOTCH_PX).round().max(1.0).copysign(y) * LINE_ZOOM)
                    }
                } else if self.modifiers.shift() {
                    let begins = self
                        .last_swipe_orbit
                        .is_none_or(|last| now.duration_since(last) > SWIPE_GAP);
                    self.last_swipe_orbit = Some(now);
                    GestureKind::Orbit {
                        delta: Vector::new(x, y),
                        begins,
                    }
                } else {
                    GestureKind::Pan {
                        delta: Vector::new(x, y),
                    }
                }
            }
        };
        out.push(self.gesture(kind, self.cursor, PointerKind::Mouse));
    }

    fn touch(&mut self, event: &touch::Event, now: Instant, out: &mut Vec<Gesture>) {
        match *event {
            touch::Event::FingerPressed { id, position } => {
                self.pending_tap = None;
                self.fingers.retain(|(f, _)| *f != id);
                self.fingers.push((id, position));
                self.finger_down(id, position, now, out);
            }
            touch::Event::FingerMoved { id, position } => {
                let Some(finger) = self.fingers.iter_mut().find(|(f, _)| *f == id) else {
                    return;
                };
                let delta = position - finger.1;
                finger.1 = position;
                if self.press.is_some_and(|p| p.finger == Some(id)) {
                    self.press_moved(position, delta, out);
                } else if let Some(two) = &mut self.two {
                    // Each finger reports its own move, so a frame is read once both did.
                    if two.moved.is_none() {
                        two.moved = Some(id);
                    } else {
                        two.moved = two.moved.filter(|f| *f == id);
                        self.two_moved(out);
                    }
                }
            }
            touch::Event::FingerLifted { id, position } => {
                if self.two.is_some_and(|t| t.moved.is_some()) {
                    self.two_moved(out);
                }
                self.fingers.retain(|(f, _)| *f != id);
                if let Some(press) = self.press.filter(|p| p.finger == Some(id)) {
                    self.press = None;
                    self.press_released(press, position, now, out);
                } else if self.fingers.len() < 2 {
                    if let Some(two) = self.two.take() {
                        if two.orbiting || two.zooming || two.rolling {
                            out.push(self.gesture(
                                GestureKind::DragEnd,
                                two.mid,
                                PointerKind::Touch,
                            ));
                        } else {
                            self.pending_tap = two.tap_since.map(|since| (since, two.mid));
                        }
                        self.lost = true;
                    }
                }
                if self.fingers.is_empty() {
                    if let Some((_, mid)) = self
                        .pending_tap
                        .take()
                        .filter(|(since, _)| now.duration_since(*since) < LONG_PRESS)
                    {
                        out.push(self.gesture(GestureKind::TwoFingerTap, mid, PointerKind::Touch));
                    }
                    self.lost = false;
                }
            }
            touch::Event::FingerLost { id, position } => {
                self.pending_tap = None;
                self.fingers.retain(|(f, _)| *f != id);
                if self.press.is_some_and(|p| p.finger == Some(id)) || self.two.is_some() {
                    self.press = None;
                    self.two = None;
                    self.lost = true;
                    out.push(self.gesture(GestureKind::Cancel, position, PointerKind::Touch));
                }
                if self.fingers.is_empty() {
                    self.lost = false;
                }
            }
        }
    }

    fn finger_down(
        &mut self,
        id: touch::Finger,
        position: Point,
        now: Instant,
        out: &mut Vec<Gesture>,
    ) {
        if self.lost {
            return;
        }
        match self.fingers.len() {
            1 if self.press.is_none() => {
                self.press = Some(Press::new(Held::Primary, Some(id), position));
                out.push(self.gesture(GestureKind::Hover, position, PointerKind::Touch));
            }
            2 if self.press.is_none_or(|p| p.finger.is_some()) => {
                let first = self.press.take();
                if first.is_some_and(|p| p.dragging) {
                    out.push(self.gesture(GestureKind::DragCancel, position, PointerKind::Touch));
                }
                let taps = first.is_none_or(|p| !p.dragging && !p.long);
                let (mid, distance, angle) = self.spread();
                self.two = Some(TwoFingers {
                    start_mid: mid,
                    start_distance: distance,
                    twist: 0.0,
                    mid,
                    distance,
                    angle,
                    orbiting: false,
                    zooming: false,
                    rolling: false,
                    moved: None,
                    tap_since: taps.then_some(now),
                });
            }
            _ => {
                if self.press.take().is_some() || self.two.take().is_some() {
                    out.push(self.gesture(GestureKind::Cancel, position, PointerKind::Touch));
                }
                self.lost = true;
            }
        }
    }

    /// Midpoint, distance and the screen angle between the first two fingers.
    fn spread(&self) -> (Point, f32, f32) {
        let (a, b) = (self.fingers[0].1, self.fingers[1].1);
        (
            Point::new(f32::midpoint(a.x, b.x), f32::midpoint(a.y, b.y)),
            a.distance(b).max(1.0),
            (b.y - a.y).atan2(b.x - a.x),
        )
    }

    fn two_moved(&mut self, out: &mut Vec<Gesture>) {
        let Some(mut two) = self.two else {
            return;
        };
        let (mid, distance, angle) = self.spread();
        let begins = !two.orbiting && two.start_mid.distance(mid) > ORBIT_DEAD_PX;
        two.orbiting |= begins;
        two.zooming |= (distance / two.start_distance - 1.0).abs() > PINCH_DEAD;
        // Screen y points down, so a counterclockwise twist lowers the angle.
        let twist = -((angle - two.angle + PI).rem_euclid(TAU) - PI);
        two.twist += twist;
        two.rolling |= two.twist.abs() > TWIST_DEAD;
        if two.orbiting {
            out.push(self.gesture(
                GestureKind::Orbit {
                    delta: mid - two.mid,
                    begins,
                },
                if begins { two.start_mid } else { mid },
                PointerKind::Touch,
            ));
        }
        if two.zooming {
            out.push(self.gesture(
                GestureKind::Zoom {
                    factor: two.distance / distance,
                },
                mid,
                PointerKind::Touch,
            ));
        }
        if two.rolling {
            out.push(self.gesture(GestureKind::Roll { angle: twist }, mid, PointerKind::Touch));
        }
        two.mid = mid;
        two.distance = distance;
        two.angle = angle;
        self.two = Some(two);
    }
}
