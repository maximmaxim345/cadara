//! Reaching the parts of an Assembly from the view: a double click edits a part in place and a
//! right click or a held press opens its menu (`docs/specs/edit-in-place.md` section 1).
//!
//! The gestures go through the window's widgets, with the 2 px a touchpad slips. The pair of
//! `tests/data/edit-in-place` is described in `edit_in_place.rs`.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use iced::mouse::{self, Button};
use iced::{touch, Event, Point, Vector};
use project::DataId;
use std::sync::{Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

const WIDE: (f32, f32) = (1440.0, 900.0);
const PHONE: (f32, f32) = (390.0, 844.0);

/// On the top of the grounded plate of the pair, away from its holes and the turned plate.
const FIRST: [f64; 3] = [-20.0, 0.0, 8.0];
/// On the top of the turned plate.
const SECOND: [f64; 3] = [50.0, 25.0, 12.0];

/// The shell showing the Assembly of the pair of plates in a window of `size`.
fn pair(size: (f32, f32)) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(size.0, size.1);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle_page();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

/// The shell showing the document `index` of the example project.
fn example(size: (f32, f32), index: usize) -> ShellHarness {
    let mut shell = ShellHarness::first_launch();
    shell.resize(size.0, size.1);
    let project = shell.project_index("Examples");
    shell.msg(&format!("openproject:{project}"));
    shell.msg(&format!("opendoc:{index}"));
    shell.settle_page();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

/// The instances the Assembly on screen places, each with the data it places.
fn placed(shell: &ShellHarness) -> Vec<(Uuid, DataId)> {
    let view = shell.project_view().expect("a tab is on screen");
    let assembly = shell.tab_data().expect("a tab is on screen");
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly)
        .expect("the tab shows an Assembly");
    let instances = data.persistent.instances().iter();
    instances.map(|i| (i.id, i.source)).collect()
}

fn send(shell: &mut ShellHarness, event: mouse::Event) {
    shell.page_event(&Event::Mouse(event));
}

/// Presses `button` at `at` and releases it after the pointer slipped 2 px.
fn click(shell: &mut ShellHarness, button: Button, at: Point) {
    send(shell, mouse::Event::CursorMoved { position: at });
    send(shell, mouse::Event::ButtonPressed(button));
    let position = at + Vector::new(2.0, 1.0);
    send(shell, mouse::Event::CursorMoved { position });
    send(shell, mouse::Event::ButtonReleased(button));
}

/// Runs `twice`, which clicks or taps twice, again while a busy machine took longer for it than a
/// double click lasts.
fn in_time(shell: &mut ShellHarness, twice: impl Fn(&mut ShellHarness)) {
    for _ in 0..5 {
        let start = std::time::Instant::now();
        twice(shell);
        let took = start.elapsed();
        shell.settle_page();
        if took < viewport::gesture::DOUBLE_TAP {
            return;
        }
        std::thread::sleep(viewport::gesture::DOUBLE_TAP);
    }
}

fn double_click(shell: &mut ShellHarness, at: Point) {
    in_time(shell, |shell| {
        click(shell, Button::Left, at);
        click(shell, Button::Left, at);
    });
}

fn right_click(shell: &mut ShellHarness, at: Point) {
    click(shell, Button::Right, at);
    shell.settle_page();
}

const FINGER: touch::Finger = touch::Finger(1);

fn finger(shell: &mut ShellHarness, event: touch::Event) {
    shell.page_event(&Event::Touch(event));
}

fn double_tap(shell: &mut ShellHarness, at: Point) {
    let (id, position) = (FINGER, at + Vector::new(1.0, 2.0));
    let tap = [
        touch::Event::FingerPressed { id, position: at },
        touch::Event::FingerMoved { id, position },
        touch::Event::FingerLifted { id, position },
    ];
    in_time(shell, |shell| {
        for event in tap.iter().chain(&tap) {
            finger(shell, *event);
        }
    });
}

/// Sends the view alone `presses`, each a press and its release at a point, 60 ms apart. The lamp
/// keeps a debug build busy for longer than a double click lasts, so the clock can't time them.
fn paced(shell: &mut ShellHarness, presses: [[Event; 2]; 2], at: Point) {
    let start = iced::time::Instant::now();
    for (step, event) in (0..).zip(presses.iter().flatten()) {
        let now = start + step * std::time::Duration::from_millis(60);
        shell.view_event_at(event, at, now);
    }
}

fn double_click_view(shell: &mut ShellHarness, at: Point) {
    double_click_says(shell, at);
}

/// Double clicks in the view and returns the notice it brings, read before the lamp settles, which
/// takes a busy machine longer than a notice stays.
fn double_click_says(shell: &mut ShellHarness, at: Point) -> Option<String> {
    let moved = Event::Mouse(mouse::Event::CursorMoved { position: at });
    shell.view_event(&moved, at);
    let click = [mouse::Event::ButtonPressed, mouse::Event::ButtonReleased]
        .map(|event| Event::Mouse(event(Button::Left)));
    paced(shell, [click.clone(), click], at);
    let says = shell.notice();
    shell.settle_page();
    says
}

fn double_tap_view(shell: &mut ShellHarness, at: Point) {
    let tap = |position| {
        let id = FINGER;
        [
            Event::Touch(touch::Event::FingerPressed { id, position }),
            Event::Touch(touch::Event::FingerLifted { id, position }),
        ]
    };
    paced(shell, [tap(at), tap(at + Vector::new(1.0, 2.0))], at);
    shell.settle_page();
}

/// Lets the time of a long press pass while something is pressed.
fn hold_on(shell: &mut ShellHarness) {
    let now = iced::time::Instant::now();
    for at in [now, now + 2 * icara::pointer::LONG_PRESS] {
        let frame = iced::window::Event::RedrawRequested(at);
        shell.page_event(&Event::Window(frame));
    }
    shell.settle_page();
}

/// Holds a finger on `at` until the menu opens and leaves it there.
fn hold(shell: &mut ShellHarness, at: Point) {
    let (id, position) = (FINGER, at);
    finger(shell, touch::Event::FingerPressed { id, position });
    hold_on(shell);
}

fn lift(shell: &mut ShellHarness, position: Point) {
    finger(
        shell,
        touch::Event::FingerLifted {
            id: FINGER,
            position,
        },
    );
    shell.settle_page();
}

fn dumped(shell: &ShellHarness, start: &str) -> Option<String> {
    let start = format!("debug dump {start}: ");
    let mut lines = shell.dump().into_iter();
    lines.find_map(|line| line.strip_prefix(&start).map(str::to_owned))
}

/// The entries of the open menu of a part.
fn menu(shell: &ShellHarness) -> Option<String> {
    dumped(shell, "part menu")
}

fn lists(shell: &ShellHarness) -> Option<String> {
    dumped(shell, "pick list")
}

/// The middle of `text` in the open menu, which lies above a row or a tile of the same name.
fn middle(shell: &mut ShellHarness, text: &str) -> Point {
    let texts = shell.texts_beside_card();
    let entry = texts.iter().rev().find(|(shown, _)| shown == text);
    entry.unwrap_or_else(|| panic!("{text} shows")).1.center()
}

/// Clicks or taps the entry `text` of the open menu.
fn choose(shell: &mut ShellHarness, text: &str) {
    let at = middle(shell, text);
    shell.click_at(at);
    shell.settle_page();
}

fn edited(shell: &ShellHarness) -> Option<Uuid> {
    shell.in_place().map(|place| place.instance)
}

#[test]
fn a_double_click_on_a_part_edits_it_in_place_and_keeps_the_camera() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let second = placed(&shell)[1].0;
    let at = shell.on_screen(SECOND);
    let camera = shell.camera();
    double_click(&mut shell, at);
    assert_eq!(edited(&shell), Some(second));
    assert_eq!(shell.tab_kind(), Some("Part"));
    shell.msg("backtohost");
    shell.settle_page();
    assert_eq!(shell.camera(), camera, "Back shows what was there before");
}

