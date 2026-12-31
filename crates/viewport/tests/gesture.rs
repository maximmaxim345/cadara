use iced::time::{Duration, Instant};
use iced::{mouse, touch, Point, Vector};
use viewport::gesture::{GestureKind, Recognizer, ScrollInput, DOUBLE_TAP};

/// Feeds `events` one after the other at `now`, returning the gesture kinds they make.
fn feed(recognizer: &mut Recognizer, now: Instant, events: &[iced::Event]) -> Vec<GestureKind> {
    events
        .iter()
        .flat_map(|e| recognizer.feed(e, mouse::Cursor::Unavailable, now))
        .map(|g| g.kind)
        .collect()
}

fn moved(x: f32, y: f32) -> iced::Event {
    iced::Event::Mouse(mouse::Event::CursorMoved {
        position: Point::new(x, y),
    })
}

fn pressed(button: mouse::Button) -> iced::Event {
    iced::Event::Mouse(mouse::Event::ButtonPressed(button))
}

fn released(button: mouse::Button) -> iced::Event {
    iced::Event::Mouse(mouse::Event::ButtonReleased(button))
}

fn finger(id: u64, x: f32, y: f32, phase: fn(touch::Finger, Point) -> touch::Event) -> iced::Event {
    iced::Event::Touch(phase(touch::Finger(id), Point::new(x, y)))
}

fn down(id: touch::Finger, position: Point) -> touch::Event {
    touch::Event::FingerPressed { id, position }
}

fn to(id: touch::Finger, position: Point) -> touch::Event {
    touch::Event::FingerMoved { id, position }
}

fn up(id: touch::Finger, position: Point) -> touch::Event {
    touch::Event::FingerLifted { id, position }
}

fn scroll(x: f32, y: f32) -> iced::Event {
    iced::Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x, y },
    })
}

fn modifiers(m: iced::keyboard::Modifiers) -> iced::Event {
    iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m))
}

#[test]
fn a_mouse_press_drags_only_past_four_pixels() {
    let mut r = Recognizer::default();
    let now = Instant::now();
    let left = mouse::Button::Left;
    let wiggle = feed(
        &mut r,
        now,
        &[
            moved(100.0, 100.0),
            pressed(left),
            moved(103.0, 101.0),
            released(left),
        ],
    );
    assert_eq!(wiggle, [GestureKind::Hover, GestureKind::Tap]);
    let drag = feed(
        &mut r,
        now + Duration::from_secs(1),
        &[
            pressed(left),
            moved(110.0, 100.0),
            moved(120.0, 100.0),
            released(left),
        ],
    );
    assert_eq!(
        drag,
        [
            GestureKind::DragStart {
                from: Point::new(103.0, 101.0)
            },
            GestureKind::Drag,
            GestureKind::DragEnd
        ]
    );
}

#[test]
fn a_mouse_press_held_long_and_released_within_the_slop_still_taps() {
    let mut r = Recognizer::default();
    let start = Instant::now();
    let left = mouse::Button::Left;
    let redraw = |at| iced::Event::Window(iced::window::Event::RedrawRequested(at));
    let mut kinds = feed(&mut r, start, &[moved(100.0, 100.0), pressed(left)]);
    for ms in (0..=1500).step_by(100) {
        let at = start + Duration::from_millis(ms);
        kinds.extend(feed(&mut r, at, &[redraw(at), moved(102.0, 101.0)]));
    }
    kinds.extend(feed(
        &mut r,
        start + Duration::from_millis(1500),
        &[moved(103.0, 101.0), released(left)],
    ));
    assert_eq!(
        kinds,
        [GestureKind::Hover, GestureKind::LongPress, GestureKind::Tap]
    );
}

#[test]
fn a_finger_taps_within_ten_pixels() {
    let mut r = Recognizer::default();
    let kinds = feed(
        &mut r,
        Instant::now(),
        &[
            finger(1, 100.0, 100.0, down),
            finger(1, 107.0, 100.0, to),
            finger(1, 107.0, 100.0, up),
        ],
    );
    assert_eq!(kinds, [GestureKind::Hover, GestureKind::Tap]);
}

