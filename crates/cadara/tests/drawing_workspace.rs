//! Views of parts and assemblies on the sheet of a drawing (`docs/specs/drawings.md`).
//!
//! The project is the baseline `drawing`: the Part `Plate` of 80 x 50 x 8 mm with four holes,
//! the Assembly `Two plates` and a drawing of each. The one of the plate shows it from the
//! front, the top and the Iso corner.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use assembly_module::assembly::{AssemblyTransaction, InstanceChange, InstanceTarget};
use cadara_lib::harness::ShellHarness;
use drawing_module::{
    Direction, Drawing, DrawingModule, DrawingTransaction, ProjectionAngle, Scale, Shows, Side,
    ViewChange,
};
use iced::{mouse, touch, Point};
use modeling_module::expression::Parameter;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::sketch::{Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, Delete, ModelingTransaction};
use modeling_module::ModelingModule;
use project::DataId;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell with the document `name` of the baseline on screen, built and drawn.
fn showing(name: &str) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.add_project("Drawing", include_bytes!("data/baselines/drawing.cadara"));
    shell.resize(1400.0, 900.0);
    shell.msg("openproject:0");
    open(&mut shell, name);
    shell
}

fn open(shell: &mut ShellHarness, name: &str) {
    pick(shell, name);
    shell.settle();
}

fn pick(shell: &mut ShellHarness, name: &str) {
    shell.click_text(name);
    if shell.tab_kind().is_none() {
        shell.double_click_text(name);
    }
    // Lets go of the row, which the window does when the button comes up.
    shell.key("Escape");
}

fn drawing(shell: &ShellHarness) -> Drawing {
    let view = shell.project_view().expect("a tab is on screen");
    let data = shell.tab_data().expect("a tab is on screen");
    let drawing = view.open_data_by_id::<DrawingModule>(data);
    drawing.expect("the tab shows a drawing").persistent.clone()
}

/// What the views of the first sheet show, from where and where they lie.
fn views(shell: &ShellHarness) -> Vec<(DataId, Direction, [f64; 2])> {
    (drawing(shell).sheets()[0].views().iter())
        .map(|view| match view.shows {
            Shows::Model {
                source,
                direction,
                at,
            } => (source, direction, at.map(drawing_module::Finite::get)),
            Shows::Side { .. } => panic!("the drawing has no side view"),
        })
        .collect()
}

/// The number after `key` in the dump line `line`.
fn number(line: &str, key: &str) -> f64 {
    let at = line.find(key).unwrap_or_else(|| panic!("{key} in {line}")) + key.len();
    let digits: String = (line[at..].chars())
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    digits.parse().expect("a number")
}

/// How often the workspace asked for lines.
fn asks(shell: &ShellHarness) -> f64 {
    number(&shell.dump()[0], "line asks=")
}

/// The dump line of the view `name`.
fn line(shell: &ShellHarness, name: &str) -> String {
    let dump = shell.dump();
    let start = format!("view {name} ");
    (dump.iter())
        .find(|line| line.starts_with(&start))
        .unwrap_or_else(|| panic!("the sheet shows {name}: {dump:#?}"))
        .clone()
}

/// Where the middle of the view `name` shows.
fn on_screen(shell: &ShellHarness, name: &str) -> Point {
    let line = line(shell, name);
    let place = &line[line.find("screen=").expect("a place on screen")..];
    let (x, y) = place.split_once(", ").expect("two numbers");
    #[expect(clippy::cast_possible_truncation, reason = "pixels")]
    let point = Point::new(number(x, "(") as f32, number(&format!("({y}"), "(") as f32);
    point
}

#[test]
fn a_new_drawing_of_a_part_shows_its_front_in_the_middle_of_a_sheet() {
    let _serial = serial();
    let mut shell = showing("Plate");
    let part = shell.tab_data().unwrap();
    shell.msg("newdrawing");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Drawing"));
    assert_eq!(views(&shell), [(part, Direction::Front, [148.5, 105.0])]);
    let line = line(&shell, "Front");
    assert!(
        line.contains("scale=1:1") && line.contains("size=(80.00, 8.00)"),
        "{line}"
    );
    assert!(number(&line, "strokes=") >= 4.0, "{line}");

    // The name of the first drawing is taken.
    let view = shell.project_view().unwrap();
    assert!(view.documents().any(|d| d.name() == "Plate drawing 2"));
    shell.msg("home");
    shell.msg("undo");
    let view = shell.project_view();
    assert!(!view.is_some_and(|view| view.documents().any(|d| d.name() == "Plate drawing 2")));
}

#[test]
fn a_new_drawing_of_an_assembly_shows_all_its_parts() {
    let _serial = serial();
    let mut shell = showing("Two plates");
    let assembly = shell.tab_data().unwrap();
    shell.msg("newdrawing");
    shell.settle();
    assert_eq!(
        views(&shell),
        [(assembly, Direction::Front, [148.5, 105.0])]
    );
    let line = line(&shell, "Front");
    // 180 x 8 mm at the scale of the sheet.
    assert!(
        line.contains("scale=1:2") && line.contains("size=(90.00, 4.00)"),
        "{line}"
    );
}

#[test]
fn a_part_without_a_shape_makes_no_drawing() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("newdrawing");
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert_eq!(shell.project_view().unwrap().documents().count(), 1);
}

#[test]
fn a_drawing_without_a_sheet_gets_one_with_its_first_view() {
    let _serial = serial();
    let mut shell = showing("Plate");
    let part = shell.tab_data().unwrap();
    shell.msg("newemptydrawing");
    shell.settle();
    assert_eq!(drawing(&shell).sheets().len(), 0);
    assert!(shell.shows_text("Add a view of a part or an assembly."));

    shell.workspace_msg("baseview");
    assert!(shell.shows_text("Pick what the view shows."));
    shell.workspace_msg("accept");
    assert_eq!(drawing(&shell).sheets().len(), 0, "nothing is picked yet");
    // Plate and Two plates, by name.
    shell.workspace_msg("viewsource:0");
    shell.workspace_msg("viewfrom:top");
    shell.settle();
    let shown = line(&shell, "draft");
    assert!(shown.contains("size=(160.00, 100.00)"), "{shown}");
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(views(&shell), [(part, Direction::Top, [148.5, 105.0])]);

    shell.msg("undo");
    assert_eq!(
        drawing(&shell).sheets().len(),
        0,
        "one undo takes both back"
    );
    shell.msg("redo");
    assert_eq!(views(&shell).len(), 1);
}

#[test]
fn new_views_keep_clear_of_the_others() {
    let _serial = serial();
    let mut shell = showing("Plate");
    shell.msg("newdrawing");
    shell.settle();
    for direction in ["top", "iso"] {
        shell.workspace_msg("baseview");
        shell.workspace_msg(&format!("viewfrom:{direction}"));
        shell.settle();
        shell.workspace_msg("accept");
        shell.settle();
    }
    let places: Vec<_> = views(&shell).into_iter().map(|(_, _, at)| at).collect();
    assert_eq!(
        places[1],
        [148.5 + 40.0 + 10.0 + 40.0, 105.0],
        "on the right"
    );
    let box_of = |name: &str| {
        let line = line(&shell, name);
        let size = line[line.find("size=").unwrap()..].to_owned();
        [number(&size, "size=("), number(&size, ", ")]
    };
    let boxes = ["Front", "Top", "Iso"].map(box_of);
    for (a, b) in [(0, 1), (0, 2), (1, 2)] {
        let apart = (0..2).any(|i| {
            (places[a][i] - places[b][i]).abs() >= (boxes[a][i] + boxes[b][i]) / 2.0 + 9.9
        });
        assert!(apart, "views {a} and {b} lie at {places:?} with {boxes:?}");
    }
}