#[test]
fn a_double_tap_on_a_part_edits_it_in_place() {
    let _serial = serial();
    let mut shell = pair(PHONE);
    let first = placed(&shell)[0].0;
    let at = shell.on_screen(FIRST);
    double_tap(&mut shell, at);
    assert_eq!(edited(&shell), Some(first));
}

#[test]
fn a_double_click_goes_through_the_lock_mark_the_first_one_shows() {
    let _serial = serial();
    for size in [WIDE, PHONE] {
        let mut shell = pair(size);
        let first = placed(&shell)[0].0;
        // The mark lies over the middle of a grounded part, on a phone near the edge of the other.
        let at = shell.on_screen([-6.0, -6.0, 8.0]);
        if size == WIDE {
            double_click(&mut shell, at);
        } else {
            double_tap(&mut shell, at);
        }
        assert_eq!(edited(&shell), Some(first), "{size:?}");
    }
}

/// Clicks the view alone at each of `at` without a slip, 60 ms between the events.
fn double_click_exactly(shell: &mut ShellHarness, at: [Point; 2]) {
    let mut now = iced::time::Instant::now();
    for position in at {
        for event in [
            mouse::Event::CursorMoved { position },
            mouse::Event::ButtonPressed(Button::Left),
            mouse::Event::ButtonReleased(Button::Left),
        ] {
            shell.view_event_at(&Event::Mouse(event), position, now);
            now += std::time::Duration::from_millis(60);
        }
    }
    shell.settle_page();
}