#[test]
fn a_second_tap_nearby_and_soon_is_a_double_tap() {
    let mut r = Recognizer::default();
    let start = Instant::now();
    let tap = |r: &mut Recognizer, at: Instant, x: f32| {
        feed(r, at, &[finger(1, x, 100.0, down), finger(1, x, 100.0, up)])[1]
    };
    assert_eq!(tap(&mut r, start, 100.0), GestureKind::Tap);
    assert_eq!(
        tap(&mut r, start + Duration::from_millis(200), 104.0),
        GestureKind::DoubleTap {
            first: Point::new(100.0, 100.0)
        }
    );
    assert_eq!(
        tap(&mut r, start + Duration::from_millis(300), 104.0),
        GestureKind::Tap,
        "a double tap starts no new one"
    );
    assert_eq!(
        tap(&mut r, start + Duration::from_millis(400), 160.0),
        GestureKind::Tap,
        "too far from the last tap"
    );
    assert_eq!(
        tap(
            &mut r,
            start + Duration::from_millis(400) + DOUBLE_TAP * 2,
            160.0
        ),
        GestureKind::Tap,
        "too late after the last tap"
    );
}

#[test]
fn a_right_click_opens_the_pick_list_and_a_right_drag_orbits_from_the_press() {
    let mut r = Recognizer::default();
    let now = Instant::now();
    let right = mouse::Button::Right;
    let click = feed(
        &mut r,
        now,
        &[moved(50.0, 60.0), pressed(right), released(right)],
    );
    assert_eq!(click, [GestureKind::Hover, GestureKind::LongPress]);
    let gestures: Vec<_> = [pressed(right), moved(60.0, 60.0), released(right)]
        .iter()
        .flat_map(|e| r.feed(e, mouse::Cursor::Unavailable, now))
        .collect();
    assert_eq!(
        gestures[0].kind,
        GestureKind::Orbit {
            delta: Vector::new(10.0, 0.0),
            begins: true
        }
    );
    assert_eq!(gestures[0].position, Point::new(50.0, 60.0));
    assert_eq!(gestures[1].kind, GestureKind::DragEnd);
}

#[test]
fn two_fingers_orbit_with_their_midpoint_and_zoom_with_their_distance() {
    let mut r = Recognizer::default();
    let now = Instant::now();
    let mut events = vec![finger(1, 100.0, 100.0, down), finger(2, 200.0, 100.0, down)];
    for step in 1..=8u8 {
        let x = f32::from(step) * 10.0;
        events.extend([
            finger(1, 100.0 + x, 100.0, to),
            finger(2, 200.0 + x, 100.0, to),
        ]);
    }
    let swipe: Vec<_> = feed(&mut r, now, &events)
        .into_iter()
        .filter(|k| *k != GestureKind::Hover)
        .collect();
    assert!(
        swipe.iter().all(|k| matches!(k, GestureKind::Orbit { .. })),
        "a swipe never zooms: {swipe:?}"
    );
    assert!(matches!(swipe[0], GestureKind::Orbit { begins: true, .. }));
    let turned: f32 = swipe
        .iter()
        .map(|k| match k {
            GestureKind::Orbit { delta, .. } => delta.x,
            _ => 0.0,
        })
        .sum();
    assert!(
        (turned - 80.0).abs() < 1e-3,
        "orbits by the midpoint's travel: {turned}"
    );
    let mut r = Recognizer::default();
    let mut events = vec![finger(1, 100.0, 100.0, down), finger(2, 200.0, 100.0, down)];
    for step in 1..=10u8 {
        let x = f32::from(step) * 2.0;
        events.extend([
            finger(1, 100.0 - x, 100.0, to),
            finger(2, 200.0 + x, 100.0, to),
        ]);
    }
    let pinch: Vec<_> = feed(&mut r, now, &events)
        .into_iter()
        .filter(|k| *k != GestureKind::Hover)
        .collect();
    assert!(
        pinch
            .iter()
            .all(|k| matches!(k, GestureKind::Zoom { factor } if *factor < 1.0)),
        "spreading fingers zooms in and never orbits: {pinch:?}"
    );
    assert!(!pinch.is_empty());
}

