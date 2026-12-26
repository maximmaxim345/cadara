//! A user who plays the guided lessons with real clicks, taps and keys.
#![allow(dead_code, reason = "each test file plays with a part of it")]

use cadara_lib::harness::ShellHarness;
use iced::Point;
use modeling_module::operation::sketch::Point2D;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
pub fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

pub const DESKTOP: (f32, f32) = (1280.0, 800.0);
pub const PHONE: (f32, f32) = (390.0, 844.0);

pub enum FingerIs {
    Down,
    Moving,
    Up,
}

/// A user who follows the card, with a mouse or with a finger.
pub struct Player {
    pub shell: ShellHarness,
    pub touch: bool,
    pub window: (f32, f32),
    /// The controls of the card's text pressed since [`Player::follows`].
    pub pressed: Vec<String>,
    /// Where the long sides of the outline lie, in millimeters.
    pub sides: [f64; 2],
}

impl Player {
    /// A new user in the empty part of a new project.
    pub fn new((width, height): (f32, f32)) -> Self {
        let mut shell = ShellHarness::first_launch();
        shell.resize(width, height);
        shell.msg("newproject:Personal");
        shell.msg("newdoc");
        shell.settle_page();
        Self {
            shell,
            touch: width < 600.0,
            window: (width, height),
            pressed: Vec::new(),
            sides: [-15.0, 15.0],
        }
    }

    /// A user who took the offer.
    pub fn started(size: (f32, f32)) -> Self {
        let mut player = Self::new(size);
        assert_eq!(player.shell.lesson(), "offer");
        player.press_text("Show me");
        player
    }

    pub fn press(&mut self, at: Point) {
        if self.touch {
            self.shell.page_tap(at);
        } else {
            self.shell.page_click(at);
        }
    }

