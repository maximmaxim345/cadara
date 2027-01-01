//! The lessons after the first, played as their cards say (`docs/specs/lessons.md`).
#![cfg(debug_driver)]

#[path = "common/player.rs"]
mod player;

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::joint::JointChange;
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use player::{serial, Player, DESKTOP, PHONE};

/// A spot of the view beside every part, on a phone and on a desktop.
const EMPTY: iced::Point = iced::Point::new(200.0, 640.0);

/// A step by its id and what the user does in it, one part for each text the card shows.
type Played = (&'static str, &'static [fn(&mut Player)]);

const BRACKET: &[Played] = &[
    ("parameter", &[Player::name_a_size]),
    ("start-sketch", &[Player::start_sketch]),
    ("outline", &[Player::draw_an_l]),
    ("equal", &[Player::equal_legs]),
    ("length", &[Player::set_the_length]),
    ("thickness", &[Player::name_both_ends]),
    ("solid", &[|player| player.extrude("20")]),
    ("retune", &[Player::double_the_thickness]),
];

const PLATE: &[Played] = &[
    ("start-sketch", &[Player::start_sketch]),
    (
        "outline",
        &[|player| player.rectangle(Point2D::new(-40.0, -20.0), ["80", "40"])],
    ),
    ("solid", &[|player| player.extrude("10")]),
    ("hollow", &[Player::hollow]),
    ("drill", &[Player::drill]),
    ("row", &[Player::repeat_the_hole]),
    (
        "opening",
        &[Player::sketch_on_the_floor, Player::cut_the_floor],
    ),
];

const KNOB: &[Played] = &[
    ("start-sketch", &[Player::start_upright]),
    ("outline", &[Player::draw_half]),
    (
        "turn",
        &[|player| player.press_named("Finish"), Player::revolve],
    ),
    ("chamfer", &[Player::chamfer]),
    ("shaft", &[Player::drill_the_shaft]),
];

const HINGE: &[Played] = &[
    ("insert", &[Player::insert_a_leaf]),
    ("second", &[Player::insert_a_leaf]),
    ("joint", &[Player::join_the_leaves]),
    ("pin", &[Player::insert_the_pin]),
    ("seat", &[Player::put_the_pin_in]),
    ("swing", &[Player::swing]),
];

/// What the harness reads while the first `at` of `steps` are done.
fn at(lesson: &str, steps: &[Played], at: usize) -> String {
    let done: Vec<&str> = steps[..at].iter().map(|(id, _)| *id).collect();
    let done = done.join(" ");
    let done = format!("done {done}");
    steps.get(at).map_or_else(
        || format!("{lesson} at its end, {done}"),
        |(id, _)| format!("{lesson} at {id}, {done}"),
    )
}

impl Player {
    /// A user in an empty part with `lesson` started.
    fn learns(lesson: &str, size: (f32, f32)) -> Self {
        let mut player = Self::new(size);
        player.shell.msg(&format!("lesson:start:{lesson}"));
        player.shell.settle_page();
        player
    }

    /// Follows the texts of the first `count` of `steps`.
    fn follows_steps(&mut self, lesson: &str, steps: &[Played], count: usize) {
        for (n, (_, parts)) in steps[..count].iter().enumerate() {
            assert_eq!(self.shell.lesson(), at(lesson, steps, n));
            for part in *parts {
                self.follows(part);
            }
        }
        assert_eq!(self.shell.lesson(), at(lesson, steps, count));
    }

    /// The sketch being drawn.
    fn drawn(&self) -> Sketch {
        let data = self.shell.tab_data().expect("a document is open");
        let view = self.shell.project_view().expect("a document is open");
        let data = view
            .open_data_by_id::<ModelingModule>(data)
            .expect("a part is open");
        let draft = data.session_data.draft.as_ref().expect("a sketch is open");
        match &draft.item.operation {
            ModelingOperation::Sketch(sketch) => sketch.clone(),
            other => panic!("{other:?} is no sketch"),
        }
    }

