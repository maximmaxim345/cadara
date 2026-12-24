//! The guided lessons, played with real clicks, taps and keys (`docs/specs/lessons.md`).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::Point;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

const DESKTOP: (f32, f32) = (1280.0, 800.0);
const PHONE: (f32, f32) = (390.0, 844.0);

enum FingerIs {
    Down,
    Moving,
    Up,
}

/// A user who follows the card, with a mouse or with a finger.
struct Player {
    shell: ShellHarness,
    touch: bool,
    /// The controls of the card's text pressed since [`Player::follows`].
    pressed: Vec<String>,
    /// Where the long sides of the outline lie, in millimeters.
    sides: [f64; 2],
}

impl Player {
    /// A new user in the empty part of a new project.
    fn new((width, height): (f32, f32)) -> Self {
        let mut shell = ShellHarness::first_launch();
        shell.resize(width, height);
        shell.msg("newproject:Personal");
        shell.msg("newdoc");
        shell.settle_page();
        Self {
            shell,
            touch: width < 600.0,
            pressed: Vec::new(),
            sides: [-15.0, 15.0],
        }
    }

    /// A user who took the offer.
    fn started(size: (f32, f32)) -> Self {
        let mut player = Self::new(size);
        assert_eq!(player.shell.lesson(), "offer");
        player.press_text("Show me");
        player
    }

    fn press(&mut self, at: Point) {
        if self.touch {
            self.shell.page_tap(at);
        } else {
            self.shell.page_click(at);
        }
    }

    /// Settles only after both presses, so a slow machine doesn't make them two single ones.
    fn press_twice(&mut self, at: Point) {
        use iced::mouse::{Button::Left, Event as Mouse};
        let mouse = |event| iced::Event::Mouse(event);
        if !self.touch {
            self.shell
                .page_event(&mouse(Mouse::CursorMoved { position: at }));
        }
        for _ in 0..2 {
            if self.touch {
                self.finger(1, at, FingerIs::Down);
                self.finger(1, at, FingerIs::Up);
            } else {
                self.shell.page_event(&mouse(Mouse::ButtonPressed(Left)));
                self.shell.page_event(&mouse(Mouse::ButtonReleased(Left)));
            }
        }
        self.shell.settle_page();
    }

    fn text_at(&self, label: &str) -> Point {
        let window = if self.touch { PHONE } else { DESKTOP };
        let at = self
            .shell
            .text_bounds(label)
            .unwrap_or_else(|| panic!("no `{label}` in {:?}", self.shell.texts()))
            .center();
        assert!(
            at.x > 0.0 && at.y > 0.0 && at.x < window.0 && at.y < window.1,
            "`{label}` lies outside the window at {at:?}"
        );
        at
    }

    fn press_text(&mut self, label: &str) {
        let at = self.text_at(label);
        self.press(at);
    }

    /// Presses the control `label` where `Show me` points, which the card must name.
    fn press_named(&mut self, label: &str) {
        let text = self.shell.lesson_text().expect("a card shows");
        assert!(
            text.contains(&format!("[{label}]")),
            "`{label}` isn't in the card: {text}"
        );
        let ring = self.ring_around(label, text.matches('[').count());
        self.press(ring.center());
        self.pressed.push(label.to_owned());
    }

    /// The ring once it lies around `label`, one of the `named` controls it goes through.
    fn ring_around(&mut self, label: &str, named: usize) -> iced::Rectangle {
        let mut others = Vec::new();
        for _ in 0..named {
            self.shell.msg("lesson:showme");
            self.shell.settle_page();
            let ring = self.shell.lesson_ring().expect("a ring");
            let texts = self.shell.texts_beside_card();
            let mut inside = texts.iter().filter(|(_, at)| ring.contains(at.center()));
            if inside.any(|(text, _)| text == label) {
                assert_one_control(ring);
                return ring;
            }
            others.push(ring);
        }
        panic!("no ring is around `{label}`, but at {others:?}");
    }

    /// Presses Skip, on a phone after a tap on the card's line.
    fn skip(&mut self) {
        if self.shell.text_bounds("Skip").is_none() {
            self.shell.msg("lesson:unfold");
            self.shell.settle_page();
        }
        self.press_text("Skip");
    }

    /// Runs `step` and checks that it used every control the card named before it.
    fn follows(&mut self, step: impl FnOnce(&mut Self)) {
        let text = self.shell.lesson_text().expect("a card shows");
        self.pressed.clear();
        step(self);
        let named = icara::guide_pieces(&text)
            .into_iter()
            .filter_map(|piece| match piece {
                icara::GuidePiece::Control(label) => Some(label.to_owned()),
                icara::GuidePiece::Words(_) => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(self.pressed, named, "the controls of: {text}");
    }

    fn enter(&mut self) {
        self.shell.page_key("Enter");
    }

    /// Types `value` into the number field that waits for it, or into the one `field` names on
    /// a phone, and confirms it.
    fn value(&mut self, field: &str, value: &str) {
        if self.touch {
            self.press_text(field);
        }
        self.shell.page_type(value);
        self.enter();
    }

    fn accept(&mut self) {
        if self.touch {
            self.press_named("Accept");
        } else {
            self.enter();
        }
    }

    fn start_sketch(&mut self) {
        let crossing = self.shell.world_point([0.0; 3]);
        self.press(crossing + iced::Vector::new(0.0, 25.0));
        self.press_named("Sketch on it");
    }

    /// Draws the outline from the lower left, 60 by 30 mm.
    fn outline(&mut self) {
        self.press_named("Rect");
        let corner = self.shell.sketch_point(-30.0, -15.0);
        self.press(corner);
        if self.touch {
            self.value("0", "60");
            self.shell.page_type("30");
        } else {
            let to = corner + iced::Vector::new(80.0, -40.0);
            self.shell
                .page_event(&iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                    position: to,
                }));
            self.shell.settle_page();
            self.shell.page_type("60");
            self.shell.page_key("Tab");
            self.shell.page_type("30");
        }
        self.enter();
    }