/// The part in the first pair of quotes of `text`.
fn named(text: &str) -> String {
    text.split('"').nth(1).expect("a name").to_owned()
}

#[test]
fn a_click_a_double_click_and_the_menu_take_the_same_part_at_an_edge() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let parts = placed(&shell);
    let names = [("Untitled 1", parts[0].0), ("Untitled 1 (2)", parts[1].0)];
    let (mut inside, mut outside) = (shell.on_screen(SECOND), shell.on_screen(FIRST));
    let part_at = |shell: &mut ShellHarness, at| {
        right_click(shell, at);
        let part = named(&menu(shell).expect("the menu opens"));
        let others = lists(shell).expect("the menu holds the list");
        shell.ui_key("Escape");
        (part, others)
    };
    // Where the turned plate, whose edge runs over the grounded one, stops being the one taken.
    while inside.distance(outside) > 2.0 {
        let between = inside + (outside - inside) * 0.5;
        if part_at(&mut shell, between).0 == names[1].0 {
            inside = between;
        } else {
            outside = between;
        }
    }
    let away = (outside - inside) * (1.0 / inside.distance(outside));
    let (_, others) = part_at(&mut shell, inside);
    assert!(
        others.contains("Edge of Untitled 1 (2)") && others.contains("Face of Untitled 1\""),
        "the edge of one lies before the face of the other: {others}"
    );
    let takes = |shell: &mut ShellHarness, presses, at| {
        let part = part_at(shell, at).0;
        double_click_exactly(shell, presses);
        let instance = names.iter().find(|(name, _)| *name == part).map(|n| n.1);
        assert_eq!(edited(shell), instance, "{part} at {at:?}");
        shell.msg("backtohost");
        shell.settle_page();
        let bar = dumped(shell, "suggestions").expect("the first click selected");
        assert_eq!(named(&bar), part, "{at:?}");
        shell.ui_key("Escape");
    };
    for beside in [-16.0, -8.0, -4.0, 0.0, 4.0, 8.0] {
        let at = inside + away * beside;
        takes(&mut shell, [at, at], at);
    }
    // The second click slipped onto the other part.
    takes(&mut shell, [inside, outside], inside);
    takes(&mut shell, [outside, inside], outside);
}

#[test]
fn a_double_click_that_adds_to_the_selection_edits_nothing() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let at = shell.on_screen(SECOND);
    let held = iced::keyboard::Modifiers::SHIFT;
    let shift = iced::keyboard::Event::ModifiersChanged(held);
    shell.page_event(&Event::Keyboard(shift));
    double_click(&mut shell, at);
    assert_eq!(edited(&shell), None);
}

#[test]
fn a_double_click_beside_the_parts_still_fits() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    shell.wheel_view(Point::new(700.0, 450.0), -3.0);
    let camera = shell.camera();
    let beside = shell.on_screen([200.0, 0.0, 0.0]);
    double_click(&mut shell, beside);
    assert_eq!(edited(&shell), None);
    assert_ne!(shell.camera(), camera, "the view fits");
}