    /// Presses the `n`-th line drawn, a third along, clear of the number at its middle.
    fn press_side(&mut self, n: usize) {
        let sketch = self.drawn();
        let lines = sketch
            .entities
            .iter()
            .filter_map(|(_, entity)| match entity {
                SketchEntity::Line { start, end } => {
                    Some((sketch.point_position(*start)?, sketch.point_position(*end)?))
                }
                _ => None,
            });
        let (from, to) = lines.clone().nth(n).expect("the line is drawn");
        let at = |a: f64, b: f64| a + (b - a) / 3.0;
        let at = self.shell.sketch_point(at(from.x, to.x), at(from.y, to.y));
        self.press(at);
    }

    /// The length of the `n`-th line drawn.
    fn side(&self, n: usize) -> f64 {
        let sketch = self.drawn();
        let (_, line) = &sketch.entities[n];
        let SketchEntity::Line { start, end } = line else {
            panic!("{line:?} is no line");
        };
        let at = |id| sketch.point_position(id).expect("the line has its ends");
        let (a, b): (Point2D, Point2D) = (at(*start), at(*end));
        (a.x - b.x).hypot(a.y - b.y)
    }

    fn draw(&mut self, corners: &[(f64, f64)]) {
        self.press_named("Line");
        for (x, y) in corners.iter().chain(&corners[..1]) {
            let corner = self.shell.sketch_point(*x, *y);
            self.press(corner);
        }
    }

    /// Types `value` into the number shown at the selected line.
    fn size_of_side(&mut self, n: usize, value: &str) {
        self.press_side(n);
        let texts = self.shell.texts();
        let number = texts
            .iter()
            .find(|text| text.ends_with(" mm  +"))
            .unwrap_or_else(|| panic!("no number at the line in {texts:?}"));
        self.press_text(number);
        self.shell.page_type(value);
        self.enter();
    }

    fn name_a_size(&mut self) {
        self.show_lists();
        if self.touch {
            self.press_text("+ Parameter");
            self.pressed.push("+ Parameter".to_owned());
        } else {
            self.press_named("+ Parameter");
        }
        self.shell.page_type("thickness");
        if self.touch {
            let value = self.shell.field_bounds("parameter-expression");
            self.press(value.expect("the row has a value").center());
        } else {
            self.shell.page_key("Tab");
        }
        self.shell.page_type("4");
        self.enter();
        self.close_lists();
    }

    fn close_lists(&mut self) {
        if self.touch {
            self.shell.msg("drawer");
            self.shell.settle_page();
        }
    }

    fn draw_an_l(&mut self) {
        self.draw(&[
            (-38.0, -34.0),
            (-38.0, 33.0),
            (-18.0, 33.0),
            (-18.0, -14.0),
            (30.0, -14.0),
            (30.0, -34.0),
        ]);
    }

    fn equal_legs(&mut self) {
        self.press_side(0);
        self.press_side(5);
        self.press_named("Equal");
        assert!((self.side(0) - self.side(5)).abs() < 1e-6);
    }

    fn set_the_length(&mut self) {
        self.size_of_side(5, "60");
        assert!((self.side(0) - 60.0).abs() < 1e-6, "the rule holds");
    }

    fn name_both_ends(&mut self) {
        for side in [4, 1] {
            let shown = self.shell.lesson();
            assert!(shown.starts_with("shelf-bracket at thickness"), "{shown}");
            self.size_of_side(side, "thickness");
            assert!((self.side(side) - 4.0).abs() < 1e-6);
        }
    }

    fn double_the_thickness(&mut self) {
        self.show_lists();
        self.press_text("4 mm");
        self.shell.page_type("8");
        self.enter();
        self.close_lists();
    }

    fn hollow(&mut self) {
        let top = self.shell.world_point([0.0, 0.0, 10.0]);
        self.press(top);
        if self.touch {
            self.press_named("More");
        }
        self.press_named("Shell, face open");
        self.value("Thickness", "2");
        self.accept();
    }

    fn drill(&mut self) {
        if self.touch {
            self.press_named("More");
        }
        self.press_named("Hole");
        let floor = self.shell.world_point([-26.0, -6.0, 2.0]);
        self.press(floor);
        if !self.touch {
            self.shell.page_type("5");
            self.enter();
        }
        self.accept();
    }

    fn repeat_the_hole(&mut self) {
        if self.touch {
            self.show_lists();
            self.press_text("Hole 1");
            self.pressed.push("Hole 1".to_owned());
            self.close_lists();
            self.press_named("More");
        } else {
            self.press_named("Hole 1");
        }
        self.press_named("Pattern");
        self.accept();
    }