    /// Settles only after both presses, so a slow machine doesn't make them two single ones.
    pub fn press_twice(&mut self, at: Point) {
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

    pub fn text_at(&self, label: &str) -> Point {
        let window = self.window;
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

    pub fn press_text(&mut self, label: &str) {
        let at = self.text_at(label);
        self.press(at);
    }

    /// Presses the control `label` where `Show me` points, which the card must name.
    pub fn press_named(&mut self, label: &str) {
        let text = self.shell.lesson_text().expect("a card shows");
        assert!(
            text.contains(&format!("[{label}]")),
            "`{label}` isn't in the card: {text}"
        );
        let ring = self.ring_around(label, text.matches('[').count());
        assert_one_control(ring);
        self.press(ring.center());
        self.pressed.push(label.to_owned());
    }

    /// The ring once it lies around `label`, one of the `named` controls it goes through.
    pub fn ring_around(&mut self, label: &str, named: usize) -> iced::Rectangle {
        let mut others = Vec::new();
        for _ in 0..named {
            self.shell.msg("lesson:showme");
            self.shell.settle_page();
            let ring = self.shell.lesson_ring();
            let ring = ring.unwrap_or_else(|| {
                let card = self.shell.lesson_text();
                panic!(
                    "no ring for `{label}` of {card:?} in {:?}",
                    self.shell.texts()
                )
            });
            let texts = self.shell.texts_beside_card();
            let mut inside = texts.iter().filter(|(_, at)| ring.contains(at.center()));
            if inside.any(|(text, _)| text == label) {
                return ring;
            }
            others.push(ring);
        }
        panic!("no ring is around `{label}`, but at {others:?}");
    }

    /// Presses Skip, on a phone after a tap on the card's line.
    pub fn skip(&mut self) {
        if self.shell.text_bounds("Skip").is_none() {
            self.shell.msg("lesson:unfold");
            self.shell.settle_page();
        }
        self.press_text("Skip");
    }

    /// Runs `step` and checks that it used every control the card named before it.
    pub fn follows(&mut self, step: impl FnOnce(&mut Self)) {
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

    pub fn enter(&mut self) {
        self.shell.page_key("Enter");
    }

    /// Types `value` into the number field that waits for it, or into the one `field` names on
    /// a phone, and confirms it.
    pub fn value(&mut self, field: &str, value: &str) {
        if self.touch {
            self.press_text(field);
        }
        self.shell.page_type(value);
        self.enter();
    }

    /// Accepts the open dialog, which the card must lead through.
    pub fn accept(&mut self) {
        let text = self.shell.lesson_text().expect("a card shows");
        assert!(!text.contains("[Cancel]"), "a wrong dialog: {text}");
        if self.touch {
            self.press_named("Accept");
        } else {
            self.enter();
        }
    }

    pub fn start_sketch(&mut self) {
        let crossing = self.shell.world_point([0.0; 3]);
        self.press(crossing + iced::Vector::new(0.0, 25.0));
        self.press_named("Sketch on it");
    }

    /// Draws the outline from the lower left, 60 by 30 mm.
    pub fn outline(&mut self) {
        self.rectangle(Point2D::new(-30.0, -15.0), ["60", "30"]);
    }

    /// Draws a rectangle from its lower left corner with typed `sides`.
    pub fn rectangle(&mut self, corner: Point2D, sides: [&str; 2]) {
        self.press_named("Rect");
        let corner = self.shell.sketch_point(corner.x, corner.y);
        self.press(corner);
        if self.touch {
            self.value("0", sides[0]);
            self.shell.page_type(sides[1]);
        } else {
            let to = corner + iced::Vector::new(80.0, -40.0);
            self.shell
                .page_event(&iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                    position: to,
                }));
            self.shell.settle_page();
            self.shell.page_type(sides[0]);
            self.shell.page_key("Tab");
            self.shell.page_type(sides[1]);
        }
        self.enter();
    }

    /// Draws the outline by clicks alone, which gives it no dimensions.
    pub fn outline_without_numbers(&mut self) {
        self.press_text("Rect");
        // Lower than the usual one, clear of the card on a desktop.
        self.sides = [-20.0, 10.0];
        for (x, y) in [(-30.0, self.sides[0]), (30.0, self.sides[1])] {
            let corner = self.shell.sketch_point(x, y);
            self.press(corner);
        }
    }

    pub fn hole(&mut self) {
        self.press_named("Circle");
        let at = self.shell.sketch_point(22.0, 0.0);
        self.press(at);
        self.value("⌀ 0 mm", "6");
    }

    pub fn solid(&mut self) {
        self.extrude("4");
    }

    /// Makes the shape in the open sketch `depth` deep.
    pub fn extrude(&mut self, depth: &str) {
        self.press_named("Finish and extrude");
        self.value("Depth", depth);
        self.accept();
    }

    /// Turns the part as the card says.
    pub fn look_around(&mut self) {
        let part = self.shell.world_point([-30.0, -15.0, 0.0]);
        let beside = if self.touch {
            part
        } else {
            part + iced::Vector::new(-20.0, 60.0)
        };
        let across = if self.touch { 72.0 } else { 180.0 };
        self.orbit(beside, iced::Vector::new(across, 0.0));
    }

    /// Drags `from` a spot beside the part by `along`, with Shift held or with two fingers.
    pub fn orbit(&mut self, from: Point, along: iced::Vector) {
        use iced::keyboard::{Event::ModifiersChanged, Modifiers};
        use iced::mouse::{Button, Event as Mouse};
        let steps = (1..=12u8).map(|step| along * (f32::from(step) / 12.0));
        if self.touch {
            let fingers = [iced::Vector::ZERO, iced::Vector::new(80.0, 0.0)];
            for (id, apart) in fingers.into_iter().enumerate() {
                self.finger(id as u64, from + apart, FingerIs::Down);
            }
            for moved in steps {
                for (id, apart) in fingers.into_iter().enumerate() {
                    self.finger(id as u64, from + apart + moved, FingerIs::Moving);
                }
            }
            for (id, apart) in fingers.into_iter().enumerate() {
                self.finger(id as u64, from + apart + along, FingerIs::Up);
            }
        } else {
            let shift = |held| iced::Event::Keyboard(ModifiersChanged(held));
            let mouse = |event| iced::Event::Mouse(event);
            self.shell.page_event(&shift(Modifiers::SHIFT));
            self.shell
                .page_event(&mouse(Mouse::CursorMoved { position: from }));
            self.shell
                .page_event(&mouse(Mouse::ButtonPressed(Button::Left)));
            for moved in steps {
                let position = from + moved;
                self.shell
                    .page_event(&mouse(Mouse::CursorMoved { position }));
            }
            self.shell
                .page_event(&mouse(Mouse::ButtonReleased(Button::Left)));
            self.shell.page_event(&shift(Modifiers::empty()));
        }
        self.shell.settle_page();
    }

    pub fn finger(&mut self, id: u64, position: Point, is: FingerIs) {
        use iced::touch::{Event, Finger};
        let id = Finger(id);
        self.shell.page_event(&iced::Event::Touch(match is {
            FingerIs::Down => Event::FingerPressed { id, position },
            FingerIs::Moving => Event::FingerMoved { id, position },
            FingerIs::Up => Event::FingerLifted { id, position },
        }));
    }

    /// Drags from `from` to `to` with the left button or one finger.
    pub fn drag(&mut self, from: Point, to: Point) {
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

    pub fn pick_corners(&mut self) {
        self.press_named("View");
        self.press_named("Home view");
        for y in self.sides {
            let edge = self.shell.world_point([30.0, y, 2.0]);
            self.press(edge);
        }
    }

    pub fn round(&mut self) {
        self.pick_corners();
        self.press_named("Fillet");
        self.value("Radius", "8");
        self.accept();
    }

    /// Opens the panel with the lists, which a phone keeps closed.
    pub fn show_lists(&mut self) {
        if self.touch {
            self.shell.msg("drawer");
            self.shell.settle_page();
        }
    }

    pub fn open_sketch(&mut self) {
        self.show_lists();
        let row = self.text_at("Sketch 1");
        self.press_twice(row);
        self.pressed.push("Sketch 1".to_owned());
    }

    pub fn resize(&mut self) {
        self.open_sketch();
        self.press_text("60 mm");
        self.shell.page_type("80");
        self.enter();
        self.press_named("Finish");
    }

    /// Plays the lesson up to the step after `steps` ones.
    pub fn plays(&mut self, steps: usize) {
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

pub fn assert_one_control(ring: iced::Rectangle) {
    assert!(ring.width < 280.0 && ring.height < 90.0, "{ring:?}");
}

impl Player {
    /// Asks the card to show where its controls are and checks that the ring is around `label`.
    pub fn shows(&mut self, label: &str) {
        let ring = self.ring();
        let at = self.text_at(label);
        assert!(ring.contains(at), "`{label}` at {at:?} is not in {ring:?}");
    }

    /// The ring after a press on `Show me`, which is no larger than a control.
    pub fn ring(&mut self) -> iced::Rectangle {
        self.press_text("Show me");
        let ring = self.shell.lesson_ring().expect("a ring");
        assert_one_control(ring);
        ring
    }

    pub fn shows_nothing(&self) {
        assert_eq!(self.shell.text_bounds("Show me"), None);
        assert_eq!(self.shell.lesson_ring(), None);
    }

    /// Turns the wheel over `at` until a row there is back at its start.
    pub fn wheel_back(&mut self, at: Point) {
        use iced::mouse::{Event as Mouse, ScrollDelta};
        let delta = ScrollDelta::Lines { x: 0.0, y: 5.0 };
        let moved = Mouse::CursorMoved { position: at };
        let turns = [Mouse::WheelScrolled { delta }; 10];
        for event in std::iter::once(moved).chain(turns) {
            self.shell.page_event(&iced::Event::Mouse(event));
        }
        self.shell.settle_page();
    }

    pub fn rename_document(&mut self, name: &str) {
        for message in ["docrename", &format!("docname:{name}"), "doccommit"] {
            self.shell.msg(message);
        }
        self.shell.settle_page();
    }
}

/// The steps of the key tag.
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
pub fn at_step(done: usize) -> String {
    let ticked = STEPS[..done].join(" ");
    STEPS.get(done).map_or_else(
        || format!("key-tag at its end, done {ticked}"),
        |step| format!("key-tag at {step}, done {ticked}"),
    )
}
