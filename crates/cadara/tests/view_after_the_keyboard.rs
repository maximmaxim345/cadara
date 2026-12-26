//! The view once a phone's keyboard gives the window its height back (`docs/specs/framing.md`).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::touch::{Event, Finger};
use iced::{Point, Rectangle};

const PHONE: [f32; 2] = [390.0, 844.0];
/// The window above an open keyboard.
const ABOVE_KEYBOARD: [f32; 2] = [390.0, 508.0];

/// Whether the value is typed on the keyboard of the phone, which lowers the window meanwhile.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keyboard {
    OnScreen,
    Attached,
}

fn resize(shell: &mut ShellHarness, [width, height]: [f32; 2]) {
    shell.resize(width, height);
    shell.settle_page();
}

fn sketching() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(PHONE[0], PHONE[1]);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.settle_page();
    for name in ["add:sketch", "plane:xy", "tool:rect"] {
        shell.workspace_msg(name);
        shell.settle_page();
    }
    shell
}

/// A plate with Extrude open and its Depth focused by a tap.
fn extruding() -> ShellHarness {
    let mut shell = sketching();
    for (x, y) in [(-30.0, -15.0), (30.0, 15.0)] {
        let at = shell.sketch_point(x, y);
        shell.page_tap(at);
    }
    for name in ["finish", "add:extrude"] {
        shell.workspace_msg(name);
        shell.settle_page();
    }
    let depth = shell
        .text_bounds("Depth")
        .expect("Extrude asks for a depth");
    shell.page_tap(Point::new(300.0, depth.center_y()));
    shell
}

/// The keyboard comes up, `keys` are pressed and it goes away again.
fn type_with(shell: &mut ShellHarness, keyboard: Keyboard, keys: &[&str]) {
    if keyboard == Keyboard::OnScreen {
        resize(shell, ABOVE_KEYBOARD);
    }
    for key in keys {
        shell.page_key(key);
    }
    if keyboard == Keyboard::OnScreen {
        resize(shell, PHONE);
    }
}

fn scene(shell: &ShellHarness) -> Rectangle {
    shell.scene_on_screen().expect("the plate is drawn")
}

/// Drags one finger over the view, which moves it.
fn pan(shell: &mut ShellHarness) {
    let id = Finger(1);
    let position = Point::new(30.0, 150.0);
    shell.page_event(&iced::Event::Touch(Event::FingerPressed { id, position }));
    for step in 1..=5_u8 {
        let position = Point::new(12.0f32.mul_add(f32::from(step), 30.0), 150.0);
        shell.page_event(&iced::Event::Touch(Event::FingerMoved { id, position }));
    }
    let position = Point::new(90.0, 150.0);
    shell.page_event(&iced::Event::Touch(Event::FingerLifted { id, position }));
    shell.settle_page();
}

#[track_caller]
fn assert_same_place(a: Rectangle, b: Rectangle) {
    for (a, b) in [
        (a.x, b.x),
        (a.y, b.y),
        (a.width, b.width),
        (a.height, b.height),
    ] {
        assert!((a - b).abs() < 1.0, "{a} instead of {b}");
    }
}

#[test]
fn a_depth_typed_on_the_keyboard_leaves_the_part_where_one_typed_without_it_does() {
    let mut without = extruding();
    type_with(&mut without, Keyboard::Attached, &["4", "Enter"]);
    let mut shell = extruding();
    type_with(&mut shell, Keyboard::OnScreen, &["4", "Enter"]);
    assert_same_place(scene(&shell), scene(&without));
}

#[test]
fn a_rectangle_typed_on_the_keyboard_is_as_large_as_one_typed_without_it() {
    let [with, without] = [Keyboard::OnScreen, Keyboard::Attached].map(|keyboard| {
        let mut shell = sketching();
        shell.page_tap(Point::new(150.0, 330.0));
        let keys = ["6", "0", "Tab", "3", "0", "Enter"];
        type_with(&mut shell, keyboard, &keys);
        let [a, b] = [(0.0, 0.0), (60.0, 30.0)].map(|(x, y)| shell.sketch_point(x, y));
        Rectangle::new(a, iced::Size::new(b.x - a.x, a.y - b.y))
    });
    assert!(with.width > 150.0, "{with:?}");
    assert_same_place(with, without);
}

#[test]
fn a_keyboard_that_comes_and_goes_moves_nothing() {
    let mut shell = extruding();
    let before = shell.camera();
    type_with(&mut shell, Keyboard::OnScreen, &[]);
    assert_eq!(shell.camera(), before);
}

#[test]
fn a_view_moved_while_the_keyboard_was_open_stays() {
    let mut shell = extruding();
    resize(&mut shell, ABOVE_KEYBOARD);
    shell.page_key("4");
    shell.page_key("Enter");
    let framed = shell.camera().expect("the view has a camera");
    pan(&mut shell);
    let panned = shell.camera().expect("the view has a camera");
    assert!(
        panned.target.distance(framed.target) > 1.0,
        "the drag moved it"
    );

    resize(&mut shell, PHONE);

    let after = shell.camera().expect("the view has a camera");
    assert_eq!(
        (after.target, after.yaw, after.pitch),
        (panned.target, panned.yaw, panned.pitch)
    );
}

#[test]
fn a_phone_turned_on_its_side_with_the_keyboard_open_does_not_go_back() {
    let mut shell = extruding();
    resize(&mut shell, ABOVE_KEYBOARD);
    shell.page_key("4");
    shell.page_key("Enter");
    resize(&mut shell, [844.0, 390.0]);
    let kept = shell.camera();
    // Its bars going away change the height by less than a keyboard.
    resize(&mut shell, [844.0, 440.0]);
    assert_eq!(
        shell.camera().map(|camera| camera.target),
        kept.map(|camera| camera.target)
    );
}