    fn sketch_on_the_floor(&mut self) {
        if self.touch {
            self.press_twice(EMPTY);
        }
        let floor = self.shell.world_point([10.0, 8.0, 2.0]);
        self.press(floor);
        self.press_named("Sketch on face");
    }

    fn cut_the_floor(&mut self) {
        self.press_named("Rect");
        for (x, y) in [(-15.0, -1.0), (15.0, 7.0)] {
            let corner = self.shell.sketch_point(x, y);
            self.press(corner);
        }
        self.press_named("Finish and extrude");
        self.press_named("Flip");
        self.accept();
    }

    fn start_upright(&mut self) {
        let corner = self.shell.world_point([0.0, 0.0, 0.0]);
        let across = if self.touch { 90.0 } else { 88.0 };
        self.press(corner + iced::Vector::new(across, -150.0));
        self.press_named("Sketch on it");
    }

    fn draw_half(&mut self) {
        self.draw(&[
            (0.0, -34.0),
            (-14.0, -34.0),
            (-14.0, -10.0),
            (-30.0, -10.0),
            (-30.0, 18.0),
            (0.0, 18.0),
        ]);
    }

    fn revolve(&mut self) {
        if self.touch {
            self.press_named("More");
        }
        self.press_named("Revolve");
        let axis = self.shell.world_point([0.0, 0.0, -20.0]);
        self.press(axis);
        self.accept();
    }

    /// The point of a circle around the knob's axis nearest to the viewer.
    fn rim(&self, radius: f64, height: f64) -> iced::Point {
        let out = radius / std::f64::consts::SQRT_2;
        self.shell.world_point([out, -out, height])
    }

    fn chamfer(&mut self) {
        let rim = self.rim(30.0, 18.0);
        self.press(rim);
        self.press_named("Chamfer");
        self.value("Distance", "3");
        self.accept();
    }

    fn drill_the_shaft(&mut self) {
        let beside = if self.touch {
            iced::Point::new(100.0, 640.0)
        } else {
            iced::Point::new(420.0, 620.0)
        };
        self.orbit(beside, iced::Vector::new(0.0, -260.0));
        let rim = self.rim(14.0, -34.0);
        self.press(rim);
        if self.touch {
            self.press_named("More");
        }
        self.press_named("Hole at center");
        if !self.touch {
            self.shell.page_type("6");
            self.enter();
        }
        self.accept();
    }
}

/// A spot on the shoulder of the pin, from its axis and its low end.
const PIN_RING: [f64; 3] = [2.5, -2.5, 2.5];

impl Player {
    /// Inserts the part `name` of the project, which the card names.
    fn insert(&mut self, name: &str) {
        self.press_named("Insert");
        let row = self.ring_around(name, 3).center();
        self.press_twice(row);
        self.pressed.push(name.to_owned());
        self.accept();
    }

    fn insert_a_leaf(&mut self) {
        self.insert("Hinge leaf");
    }

    fn insert_the_pin(&mut self) {
        self.insert("Hinge pin");
    }

    fn put_the_pin_in(&mut self) {
        self.press_named("Joint");
        let [min, max] = self.bounds_of_the_pin();
        let ring = self.shell.world_point([
            f64::midpoint(min[0], max[0]) + PIN_RING[0],
            f64::midpoint(min[1], max[1]) + PIN_RING[1],
            min[2] + PIN_RING[2],
        ]);
        self.press(ring);
        let top = self.shell.world_point([2.0, -2.0, 40.0]);
        self.press(top);
        self.accept();
    }

    /// Presses the tops of both barrels, the right one first.
    fn press_the_tops(&mut self) {
        for x in [49.0, 0.0] {
            let top = self.shell.world_point([x + 2.0, -2.0, 20.0]);
            self.press(top);
        }
    }

    fn join_the_leaves(&mut self) {
        self.press_named("Joint");
        self.press_the_tops();
        self.press_named("Revolute");
        self.accept();
    }