    /// Draws the outline by clicks alone, which gives it no dimensions.
    fn outline_without_numbers(&mut self) {
        self.press_text("Rect");
        // Lower than the usual one, clear of the card on a desktop.
        self.sides = [-20.0, 10.0];
        for (x, y) in [(-30.0, self.sides[0]), (30.0, self.sides[1])] {
            let corner = self.shell.sketch_point(x, y);
            self.press(corner);
        }
    }

    fn hole(&mut self) {
        self.press_named("Circle");
        let at = self.shell.sketch_point(22.0, 0.0);
        self.press(at);
        self.value("⌀ 0 mm", "6");
    }

    fn solid(&mut self) {
        self.press_named("Finish and extrude");
        self.value("Depth", "4");
        self.accept();
    }

    /// Turns the part as the card says, with Shift and a drag or with two fingers.
    fn look_around(&mut self) {
        use iced::keyboard::{Event::ModifiersChanged, Modifiers};
        use iced::mouse::{Button, Event as Mouse};
        let part = self.shell.world_point([-30.0, -15.0, 0.0]);
        if self.touch {
            let fingers = [iced::Vector::ZERO, iced::Vector::new(80.0, 0.0)];
            for (id, apart) in fingers.into_iter().enumerate() {
                self.finger(id as u64, part + apart, FingerIs::Down);
            }
            for step in 1..=12u8 {
                let moved = iced::Vector::new(f32::from(step) * 6.0, 0.0);
                for (id, apart) in fingers.into_iter().enumerate() {
                    self.finger(id as u64, part + apart + moved, FingerIs::Moving);
                }
            }
            for (id, apart) in fingers.into_iter().enumerate() {
                let at = part + apart + iced::Vector::new(72.0, 0.0);
                self.finger(id as u64, at, FingerIs::Up);
            }
        } else {
            let beside = part + iced::Vector::new(-20.0, 60.0);
            let shift = |held| iced::Event::Keyboard(ModifiersChanged(held));
            let mouse = |event| iced::Event::Mouse(event);
            self.shell.page_event(&shift(Modifiers::SHIFT));
            self.shell
                .page_event(&mouse(Mouse::CursorMoved { position: beside }));
            self.shell
                .page_event(&mouse(Mouse::ButtonPressed(Button::Left)));
            for step in 1..=12u8 {
                let position = beside + iced::Vector::new(f32::from(step) * 15.0, 0.0);
                self.shell
                    .page_event(&mouse(Mouse::CursorMoved { position }));
            }
            self.shell
                .page_event(&mouse(Mouse::ButtonReleased(Button::Left)));
            self.shell.page_event(&shift(Modifiers::empty()));
        }
        self.shell.settle_page();
    }

    fn finger(&mut self, id: u64, position: Point, is: FingerIs) {
        use iced::touch::{Event, Finger};
        let id = Finger(id);
        self.shell.page_event(&iced::Event::Touch(match is {
            FingerIs::Down => Event::FingerPressed { id, position },
            FingerIs::Moving => Event::FingerMoved { id, position },
            FingerIs::Up => Event::FingerLifted { id, position },
        }));
    }

    /// Drags from `from` to `to` with the left button or one finger.
    fn drag(&mut self, from: Point, to: Point) {
        use iced::mouse::{Button, Event as Mouse};
        let steps = (0..=10u8).map(|step| from + (to - from) * (f32::from(step) / 10.0));
        let mouse = |event| iced::Event::Mouse(event);
        if self.touch {
            self.finger(1, from, FingerIs::Down);
            for at in steps {
                self.finger(1, at, FingerIs::Moving);
            }
            self.finger(1, to, FingerIs::Up);
        } else {
            let moved = |position| mouse(Mouse::CursorMoved { position });
            self.shell.page_event(&moved(from));
            self.shell
                .page_event(&mouse(Mouse::ButtonPressed(Button::Left)));
            for at in steps {
                self.shell.page_event(&moved(at));
            }
            self.shell
                .page_event(&mouse(Mouse::ButtonReleased(Button::Left)));
        }
        self.shell.settle_page();
    }

    fn pick_corners(&mut self) {
        self.press_named("View");
        self.press_named("Home view");
        for y in self.sides {
            let edge = self.shell.world_point([30.0, y, 2.0]);
            self.press(edge);
        }
    }

    fn round(&mut self) {
        self.pick_corners();
        self.press_named("Fillet");
        self.value("Radius", "8");
        self.accept();
    }

    fn open_sketch(&mut self) {
        if self.touch {
            self.shell.msg("drawer");
            self.shell.settle_page();
        }
        let row = self.text_at("Sketch 1");
        self.press_twice(row);
        self.pressed.push("Sketch 1".to_owned());
    }

    fn resize(&mut self) {
        self.open_sketch();
        self.press_text("60 mm");
        self.shell.page_type("80");
        self.enter();
        self.press_named("Finish");
    }

    /// Plays the lesson up to the step after `steps` ones.
    fn plays(&mut self, steps: usize) {
        let all: [fn(&mut Self); 7] = [
            Self::start_sketch,
            Self::outline,
            Self::hole,
            Self::solid,
            Self::look_around,
            Self::round,
            Self::resize,
        ];
        for (at, step) in all[..steps].iter().enumerate() {
            let before = self.shell.lesson();
            assert_eq!(before, at_step(at), "step {at} is on screen");
            self.follows(step);
        }
    }
}

fn assert_one_control(ring: iced::Rectangle) {
    assert!(ring.width < 280.0 && ring.height < 90.0, "{ring:?}");
}

const STEPS: [&str; 7] = [
    "start-sketch",
    "outline",
    "hole",
    "solid",
    "look-around",
    "round",
    "resize",
];

/// What the harness reads while the first `done` steps are done and the next one shows.
fn at_step(done: usize) -> String {
    let ticked = STEPS[..done].join(" ");
    STEPS.get(done).map_or_else(
        || format!("key-tag at its end, done {ticked}"),
        |step| format!("key-tag at {step}, done {ticked}"),
    )
}