#[test]
fn a_drag_after_a_click_edits_nothing() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let at = shell.on_screen(FIRST);
    click(&mut shell, Button::Left, at);
    send(&mut shell, mouse::Event::ButtonPressed(Button::Left));
    for step in 1..=6_u8 {
        let position = at + Vector::new(f32::from(step) * 4.0, 0.0);
        send(&mut shell, mouse::Event::CursorMoved { position });
    }
    send(&mut shell, mouse::Event::ButtonReleased(Button::Left));
    shell.settle_page();
    assert_eq!(edited(&shell), None);
    assert_eq!(menu(&shell), None);
}

#[test]
fn a_right_drag_from_a_part_opens_no_menu() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let at = shell.on_screen(FIRST);
    send(&mut shell, mouse::Event::CursorMoved { position: at });
    send(&mut shell, mouse::Event::ButtonPressed(Button::Right));
    for step in 1..=6_u8 {
        let position = at + Vector::new(f32::from(step) * 4.0, 0.0);
        send(&mut shell, mouse::Event::CursorMoved { position });
    }
    send(&mut shell, mouse::Event::ButtonReleased(Button::Right));
    shell.settle_page();
    assert_eq!((menu(&shell), lists(&shell)), (None, None));
}

#[test]
fn a_right_click_on_a_part_opens_its_menu_with_editing_first() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let second = placed(&shell)[1].0;
    let at = shell.on_screen(SECOND);
    right_click(&mut shell, at);
    let entries = menu(&shell).expect("the menu opens");
    assert!(
        entries.starts_with(r#"["Untitled 1 (2)", "Edit in place", "Open", "#),
        "{entries}"
    );
    assert!(entries.ends_with(r#""Select other"]"#), "{entries}");
    choose(&mut shell, "Edit in place");
    assert_eq!(edited(&shell), Some(second));
}

#[test]
fn the_menu_opens_the_part_and_lists_what_lies_behind() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let at = shell.on_screen(SECOND);
    right_click(&mut shell, at);
    choose(&mut shell, "Select other");
    let face = "Face of Untitled 1 (2)";
    assert!(shell.shows_text(face), "{:?}", shell.texts());
    choose(&mut shell, face);
    assert_eq!(menu(&shell), None, "choosing closes the menu");
    let chosen = dumped(&shell, "suggestions").expect("the bar shows");
    assert!(
        chosen.starts_with(r#"selection=Some("Untitled 1 (2)")"#),
        "{chosen}"
    );
    let whole = dumped(&shell, "manipulator").expect("the view is dumped");
    assert!(whole.contains(" selected=[] "), "only its face: {whole}");

    right_click(&mut shell, at);
    choose(&mut shell, "Open");
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert_eq!(edited(&shell), None, "its own tab, not in place");
}

#[test]
fn the_arrow_keys_and_enter_take_an_entry_of_the_menu() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let second = placed(&shell)[1].0;
    let at = shell.on_screen(SECOND);
    right_click(&mut shell, at);
    shell.ui_key("ArrowDown");
    assert_eq!(shell.ui_ring().as_deref(), Some("Edit in place"));
    shell.ui_key("ArrowUp");
    assert_eq!(shell.ui_ring().as_deref(), Some("Select other"));
    shell.ui_key("ArrowDown");
    shell.ui_key("Enter");
    shell.settle_page();
    assert_eq!(edited(&shell), Some(second));
}

#[test]
fn a_right_click_on_the_arrows_of_a_selected_part_opens_its_menu() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let at = shell.on_screen(SECOND);
    click(&mut shell, Button::Left, at);
    shell.settle_page();
    // The arrows of Move start in the middle of the part.
    let on_arrow = shell.on_screen([50.0, 20.0, 10.0]) + Vector::new(20.0, 0.0);
    right_click(&mut shell, on_arrow);
    assert!(menu(&shell).is_some());
}

#[test]
fn a_held_finger_opens_the_menu_and_leaves_it_open_when_it_lifts() {
    let _serial = serial();
    let mut shell = pair(PHONE);
    let first = placed(&shell)[0].0;
    let at = shell.on_screen(FIRST);
    hold(&mut shell, at);
    assert!(menu(&shell).is_some());
    lift(&mut shell, at);
    assert!(menu(&shell).is_some(), "a lift in place runs nothing");
    let entry = middle(&mut shell, "Edit in place");
    shell.tap_at(entry);
    shell.settle_page();
    assert_eq!(edited(&shell), Some(first));
}