    fn swing(&mut self) {
        if self.touch {
            self.press_twice(EMPTY);
        }
        let from = self.shell.world_point([25.0, -4.0, 32.0]);
        let to = self.shell.world_point([-4.0, -25.0, 32.0]);
        self.drag(from, to);
    }

    /// Goes to the page of the project the lessons are in.
    fn shows_the_lessons(&mut self) {
        for listed in 0..3 {
            self.shell.msg("home");
            self.shell.msg(&format!("openproject:{listed}"));
            self.shell.settle_page();
            if self.shell.text_bounds("Hinge leaf").is_some() {
                return;
            }
        }
        panic!("no project page lists the leaf");
    }

    /// Turns the hinge to `degrees` and gives what the Interference tool finds.
    fn overlaps_at(&mut self, degrees: f64) -> String {
        let data = self.shell.tab_data().expect("a document is open");
        let view = self.shell.project_view().expect("a document is open");
        let assembly = view.open_data_by_id::<AssemblyModule>(data);
        let assembly = assembly.expect("an assembly is open");
        let id = assembly.persistent.joints()[0].id;
        let change = JointChange::SetAngle(degrees);
        let turn = AssemblyTransaction::EditJoint { id, change };
        self.shell.change_assembly(data, turn);
        self.shell.workspace_msg("interference");
        self.shell.settle_page();
        let dump = self.shell.dump();
        self.shell.workspace_msg("interference");
        let mut lines = dump.into_iter();
        let line = lines.find(|line| line.contains("dump interference"));
        line.expect("the tool is open")
    }

    /// The low and the high corner of the box around the pin.
    fn bounds_of_the_pin(&self) -> [[f64; 3]; 2] {
        let mut lines = self.shell.dump().into_iter();
        let line = lines.find(|line| line.starts_with("debug dump instance: Hinge pin"));
        let line = line.expect("the pin is placed");
        let bounds = line
            .split("bounds=")
            .nth(1)
            .expect("the line has its bounds");
        let bounds = bounds.split(" overrides=").next().unwrap_or_default();
        let other = |c: char| !(c.is_ascii_digit() || "-.e".contains(c));
        let numbers = bounds.split(other).filter_map(|text| text.parse().ok());
        let numbers: Vec<f64> = numbers.collect();
        [0, 3].map(|n| [numbers[n], numbers[n + 1], numbers[n + 2]])
    }

    /// How many documents of the project on screen have this name.
    fn documents_named(&self, name: &str) -> usize {
        let view = self.shell.project_view().expect("a document is open");
        view.documents().filter(|d| d.name() == name).count()
    }
}

impl Player {
    fn undo(&mut self) {
        self.shell.driver_msg("undo");
        self.shell.settle_page();
    }

    /// The card is at a number no size reads, with no line that points anywhere.
    fn has_nothing_to_change(&self) {
        let shown = self.shell.lesson();
        assert!(shown.starts_with("shelf-bracket at retune"), "{shown}");
        let text = self.shell.lesson_text().expect("a card shows");
        assert!(text.starts_with("No size of this part reads"), "{text}");
    }

    fn says(&self, words: &str) {
        let text = self.shell.lesson_text().expect("a card shows");
        assert!(text.contains(words), "no `{words}` in: {text}");
    }
}

/// Plays `steps` of `lesson` to the end with the mouse and with taps on a phone.
fn plays_to_the_end(lesson: &str, steps: &[Played]) {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::learns(lesson, size);
        player.follows_steps(lesson, steps, steps.len());
        assert!(player.shell.saved_lessons().done.contains_key(lesson));
    }
}

#[test]
fn the_card_leads_through_the_shelf_bracket() {
    plays_to_the_end("shelf-bracket", BRACKET);
}

#[test]
fn the_card_leads_through_the_wall_plate() {
    plays_to_the_end("wall-plate", PLATE);
}

#[test]
fn the_card_leads_through_the_knob() {
    plays_to_the_end("knob", KNOB);
}

