use icara::pointer::{Gesture, Tracker};
use iced::advanced::{mouse, Shell};
use iced::time::{Duration, Instant};
use iced::{touch, window, Event, Point, Rectangle, Size};

fn long_press(tracker: &mut Tracker, finger: u64, at: Point) -> Option<Gesture> {
    let bounds = Rectangle::new(Point::ORIGIN, Size::new(100.0, 40.0));
    let cursor = mouse::Cursor::Available(at);
    let id = touch::Finger(finger);
    let mut messages: Vec<()> = Vec::new();
    let mut update = |tracker: &mut Tracker, event: Event| {
        let mut shell = Shell::new(&mut messages);
        tracker.update(&event, cursor, bounds, (true, true), &mut shell)
    };
    update(
        tracker,
        Event::Touch(touch::Event::FingerPressed { id, position: at }),
    );
    let later = Instant::now() + Duration::from_millis(600);
    let gesture = update(
        tracker,
        Event::Window(window::Event::RedrawRequested(later)),
    );
    update(
        tracker,
        Event::Touch(touch::Event::FingerLifted { id, position: at }),
    );
    gesture
}

#[test]
fn a_second_long_press_in_the_same_spot_reports_again() {
    let mut tracker = Tracker::default();
    let at = Point::new(20.0, 10.0);
    assert_eq!(
        long_press(&mut tracker, 3, at),
        Some(Gesture::LongPress(at))
    );
    assert_eq!(
        long_press(&mut tracker, 3, at),
        Some(Gesture::LongPress(at))
    );
}