#[test]
fn a_third_finger_cancels_until_every_finger_lifts() {
    let mut r = Recognizer::default();
    let kinds = feed(
        &mut r,
        Instant::now(),
        &[
            finger(1, 100.0, 100.0, down),
            finger(2, 200.0, 100.0, down),
            finger(1, 140.0, 100.0, to),
            finger(3, 300.0, 100.0, down),
            finger(1, 200.0, 100.0, to),
            finger(3, 300.0, 100.0, up),
            finger(2, 260.0, 100.0, to),
            finger(2, 260.0, 100.0, up),
            finger(1, 200.0, 100.0, up),
        ],
    );
    let cancel = kinds
        .iter()
        .position(|k| *k == GestureKind::Cancel)
        .expect("the third finger cancels");
    assert_eq!(
        cancel,
        kinds.len() - 1,
        "nothing after the cancel: {kinds:?}"
    );
}

#[test]
fn pixel_scrolls_zoom_until_a_plain_one_moves_along_both_axes_then_pan() {
    let mut r = Recognizer::default();
    let now = Instant::now();
    let wheel = feed(
        &mut r,
        now,
        &[
            scroll(0.0, 10.0),
            scroll(5.0, 0.0),
            modifiers(iced::keyboard::Modifiers::SHIFT),
            scroll(10.0, 2.0),
            modifiers(iced::keyboard::Modifiers::empty()),
            scroll(0.0, 10.0),
        ],
    );
    assert!(
        wheel.iter().all(|k| matches!(k, GestureKind::Zoom { .. })),
        "a tilt or shifted wheel still reads as a wheel: {wheel:?}"
    );
    let swipes = feed(&mut r, now, &[scroll(2.0, 10.0), scroll(0.0, 10.0)]);
    assert_eq!(
        swipes,
        [
            GestureKind::Pan {
                delta: Vector::new(2.0, 10.0)
            },
            GestureKind::Pan {
                delta: Vector::new(0.0, 10.0)
            }
        ]
    );
    let shifted = feed(
        &mut r,
        now,
        &[
            modifiers(iced::keyboard::Modifiers::SHIFT),
            scroll(0.0, 10.0),
        ],
    );
    assert!(matches!(
        shifted[..],
        [GestureKind::Orbit { begins: true, .. }]
    ));
    let pinch = feed(
        &mut r,
        now,
        &[
            modifiers(iced::keyboard::Modifiers::CTRL),
            scroll(0.0, 10.0),
        ],
    );
    assert!(matches!(pinch[..], [GestureKind::Zoom { .. }]));
    r.set_scroll_input(ScrollInput::MouseWheel, false);
    let wheel = feed(
        &mut r,
        now,
        &[
            modifiers(iced::keyboard::Modifiers::empty()),
            scroll(3.0, 10.0),
        ],
    );
    assert!(matches!(wheel[..], [GestureKind::Zoom { .. }]));
}

#[test]
fn a_large_pixel_wheel_scroll_zooms_by_wheel_lines() {
    let mut r = Recognizer::default();
    let now = Instant::now();
    let lines = |y| {
        iced::Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y },
        })
    };
    let line = feed(&mut r, now, &[lines(1.0)]);
    let notch = feed(&mut r, now, &[scroll(0.0, 120.0)]);
    assert_eq!(notch, line, "a browser wheel notch zooms like a native one");
    let three = feed(&mut r, now, &[lines(-3.0)]);
    let merged = feed(&mut r, now, &[scroll(0.0, -300.0)]);
    assert_eq!(merged, three, "merged notches zoom like as many lines");
}

