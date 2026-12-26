//! Touch density: on after the first finger lifts, on a Compact or Phone window, or by the
//! setting, and the sizes it gives the controls.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use iced::touch::{Event, Finger};
use iced::Point;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn finger(shell: &mut ShellHarness, event: fn(Finger, Point) -> Event) {
    shell.event(&iced::Event::Touch(event(
        Finger(1),
        Point::new(400.0, 300.0),
    )));
}

fn press(id: Finger, position: Point) -> Event {
    Event::FingerPressed { id, position }
}

fn lift(id: Finger, position: Point) -> Event {
    Event::FingerLifted { id, position }
}

fn wide_shell() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell
}

#[test]
fn touch_density_waits_for_the_first_finger_to_lift() {
    let _serial = serial();
    let mut shell = wide_shell();
    assert!(
        !shell.touch_density(),
        "a wide window starts at mouse density"
    );

    finger(&mut shell, press);
    assert!(!shell.touch_density(), "the pressed control keeps its size");
    finger(&mut shell, lift);

    assert!(shell.touch_density());
}

#[test]
fn density_off_forgets_the_touches_until_the_next_finger() {
    let _serial = serial();
    let mut shell = wide_shell();
    finger(&mut shell, press);
    finger(&mut shell, lift);

    shell.density(false);
    assert!(!shell.touch_density(), "off forgets the touch");
    finger(&mut shell, press);
    finger(&mut shell, lift);

    assert!(shell.touch_density(), "the next finger turns it on again");
}

#[test]
fn the_setting_forces_touch_density_on_a_wide_window_and_is_kept() {
    let _serial = serial();
    let mut shell = wide_shell();

    shell.density(true);
    assert!(shell.touch_density());
    icara::density::set_forced(false);
    shell.restart();
    shell.resize(1280.0, 800.0);

    assert!(shell.touch_density(), "the setting is saved");
    shell.density(false);
    assert!(!shell.touch_density());
}

#[test]
fn a_phone_window_is_at_touch_density_without_a_finger() {
    let _serial = serial();
    let mut shell = wide_shell();

    shell.resize(390.0, 800.0);
    assert!(shell.touch_density());
    shell.resize(1280.0, 800.0);

    assert!(!shell.touch_density(), "a wide window again drops it");
}

#[test]
fn the_view_of_the_open_tab_follows_touch_density() {
    let _serial = serial();
    let mut shell = wide_shell();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    assert_eq!(shell.view_touch_density(), Some(false), "a wide window");

    finger(&mut shell, press);
    finger(&mut shell, lift);
    assert_eq!(
        shell.view_touch_density(),
        Some(true),
        "after the first finger"
    );
    shell.density(false);
    shell.resize(1280.0, 800.0);
    assert_eq!(shell.view_touch_density(), Some(false), "density off");
    shell.resize(390.0, 844.0);

    assert_eq!(shell.view_touch_density(), Some(true), "a phone window");
}

/// The `dump` line starting with `start`.
fn dump_line(harness: &WorkspaceHarness, start: &str) -> String {
    harness
        .dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line"))
}

/// Where the step's value box sits and whether it is typed into.
fn step_box(part: &WorkspaceHarness) -> (Point, bool) {
    let line = dump_line(part, "debug dump value box: at=(");
    let numbers: Vec<f32> = line["debug dump value box: at=(".len()..]
        .split([',', ')', ' '])
        .filter(|word| !word.is_empty())
        .take(2)
        .map(|word| word.parse().expect("a number"))
        .collect();
    (
        Point::new(numbers[0], numbers[1]),
        line.ends_with("editing=true"),
    )
}

/// A Part with an open Extrude dialog on a rectangle, its value box typed into.
fn extrude_typing() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.ui_msg("valuebox");
    part
}

/// Whether a press `below` px under the center of the box typed into lands on it.
fn box_reaches(part: &mut WorkspaceHarness, below: f32) -> bool {
    part.ui_msg("valuebox");
    let (at, editing) = step_box(part);
    assert!(editing, "the box is typed into");
    part.ui_click(Point::new(at.x, at.y + below));
    step_box(part).1
}

#[test]
fn touch_density_grows_the_dialog_field_and_keeps_the_value_box() {
    let _serial = serial();
    let mut shell = wide_shell();
    let mut part = extrude_typing();
    let dialog = part
        .ui_field("step-number-Depth")
        .expect("the dialog shows Depth");
    assert!((dialog.height - 19.6).abs() < 0.5, "mouse field {dialog:?}");
    assert!(box_reaches(&mut part, 13.0), "the box is 28 px tall");
    assert!(!box_reaches(&mut part, 15.0), "the box is 28 px tall");

    finger(&mut shell, press);
    finger(&mut shell, lift);

    let dialog = part
        .ui_field("step-number-Depth")
        .expect("the dialog shows Depth");
    assert!((dialog.height - 41.6).abs() < 0.5, "touch field {dialog:?}");
    assert!(box_reaches(&mut part, 13.0), "the box stays 28 px tall");
    assert!(!box_reaches(&mut part, 15.0), "the box stays 28 px tall");
}

#[test]
fn a_swipe_from_the_title_opens_no_menu_and_a_tap_does() {
    let _serial = serial();
    for (width, height) in [(390.0, 844.0), (820.0, 1180.0), (1280.0, 800.0)] {
        let mut shell = ShellHarness::new();
        shell.resize(width, height);
        shell.msg("newproject:Personal");
        shell.msg("newdoc");
        if width < 1000.0 {
            shell.msg("drawer");
        }
        let named = shell.texts_beside_card().into_iter();
        let mut named: Vec<Point> = named
            .filter_map(|(text, bounds)| (text == "Untitled 1").then(|| bounds.center()))
            .collect();
        named.sort_by(|a, b| a.y.total_cmp(&b.y));
        // A wide window has the tab of the same name above the title box.
        let title = named[usize::from(width > 1000.0)];

        shell.swipe(title, Point::new(title.x, title.y + 120.0));
        assert!(
            !shell.shows_text("Show in project"),
            "a swipe at {width} x {height}"
        );
        shell.tap_at(title);
        assert!(
            shell.shows_text("Show in project"),
            "a tap at {width} x {height}"
        );
    }
}

#[test]
fn a_shortened_panel_shows_two_finger_rows() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(844.0, 390.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for _ in 0..5 {
        shell.workspace_msg("add:datum");
        shell.workspace_msg("plane:xy");
        shell.workspace_msg("accept");
    }
    shell.msg("drawer");
    let top = |label: &str| shell.text_bounds(label).expect(label).y;

    let design = top("Parts") - top("Design");
    assert!((design - 190.0).abs() < 1.0, "Design is {design} px high");
    let rows = top("Datum 3") - top("Datum 2");
    assert!(rows >= icara::density::TOUCH_TARGET, "a row is {rows} px");
}