#[test]
fn the_card_leads_through_the_lesson_with_the_mouse() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(7);
    assert_eq!(player.shell.lesson(), at_step(7));
    assert!(player.shell.saved_lessons().done.contains_key("key-tag"));
    player.press_text("Done");
    assert_eq!(player.shell.lesson(), "none");
    assert!(player.shell.saved_lessons().open.is_empty());
}

#[test]
fn the_card_leads_through_the_lesson_with_taps_on_a_phone() {
    let _serial = serial();
    let mut player = Player::started(PHONE);
    player.plays(7);
    assert_eq!(player.shell.lesson(), at_step(7));
}

impl Player {
    /// Asks the card to show where its controls are and checks that the ring is around `label`.
    fn shows(&mut self, label: &str) {
        let ring = self.ring();
        let at = self.text_at(label);
        assert!(ring.contains(at), "`{label}` at {at:?} is not in {ring:?}");
    }

    /// The ring after a press on `Show me`, which is no larger than a control.
    fn ring(&mut self) -> iced::Rectangle {
        self.press_text("Show me");
        let ring = self.shell.lesson_ring().expect("a ring");
        assert_one_control(ring);
        ring
    }

    fn shows_nothing(&self) {
        assert_eq!(self.shell.text_bounds("Show me"), None);
        assert_eq!(self.shell.lesson_ring(), None);
    }

    /// Turns the wheel over `at` until a row there is back at its start.
    fn wheel_back(&mut self, at: Point) {
        use iced::mouse::{Event as Mouse, ScrollDelta};
        let delta = ScrollDelta::Lines { x: 0.0, y: 5.0 };
        let moved = Mouse::CursorMoved { position: at };
        let turns = [Mouse::WheelScrolled { delta }; 10];
        for event in std::iter::once(moved).chain(turns) {
            self.shell.page_event(&iced::Event::Mouse(event));
        }
        self.shell.settle_page();
    }

    fn rename_document(&mut self, name: &str) {
        for message in ["docrename", &format!("docname:{name}"), "doccommit"] {
            self.shell.msg(message);
        }
        self.shell.settle_page();
    }
}

#[test]
fn show_me_rings_the_controls_of_each_step_in_turn() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.shows_nothing();
    player.start_sketch();
    player.shows("Rect");
    let empty = player.shell.sketch_point(10.0, 25.0);
    player.press(empty);
    assert_eq!(player.shell.lesson_ring(), None, "a press ends the ring");
    player.outline();
    player.shows("Circle");
    player.hole();
    player.shows("Finish and extrude");
    player.solid();
    player.shows_nothing();
    player.look_around();
    player.shows("View");
    player.shows("Fillet");
    player.shows("View");
    player.press_text("View");
    player.press_text("Home view");
    player.shows("Fillet");
    player.round();
    player.shows("Sketch 1");
    player.open_sketch();
    player.press_text("60 mm");
    player.shell.page_type("80");
    player.enter();
    let finish = player.ring();
    player.press(finish.center());
    assert_eq!(player.shell.lesson(), at_step(7));
}

#[test]
fn show_me_scrolls_to_a_tool_outside_the_window() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(5);
    player.shell.resize(600.0, 900.0);
    player.shell.settle_page();
    let tool = player.shell.text_bounds("Fillet").expect("a tool");
    // The row of tools ends before this button, wherever the font puts the tool.
    let end = player.shell.text_bounds("All tools").expect("a button").x;
    assert!(
        tool.x + tool.width > end,
        "the tool shows: {tool:?} before {end}"
    );
    player.shows("View");
    let ring = player.ring();
    let holds = |ring: iced::Rectangle| ring.x >= 0.0 && ring.x + ring.width <= end;
    let beside = |ring: iced::Rectangle| ring.y <= tool.y && ring.y + ring.height >= tool.y;
    assert!(holds(ring) && beside(ring), "{ring:?} with {tool:?}");
    player.wheel_back(ring.center());
    let away = player.shell.lesson_ring().expect("the ring follows");
    assert!(away.x > ring.x + 10.0, "{away:?} jumped back to {ring:?}");
    player.shows("View");
    assert_eq!(player.ring(), ring, "another press scrolls to it again");
    player.shell.resize(DESKTOP.0, DESKTOP.1);
    player.shell.driver_msg("lesson:skip");
    player.shell.settle_page();
    assert!(player.shell.text_bounds("Show me").is_some());
    assert_eq!(
        player.shell.lesson_ring(),
        None,
        "the next step has no ring"
    );
}

#[test]
fn show_me_points_at_the_row_of_a_selected_step_and_not_at_the_bar() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(6);
        if player.touch {
            player.shell.msg("drawer");
            player.shell.settle_page();
        }
        player.press_text("Sketch 1");
        if player.touch {
            player.shell.msg("drawer");
            player.shell.msg("lesson:unfold");
            player.shell.settle_page();
            assert!(player.shell.text_bounds("Sketch 1").is_some());
            player.shows_nothing();
        } else {
            let texts = player.shell.texts();
            let named = texts.iter().filter(|text| *text == "Sketch 1").count();
            assert_eq!(named, 2, "the bar names the selection: {texts:?}");
            player.shows("Sketch 1");
        }
    }
}

#[test]
fn show_me_takes_a_tool_before_a_name_the_user_gave() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(2);
        player.skip();
        player.solid();
        for _ in 0..3 {
            player.skip();
        }
        let text = player.shell.lesson_text().expect("a card shows");
        assert!(text.contains("[Hole]"), "{size:?}: {text}");
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        let tool = player.ring();
        player.rename_document("Hole");
        for message in ["partrename:0", "renametext:Hole", "renamecommit"] {
            player.shell.driver_msg(message);
        }
        player.shell.settle_page();
        for _ in 0..2 {
            player.shell.msg("lesson:unfold");
            player.shell.settle_page();
            assert_eq!(player.ring(), tool, "{size:?}");
        }
    }
}

#[test]
fn the_name_on_a_tab_is_no_control() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.shell.msg("drawer");
    player.rename_document("Sketch on it");
    let texts = player.shell.texts();
    assert!(texts.iter().any(|text| text == "Sketch on it"), "{texts:?}");
    player.shows_nothing();
}