#[test]
fn pixel_scrolls_move_by_logical_pixels() {
    let mut r = Recognizer::default();
    r.set_scroll_input(ScrollInput::Touchpad, false);
    r.set_scale_factor(2.0);
    let swipe = feed(&mut r, Instant::now(), &[scroll(8.0, 20.0)]);
    assert_eq!(
        swipe,
        [GestureKind::Pan {
            delta: Vector::new(4.0, 10.0)
        }]
    );
}

#[test]
fn a_larger_page_pans_with_the_fingers_and_zooms_as_far_as_the_usual_one() {
    let now = Instant::now();
    let kinds = |interface: f32, input, ctrl: bool| {
        let mut r = Recognizer::default();
        r.set_scroll_input(input, false);
        r.set_scale_factor(2.0);
        r.set_interface_scale(interface);
        if ctrl {
            let held = iced::keyboard::Modifiers::CTRL;
            let event = iced::keyboard::Event::ModifiersChanged(held);
            feed(&mut r, now, &[iced::Event::Keyboard(event)]);
        }
        // The page hands the scroll on in its own pixels.
        feed(&mut r, now, &[scroll(8.0 / interface, 40.0 / interface)])
    };
    let pan = |x, y| {
        [GestureKind::Pan {
            delta: Vector::new(x, y),
        }]
    };
    assert_eq!(kinds(1.0, ScrollInput::Touchpad, false), pan(4.0, 20.0));
    assert_eq!(kinds(2.0, ScrollInput::Touchpad, false), pan(2.0, 10.0));
    for (input, ctrl) in [
        (ScrollInput::Touchpad, true),
        (ScrollInput::MouseWheel, false),
    ] {
        assert_eq!(
            kinds(2.0, input, ctrl),
            kinds(1.0, input, ctrl),
            "{input:?}"
        );
    }
}

#[test]
fn the_first_wheel_zoom_back_in_a_view_uses_the_current_cursor() {
    let now = Instant::now();
    let mut r = Recognizer::default();
    feed(&mut r, now, &[moved(100.0, 200.0)]);
    let at = Point::new(700.0, 200.0);
    let wheel = iced::Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
    });
    let gestures = r.feed(&wheel, mouse::Cursor::Available(at), now);
    assert!(matches!(gestures[0].kind, GestureKind::Zoom { .. }));
    assert_eq!(gestures[0].position, at);
}

#[test]
fn the_pointer_rests_where_it_was_on_the_screen_when_the_page_grows() {
    let now = Instant::now();
    let mut r = Recognizer::default();
    r.set_interface_scale(1.0);
    feed(&mut r, now, &[moved(200.0, 100.0)]);
    r.set_interface_scale(2.0);
    let wheel = iced::Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
    });
    let zoomed = r.feed(&wheel, mouse::Cursor::Unavailable, now);
    assert_eq!(zoomed[0].position, Point::new(100.0, 50.0));

    feed(
        &mut r,
        now,
        &[pressed(mouse::Button::Middle), moved(120.0, 50.0)],
    );
    r.set_interface_scale(1.0);
    assert_eq!(
        feed(&mut r, now, &[moved(250.0, 100.0)]),
        [GestureKind::Pan {
            delta: Vector::new(10.0, 0.0)
        }]
    );
}

#[test]
fn a_second_finger_cancels_a_one_finger_drag_and_takes_over() {
    let mut r = Recognizer::default();
    let kinds = feed(
        &mut r,
        Instant::now(),
        &[
            finger(1, 100.0, 100.0, down),
            finger(1, 140.0, 100.0, to),
            finger(2, 300.0, 100.0, down),
            finger(1, 160.0, 100.0, to),
            finger(2, 320.0, 100.0, to),
        ],
    );
    assert!(
        !kinds.contains(&GestureKind::DragEnd),
        "the drag never ends where it would commit: {kinds:?}"
    );
    let cancel = kinds
        .iter()
        .position(|k| *k == GestureKind::DragCancel)
        .expect("the second finger cancels the drag");
    assert!(matches!(
        kinds[cancel + 1..],
        [GestureKind::Orbit { begins: true, .. }]
    ));
}