#[test]
fn dragging_a_view_moves_it_alone_and_starts_no_line_work() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = views(&shell);
    let asked = asks(&shell);
    let from = on_screen(&shell, "Front");
    let zoom = number(&shell.dump()[0], "zoom=");
    let path: Vec<_> = (0..=20u8)
        .map(|n| Point::new(from.x - f32::from(n) * 2.0, from.y - f32::from(n)))
        .collect();
    shell.drag_view(&path);
    shell.settle();
    let after = views(&shell);
    assert_eq!(after[1..], before[1..], "the others stay");
    let moved = [0, 1].map(|axis| after[0].2[axis] - before[0].2[axis]);
    let wanted = [-40.0 / zoom, 20.0 / zoom];
    assert!(
        (0..2).all(|axis| (moved[axis] - wanted[axis]).abs() < 0.02),
        "moved by {moved:?}, not {wanted:?}"
    );
    assert_eq!(asks(&shell), asked, "a drag asks for no lines");

    shell.msg("undo");
    shell.settle();
    assert_eq!(views(&shell), before);
    shell.workspace_msg("fit");
    shell.resize(390.0, 844.0);
    shell.settle();
    assert_eq!(asks(&shell), asked, "nor does another zoom or an undo");
}

#[test]
fn a_view_follows_its_part() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = line(&shell, "Front");
    assert!(before.contains("size=(80.00, 8.00)"), "{before}");
    shell.workspace_msg("opensource:0");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    // The extrude of the plate.
    shell.workspace_msg("edit:1");
    shell.workspace_msg("value:12");
    shell.workspace_msg("accept");
    shell.settle();
    shell.msg("tab:1");
    shell.settle();
    let after = line(&shell, "Front");
    assert!(after.contains("size=(80.00, 12.00)"), "{after}");
}

#[test]
fn a_view_of_a_deleted_assembly_says_so_and_can_show_something_else() {
    let _serial = serial();
    let mut shell = showing("Two plates drawing");
    let assembly = views(&shell)[0].0;
    delete(&mut shell, assembly);
    let trouble = line(&shell, "Front");
    assert!(
        trouble.ends_with("trouble=Gone") && trouble.contains("strokes=0"),
        "{trouble}"
    );
    assert!(shell.shows_text("What it shows was deleted"));

    shell.workspace_msg("editview:0");
    let said =
        "What this view showed was deleted. Edit the view to show something else, or delete it.";
    assert!(shell.shows_text(said), "{:#?}", shell.texts());
    shell.workspace_msg("accept");
    assert_eq!(
        views(&shell)[0].0,
        assembly,
        "Accept waits for something to show"
    );
    // Plate is the only one left.
    shell.workspace_msg("viewsource:0");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    assert_ne!(views(&shell)[0].0, assembly);
    let shown = line(&shell, "Front");
    assert!(!shown.contains("trouble"), "{shown}");
}

#[test]
fn deleting_what_a_drawing_shows_asks_naming_the_drawing() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.msg("tab:0");
    shell.msg("deldoc:0");
    let question = shell.delete_question().expect("the confirm is open");
    assert_eq!(
        question,
        "Delete Plate? Plate drawing, Two plates and Two plates drawing use it."
    );
}

#[test]
fn an_assembly_does_not_offer_drawings_to_insert() {
    let _serial = serial();
    let mut shell = showing("Two plates");
    shell.workspace_msg("insert");
    shell.settle();
    assert!(shell.shows_text("Plate"));
    assert!(!shell.shows_text("Plate drawing"));
}

/// Deletes the document of `data` as another person would.
fn delete(shell: &mut ShellHarness, data: DataId) {
    shell.change_project(|view, cb| {
        let owner = view.owner_of(data).expect("the data is in a document");
        view.open_document(owner)
            .expect("the document is there")
            .delete(cb);
    });
    shell.settle();
}

#[test]
fn the_dialog_undoes_its_choices_and_cancel_changes_nothing() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = drawing(&shell);
    shell.workspace_msg("editview:0");
    shell.workspace_msg("viewfrom:left");
    shell.settle();
    assert!(line(&shell, "Front").contains("size=(50.00, 8.00)"));
    shell.msg("undo");
    shell.settle();
    assert!(line(&shell, "Front").contains("size=(80.00, 8.00)"));
    shell.msg("redo");
    shell.key("Escape");
    assert!(
        shell.shows_text("Accept"),
        "Esc keeps a dialog with changes open"
    );
    shell.workspace_msg("cancel");
    assert_eq!(drawing(&shell), before);
    assert!(!shell.shows_text("Accept"));

    shell.workspace_msg("editview:0");
    shell.workspace_msg("viewfrom:left");
    shell.workspace_msg("accept");
    assert_eq!(views(&shell)[0].1, Direction::Left);
    shell.msg("undo");
    assert_eq!(drawing(&shell), before);
}

#[test]
fn the_dialog_greys_undo_and_redo_only_where_the_drawing_has_a_step() {
    let _serial = serial();
    let held = Some("Press Accept or Cancel in the open dialog first");
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("deleteview:2");
    shell.workspace_msg("deleteview:1");
    shell.msg("undo");
    assert_eq!(shell.undo_tips(), [None; 2]);
    shell.workspace_msg("editview:0");
    assert_eq!(shell.undo_tips(), [held; 2]);
    shell.workspace_msg("viewfrom:left");
    assert_eq!(shell.undo_tips(), [None, held], "the dialog has a step");
    shell.workspace_msg("cancel");
    shell.msg("redo");
    shell.workspace_msg("editview:0");
    assert_eq!(shell.undo_tips(), [held, None], "nothing to redo");
}

#[test]
fn delete_removes_the_selected_view() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let at = on_screen(&shell, "Top");
    shell.click_view(at);
    assert!(line(&shell, "Top").contains(" selected"));
    shell.key("Delete");
    let left: Vec<_> = views(&shell).into_iter().map(|(_, from, _)| from).collect();
    assert_eq!(left, [Direction::Front, Direction::Iso]);
}

#[test]
fn an_earlier_state_shows_its_views_and_changes_nothing() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = drawing(&shell);
    shell.msg("history");
    // The state with its first view only.
    shell.msg("historypoint:1");
    shell.settle();
    let at = on_screen(&shell, "Front");
    assert_eq!(shell.dump().len(), 2, "{:#?}", shell.dump());
    shell.drag_view(&[
        at,
        Point::new(at.x + 30.0, at.y),
        Point::new(at.x + 60.0, at.y),
    ]);
    shell.click_view(at);
    shell.key("Delete");
    shell.msg("historypoint:present");
    shell.settle();
    assert_eq!(drawing(&shell), before);
}