#[test]
fn a_lesson_begun_anew_shows_no_control_of_the_last_one() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(1);
    player.shows("Rect");
    player.shell.driver_msg("finish");
    player.shell.settle_page();
    player.shows("Sketch 1");
    player.shell.msg("home");
    player.shell.settle_page();
    player.shell.msg("deldoc:0");
    player.shell.msg("confirmdel");
    player.shell.msg("lesson:open");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), at_step(0));
    player.shows_nothing();
}

#[test]
fn another_way_to_the_same_result_ticks_the_same_steps() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    let shell = &mut player.shell;
    shell.driver_msg("add:sketch");
    shell.driver_msg("plane:xy");
    shell.settle_page();
    shell.driver_msg("tool:polygon");
    shell.page_click(shell.sketch_point(0.0, 0.0));
    shell.page_click(shell.sketch_point(20.0, 0.0));
    assert_eq!(shell.lesson(), at_step(2));
    shell.driver_msg("finish");
    shell.driver_msg("add:extrude");
    shell.settle_page();
    shell.driver_msg("accept");
    shell.settle_page();
    let missed = "done start-sketch outline solid";
    assert_eq!(shell.lesson(), format!("key-tag at look-around, {missed}"));
    shell.driver_msg("add:hole");
    shell.settle_page();
    let top = shell.drawn_height().expect("the solid is drawn");
    shell.page_click(shell.world_point([0.0, 0.0, top]));
    shell.driver_msg("accept");
    shell.settle_page();
    shell.driver_msg("add:chamfer");
    shell.settle_page();
    shell.page_click(shell.world_point([20.0, 0.0, top / 2.0]));
    shell.driver_msg("accept");
    shell.settle_page();
    let missed = "done start-sketch outline hole solid round";
    assert_eq!(shell.lesson(), format!("key-tag at look-around, {missed}"));
    shell.driver_msg("view:front");
    shell.settle_page();
    assert_eq!(shell.lesson(), at_step(6));
}

#[test]
fn undoing_the_solid_brings_its_step_back() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(5);
    player.shell.command_key("z");
    player.shell.settle_page();
    let shown = player.shell.lesson();
    assert_eq!(
        shown,
        "key-tag at solid, done start-sketch outline hole look-around"
    );
    player.shell.driver_msg("redo");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), at_step(5));
}

#[test]
fn undo_and_redo_of_the_solid_do_not_change_the_width() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(6);
    for _ in 0..2 {
        player.shell.driver_msg("undo");
        player.shell.settle_page();
    }
    assert_eq!(
        player.shell.lesson(),
        "key-tag at solid, done start-sketch outline hole look-around"
    );
    for _ in 0..2 {
        player.shell.driver_msg("redo");
        player.shell.settle_page();
    }
    assert_eq!(player.shell.lesson(), at_step(6));
}

#[test]
fn a_solid_made_again_from_a_larger_sketch_does_not_change_the_width() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    let shell = &mut player.shell;
    let rect = |shell: &mut ShellHarness, x: f64, y: f64| {
        shell.settle_page();
        shell.driver_msg("tool:rect");
        shell.page_click(shell.sketch_point(-x, -y));
        shell.page_click(shell.sketch_point(x, y));
        shell.driver_msg("finish");
        shell.driver_msg("add:extrude");
        shell.settle_page();
        shell.driver_msg("accept");
        shell.settle_page();
    };
    shell.driver_msg("add:sketch");
    shell.driver_msg("plane:xy");
    rect(shell, 10.0, 5.0);
    assert!(shell.lesson().starts_with("key-tag at look-around"));
    shell.driver_msg("undo");
    shell.settle_page();
    assert!(shell.lesson().starts_with("key-tag at hole"));
    shell.driver_msg("edit:0");
    rect(shell, 30.0, 20.0);
    let shown = shell.lesson();
    assert!(shown.starts_with("key-tag at look-around"), "{shown}");
    assert!(!shown.contains("resize"), "{shown}");
}

#[test]
fn a_corner_rounded_in_the_sketch_counts_once_the_part_is_solid() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(2);
    let shell = &mut player.shell;
    for name in [
        "sfillet:fillet",
        "sfcorner:0",
        "sfvalue:radius=4",
        "sfaccept",
    ] {
        shell.driver_msg(name);
    }
    shell.settle_page();
    assert_eq!(shell.lesson(), at_step(2));
    player.hole();
    player.solid();
    let done = "done start-sketch outline hole solid round";
    assert_eq!(
        player.shell.lesson(),
        format!("key-tag at look-around, {done}")
    );
    player.look_around();
    assert_eq!(player.shell.lesson(), at_step(6));
}

#[test]
fn an_outline_without_numbers_is_widened_by_a_drag() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.start_sketch();
        player.outline_without_numbers();
        player.hole();
        player.solid();
        player.look_around();
        player.round();
        let text = player.shell.lesson_text().expect("a card shows");
        assert!(text.contains("Drag a side"), "{size:?}: {text}");
        player.open_sketch();
        let text = player.shell.lesson_text().expect("a card shows");
        assert!(text.starts_with("Drag a side"), "{size:?}: {text}");
        let side = player.shell.sketch_point(30.0, -4.0);
        let out = player.shell.sketch_point(40.0, -4.0);
        player.drag(side, out);
        player.press_named("Finish");
        assert_eq!(player.shell.lesson(), at_step(7), "{size:?}");
    }
}