#[test]
fn a_held_finger_that_slides_to_an_entry_runs_it() {
    let _serial = serial();
    let mut shell = pair(PHONE);
    let first = placed(&shell)[0].0;
    let at = shell.on_screen(FIRST);
    hold(&mut shell, at);
    let entry = middle(&mut shell, "Edit in place");
    for step in 1..=10_u8 {
        let (id, position) = (FINGER, at + (entry - at) * (f32::from(step) / 10.0));
        finger(&mut shell, touch::Event::FingerMoved { id, position });
        shell.settle_page();
    }
    lift(&mut shell, entry);
    assert_eq!(edited(&shell), Some(first));
}

#[test]
fn a_held_press_that_leaves_a_submenu_runs_nothing() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let at = shell.on_screen(SECOND);
    let to = |shell: &mut ShellHarness, position| {
        send(shell, mouse::Event::CursorMoved { position });
        shell.settle_page();
    };
    for leaves in [true, false] {
        send(&mut shell, mouse::Event::CursorMoved { position: at });
        send(&mut shell, mouse::Event::ButtonPressed(Button::Left));
        hold_on(&mut shell);
        for entry in ["Select other", "Face of Untitled 1 (2)"] {
            let entry = middle(&mut shell, entry);
            to(&mut shell, entry);
        }
        if leaves {
            to(&mut shell, at - Vector::new(100.0, 0.0));
        }
        send(&mut shell, mouse::Event::ButtonReleased(Button::Left));
        shell.settle_page();
        let bar = dumped(&shell, "suggestions").expect("the bar shows");
        assert_eq!(bar.contains("Untitled 1 (2)"), !leaves, "{bar}");
        assert_eq!(
            menu(&shell).is_some(),
            leaves,
            "a release beside it runs nothing"
        );
        shell.ui_key("Escape");
    }
}

#[test]
fn the_menu_closes_when_someone_else_deletes_the_part() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let second = placed(&shell)[1].0;
    let at = shell.on_screen(SECOND);
    right_click(&mut shell, at);
    assert!(menu(&shell).is_some());
    let assembly = shell.tab_data().expect("a tab is on screen");
    shell.change_assembly(assembly, AssemblyTransaction::RemoveInstance(second));
    shell.settle_page();
    assert_eq!((menu(&shell), lists(&shell)), (None, None));
}

#[test]
fn the_menu_hides_the_part_and_shows_it_again() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let at = shell.on_screen(SECOND);
    right_click(&mut shell, at);
    let entries = menu(&shell).expect("the menu opens");
    assert!(
        entries.contains(r#""Edit in place", "Open", "Hide", "#),
        "{entries}"
    );
    choose(&mut shell, "Hide");
    right_click(&mut shell, at);
    let under = menu(&shell);
    assert!(
        !under.is_some_and(|entries| entries.contains("Untitled 1 (2)")),
        "it no longer lies there"
    );
}

#[test]
fn a_field_that_picks_keeps_two_clicks_and_the_pick_list_alone() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let at = shell.on_screen(SECOND);
    for (tool, lists_there) in [("insertsrc:0", true), ("measure", true), ("pattern", false)] {
        shell.driver_msg(tool);
        shell.settle_page();
        double_click(&mut shell, at);
        assert_eq!(edited(&shell), None, "{tool}");
        right_click(&mut shell, at);
        assert_eq!(lists(&shell).is_some(), lists_there, "{tool}");
        assert_eq!(menu(&shell), None, "{tool}");
        for _ in 0..3 {
            shell.ui_key("Escape");
        }
        shell.settle_page();
    }
}

#[test]
fn a_copy_of_a_pattern_leads_to_its_original() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    let first = placed(&shell)[0].0;
    for message in [
        "part:0",
        "pattern",
        "ptype:linear",
        "paxis:y",
        "value:count=2",
        "value:spacing=-60",
        "accept",
        "fit",
    ] {
        shell.workspace_msg(message);
        shell.settle_page();
    }
    let copy = shell.on_screen([-20.0, -60.0, 8.0]);
    right_click(&mut shell, copy);
    let entries = menu(&shell).expect("the menu opens");
    assert!(
        entries.starts_with(r#"["Untitled 1 #2", "Edit in place", "Open", "#),
        "{entries}"
    );
    assert!(shell.shows_text("Edits the original, Untitled 1"));
    shell.ui_key("Escape");
    assert_eq!(menu(&shell), None);

    let copy = shell.on_screen([-20.0, -60.0, 8.0]);
    double_click(&mut shell, copy);
    assert_eq!(edited(&shell), Some(first));
    let notice = shell.notice().expect("it says which part is edited");
    assert!(notice.contains("Untitled 1 #2"), "{notice}");
}