#[test]
fn the_sheet_lies_clear_of_the_panels_and_the_bar_at_every_size() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    for (width, height) in [
        (1400.0, 900.0),
        (900.0, 700.0),
        (390.0, 844.0),
        (844.0, 390.0),
    ] {
        shell.resize(width, height);
        shell.settle();
        let dump = shell.dump();
        let zoom = number(&dump[0], "zoom=");
        let front = line(&shell, "Front");
        let place = &front[front.find("at=").unwrap()..];
        let (at, screen) = (
            [number(place, "at=("), number(place, ", ")],
            on_screen(&shell, "Front"),
        );
        let bottom = f64::from(screen.y) + at[1] * zoom;
        let bar = shell
            .text_bounds("Base view")
            .into_iter()
            .chain(shell.text_bounds("More"))
            .map(|bounds| f64::from(bounds.y))
            .fold(0.0, f64::max);
        assert!(
            bar > bottom,
            "at {width} x {height} the sheet ends at {bottom}, the bar's labels start at {bar}"
        );
    }
}

/// Presses the mouse or a finger on the view at `at`, moves it along `by` in steps and lets go,
/// pressing Esc after the first half when `escape`.
fn swipe(shell: &mut ShellHarness, touch: bool, at: Point, by: [f32; 2], escape: bool) {
    let steps = 10u8;
    let place = |n: u8| {
        let share = f32::from(n) / f32::from(steps);
        Point::new(at.x + by[0] * share, at.y + by[1] * share)
    };
    let event = |phase: u8, position: Point| {
        let id = touch::Finger(1);
        match (touch, phase) {
            (true, 0) => iced::Event::Touch(touch::Event::FingerPressed { id, position }),
            (true, 1) => iced::Event::Touch(touch::Event::FingerMoved { id, position }),
            (true, _) => iced::Event::Touch(touch::Event::FingerLifted { id, position }),
            (false, 0) => iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            (false, 1) => iced::Event::Mouse(mouse::Event::CursorMoved { position }),
            (false, _) => iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        }
    };
    if !touch {
        shell.view_event(&event(1, at), at);
    }
    shell.view_event(&event(0, at), at);
    for n in 1..=steps {
        shell.view_event(&event(1, place(n)), place(n));
        if escape && n == steps / 2 {
            shell.key("Escape");
        }
    }
    shell.view_event(&event(2, place(steps)), place(steps));
    shell.settle();
}

/// How far the view `name` lies on screen from `before`.
fn travel(shell: &ShellHarness, name: &str, before: Point) -> [f32; 2] {
    let now = on_screen(shell, name);
    [now.x - before.x, now.y - before.y]
}

fn assert_near(got: [f32; 2], wanted: [f32; 2], what: &str) {
    let near = (0..2).all(|axis| (got[axis] - wanted[axis]).abs() < 0.2);
    assert!(near, "{what}: moved by {got:?}, not {wanted:?}");
}

#[test]
fn a_drag_beside_the_views_moves_the_sheet_all_the_way() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let saved = drawing(&shell);
    let front = on_screen(&shell, "Front");
    let beside = Point::new(front.x, front.y - 60.0);
    for touch in [false, true] {
        let before = on_screen(&shell, "Front");
        swipe(&mut shell, touch, beside, [70.0, 40.0], false);
        let what = format!("beside the views, touch {touch}");
        assert_near(travel(&shell, "Front", before), [70.0, 40.0], &what);
        shell.workspace_msg("fit");
        shell.settle();
    }

    // A finger moves only the view selected before, so on any other it moves the sheet.
    let before = on_screen(&shell, "Top");
    swipe(&mut shell, true, before, [-50.0, 30.0], false);
    assert_near(travel(&shell, "Top", before), [-50.0, 30.0], "a finger");
    assert_eq!(drawing(&shell), saved);

    let before = on_screen(&shell, "Top");
    shell.click_view(before);
    swipe(&mut shell, true, before, [-20.0, 0.0], false);
    assert_ne!(drawing(&shell), saved, "a finger on the selected view");
}

#[test]
fn esc_during_the_drag_of_a_view_moves_nothing_after_it() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let saved = drawing(&shell);
    let before = on_screen(&shell, "Front");
    let top = on_screen(&shell, "Top");
    swipe(&mut shell, false, before, [60.0, 60.0], true);
    assert_near(travel(&shell, "Front", before), [0.0; 2], "the view");
    assert_near(travel(&shell, "Top", top), [0.0; 2], "the sheet");
    assert_eq!(drawing(&shell), saved);
}

#[test]
fn a_pan_starts_where_the_sheet_lies() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    // The middle of a phone held upright lies past the paper while the whole sheet shows.
    for (width, height) in [(1400.0, 900.0), (390.0, 844.0), (844.0, 390.0)] {
        shell.resize(width, height);
        shell.workspace_msg("fit");
        shell.settle();
        let before = on_screen(&shell, "Front");
        let middle = Point::new(before.x, before.y);
        swipe(&mut shell, true, middle, [0.0, 12.0], false);
        assert_near(travel(&shell, "Front", before), [0.0, 12.0], "a pan");
    }
}

/// Scrolls the view on screen by pixels, as a touchpad or a browser does.
fn scroll(shell: &mut ShellHarness, at: Point, x: f32, y: f32) {
    let moved = mouse::Event::CursorMoved { position: at };
    shell.view_event(&iced::Event::Mouse(moved), at);
    let delta = mouse::ScrollDelta::Pixels { x, y };
    shell.view_event(
        &iced::Event::Mouse(mouse::Event::WheelScrolled { delta }),
        at,
    );
}

#[test]
fn the_scroll_settings_and_pinches_reach_the_sheet() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let zoom = |shell: &ShellHarness| number(&shell.dump()[0], "zoom=");
    let (before, whole) = (on_screen(&shell, "Front"), zoom(&shell));
    scroll(&mut shell, before, 0.0, 10.0);
    assert!(zoom(&shell) > whole, "a wheel zooms");

    // The setting is chosen in the view menu of a part.
    shell.workspace_msg("fit");
    shell.workspace_msg("opensource:0");
    shell.settle();
    shell.workspace_msg("scrollinput:touchpad");
    let part = shell.camera().expect("the part drew");
    let at = Point::new(700.0, 500.0);
    scroll(&mut shell, at, 0.0, 0.0);
    shell.pinch(0.2);
    assert_ne!(shell.camera(), Some(part), "a pinch zooms a part");
    shell.msg("tab:1");
    shell.settle();
    scroll(&mut shell, before, 30.0, 20.0);
    assert!((zoom(&shell) - whole).abs() < 1e-3, "a touchpad pans");
    assert_near(travel(&shell, "Front", before), [30.0, 20.0], "a swipe");

    let window = iced::window::Event::Rescaled(2.0);
    shell.event(&iced::Event::Window(window));
    shell.workspace_msg("fit");
    scroll(&mut shell, before, 30.0, 20.0);
    let half = travel(&shell, "Front", before);
    assert_near(half, [15.0, 10.0], "a swipe on a screen of scale 2");

    shell.workspace_msg("fit");
    shell.pinch(0.5);
    let grown = zoom(&shell) / whole;
    assert!((grown - 1.5).abs() < 0.01, "a pinch by half zooms {grown}");
    assert_near(travel(&shell, "Front", before), [0.0; 2], "under the pinch");
}