#[test]
fn a_solid_without_its_hole_is_drilled() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(2);
        player.skip();
        player.solid();
        for _ in 0..3 {
            player.skip();
        }
        let again = "key-tag at hole again, done start-sketch outline solid";
        assert_eq!(player.shell.lesson(), again, "{size:?}");
        player.follows(|player| {
            if player.touch {
                player.press_named("More");
            }
            player.press_named("Hole");
            let spot = player.shell.world_point([22.0, 0.0, 4.0]);
            player.press(spot);
            if player.touch {
                // The field lies below the sheet's edge, where a finger scrolls to it.
                let below = player.shell.text_bounds("Diameter").expect("a field");
                let up = iced::Vector::new(0.0, 150.0);
                let sheet = player.text_at("Accept") - iced::Vector::new(0.0, 60.0);
                player.drag(sheet, sheet - up);
                player.press(below.center() - up);
                player.shell.page_type("6");
                player.enter();
            } else {
                player.value("Diameter", "6");
            }
            player.accept();
        });
        let done = "done start-sketch outline hole solid";
        let shown = player.shell.lesson();
        assert_eq!(
            shown,
            format!("key-tag at look-around again, {done}"),
            "{size:?}"
        );
    }
}

#[test]
fn a_finished_sketch_is_extruded_from_the_model() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(3);
        player.press_text("Finish");
        player.follows(|player| {
            let inside = player.shell.world_point([0.0; 3]);
            player.press(inside);
            player.press_named("Extrude");
            player.value("Depth", "4");
            player.accept();
        });
        assert_eq!(player.shell.lesson(), at_step(4), "{size:?}");
    }
}

#[test]
fn the_lines_above_the_text_name_what_is_on_screen() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(2);
        player.press_text("Finish");
        let text = player.shell.lesson_text().expect("a card shows");
        assert!(text.contains("[Sketch 1]"), "{size:?}: {text}");
        let small = "The button at the bottom left opens the Design list.";
        assert_eq!(text.contains(small), player.touch, "{size:?}: {text}");
        if !player.touch {
            let top = "The button at the top left opens the Design list.";
            assert!(!text.contains(top), "{text}");
            player.shell.msg("drawer");
            player.shell.settle_page();
            let text = player.shell.lesson_text().expect("a card shows");
            assert!(text.contains(top), "{text}");
            player.shell.msg("drawer");
            player.shell.settle_page();
        }
        player.open_sketch();
        assert_eq!(player.shell.lesson(), at_step(2), "{size:?}");
        player.hole();
        player.solid();
        player.look_around();
        player.open_sketch();
        let text = player.shell.lesson_text().expect("a card shows");
        assert!(text.contains("[Finish] first"), "{size:?}: {text}");
        player.press_named("Finish");
    }
}

#[test]
fn the_end_names_the_way_to_export() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        player.plays(7);
        if player.touch {
            player.shell.msg("drawer");
            player.shell.settle_page();
            player.press_text("Untitled 1");
        } else {
            player.shows("Export");
        }
        player.press_named("Export");
    }
}

#[test]
fn history_shows_no_lesson_and_ticks_nothing() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(4);
    let saved = player.shell.saved_lessons();
    let shell = &mut player.shell;
    shell.msg("history");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
    shell.msg("historyprev");
    shell.driver_msg("view:back");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
    assert!(shell.lesson_card().is_none());
    shell.msg("present");
    shell.settle_page();
    assert_eq!(shell.lesson(), at_step(4));
    assert_eq!(shell.saved_lessons(), saved);
}

#[test]
fn history_shows_no_offer() {
    let _serial = serial();
    let mut player = Player::new(DESKTOP);
    assert_eq!(player.shell.lesson(), "offer");
    player.shell.msg("history");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), "none");
    player.shell.msg("present");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), "offer");
}

#[test]
fn a_skipped_step_comes_up_once_more_and_the_lesson_still_ends() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(2);
    player.press_text("Skip");
    assert_eq!(
        player.shell.lesson(),
        "key-tag at solid, done start-sketch outline"
    );
    player.solid();
    player.look_around();
    player.press_text("Skip");
    player.press_text("Skip");
    let again = "again, done start-sketch outline solid look-around";
    for step in ["hole", "round", "resize"] {
        assert_eq!(player.shell.lesson(), format!("key-tag at {step} {again}"));
        player.press_text("Skip");
    }
    assert!(player.shell.lesson().starts_with("key-tag at its end"));
}

#[test]
fn the_lesson_goes_on_where_it_was_after_a_restart() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(5);
    player.shell.quit();
    player.shell.restart();
    let shell = &mut player.shell;
    shell.resize(DESKTOP.0, DESKTOP.1);
    let mine = shell.project_index(&shell.saved_lessons().open[0].path);
    shell.msg(&format!("openproject:{mine}"));
    shell.msg("opendoc:0");
    shell.settle_page();
    assert_eq!(shell.lesson(), at_step(5));
}

#[test]
fn the_lesson_follows_its_renamed_project_and_goes_with_its_document() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(1);
    let shell = &mut player.shell;
    shell.driver_msg("finish");
    shell.settle_page();
    shell.msg("home");
    let mine = shell.project_index(&shell.saved_lessons().open[0].path);
    shell.msg(&format!("renameproject:{mine}"));
    shell.msg("draft:Tags");
    shell.msg("submitdraft");
    let saved = shell.saved_lessons();
    assert!(
        saved.open[0].path.ends_with("Tags"),
        "the lesson lies in {}",
        saved.open[0].path
    );
    shell.msg("deldoc:0");
    shell.msg("confirmdel");
    assert!(shell.saved_lessons().open.is_empty());
}

#[test]
fn a_closed_card_comes_back_with_show_lesson() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.shell.msg("lesson:hide");
    assert_eq!(player.shell.lesson(), "hidden");
    assert!(player.shell.lesson_card().is_none());
    player.shell.msg("lesson:show");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), at_step(0));
}

#[test]
fn a_library_from_before_the_lessons_is_offered_none() {
    let _serial = serial();
    // One start made only the example, the other has a project of its own without a sketch.
    for own in [false, true] {
        let mut shell = ShellHarness::new();
        if own {
            shell.msg("newproject:Personal");
            shell.msg("newdoc");
            shell.quit();
        }
        let path = shell.projects_dir().join(".library/state.json");
        let text = std::fs::read_to_string(&path).expect("the library state reads");
        let mut state: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let state_keys = state.as_object_mut().expect("the state is an object");
        state_keys.remove("lessons");
        std::fs::write(&path, state.to_string()).expect("the library state is writable");
        shell.launch();
        shell.resize(DESKTOP.0, DESKTOP.1);
        assert!(!shell.saved_lessons().offer);
        shell.msg("newproject:Personal");
        shell.msg("newdoc");
        shell.settle_page();
        assert_eq!(shell.lesson(), "none");
        assert!(shell.lesson_card().is_none());
        assert!(!shell.saved_lessons().offer);
    }
}