/// The Hole's tall sheet shows the plate at the top of the window, where the card opens next.
#[test]
fn the_card_of_a_phone_opens_beside_the_plate_after_each_step() {
    let _serial = serial();
    let mut player = Player::learns("wall-plate", PHONE);
    player.follows_steps("wall-plate", PLATE, 3);
    for (n, (step, parts)) in PLATE.iter().enumerate().take(5).skip(3) {
        for part in *parts {
            player.follows(part);
        }
        assert_eq!(player.shell.lesson(), at("wall-plate", PLATE, n + 1));
        let before = player.shell.camera();
        player.shell.msg("lesson:unfold");
        player.shell.settle_page();
        let card = player.shell.lesson_card().expect("the card shows");
        for along in (0..=20).map(|part| f64::from(part) / 20.0 - 0.5) {
            for [x, y] in [[along, -0.5], [along, 0.5], [-0.5, along], [0.5, along]] {
                for z in [0.0, 10.0] {
                    let shown = player.shell.world_point([x * 80.0, y * 40.0, z]);
                    assert!(
                        !card.contains(shown),
                        "after {step} the card at {card:?} covers the plate at {shown:?}"
                    );
                }
            }
        }
        assert_eq!(player.shell.camera(), before, "opening it moves nothing");
        player.shell.msg("lesson:fold");
        player.shell.settle_page();
    }
}

/// Starts the hinge from its card in the Learning Center.
fn hinge(size: (f32, f32)) -> Player {
    let mut player = Player::new(size);
    player.shell.msg("lesson:open:hinge");
    player.shell.settle_page();
    // Picks the text for this pointer, too far from `EMPTY` for a double tap with the next one.
    player.press(iced::Point::new(100.0, 560.0));
    player
}

#[test]
fn the_card_leads_through_the_hinge() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = hinge(size);
        assert_eq!(player.shell.tab_kind(), Some("Assembly"));
        player.follows_steps("hinge", HINGE, HINGE.len());
        player.says("Both leaves come from");
        assert!(player.shell.saved_lessons().done.contains_key("hinge"));
    }
}

#[test]
fn a_joint_that_lets_nothing_turn_is_no_hinge() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = hinge(size);
        player.follows_steps("hinge", HINGE, 2);
        player.press_named("Joint");
        player.press_the_tops();
        player.accept();
        assert_eq!(player.shell.lesson(), at("hinge", HINGE, 2));
        player.says("[Rigid 1] lets nothing turn.");
        if player.touch {
            player.says("The button at the bottom left opens the Joints list.");
            player.show_lists();
        }
        let row = player.text_at("Rigid 1");
        player.press_twice(row);
        assert!(!player.shell.lesson_text().unwrap().contains("round top"));
        player.press_named("Revolute");
        player.accept();
        assert_eq!(player.shell.lesson(), at("hinge", HINGE, 3));
    }
}

#[test]
fn undo_takes_the_hinge_apart_but_keeps_that_it_swung() {
    let _serial = serial();
    let mut player = hinge(DESKTOP);
    player.follows_steps("hinge", HINGE, HINGE.len());
    player.undo();
    assert_eq!(player.shell.lesson(), at("hinge", HINGE, HINGE.len()));
    for apart in [
        "hinge at seat, done insert second joint pin swing",
        "hinge at pin, done insert second joint swing",
        "hinge at joint, done insert second swing",
    ] {
        player.undo();
        assert_eq!(player.shell.lesson(), apart);
    }
}

#[test]
fn skipped_steps_leave_nothing_to_join_or_swing() {
    let _serial = serial();
    let mut player = hinge(DESKTOP);
    player.skip();
    player.skip();
    player.says("A joint needs two parts.");
    player.shows_nothing();
    player.skip();
    player.skip();
    player.says("There is no third part to join yet.");
    player.shows_nothing();
    player.skip();
    player.says("No joint lets a part turn yet.");
    player.shows_nothing();
    for _ in 0..=HINGE.len() {
        player.skip();
    }
    player.says("You skipped some steps.");
}

#[test]
fn the_leaves_of_the_hinge_swing_clear_of_each_other_and_of_the_pin() {
    let _serial = serial();
    let mut player = hinge(DESKTOP);
    player.follows_steps("hinge", HINGE, 5);
    for degrees in [0.0, -90.0, -180.0] {
        let found = player.overlaps_at(degrees);
        assert!(found.contains("overlaps=[]"), "{found}");
        assert!(
            found.contains("touching=[Hinge leaf+Hinge leaf 2, Hinge leaf 2+Hinge pin]"),
            "{found}"
        );
    }
}