/// Adds a hole on a plane that is gone to the part `data`, a step that fails and leaves the plate as it is.
fn add_failing_hole(shell: &mut ShellHarness, data: DataId) {
    shell.change_project(|view, cb| {
        let part = view.open_data_by_id::<ModelingModule>(data);
        let create = Create {
            id: uuid::Uuid::from_u128(0xda7a),
            before: None,
            name: "Hole 1".into(),
            operation: ModelingOperation::Hole(Hole {
                plane: SketchPlane::Datum(uuid::Uuid::from_u128(1)),
                centers: vec![Point2D::new(10.0, 10.0)],
                ..Hole::new(5.0)
            }),
            part_number: None,
            folder: None,
        };
        (part.expect("the project holds the part"))
            .apply_persistent(ModelingTransaction::Create(create), cb);
    });
}

fn source_of(shell: &ShellHarness, name: &str) -> DataId {
    let view = shell.project_view().expect("a tab is on screen");
    let mut documents = view.documents();
    let named = documents.find(|document| document.name() == name);
    named.expect("the project holds it").primary()
}

#[test]
fn a_failed_step_marks_the_view_and_keeps_its_lines() {
    let _serial = serial();
    for (name, view_of) in [
        ("Plate drawing", "Plate"),
        ("Two plates drawing", "Two plates"),
    ] {
        let mut shell = showing(name);
        let part = source_of(&shell, "Plate");
        let strokes = number(&line(&shell, "Front"), "strokes=");
        add_failing_hole(&mut shell, part);
        shell.settle();
        let marked = line(&shell, "Front");
        assert!(marked.contains("trouble=Part(Step"), "{marked}");
        assert!(
            (number(&marked, "strokes=") - strokes).abs() < 0.5,
            "{marked}"
        );
        shell.workspace_msg("editview:0");
        let said = "Hole 1 of Plate failed, so the view may miss something. Open Plate to see why.";
        assert!(shell.shows_text(said), "{view_of}: {:#?}", shell.texts());
        assert!(!shell.shows_text("A step failed"), "the lines are there");
        shell.workspace_msg("cancel");

        shell.change_project(|view, cb| {
            let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
            let delete = Delete {
                id: uuid::Uuid::from_u128(0xda7a),
                name: "Hole 1".into(),
            };
            part.apply_persistent(ModelingTransaction::Delete(delete), cb);
        });
        shell.settle();
        let fine = line(&shell, "Front");
        assert!(!fine.contains("trouble"), "{fine}");
    }
}

#[test]
fn a_part_an_assembly_can_not_place_marks_its_view() {
    let _serial = serial();
    let mut shell = showing("Two plates drawing");
    let assembly = source_of(&shell, "Two plates");
    let view = shell.project_view().unwrap();
    let id = view
        .open_data_by_id::<assembly_module::AssemblyModule>(assembly)
        .unwrap()
        .persistent
        .instances()[1]
        .id;
    let gone = modeling_module::body::BodyId {
        step: uuid::Uuid::from_u128(1),
        seed: None,
        index: 0,
    };
    shell.change_assembly(
        assembly,
        AssemblyTransaction::EditInstance {
            id,
            change: InstanceChange::SetTarget(InstanceTarget::Body(gone)),
        },
    );
    shell.settle();
    let marked = line(&shell, "Front");
    assert!(marked.contains("trouble=Part(Instance"), "{marked}");
    assert!(marked.contains("size=(40.00, 4.00)"), "{marked}");
    shell.workspace_msg("editview:0");
    let said = "Plate 2 of Two plates could not be placed, so the view may miss something. \
                Open Two plates to see why.";
    assert!(shell.shows_text(said), "{:#?}", shell.texts());
}

#[test]
fn old_lines_stay_without_a_mark_while_the_model_is_built() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let part = source_of(&shell, "Plate");
    shell.hold_builds();
    shell.msg("closetab:1");
    shell.msg("home");
    pick(&mut shell, "Plate drawing");
    shell.land_builds();
    shell.settle();
    let before = line(&shell, "Front");
    assert!(!before.contains("trouble"), "{before}");
    add_failing_hole(&mut shell, part);
    shell.settle_view();
    assert_eq!(line(&shell, "Front"), before, "the build waits");
    shell.land_builds();
    shell.settle();
    let marked = line(&shell, "Front");
    assert!(marked.contains("trouble=Part(Step"), "{marked}");
}

#[test]
fn new_drawing_says_why_it_waits() {
    const REASONS: [&str; 3] = [
        "The model is still being built",
        "The model could not be built",
        "Model something first",
    ];
    /// What the entry in the title menu says, `None` while it can be pressed.
    fn reason(shell: &mut ShellHarness) -> Option<&'static str> {
        shell.msg("title_menu");
        assert!(shell.shows_text("New drawing"), "{:#?}", shell.texts());
        let said = REASONS.into_iter().find(|reason| shell.shows_text(reason));
        shell.key("Escape");
        said
    }
    let _serial = serial();
    let mut shell = showing("Plate");
    let part = shell.tab_data().unwrap();
    assert_eq!(reason(&mut shell), None);
    add_failing_hole(&mut shell, part);
    shell.settle();
    assert_eq!(reason(&mut shell), None, "the plate is still there");

    let sketch = |suppressed| {
        move |view: &project::ProjectView, cb: &mut project::ChangeBuilder| {
            let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
            let step_id = part.persistent.steps()[0].id;
            let change = ModelingTransaction::Suppress {
                step_id,
                suppressed,
            };
            part.apply_persistent(change, cb);
        }
    };
    shell.change_project(sketch(true));
    shell.settle();
    assert_eq!(reason(&mut shell), Some(REASONS[1]));
    let documents = shell.project_view().unwrap().documents().count();
    shell.msg("newdrawing");
    assert_eq!(shell.project_view().unwrap().documents().count(), documents);
    shell.change_project(sketch(false));
    shell.settle();
    assert_eq!(reason(&mut shell), None);

    shell.hold_builds();
    shell.msg("closetab:1");
    shell.msg("home");
    pick(&mut shell, "Plate");
    shell.land_builds();
    assert_eq!(reason(&mut shell), None);
    shell.change_project(sketch(true));
    shell.settle_view();
    assert_eq!(reason(&mut shell), Some(REASONS[0]), "it is built again");
    shell.land_builds();
    assert_eq!(reason(&mut shell), Some(REASONS[1]));

    shell.msg("newdoc");
    shell.land_builds();
    assert_eq!(reason(&mut shell), Some(REASONS[2]));
}

#[test]
fn a_tap_with_two_fingers_says_what_it_undid() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let tap = |shell: &mut ShellHarness| {
        let fingers = [Point::new(700.0, 500.0), Point::new(760.0, 500.0)];
        for lift in [false, true] {
            for (id, position) in (1..).map(touch::Finger).zip(fingers) {
                let event = if lift {
                    touch::Event::FingerLifted { id, position }
                } else {
                    touch::Event::FingerPressed { id, position }
                };
                shell.view_event(&iced::Event::Touch(event), position);
            }
        }
        shell.settle();
    };
    shell.workspace_msg("deleteview:0");
    tap(&mut shell);
    assert_eq!(views(&shell).len(), 3);
    assert_eq!(shell.notice().as_deref(), Some("Undid delete view"));
    while shell.project_view().is_some() && shell.notice().as_deref() != Some("Nothing to undo") {
        tap(&mut shell);
    }
}