#[test]
fn an_offer_nobody_answered_is_there_on_the_next_launch() {
    let _serial = serial();
    let mut shell = ShellHarness::first_launch();
    shell.launch();
    shell.resize(DESKTOP.0, DESKTOP.1);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.settle_page();
    assert_eq!(shell.lesson(), "offer");
}

#[test]
fn only_a_sketch_of_ones_own_in_the_example_ends_the_offer() {
    let _serial = serial();
    let mut shell = ShellHarness::first_launch();
    shell.resize(DESKTOP.0, DESKTOP.1);
    let example = shell.project_index("Examples");
    shell.msg(&format!("openproject:{example}"));
    shell.msg("opendoc:0");
    shell.settle_page();
    shell.driver_msg("edit:0");
    shell.settle_page();
    assert!(shell.text_bounds("Rect").is_some(), "a sketch is open");
    shell.driver_msg("cancel");
    shell.settle_page();
    assert!(
        shell.saved_lessons().offer,
        "looking at a sketch is not drawing one"
    );
    shell.msg("home");
    shell.msg("newdoc");
    shell.settle_page();
    assert_eq!(shell.lesson(), "offer");
    shell.driver_msg("add:sketch");
    shell.driver_msg("plane:xy");
    shell.settle_page();
    shell.driver_msg("tool:rect");
    shell.page_click(shell.sketch_point(0.0, 0.0));
    shell.page_click(shell.sketch_point(20.0, 10.0));
    shell.driver_msg("finish");
    shell.settle_page();
    assert!(!shell.saved_lessons().offer);
}

#[test]
fn a_declined_offer_never_comes_back() {
    let _serial = serial();
    let mut player = Player::new(DESKTOP);
    player.press_text("No thanks");
    assert_eq!(player.shell.lesson(), "none");
    player.shell.msg("newdoc");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), "none");
    assert!(!player.shell.saved_lessons().offer);
}

#[test]
fn finishing_a_sketch_without_the_lesson_ends_the_offer() {
    let _serial = serial();
    let mut player = Player::new(DESKTOP);
    let shell = &mut player.shell;
    shell.driver_msg("add:sketch");
    shell.driver_msg("plane:xy");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
    assert!(shell.saved_lessons().offer);
    shell.driver_msg("tool:rect");
    shell.page_click(shell.sketch_point(0.0, 0.0));
    shell.page_click(shell.sketch_point(20.0, 10.0));
    shell.driver_msg("finish");
    shell.settle_page();
    assert!(!shell.saved_lessons().offer);
    shell.msg("newdoc");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
}

#[test]
fn somebody_who_has_a_sketch_gets_no_offer() {
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(DESKTOP.0, DESKTOP.1);
    shell.msg("lesson:offer");
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
    assert!(!shell.saved_lessons().offer);
}

#[test]
fn the_card_keeps_clear_of_the_dialog_the_bar_and_the_sheet() {
    let _serial = serial();
    for size in [
        DESKTOP,
        (900.0, 700.0),
        (768.0, 1024.0),
        (1024.0, 768.0),
        PHONE,
    ] {
        let mut player = Player::started(size);
        player.shell.driver_msg("add:sketch");
        player.shell.driver_msg("plane:xy");
        player.shell.settle_page();
        player.shell.msg("lesson:unfold");
        player.shell.driver_msg("tool:rect");
        player.shell.settle_page();
        player.clear(size, "in the sketch");
        player
            .shell
            .page_click(player.shell.sketch_point(-10.0, -5.0));
        player
            .shell
            .page_click(player.shell.sketch_point(10.0, 5.0));
        player.shell.driver_msg("finish");
        player.shell.driver_msg("add:extrude");
        player.shell.settle_page();
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        player.clear(size, "beside the Extrude dialog");
        player.shell.driver_msg("accept");
        player.shell.settle_page();
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        player.clear(size, "over the part");
        player.shell.driver_msg("edit:0");
        player.shell.settle_page();
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        player.clear(size, "in the sketch opened again");
    }
}

/// A phone upright and on its side, and a small one on its side.
const PHONES: [(f32, f32); 3] = [PHONE, (844.0, 390.0), (667.0, 375.0)];

/// A large phone held sideways, which gets the layout with a toolbar.
const LOW: (f32, f32) = (932.0, 430.0);

const PICK_PLANE: &str = "Pick a plane or a flat face in the view.";

#[test]
fn the_prompt_of_a_sketch_shows_beside_the_card_on_a_phone() {
    let _serial = serial();
    for size in PHONES {
        let mut player = Player::started(size);
        player.shell.driver_msg("add:sketch");
        player.shell.settle_page();
        for form in ["fold", "unfold"] {
            player.shell.msg(&format!("lesson:{form}"));
            player.shell.settle_page();
            assert!(player.shell.shows_text(PICK_PLANE), "{form} at {size:?}");
            player.clear(size, form);
        }
        let below_prompt = player.shell.lesson_card().expect("the card shows").y;
        player.shell.driver_msg("plane:xy");
        player.shell.settle_page();
        assert!(!player.shell.shows_text(PICK_PLANE));
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        let card = player.shell.lesson_card().expect("the card shows");
        assert!(
            card.y < below_prompt,
            "the card moves up once the plane is picked"
        );
    }
}

#[test]
fn the_card_keeps_off_the_suggestion_bar_of_a_low_window() {
    let _serial = serial();
    for size in [LOW, (900.0, 500.0), (1280.0, 520.0)] {
        let mut player = Player::started(size);
        player.clear(size, "at the start");
        for message in ["add:sketch", "plane:xy"] {
            player.shell.driver_msg(message);
            player.shell.settle_page();
            for form in ["fold", "unfold"] {
                player.shell.msg(&format!("lesson:{form}"));
                player.shell.settle_page();
                player.clear(size, message);
            }
        }
    }
}