#[test]
fn who_may_only_view_opens_a_part_and_edits_none() {
    let _serial = serial();
    let mut shell = pair(WIDE);
    shell.set_access(project::Access::View);
    let at = shell.on_screen(SECOND);
    double_click(&mut shell, at);
    assert_eq!(edited(&shell), None);
    assert!(shell.notice().is_some(), "it says why");
    right_click(&mut shell, at);
    let entries = menu(&shell).expect("the menu opens");
    assert!(
        entries.contains(r#""Edit in place (greyed)", "Open", "#),
        "{entries}"
    );
    choose(&mut shell, "Open");
    assert_eq!(shell.tab_kind(), Some("Part"));
}

#[test]
fn rename_from_the_view_shows_the_field_on_a_phone() {
    let _serial = serial();
    let mut shell = pair(PHONE);
    let at = shell.on_screen(FIRST);
    hold(&mut shell, at);
    lift(&mut shell, at);
    let fields = shell.field_count();
    choose(&mut shell, "Rename");
    assert!(shell.panels_shown(), "the drawer with the row opens");
    assert_eq!(shell.field_count(), fields + 1);
}

/// The Desk lamp among the documents of the example, by name.
const LAMP: usize = 5;

/// Whether the menu with `entries` is of a part of the Pedestal.
fn in_pedestal(entries: &str) -> bool {
    entries.ends_with(r#""Pedestal", "Select other"]"#)
}

/// Edits a part of the lamp's Pedestal in place in a window of `size` with one `gesture`.
fn reach_a_part_of_the_pedestal(size: (f32, f32), gesture: fn(&mut ShellHarness, Point)) {
    let mut shell = example(size, LAMP);
    let lamp = shell.tab_data().expect("a tab is on screen");
    let pedestal = lamp_pedestal(&shell);
    let at = find(&mut shell, in_pedestal);
    let camera = shell.camera();
    gesture(&mut shell, at);
    assert_eq!(shell.tab_kind(), Some("Part"));
    let place = shell.in_place().expect("a part is edited in place");
    assert_eq!((place.around, place.host), (lamp, pedestal));
    assert_eq!(place.way.len(), 2);
    assert!(shell.shows_text("‹ Back to Desk lamp") || shell.shows_text("‹ Desk lamp"));
    shell.msg("backtohost");
    shell.settle_page();
    assert_eq!(shell.tab_data(), Some(lamp));
    assert_eq!(shell.camera(), camera);
}

#[test]
fn a_double_click_edits_a_part_of_a_sub_assembly_of_the_lamp() {
    let _serial = serial();
    reach_a_part_of_the_pedestal(WIDE, double_click_view);
}

#[test]
fn a_double_tap_edits_a_part_of_a_sub_assembly_of_the_lamp() {
    let _serial = serial();
    reach_a_part_of_the_pedestal(PHONE, double_tap_view);
}

#[test]
fn the_menu_of_a_part_of_the_lamp_s_pedestal_edits_it_in_place() {
    let _serial = serial();
    let mut shell = example(WIDE, LAMP);
    let at = find(&mut shell, in_pedestal);
    right_click(&mut shell, at);
    choose(&mut shell, "Edit in place");
    let place = shell.in_place().expect("a part is edited in place");
    assert_eq!(place.way.len(), 2);
}

#[test]
fn who_may_only_view_edits_no_part_of_the_lamp_s_pedestal() {
    let _serial = serial();
    let mut shell = example(WIDE, LAMP);
    shell.set_access(project::Access::View);
    let lamp = shell.tab_data();
    let at = find(&mut shell, in_pedestal);
    let says = double_click_says(&mut shell, at);
    let why = "You have view only access to this project.";
    assert_eq!(says.as_deref(), Some(why));
    assert_eq!((shell.tab_data(), edited(&shell)), (lamp, None));
    right_click(&mut shell, at);
    let entries = menu(&shell).expect("the menu opens");
    assert!(
        entries.contains(r#""Edit in place (greyed)", "Open", "Open Pedestal", "#),
        "{entries}"
    );
}

#[test]
fn a_part_of_the_lamp_s_pedestal_selected_by_its_row_offers_to_edit_it() {
    let _serial = serial();
    let mut shell = example(WIDE, LAMP);
    let pedestal = placed_in_order(&shell, "Pedestal");
    shell.workspace_msg(&format!("inside:{pedestal}/0"));
    shell.settle_page();
    let selected = dumped(&shell, "suggestions").expect("a part is selected");
    assert!(
        selected.contains("in Pedestal") && selected.contains("Edit in place"),
        "{selected}"
    );
    shell.click_text("Edit in place");
    shell.settle_page();
    let place = shell.in_place().expect("a part is edited in place");
    assert_eq!(place.way.len(), 2);
}

#[test]
fn a_part_of_a_copy_of_the_pedestal_edits_the_part_of_the_original() {
    let _serial = serial();
    let mut shell = example(WIDE, LAMP);
    let pedestal = placed_in_order(&shell, "Pedestal");
    let original = placed(&shell)[pedestal].0;
    for message in [
        &format!("part:{pedestal}"),
        "pattern",
        "ptype:linear",
        "paxis:y",
        "value:count=2",
        "value:spacing=-250",
        "accept",
        "fit",
    ] {
        shell.workspace_msg(message);
        shell.settle_page();
    }
    let at = find_over(&mut shell, [-50.0, -290.0], |entries| {
        entries.starts_with(r#"["Plinth in Pedestal #2", "Edit in place", "Open", "#)
    });
    right_click(&mut shell, at);
    assert!(shell.shows_text("Edits the original, Plinth in Pedestal"));
    shell.ui_key("Escape");
    let notice = double_click_says(&mut shell, at).expect("it says which part is edited");
    let place = shell.in_place().expect("the original is edited in place");
    assert_eq!((place.way.len(), place.way[0]), (2, original));
    assert!(
        notice.contains("Plinth in Pedestal #2 is a copy")
            && notice.contains("the original, Plinth in Pedestal."),
        "{notice}"
    );
}

#[test]
fn the_menu_of_a_part_of_the_lamp_s_pedestal_offers_the_pedestal_too() {
    let _serial = serial();
    let mut shell = example(WIDE, LAMP);
    let pedestal = lamp_pedestal(&shell);
    let at = find(&mut shell, in_pedestal);
    right_click(&mut shell, at);
    let entries = menu(&shell).expect("the menu opens");
    assert!(
        entries.contains(r#""Edit in place", "Open", "Open Pedestal", "Hide", "#),
        "{entries}"
    );
    assert!(
        entries.ends_with(r#""Pedestal", "Select other"]"#),
        "{entries}"
    );
    let says = "Pick a part of Pedestal to edit it in place";
    choose(&mut shell, "Pedestal");
    assert!(shell.shows_text(says));

    // The same with the keys, from the other submenu.
    shell.ui_key("Escape");
    right_click(&mut shell, at);
    for (key, ring) in [
        ("ArrowUp", "Select other"),
        ("ArrowRight", "Edge of Plinth"),
        ("ArrowLeft", "Select other"),
        ("ArrowUp", "Pedestal"),
    ] {
        shell.ui_key(key);
        assert_eq!(shell.ui_ring().as_deref(), Some(ring), "{key}");
    }
    shell.ui_key("ArrowRight");
    assert!(shell.shows_text(says));
    shell.ui_key("Escape");
    shell.ui_key("Escape");
    right_click(&mut shell, at);
    choose(&mut shell, "Open Pedestal");
    assert_eq!(shell.tab_data(), Some(pedestal));
}

/// The lamp in one tab and its Pedestal in another, which `before` leaves in some state, given the
/// place of the Collar in it. Then `Open Pedestal` in the menu of the Plinth shows that tab.
fn show_the_plinth(before: impl FnOnce(&mut ShellHarness, usize)) -> ShellHarness {
    let mut shell = example(WIDE, LAMP);
    let pedestal = lamp_pedestal(&shell);
    let at = find(&mut shell, |entries| {
        in_pedestal(entries) && entries.starts_with(r#"["Plinth in Pedestal""#)
    });
    shell.open_data(pedestal);
    shell.settle_page();
    let collar = placed_in_order(&shell, "Collar");
    before(&mut shell, collar);
    shell.settle_page();
    shell.msg(&format!("opendoc:{LAMP}"));
    shell.settle_page();
    right_click(&mut shell, at);
    choose(&mut shell, "Open Pedestal");
    assert_eq!(shell.tab_data(), Some(pedestal));
    assert_eq!(edited(&shell), None);
    shell
}

/// Which of the instances of the Assembly on screen places the document `name`.
fn placed_in_order(shell: &ShellHarness, name: &str) -> usize {
    let view = shell.project_view().expect("a tab is on screen");
    let named = |data| {
        let document = view.owner_of(data).and_then(|id| view.open_document(id));
        document.is_some_and(|document| document.name() == name)
    };
    let parts = placed(shell);
    let found = parts.iter().position(|(_, data)| named(*data));
    found.unwrap_or_else(|| panic!("no {name} is placed"))
}

fn selects_the_plinth(shell: &ShellHarness) -> bool {
    dumped(shell, "suggestions").is_some_and(|bar| bar.contains(r#"selection=Some("Plinth")"#))
}

#[test]
fn a_tab_editing_another_part_goes_back_and_keeps_its_draft() {
    let _serial = serial();
    let mut shell = show_the_plinth(|shell, collar| {
        shell.driver_msg(&format!("partinplace:{collar}"));
        shell.settle_page();
        assert!(edited(shell).is_some());
        shell.driver_msg("add:extrude");
        shell.settle_page();
        assert!(shell.has_draft());
    });
    assert!(selects_the_plinth(&shell), "{:?}", shell.dump());
    let collar = placed_in_order(&shell, "Collar");
    shell.driver_msg(&format!("partinplace:{collar}"));
    shell.settle_page();
    assert!(shell.has_draft(), "the draft waits where it was left");
}

#[test]
fn a_tab_that_can_not_select_the_part_says_why() {
    let _serial = serial();
    for (tool, reason) in [
        ("joint", "Accept or cancel the open dialog first"),
        ("measure", "Close the open tool first"),
    ] {
        let shell = show_the_plinth(|shell, _| shell.driver_msg(tool));
        assert_eq!(shell.notice().as_deref(), Some(reason), "{tool}");
        assert!(!selects_the_plinth(&shell), "{tool}");
    }
}

#[test]
fn a_tab_that_hides_the_part_says_so() {
    let _serial = serial();
    let shell = show_the_plinth(|shell, _| {
        let plinth = placed_in_order(shell, "Plinth");
        shell.driver_msg(&format!("parthide:{plinth}"));
    });
    let notice = shell.notice();
    assert_eq!(notice.as_deref(), Some("Plinth is selected, but hidden"));
    assert!(selects_the_plinth(&shell));
}

/// The data of the Pedestal, which the Desk lamp on screen places.
fn lamp_pedestal(shell: &ShellHarness) -> DataId {
    let view = shell.project_view().expect("a tab is on screen");
    placed(shell)
        .into_iter()
        .map(|(_, data)| data)
        .find(|data| {
            let document = view.owner_of(*data).and_then(|id| view.open_document(id));
            document.is_some_and(|document| document.name() == "Pedestal")
        })
        .expect("the lamp stands on its Pedestal")
}

/// Right clicks on the plate of the lamp's foot, which the Pedestal places, until a menu opens
/// whose entries `are` right, closes it and returns where that was.
fn find(shell: &mut ShellHarness, are: impl Fn(&str) -> bool) -> Point {
    find_over(shell, [-50.0, -40.0], are)
}

/// The point over `x` and `y` near the ground where the menu of the part there has the entries
/// `are` accepts.
fn find_over(shell: &mut ShellHarness, [x, y]: [f64; 2], are: impl Fn(&str) -> bool) -> Point {
    for step in 0..12_u8 {
        let at = shell.on_screen([x, y, 20.0 + 2.0 * f64::from(step)]);
        right_click(shell, at);
        let found = menu(shell).is_some_and(|entries| are(&entries));
        if lists(shell).is_some() {
            shell.ui_key("Escape");
        }
        assert_eq!(lists(shell), None, "Esc closes the menu");
        if found {
            return at;
        }
    }
    panic!("no such part at the foot of the lamp");
}