/// Width and height the dump gives the view `name`.
fn size(shell: &ShellHarness, name: &str) -> [f64; 2] {
    pair(&line(shell, name), "size=(")
}

/// Where the dump places the middle of the view `name`.
fn at(shell: &ShellHarness, name: &str) -> [f64; 2] {
    pair(&line(shell, name), "at=(")
}

fn pair(line: &str, key: &str) -> [f64; 2] {
    let rest = &line[line.find(key).expect("the pair is there")..];
    [number(rest, key), number(rest, ", ")]
}

/// Adds the side `side` of the view `of` with the dialog.
fn add_side(shell: &mut ShellHarness, of: usize, side: &str) {
    shell.workspace_msg(&format!("selectview:{of}"));
    shell.workspace_msg("sideview");
    shell.workspace_msg(&format!("viewside:{side}"));
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
}

/// The shell with a new drawing of the plate, its front view and the view from the right of it.
fn with_side() -> ShellHarness {
    let mut shell = showing("Plate");
    shell.msg("newdrawing");
    shell.settle();
    add_side(&mut shell, 0, "right");
    shell
}

#[test]
fn a_side_view_shows_the_side_in_line_with_its_view() {
    let _serial = serial();
    let mut shell = with_side();
    assert_eq!(size(&shell, "Right"), [50.0, 8.0]);
    let (front, right) = (at(&shell, "Front"), at(&shell, "Right"));
    // First angle: across from the side it shows, 20 mm away.
    assert_eq!(right, [front[0] - 40.0 - 20.0 - 25.0, front[1]]);

    shell.workspace_msg("sideview");
    assert!(shell.shows_text("Side view"));
    shell.workspace_msg("cancel");
    // A side of the side view.
    add_side(&mut shell, 1, "above");
    let after = drawing(&shell);
    let sides = after.sheets()[0]
        .views()
        .iter()
        .filter(|v| v.side_of().is_some());
    assert_eq!(sides.count(), 2);
    assert_eq!(size(&shell, "From above"), [50.0, 80.0]);
    assert!(at(&shell, "From above")[0] == right[0], "in line with it");
    shell.msg("undo");
    shell.msg("undo");
    assert_eq!(drawing(&shell).sheets()[0].views().len(), 1);
}

#[test]
fn sides_move_along_with_their_view_and_alone_only_toward_it() {
    let _serial = serial();
    let mut shell = with_side();
    let asked = asks(&shell);
    let zoom = number(&shell.dump()[0], "zoom=");
    let (front, right) = (at(&shell, "Front"), at(&shell, "Right"));
    let drag = |shell: &mut ShellHarness, name: &str, by: [f32; 2]| {
        let from = on_screen(shell, name);
        let path = (0..=10u8).map(|n| f32::from(n) / 10.0);
        let path: Vec<_> = path
            .map(|part| Point::new(from.x + by[0] * part, from.y + by[1] * part))
            .collect();
        shell.drag_view(&path);
        shell.settle();
    };
    drag(&mut shell, "Front", [50.0, 30.0]);
    let moved = |now: [f64; 2], before: [f64; 2]| [now[0] - before[0], now[1] - before[1]];
    let by = moved(at(&shell, "Front"), front);
    assert!((by[0] - 50.0 / zoom).abs() < 0.02, "{by:?}");
    let along = moved(at(&shell, "Right"), right);
    assert!(
        (0..2).all(|i| (along[i] - by[i]).abs() < 0.02),
        "{along:?} not {by:?}"
    );

    // Only the gap follows a drag of the side view.
    let before = at(&shell, "Right");
    drag(&mut shell, "Right", [-30.0, 40.0]);
    let by = moved(at(&shell, "Right"), before);
    assert!(
        (by[0] + 30.0 / zoom).abs() < 0.02 && by[1].abs() < 1e-9,
        "{by:?}"
    );
    // It stops where it touches the view it belongs to.
    drag(&mut shell, "Right", [400.0, 0.0]);
    let gap = match drawing(&shell).sheets()[0].views()[1].shows {
        Shows::Side { gap, .. } => gap.get(),
        Shows::Model { .. } => panic!("the second view is a side view"),
    };
    assert!(gap.abs() < 1e-9, "{gap}");
    assert_eq!(asks(&shell), asked, "no drag asks for lines");
}

#[test]
fn the_angle_and_the_scale_of_the_sheet_move_views_and_ask_for_no_lines() {
    let _serial = serial();
    let mut shell = with_side();
    let before = drawing(&shell);
    let asked = asks(&shell);
    let (front, right) = (at(&shell, "Front"), at(&shell, "Right"));
    shell.workspace_msg("editsheet");
    shell.workspace_msg("angle:third");
    shell.settle();
    let across = [2.0 * front[0] - right[0], right[1]];
    assert_eq!(at(&shell, "Right"), across, "previewed before Accept");
    shell.workspace_msg("scale:1:2");
    shell.settle();
    assert_eq!(size(&shell, "Right"), [25.0, 4.0]);
    assert_eq!(drawing(&shell), before, "nothing is written yet");
    shell.workspace_msg("accept");
    shell.settle();
    let after = drawing(&shell);
    assert_eq!(after.angle(), ProjectionAngle::Third);
    assert_eq!(after.sheets()[0].scale, Scale::new(1, 2).unwrap());
    assert_eq!(after.sheets()[0].views(), before.sheets()[0].views());
    assert_eq!(asks(&shell), asked);
    shell.msg("undo");
    assert_eq!(drawing(&shell), before);
}

#[test]
fn a_view_can_have_its_own_scale_which_its_sides_take() {
    let _serial = serial();
    let mut shell = with_side();
    shell.workspace_msg("editview:0");
    shell.workspace_msg("typescale:3:");
    shell.workspace_msg("typescale:3:4");
    shell.settle();
    assert_eq!(size(&shell, "Front"), [60.0, 6.0]);
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(size(&shell, "Right"), [37.5, 6.0]);
    let views = drawing(&shell).sheets()[0].views().to_vec();
    assert_eq!(views[0].scale, Scale::new(3, 4));
    assert_eq!(views[1].scale, None);
    shell.workspace_msg("editview:0");
    shell.workspace_msg("scale");
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(
        size(&shell, "Front"),
        [80.0, 8.0],
        "that of the sheet again"
    );
}