#[test]
fn the_card_ends_above_a_notice() {
    let _serial = serial();
    for size in PHONES.into_iter().chain([LOW]) {
        let mut player = Player::started(size);
        player.shell.driver_msg("add:sketch");
        player.shell.settle_page();
        player.shell.msg("lesson:unfold");
        player.shell.show_notice(LONG_NOTICE);
        player.shell.settle_page();
        assert!(player.shell.shows_text(LONG_NOTICE), "{size:?}");
        player.clear(size, "over a notice");
    }
}

/// As long as the longest notices of the app.
const LONG_NOTICE: &str = "The file could not be read as a STEP file, so nothing was \
                           imported. Check that it opens in the app that wrote it.";

/// Where the value box of the open step lies, as the driver's `dump` says.
fn value_box(shell: &ShellHarness) -> iced::Rectangle {
    let lines = shell.dump();
    let at = lines
        .iter()
        .find_map(|line| line.strip_prefix("debug dump value box: at=("))
        .and_then(|rest| rest.split_once(')'))
        .unwrap_or_else(|| panic!("no value box in {lines:#?}"))
        .0;
    let (x, y) = at.split_once(", ").expect("two numbers");
    let center = Point::new(x.parse().expect("a number"), y.parse().expect("a number"));
    // Narrower and lower than any value box.
    iced::Rectangle::new(center - iced::Vector::new(40.0, 12.0), (80.0, 24.0).into())
}

/// Drags the view with the middle button.
fn pan(shell: &mut ShellHarness, from: Point, by: iced::Vector) {
    use iced::mouse::{Button::Middle, Event as Mouse};
    for event in [
        Mouse::CursorMoved { position: from },
        Mouse::ButtonPressed(Middle),
        Mouse::CursorMoved {
            position: from + by * 0.5,
        },
        Mouse::CursorMoved {
            position: from + by,
        },
        Mouse::ButtonReleased(Middle),
    ] {
        shell.page_event(&iced::Event::Mouse(event));
    }
    shell.settle_page();
}

#[test]
fn the_value_box_of_a_handle_keeps_clear_of_the_card() {
    let _serial = serial();
    for size in PHONES {
        let mut player = Player::started(size);
        player.shell.driver_msg("add:sketch");
        player.shell.driver_msg("plane:xy");
        player.shell.settle_page();
        // The open card would take the first corner.
        player.shell.msg("lesson:fold");
        player.shell.settle_page();
        player.outline();
        player.press_text("Finish and extrude");
        let shell = &mut player.shell;
        shell.settle_page();
        let mut hidden = 0;
        // Moves the arrow through the card, up and to the left.
        for _ in 0..16 {
            shell.msg("lesson:hide");
            shell.settle_page();
            let free = value_box(shell);
            shell.msg("lesson:show");
            shell.msg("lesson:unfold");
            shell.settle_page();
            let card = shell.lesson_card().expect("the card shows");
            hidden += usize::from(card.intersects(&free));
            let shown = value_box(shell);
            assert!(
                !card.intersects(&shown),
                "at {size:?} the card at {card:?} covers the value box at {shown:?}"
            );
            let from = Point::new(size.0 * 0.7, size.1 * 0.4);
            pan(shell, from, iced::Vector::new(-size.0 / 40.0, -10.0));
        }
        assert!(hidden > 0, "at {size:?} the box never came near the card");
    }
}

#[test]
fn a_part_is_framed_beside_the_card() {
    let _serial = serial();
    for size in [DESKTOP, (900.0, 700.0), (768.0, 1024.0)] {
        let mut player = Player::started(size);
        let shell = &mut player.shell;
        shell.driver_msg("add:sketch");
        shell.driver_msg("plane:xy");
        shell.driver_msg("tool:rect");
        shell.settle_page();
        shell.page_click(shell.sketch_point(-30.0, -30.0));
        shell.page_click(shell.sketch_point(30.0, 30.0));
        shell.driver_msg("finish");
        shell.driver_msg("add:extrude");
        shell.driver_msg("accept");
        shell.settle_page();
        shell.driver_msg("fit");
        shell.settle_page();
        let card = shell.lesson_card().expect("the card shows");
        for step in 0..=20 {
            let along = 3.0f64.mul_add(f64::from(step), -30.0);
            for side in [-30.0, 30.0] {
                for at in [[along, side, 0.0], [side, along, 0.0]] {
                    let shown = shell.world_point(at);
                    assert!(
                        !card.contains(shown),
                        "at {size:?} the card at {card:?} covers the part at {shown:?}"
                    );
                }
            }
        }
    }
}

impl Player {
    /// Asserts that the card covers nothing the user may need, `when`.
    fn clear(&mut self, size: (f32, f32), when: &str) {
        let card =
            (self.shell.lesson_card()).unwrap_or_else(|| panic!("no card {when} at {size:?}"));
        for (name, bounds) in self.shell.texts_beside_card() {
            assert!(
                card.intersection(&bounds).is_none(),
                "{when} at {size:?} the card at {card:?} covers `{name}` at {bounds:?}"
            );
        }
        let window = iced::Rectangle::with_size(iced::Size::new(size.0, size.1));
        let shown = card.intersection(&window).unwrap_or_default();
        assert!(
            (shown.area() - card.area()).abs() < 1.0,
            "{when} the card at {card:?} leaves the window of {size:?}"
        );
    }
}

/// A new user on the Projects page, in a window that shows all of it.
fn on_the_projects_page() -> ShellHarness {
    let mut shell = ShellHarness::first_launch();
    shell.resize(1280.0, 1400.0);
    shell.settle_page();
    shell
}

/// Clicks the text `label` of the Projects page.
fn click(shell: &mut ShellHarness, label: &str) {
    let at = shell
        .text_bounds(label)
        .unwrap_or_else(|| panic!("no `{label}` in {:?}", shell.texts()));
    shell.page_click(at.center());
}

fn top(shell: &ShellHarness, label: &str) -> f32 {
    shell.text_bounds(label).expect("the heading shows").y
}