/// The pin turns with the leaf its joint holds it on, and its head stays on top.
#[test]
fn the_pin_sits_in_the_hinge_with_its_head_on_top() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = hinge(size);
        player.follows_steps("hinge", HINGE, HINGE.len());
        let [[.., low], [.., high]] = player.bounds_of_the_pin();
        assert!(
            (low + 1.0).abs() < 0.05 && (high - 42.5).abs() < 0.05,
            "{low} {high}"
        );
    }
}

#[test]
fn a_deleted_leaf_is_back_once_the_lesson_goes_on() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = hinge(size);
        player.follows_steps("hinge", HINGE, 2);
        player.shows_the_lessons();
        player.shell.msg("deldoc:1");
        player.shell.msg("confirmdel");
        player.shell.msg("lesson:open:hinge");
        player.shell.settle_page();
        for name in ["Hinge", "Hinge leaf", "Hinge pin"] {
            assert_eq!(player.documents_named(name), 1, "{name}");
        }
        assert_eq!(player.shell.lesson(), at("hinge", HINGE, 0));
        for row in ["Missing part", "Missing part 2"] {
            player.says(&format!("The part of [{row}] was deleted."));
            assert!(!player.shell.lesson_text().unwrap().contains("empty spot"));
            player.show_lists();
            player.text_at(row);
            player.close_lists();
            player.shell.workspace_msg("partdelete:0");
            player.shell.settle_page();
        }
        assert!(!player.shell.lesson_text().unwrap().contains("Missing"));
        player.follows_steps("hinge", HINGE, HINGE.len());
    }
}

#[test]
fn one_undo_on_the_projects_page_takes_a_started_hinge_back() {
    let _serial = serial();
    let mut player = hinge(DESKTOP);
    player.shows_the_lessons();
    assert!(player.shell.text_bounds("Hinge leaf").is_some());
    player.shell.command_key("z");
    player.shell.settle_page();
    let texts = player.shell.texts();
    assert!(!texts.iter().any(|text| text == "Hinge leaf"), "{texts:?}");
    player.shell.msg("lesson:open:hinge");
    player.shell.settle_page();
    assert_eq!(player.documents_named("Hinge leaf"), 1);
}

#[test]
fn a_dialog_the_hinge_goes_without_is_to_be_cancelled() {
    let _serial = serial();
    let mut player = hinge(DESKTOP);
    player.follows_steps("hinge", HINGE, 2);
    player.shell.workspace_msg("move:1");
    player.shell.settle_page();
    player.says("Move is open, but the lesson goes on without it.");
    player.press_named("Cancel");
    player.join_the_leaves();
    assert_eq!(player.shell.lesson(), at("hinge", HINGE, 3));
}

#[test]
fn a_hinge_started_again_places_the_same_leaf() {
    let _serial = serial();
    let mut player = hinge(DESKTOP);
    player.shell.msg("lesson:done");
    player.shell.msg("lesson:open:hinge");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), at("hinge", HINGE, 0));
    for (name, count) in [
        ("Hinge", 1),
        ("Hinge 2", 1),
        ("Hinge leaf", 1),
        ("Hinge pin", 1),
    ] {
        assert_eq!(player.documents_named(name), count, "{name}");
    }
}

#[test]
fn undo_opens_a_step_again() {
    let _serial = serial();
    let mut player = Player::learns("wall-plate", DESKTOP);
    player.follows_steps("wall-plate", PLATE, 6);
    player.undo();
    assert_eq!(player.shell.lesson(), at("wall-plate", PLATE, 5));
    player.undo();
    assert_eq!(player.shell.lesson(), at("wall-plate", PLATE, 4));
    player.shell.driver_msg("redo");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), at("wall-plate", PLATE, 5));
}

#[test]
fn a_hole_drawn_in_the_outline_is_none_to_repeat() {
    let _serial = serial();
    let mut player = Player::learns("wall-plate", DESKTOP);
    player.follows_steps("wall-plate", PLATE, 2);
    player.shell.driver_msg("tool:circle");
    for (x, y) in [(-26.0, -6.0), (-23.0, -6.0)] {
        let at = player.shell.sketch_point(x, y);
        player.press(at);
    }
    player.extrude("10");
    player.hollow();
    assert_eq!(player.shell.lesson(), at("wall-plate", PLATE, 4));
    player.skip();
    player.says("There is no hole to repeat yet.");
    player.shows_nothing();
}