#[test]
fn two_fingers_lifting_soon_without_orbit_or_zoom_tap() {
    let now = Instant::now();
    let soon = now + Duration::from_millis(100);
    let two_down = [finger(1, 100.0, 100.0, down), finger(2, 200.0, 100.0, down)];
    let mut r = Recognizer::default();
    feed(&mut r, now, &two_down);
    let first = [finger(1, 100.0, 100.0, up)];
    let last = [finger(2, 200.0, 100.0, up)];
    assert!(feed(&mut r, soon, &first).is_empty());
    assert_eq!(feed(&mut r, soon, &last), [GestureKind::TwoFingerTap]);

    feed(&mut r, now, &two_down);
    assert!(feed(&mut r, soon, &first).is_empty());
    assert!(feed(&mut r, now + Duration::from_millis(600), &last).is_empty());

    feed(&mut r, now, &two_down);
    feed(&mut r, soon, &first);
    assert!(feed(
        &mut r,
        soon,
        &[finger(3, 100.0, 100.0, down), finger(3, 100.0, 100.0, up)]
    )
    .is_empty());
    assert!(feed(&mut r, soon, &last).is_empty());

    let mut r = Recognizer::default();
    feed(&mut r, now, &two_down);
    let orbited = feed(
        &mut r,
        soon,
        &[
            finger(1, 140.0, 100.0, to),
            finger(2, 240.0, 100.0, to),
            finger(1, 140.0, 100.0, up),
            finger(2, 240.0, 100.0, up),
        ],
    );
    assert!(!orbited.contains(&GestureKind::TwoFingerTap));
}

#[test]
fn two_fingers_twisting_past_the_dead_zone_roll_with_them_and_never_tap() {
    let now = Instant::now();
    let twisted = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [
            finger(1, 150.0 - 50.0 * cos, 100.0 + 50.0 * sin, to),
            finger(2, 150.0 + 50.0 * cos, 100.0 - 50.0 * sin, to),
        ]
    };
    let two_down = [finger(1, 100.0, 100.0, down), finger(2, 200.0, 100.0, down)];
    let lift = [finger(1, 100.0, 100.0, up), finger(2, 200.0, 100.0, up)];

    let mut r = Recognizer::default();
    feed(&mut r, now, &two_down);
    let wobble = feed(&mut r, now, &twisted(4.0));
    assert!(wobble.is_empty(), "a small twist rolls nothing: {wobble:?}");
    let tapped = feed(&mut r, now + Duration::from_millis(100), &lift);
    assert_eq!(tapped, vec![GestureKind::TwoFingerTap]);

    let mut r = Recognizer::default();
    feed(&mut r, now, &two_down);
    let mut gestures = Vec::new();
    for step in 1..=10u8 {
        gestures.extend(feed(&mut r, now, &twisted(f32::from(step) * 3.0)));
    }
    assert!(
        gestures
            .iter()
            .all(|k| matches!(k, GestureKind::Roll { angle } if *angle > 0.0)),
        "a counterclockwise twist only rolls counterclockwise: {gestures:?}"
    );
    let rolled: f32 = gestures
        .iter()
        .map(|k| match k {
            GestureKind::Roll { angle } => *angle,
            _ => 0.0,
        })
        .sum();
    assert!(
        (rolled - 24f32.to_radians()).abs() < 1e-3,
        "rolls by the twist past the dead zone: {}",
        rolled.to_degrees()
    );
    let lifted = feed(&mut r, now + Duration::from_millis(100), &lift);
    assert_eq!(lifted, vec![GestureKind::DragEnd]);
}