/// The projects lessons lie in, newest lesson first.
fn lesson_projects(shell: &ShellHarness) -> Vec<String> {
    let open = shell.saved_lessons().open;
    open.into_iter().map(|lesson| lesson.path).collect()
}

#[test]
fn start_in_the_learning_center_puts_every_lesson_part_in_one_project() {
    let _serial = serial();
    let mut shell = on_the_projects_page();
    assert!(top(&shell, "Learning Center") < top(&shell, "Recent projects"));
    click(&mut shell, "Start");
    assert_eq!(shell.lesson(), at_step(0));
    assert!(!shell.saved_lessons().offer);
    shell.msg("lesson:done");
    shell.msg("home");
    shell.settle_page();
    assert!(top(&shell, "Learning Center") > top(&shell, "Collections"));
    click(&mut shell, "Start");
    assert_eq!(shell.lesson(), at_step(0));
    assert_eq!(lesson_projects(&shell), ["Lessons"]);
    shell.msg("home");
    shell.msg(&format!("openproject:{}", shell.project_index("Lessons")));
    shell.settle_page();
    let texts = shell.texts();
    for name in ["Key tag", "Key tag 2"] {
        assert!(texts.iter().any(|text| text == name), "{name} in {texts:?}");
    }
}

#[test]
fn continue_opens_the_part_the_lesson_was_left_in() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(1);
    let shell = &mut player.shell;
    shell.driver_msg("finish");
    shell.msg("lesson:hide");
    shell.msg("newdoc");
    shell.settle_page();
    assert_eq!(shell.lesson(), "none");
    shell.quit();
    shell.restart();
    shell.resize(1280.0, 1400.0);
    shell.settle_page();
    click(shell, "Continue at 2/7");
    assert_eq!(shell.lesson(), at_step(1));
    assert!(shell.lesson_card().is_some());
    assert_eq!(lesson_projects(shell).len(), 1);
}

#[test]
fn a_finished_lesson_starts_again_in_a_new_part() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    player.plays(7);
    let shell = &mut player.shell;
    shell.resize(1280.0, 1400.0);
    shell.msg("home");
    shell.msg("nav:0");
    shell.settle_page();
    assert!(shell.text_bounds("Finished").is_some());
    click(shell, "Start again");
    assert_eq!(shell.lesson(), at_step(0));
    assert_eq!(lesson_projects(shell).len(), 2);
}

#[test]
fn the_project_of_the_lessons_is_followed_and_made_again_once_deleted() {
    let _serial = serial();
    let mut shell = on_the_projects_page();
    shell.msg("lesson:open");
    shell.msg("lesson:done");
    shell.msg("home");
    shell.msg(&format!("renameproject:{}", shell.project_index("Lessons")));
    shell.msg("draft:Tags");
    shell.msg("submitdraft");
    shell.msg("lesson:open");
    assert_eq!(lesson_projects(&shell), ["Tags"]);

    shell.msg("home");
    shell.msg(&format!("delproject:{}", shell.project_index("Tags")));
    shell.msg("confirmdelproject");
    assert_eq!(shell.saved_lessons().project, None);
    shell.msg("newproject:Personal");
    shell.msg("home");
    let mine = shell.project_index("New project");
    shell.msg(&format!("renameproject:{mine}"));
    shell.msg("draft:Lessons");
    shell.msg("submitdraft");
    shell.msg("lesson:open");
    shell.settle_page();
    assert_eq!(shell.lesson(), at_step(0));
    assert_eq!(lesson_projects(&shell), ["Lessons (2)"]);
}

#[test]
fn a_selection_that_hides_the_named_control_is_cleared_first() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::started(size);
        let asks = |player: &Player| {
            let text = player.shell.lesson_text().expect("a card shows");
            text.contains("an empty spot of the view first")
        };
        let select_the_axis = |player: &mut Player| {
            // Clear of the dimensions of the outline.
            let axis = player.shell.sketch_point(0.0, 8.0);
            player.press(axis);
            let offered = player.shell.deselected_actions();
            assert!(
                offered.contains(&"Finish".to_owned()),
                "{size:?}: {offered:?}"
            );
        };
        let press_an_empty_spot = |player: &mut Player| {
            let empty = player.shell.sketch_point(-10.0, 25.0);
            player.press(empty);
            assert_eq!(player.shell.deselected_actions(), [""; 0], "{size:?}");
        };
        player.start_sketch();
        select_the_axis(&mut player);
        assert!(!asks(&player), "{size:?}: the bar never offers Rect");
        press_an_empty_spot(&mut player);
        player.outline();
        player.hole();
        select_the_axis(&mut player);
        assert_eq!(player.shell.text_bounds("Finish and extrude"), None);
        assert!(asks(&player), "{size:?}");
        press_an_empty_spot(&mut player);
        assert!(!asks(&player), "{size:?}");
        player.solid();
        player.look_around();
        player.round();
        player.open_sketch();
        select_the_axis(&mut player);
        assert!(!asks(&player), "{size:?}: the page still shows Finish");
    }
}

#[test]
fn a_selected_plane_hides_only_what_the_bar_offers_without_it() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    assert_eq!(player.shell.deselected_actions(), [""; 0]);
    let crossing = player.shell.world_point([0.0; 3]);
    player.press(crossing + iced::Vector::new(0.0, 25.0));
    assert_eq!(player.shell.deselected_actions(), ["Sketch"]);
}

#[test]
fn the_card_is_reached_with_f6_and_hidden_with_esc() {
    let _serial = serial();
    let mut player = Player::started(DESKTOP);
    let shell = &mut player.shell;
    let mut seen = Vec::new();
    while shell.ui_ring().as_deref() != Some("Close") {
        assert!(seen.len() < 12, "F6 never reaches the card: {seen:?}");
        shell.ui_key("F6");
        seen.push(shell.ui_ring());
    }
    shell.ui_key("End");
    assert_eq!(shell.ui_ring().as_deref(), Some("Skip"));
    shell.ui_key("Escape");
    assert_eq!(shell.lesson(), "hidden");
}