#[test]
fn a_parameter_no_size_reads_leaves_nothing_to_change() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut player = Player::learns("shelf-bracket", size);
        player.follows_steps("shelf-bracket", BRACKET, 3);
        for _ in 0..3 {
            player.skip();
        }
        player.extrude("20");
        player.has_nothing_to_change();
        player.double_the_thickness();
        player.has_nothing_to_change();
        for _ in 0..4 {
            player.skip();
        }
        assert!(player.shell.lesson().contains(" again"));
        player.has_nothing_to_change();
    }
}

#[test]
fn a_dialog_the_step_goes_without_is_to_be_cancelled() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        for (lesson, steps, at, own) in [
            ("knob", KNOB, 2, "[Revolve]"),
            ("shelf-bracket", BRACKET, 3, "[Equal]"),
        ] {
            let mut player = Player::learns(lesson, size);
            player.follows_steps(lesson, steps, at);
            player.press_text("Finish and extrude");
            player.says("Extrude is open, but the lesson goes on without it.");
            player.says(own);
            player.press_named("Cancel");
            player.says(own);
            assert!(!player.shell.lesson_text().unwrap().contains("[Cancel]"));
        }
    }
}

#[test]
fn a_hole_dialog_without_a_solid_is_to_be_cancelled() {
    let _serial = serial();
    let mut player = Player::learns("key-tag", DESKTOP);
    player.start_sketch();
    player.outline();
    player.shell.driver_msg("finish");
    player.shell.driver_msg("add:hole");
    player.shell.settle_page();
    player.says("Hole is open, but the lesson goes on without it.");
    player.says("[Circle]");
}

#[test]
fn a_knob_goes_on_after_the_wrong_dialog() {
    let _serial = serial();
    let mut player = Player::learns("knob", DESKTOP);
    player.follows_steps("knob", KNOB, 2);
    player.press_text("Finish and extrude");
    player.press_named("Cancel");
    player.revolve();
    assert_eq!(player.shell.lesson(), at("knob", KNOB, 3));
}

#[test]
fn a_step_left_halfway_goes_on_from_there() {
    let _serial = serial();
    let mut player = Player::learns("wall-plate", DESKTOP);
    player.follows_steps("wall-plate", PLATE, 6);
    player.sketch_on_the_floor();
    player.shell.driver_msg("tool:rect");
    for (x, y) in [(-15.0, -1.0), (15.0, 7.0)] {
        let corner = player.shell.sketch_point(x, y);
        player.press(corner);
    }
    player.press_named("Finish and extrude");
    player.says("Click [Flip], so it cuts down through the floor.");
    player.shell.driver_msg("cancel");
    player.shell.settle_page();
    player.says("Click inside the rectangle, then [Extrude]");
    assert_eq!(player.shell.lesson(), at("wall-plate", PLATE, 6));
}

#[test]
fn an_extruded_half_is_no_turned_part() {
    let _serial = serial();
    let mut player = Player::learns("knob", DESKTOP);
    player.follows_steps("knob", KNOB, 2);
    player.press_named("Finish");
    player.says("[Revolve]");
    let inside = player.shell.world_point([-15.0, 0.0, 5.0]);
    player.press(inside);
    player.shell.driver_msg("add:extrude");
    player.shell.driver_msg("accept");
    player.shell.settle_page();
    assert_eq!(player.shell.lesson(), at("knob", KNOB, 2));
}

#[test]
fn the_learning_center_starts_the_lesson_that_is_clicked() {
    let _serial = serial();
    for (title, lesson, steps) in [
        ("Shelf bracket", "shelf-bracket", BRACKET),
        ("Wall plate", "wall-plate", PLATE),
        ("Knob", "knob", KNOB),
        ("Hinge", "hinge", HINGE),
    ] {
        let mut shell = ShellHarness::first_launch();
        shell.resize(1280.0, 1400.0);
        shell.settle_page();
        let card = shell.text_bounds(title).expect("a card shows");
        shell.page_click(card.center());
        assert_eq!(shell.lesson(), at(lesson, steps, 0));
    }
}