#[test]
fn hidden_lines_add_the_holes_and_keep_the_view_in_place() {
    let _serial = serial();
    let mut shell = with_side();
    let asked = asks(&shell);
    let before = line(&shell, "Front");
    shell.workspace_msg("editview:0");
    shell.workspace_msg("hidden:on");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    let after = line(&shell, "Front");
    // The sides of two holes, the other two lying behind them.
    assert!(number(&after, "strokes=") >= number(&before, "strokes=") + 4.0);
    let place =
        |line: &str| line[line.find("at=").unwrap()..line.find(" strokes=").unwrap()].to_owned();
    assert_eq!(place(&after), place(&before));
    assert_eq!(asks(&shell), asked, "hidden lines come with the others");
    add_side(&mut shell, 0, "above");
    let views = drawing(&shell).sheets()[0].views().to_vec();
    let hidden: Vec<_> = views.iter().map(|view| view.hidden).collect();
    assert_eq!(
        hidden,
        [true, false, true],
        "a new side view takes after its view"
    );
}

#[test]
fn an_iso_view_has_no_sides_and_a_view_with_sides_never_turns_iso() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    // Front, Top and Iso.
    shell.workspace_msg("selectview:2");
    shell.workspace_msg("sideview");
    assert!(!shell.shows_text("Side of"));
    add_side(&mut shell, 0, "left");
    shell.workspace_msg("editview:0");
    assert!(shell.shows_text("Iso is off, since this view has side views."));
    let sides = drawing(&shell).sheets()[0].views().to_vec();
    assert!(matches!(
        sides[3].shows,
        Shows::Side {
            side: Side::Left,
            ..
        }
    ));
}

#[test]
fn new_side_views_go_around_their_view_clear_of_the_others() {
    let _serial = serial();
    let mut shell = showing("Plate");
    shell.msg("newdrawing");
    shell.settle();
    for _ in 0..4 {
        shell.workspace_msg("sideview");
        shell.settle();
        shell.workspace_msg("accept");
        shell.settle();
    }
    let sides: Vec<_> = (drawing(&shell).sheets()[0].views()[1..].iter())
        .map(|view| match view.shows {
            Shows::Side { side, .. } => side,
            Shows::Model { .. } => panic!("only side views were added"),
        })
        .collect();
    assert_eq!(sides, [Side::Right, Side::Above, Side::Left, Side::Below]);
    // The right side of the view from the right would lie on the front view.
    shell.workspace_msg("selectview:1");
    shell.workspace_msg("sideview");
    shell.settle();
    let (draft, front) = (at(&shell, "draft"), at(&shell, "Front"));
    assert_ne!(draft, front);
}

/// Applies `change` to the drawing on screen as another person's.
fn change_drawing(shell: &mut ShellHarness, change: DrawingTransaction) {
    let data = shell.tab_data().expect("a tab is on screen");
    shell.change_project(|view, cb| {
        let drawing = view.open_data_by_id::<DrawingModule>(data);
        let drawing = drawing.expect("the tab shows a drawing");
        drawing.apply_persistent(change, cb);
    });
    shell.settle();
}

#[test]
fn deleting_a_view_takes_its_sides_along_and_closes_their_dialog() {
    let _serial = serial();
    // The dialog of a side view that is there, and that of a new one.
    for open in ["editview:1", "sideview"] {
        let mut shell = with_side();
        let front = drawing(&shell).sheets()[0].views()[0].id;
        shell.workspace_msg(open);
        assert!(shell.shows_text("Seen from"), "{:#?}", shell.texts());
        change_drawing(&mut shell, DrawingTransaction::RemoveView(front));
        assert_eq!(drawing(&shell).sheets()[0].views().len(), 0);
        assert!(!shell.shows_text("Seen from"), "{open}");
    }
    let mut shell = with_side();
    shell.workspace_msg("deleteview:0");
    assert_eq!(drawing(&shell).sheets()[0].views().len(), 0);
    shell.msg("undo");
    shell.settle();
    assert_eq!(drawing(&shell).sheets()[0].views().len(), 2, "one step");
}

#[test]
fn a_new_side_view_goes_when_its_view_turns_iso() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let front = drawing(&shell).sheets()[0].views()[0].id;
    shell.workspace_msg("selectview:0");
    shell.workspace_msg("sideview");
    assert!(shell.shows_text("Seen from"));
    let change = ViewChange::SetDirection(Direction::Iso);
    change_drawing(
        &mut shell,
        DrawingTransaction::EditView { id: front, change },
    );
    assert!(!shell.shows_text("Seen from"), "{:#?}", shell.texts());
}

/// What the views of the first sheet are sides of and which side, `None` for a base view.
fn sides(shell: &ShellHarness) -> Vec<Option<(uuid::Uuid, Side)>> {
    (drawing(shell).sheets()[0].views().iter())
        .map(|view| match view.shows {
            Shows::Side { of, side, .. } => Some((of, side)),
            Shows::Model { .. } => None,
        })
        .collect()
}

#[test]
fn another_view_to_be_a_side_of_picks_the_side_and_the_lines_again() {
    let _serial = serial();
    let mut shell = with_side();
    let ids: Vec<_> = (drawing(&shell).sheets()[0].views().iter())
        .map(|view| view.id)
        .collect();
    for change in ["hidden:on", "tangent:on"] {
        shell.workspace_msg("editview:1");
        shell.workspace_msg(change);
        shell.settle();
        shell.workspace_msg("accept");
        shell.settle();
    }
    // The left side of the view from the right would lie on the front view.
    shell.workspace_msg("selectview:0");
    shell.workspace_msg("sideview");
    shell.workspace_msg("viewside:left");
    shell.workspace_msg("tangent:on");
    shell.workspace_msg("tangent:off");
    shell.workspace_msg("viewof:1");
    shell.settle();
    let (draft, front) = (at(&shell, "draft"), at(&shell, "Front"));
    assert_ne!(draft, front);
    shell.workspace_msg("accept");
    shell.settle();
    let after = drawing(&shell).sheets()[0].views().to_vec();
    let (of, side) = sides(&shell)[2].expect("a side view");
    assert_eq!(of, ids[1]);
    assert_ne!(side, Side::Left);
    assert!(after[2].hidden, "taken from the view it belongs to");
    assert!(!after[2].smooth, "set in the dialog");
}

#[test]
fn a_typed_scale_is_one_step_and_a_refused_one_changes_nothing() {
    const WRONG: &str = "A scale like 3:4 or 1:2.5, up to 1000 in whole numbers.";
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = drawing(&shell);
    let width = |shell: &ShellHarness| size(shell, "Front")[0];
    let type_in = |shell: &mut ShellHarness, typed: &str| {
        shell.workspace_msg(&format!("typescale:{typed}"));
        shell.settle();
    };
    shell.workspace_msg("editsheet");
    shell.workspace_msg("viewlist:scales");
    for (typed, wide) in [
        ("1", 80.0),
        ("1:", 80.0),
        ("1:1", 80.0),
        ("1:12", 6.67),
        ("1:125", 0.64),
        ("1:1250", 80.0),
    ] {
        type_in(&mut shell, typed);
        assert!(
            (width(&shell) - wide).abs() < 1e-9,
            "{typed}: {}",
            width(&shell)
        );
    }
    assert!(shell.shows_text(WRONG), "{:#?}", shell.texts());
    for key in ["accept", "submitscale"] {
        shell.workspace_msg(key);
        shell.settle();
        assert_eq!(drawing(&shell), before);
        assert!(shell.shows_text(WRONG), "{key} keeps it in sight");
    }

    type_in(&mut shell, "1:2.5");
    assert!((width(&shell) - 32.0).abs() < 1e-9);
    shell.workspace_msg("submitscale");
    assert!(!shell.shows_text("Other") && shell.shows_text("2:5"));
    shell.msg("undo");
    shell.settle();
    assert!((width(&shell) - 80.0).abs() < 1e-9, "all of it is one step");
    assert_eq!(shell.undo_tips()[0], None);
    shell.msg("redo");
    shell.settle();
    assert!((width(&shell) - 32.0).abs() < 1e-9);

    // Esc takes back what was typed and leaves no step.
    shell.workspace_msg("viewlist:scales");
    type_in(&mut shell, "1:5");
    shell.key("Escape");
    shell.settle();
    assert!((width(&shell) - 32.0).abs() < 1e-9);
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(drawing(&shell).sheets()[0].scale, Scale::new(2, 5).unwrap());
}

#[test]
fn typed_scales_are_read_as_whole_numbers() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = drawing(&shell).sheets()[0].scale;
    for (typed, wanted) in [
        ("3:4", Scale::new(3, 4)),
        ("2:4", Scale::new(2, 4)),
        (" 1 / 2.5 ", Scale::new(2, 5)),
        ("2.5:1", Scale::new(5, 2)),
        ("1:12.5", Scale::new(2, 25)),
        ("0.5:1.25", Scale::new(2, 5)),
        ("1:0.001", Scale::new(1000, 1)),
        ("1:0.0001", None),
        ("1:3.1415", None),
        ("0:1", None),
        ("1:0.0", None),
        ("-3:4", None),
        ("+3:4", None),
        ("1:1001", None),
        ("1:.", None),
        ("1:2.5.1", None),
        ("1:1e2", None),
        ("99999999999999999999:1", None),
        ("0.00000000000000000000001:1", None),
    ] {
        shell.workspace_msg("editsheet");
        shell.workspace_msg(&format!("typescale:{typed}"));
        shell.workspace_msg("accept");
        let scale = drawing(&shell).sheets()[0].scale;
        assert_eq!(scale, wanted.unwrap_or(before), "{typed}");
        if wanted.is_some() {
            shell.msg("undo");
        }
    }
}

#[test]
fn a_dialog_names_the_view_that_passes_the_border() {
    let _serial = serial();
    let mut shell = with_side();
    let says = |shell: &mut ShellHarness, scale: &str| {
        shell.workspace_msg(&format!("scale:{scale}"));
        shell.settle();
        let mut texts = shell.texts().into_iter();
        texts.find(|text| text.contains("passes the border"))
    };
    // The side view lies left of the front view, 80 and 50 mm wide on a sheet of 297.
    shell.workspace_msg("editview:0");
    assert_eq!(says(&mut shell, "1:1"), None);
    let side = Some("Right passes the border of the sheet.".to_owned());
    assert_eq!(says(&mut shell, "3:2"), side);
    let own = Some("It passes the border of the sheet.".to_owned());
    assert_eq!(says(&mut shell, "5:1"), own);
    shell.workspace_msg("cancel");
    shell.workspace_msg("editview:1");
    assert_eq!(says(&mut shell, "3:1"), own);
    shell.workspace_msg("cancel");
    shell.workspace_msg("editsheet");
    assert_eq!(says(&mut shell, "3:2"), side);
    assert_eq!(says(&mut shell, "1:1"), None);
}

#[test]
fn only_the_pictures_on_the_sheet_are_kept() {
    let _serial = serial();
    let mut shell = with_side();
    let pictures = |shell: &ShellHarness| number(&shell.dump()[0], "pictures=");
    let shown = pictures(&shell);
    assert!((shown - 2.0).abs() < 0.1, "{shown}");
    shell.workspace_msg("editview:0");
    for scale in ["1:2", "1:5", "2:1", "1:10"] {
        for hidden in ["on", "off"] {
            shell.workspace_msg(&format!("scale:{scale}"));
            shell.workspace_msg(&format!("hidden:{hidden}"));
            shell.settle();
            assert!(
                (pictures(&shell) - shown).abs() < 0.1,
                "{scale}, hidden {hidden}"
            );
        }
    }
}

#[test]
fn a_failed_step_marks_a_view_and_its_sides_and_moves_neither() {
    let _serial = serial();
    let mut shell = with_side();
    let part = source_of(&shell, "Plate");
    let before = ["Front", "Right"].map(|name| line(&shell, name));
    add_failing_hole(&mut shell, part);
    shell.settle();
    for (name, before) in ["Front", "Right"].into_iter().zip(before) {
        let marked = line(&shell, name);
        assert!(marked.starts_with(&before), "{marked}, not {before}");
        assert!(marked.contains("trouble=Part(Step"), "{marked}");
    }
}

/// The shell with a part modeled inside the assembly `Two plates` on screen: the plate again,
/// named `Rib`.
fn with_inline_part() -> (ShellHarness, DataId) {
    let mut shell = showing("Two plates");
    let assembly = shell.tab_data().unwrap();
    let plate = source_of(&shell, "Plate");
    shell.workspace_msg("newpart");
    shell.settle();
    let part = shell.tab_data().unwrap();
    assert_ne!(part, assembly);
    shell.change_project(|view, cb| {
        let steps = view.open_data_by_id::<ModelingModule>(plate).unwrap();
        let part_data = view.open_data_by_id::<ModelingModule>(part).unwrap();
        for step in steps.persistent.steps() {
            let create = Create {
                id: step.id,
                before: None,
                name: step.name.clone(),
                operation: step.operation.clone(),
                part_number: step.part_number,
                folder: None,
            };
            part_data.apply_persistent(ModelingTransaction::Create(create), cb);
        }
    });
    shell.change_assembly(
        assembly,
        AssemblyTransaction::RenameInlinePart {
            data: part,
            name: "Rib".into(),
        },
    );
    shell.settle();
    (shell, part)
}

#[test]
fn a_part_modeled_inside_an_assembly_gets_a_drawing_that_follows_it() {
    let _serial = serial();
    let (mut shell, part) = with_inline_part();
    shell.msg("newdrawing");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Drawing"));
    assert_eq!(views(&shell), [(part, Direction::Front, [148.5, 105.0])]);
    let view = shell.project_view().unwrap();
    assert!(view.documents().any(|d| d.name() == "Rib drawing"));
    let before = line(&shell, "Front");
    assert!(before.contains("size=(80.00, 8.00)"), "{before}");

    // The extrude of the plate.
    shell.workspace_msg("opensource:0");
    shell.settle();
    assert_eq!(shell.tab_data(), Some(part));
    shell.workspace_msg("edit:1");
    shell.workspace_msg("value:12");
    shell.workspace_msg("accept");
    // It keeps its views once it has a document of its own.
    shell.msg("owndoc");
    shell.settle();
    let view = shell.project_view().unwrap();
    assert!(view.documents().any(|d| d.name() == "Rib"));
    shell.msg("tab:3");
    shell.settle();
    let after = line(&shell, "Front");
    assert!(
        after.contains("size=(80.00, 12.00)") && !after.contains("trouble"),
        "{after}"
    );
}

#[test]
fn a_view_can_show_a_part_modeled_inside_an_assembly() {
    let _serial = serial();
    let (mut shell, part) = with_inline_part();
    shell.msg("home");
    open(&mut shell, "Plate drawing");
    shell.workspace_msg("editview:0");
    shell.workspace_msg("viewlist:sources");
    // Listed below its assembly, which comes after the plate.
    let texts = shell.texts();
    let at = |name: &str| texts.iter().rposition(|text| text == name);
    assert!(at("Two plates") < at("Rib"), "{texts:#?}");
    shell.workspace_msg("viewsource:2");
    shell.settle();
    assert!(
        shell.shows_text("Rib in Two plates"),
        "{:#?}",
        shell.texts()
    );
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(views(&shell)[0].0, part);
    let shown = line(&shell, "Front");
    assert!(!shown.contains("trouble"), "{shown}");
}

#[test]
fn deleting_a_part_modeled_inside_an_assembly_names_the_drawing_of_it() {
    let _serial = serial();
    let (mut shell, _) = with_inline_part();
    shell.msg("newdrawing");
    shell.settle();
    shell.msg("home");
    let question = |shell: &mut ShellHarness, asks: &str| {
        shell.msg(asks);
        let question = shell.delete_question().expect("the confirm is open");
        shell.key("Escape");
        question
    };
    assert_eq!(
        question(&mut shell, "delinline:0"),
        "Delete Rib? Rib goes with it. Rib drawing uses it."
    );
    // The drawing shows nothing of the assembly but that part.
    assert_eq!(
        question(&mut shell, "deldoc:3"),
        "Delete Two plates? Rib drawing and Two plates drawing use it."
    );
}

/// How many pixels of the thumbnail `pixels` are paper, and how many of those are drawn on.
fn paper(pixels: &[u8]) -> (usize, usize) {
    let paper = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] == 255);
    let drawn = paper.clone().filter(|pixel| pixel[0] < 200).count();
    (paper.count(), drawn)
}

#[test]
fn the_thumbnail_of_a_drawing_is_its_sheet_and_follows_what_it_shows() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let part = source_of(&shell, "Plate");
    let before = shell.tab_thumbnail().expect("the drawing has a thumbnail");
    let (sheet, drawn) = paper(&before);
    assert!(sheet > 108 * 76, "an A4 sheet fills the height: {sheet}");
    // The border alone is some 350 pixels.
    assert!(drawn > 420, "{drawn}");

    // The extrude of the plate.
    shell.workspace_msg("opensource:0");
    shell.settle();
    shell.workspace_msg("edit:1");
    shell.workspace_msg("value:30");
    shell.workspace_msg("accept");
    shell.msg("tab:1");
    // Nothing waits here for the new model, only the thumbnail does.
    let after = shell.tab_thumbnail().expect("it is drawn anew");
    assert_ne!(before, after);

    add_failing_hole(&mut shell, part);
    assert_eq!(shell.tab_thumbnail(), None, "the last good one stays");
}

#[test]
fn a_drawing_without_lines_has_no_thumbnail() {
    let _serial = serial();
    let mut shell = showing("Two plates drawing");
    assert!(shell.tab_thumbnail().is_some());
    let assembly = views(&shell)[0].0;
    delete(&mut shell, assembly);
    assert_eq!(shell.tab_thumbnail(), None, "its only view shows nothing");
    shell.msg("home");
    shell.msg("newemptydrawing");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Drawing"));
    assert_eq!(shell.tab_thumbnail(), None, "it has no sheet");
}

/// [`with_inline_part`] and its drawing, with its thumbnail drawn and the assembly on screen.
fn with_drawn_part() -> (ShellHarness, DataId, DataId) {
    let (mut shell, part) = with_inline_part();
    shell.msg("newdrawing");
    shell.settle();
    let drawing = shell.tab_data().unwrap();
    shell.msg("tab:1");
    shell.settle();
    shell.draw_thumbnails();
    assert!(shell.has_thumbnail_of(drawing));
    (shell, part, drawing)
}

#[test]
fn a_change_made_in_place_reaches_the_drawing_of_the_part() {
    let _serial = serial();
    let (mut shell, part, drawing) = with_drawn_part();
    let assembly = shell.tab_data().unwrap();
    // The Rib is placed after the two plates.
    shell.workspace_msg("partinplace:2");
    shell.settle();
    assert_eq!(shell.tab_data(), Some(part));
    shell.draw_thumbnails();
    shell.workspace_msg("edit:1");
    shell.workspace_msg("value:12");
    shell.workspace_msg("accept");
    shell.msg("backtohost");
    assert_eq!(shell.tab_data(), Some(assembly));
    shell.msg("home");
    let drawn = shell.draw_thumbnails();
    let wanted = [part, assembly, drawing];
    assert!(wanted.iter().all(|data| drawn.contains(data)), "{drawn:?}");
}

#[test]
fn deleting_a_part_in_its_assembly_and_undoing_it_reach_the_drawing_of_the_part() {
    let _serial = serial();
    let (mut shell, _, drawing) = with_drawn_part();
    shell.workspace_msg("deletepart:0");
    shell.workspace_msg("confirmdelete");
    shell.msg("home");
    shell.draw_thumbnails();
    assert!(
        !shell.has_thumbnail_of(drawing),
        "the icon of its kind shows"
    );
    shell.msg("tab:1");
    shell.settle();
    shell.command_key("z");
    shell.msg("home");
    shell.draw_thumbnails();
    assert!(shell.has_thumbnail_of(drawing));
}

#[test]
fn deleting_a_part_on_the_projects_page_reaches_the_drawing_of_the_part() {
    let _serial = serial();
    let (mut shell, _, drawing) = with_drawn_part();
    shell.msg("home");
    shell.draw_thumbnails();
    shell.msg("delinline:0");
    shell.msg("confirmdel");
    shell.draw_thumbnails();
    assert!(
        !shell.has_thumbnail_of(drawing),
        "the icon of its kind shows"
    );
}

#[test]
fn a_parameter_of_an_assembly_reaches_the_drawings_of_the_parts_reading_it() {
    let _serial = serial();
    let (mut shell, part) = with_inline_part();
    shell.msg("newdrawing");
    shell.settle();
    let drawing = shell.tab_data().unwrap();
    let view = shell.project_view().unwrap();
    let assembly = view.open_document(view.owner_of(part).unwrap()).unwrap();
    let assembly = assembly.primary();
    // Leaves the assembly after its parameter changed.
    let change = |shell: &mut ShellHarness, value: &str| {
        shell.msg("tab:1");
        shell.settle();
        assert_eq!(shell.tab_data(), Some(assembly));
        shell.draw_thumbnails();
        let parameter = Parameter::new("deep", value);
        shell.change_assembly(assembly, AssemblyTransaction::SetParameter(parameter));
        shell.msg("home");
        shell.draw_thumbnails()
    };
    assert!(!change(&mut shell, "8 mm").contains(&drawing));
    shell.msg("tab:1");
    shell.change_project(|view, cb| {
        let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let own = Parameter::new("own", "deep * 2");
        part.apply_persistent(ModelingTransaction::SetParameter(own), cb);
    });
    let drawn = change(&mut shell, "9 mm");
    assert!(
        drawn.contains(&part) && drawn.contains(&drawing),
        "{drawn:?}"
    );
}
