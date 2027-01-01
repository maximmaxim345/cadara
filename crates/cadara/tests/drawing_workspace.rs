//! Views of parts and assemblies on the sheet of a drawing (`docs/specs/drawings.md`).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

mod common;

use assembly_module::assembly::{AssemblyTransaction, InstanceChange, InstanceTarget};
use assembly_module::explosion::ExplosionChange;
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use common::drawing::{
    at, change_drawing, drawing, explode, lifted, line, number, on_screen, open, pair, pick,
    serial, sheet_point, showing, source_of, with_exploded_view, Written, LID_OFF,
};
use drawing_module::{
    Direction, DrawingTransaction, Paper, ProjectionAngle, Scale, Shows, Side, ViewChange,
};
use iced::{mouse, touch, Point};
use modeling_module::expression::Parameter;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::sketch::{Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, Delete, ModelingTransaction};
use modeling_module::ModelingModule;
use project::DataId;

texts::area!(says, "drawing");

/// The middle of the room above the title block of a landscape A4 sheet.
const MIDDLE: [f64; 2] = [153.5, 116.0];

/// What the views of the first sheet show, from where and where they lie.
fn views(shell: &ShellHarness) -> Vec<(DataId, Direction, [f64; 2])> {
    (drawing(shell).sheets()[0].views().iter())
        .map(|view| match view.shows {
            Shows::Model {
                source,
                direction,
                at,
                ..
            } => (source, direction, at.map(drawing_module::Finite::get)),
            _ => panic!("the drawing has only base views"),
        })
        .collect()
}

/// How often the workspace asked for lines.
fn asks(shell: &ShellHarness) -> f64 {
    number(&shell.dump()[0], "line asks=")
}

#[test]
fn a_new_drawing_of_a_part_shows_its_front_in_the_middle_of_a_sheet() {
    let _serial = serial();
    let mut shell = showing("Plate");
    let part = shell.tab_data().unwrap();
    shell.msg("newdrawing");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Drawing"));
    assert_eq!(views(&shell), [(part, Direction::Front, MIDDLE)]);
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
fn a_new_drawing_is_numbered_by_what_lies_beside_its_document() {
    let _serial = serial();
    let mut shell = showing("Plate");
    let names = |shell: &ShellHarness| {
        let view = shell.project_view().unwrap();
        let paths = view.documents().filter_map(|d| Some(d.path()?.to_string()));
        paths.collect::<std::collections::BTreeSet<_>>()
    };
    shell.msg("home");
    shell.msg("newfolder:Plate_drawing_2");
    let before = names(&shell);
    open(&mut shell, "Plate");
    shell.msg("newdrawing");
    shell.settle();
    let after = names(&shell);
    let made: Vec<_> = after.difference(&before).collect();
    assert_eq!(made, ["/Plate drawing 3"], "a folder has the second name");

    // The first drawing leaves, and its name is free here.
    shell.msg("home");
    shell.msg("movedoc:1:Plate_drawing_2");
    let before = names(&shell);
    assert!(
        before.contains("/Plate drawing 2/Plate drawing"),
        "{before:?}"
    );
    open(&mut shell, "Plate");
    shell.msg("newdrawing");
    shell.settle();
    let after = names(&shell);
    let made: Vec<_> = after.difference(&before).collect();
    assert_eq!(made, ["/Plate drawing"]);
}

/// What stands in the title block and beside the border.
fn texts(shell: &ShellHarness) -> String {
    let dump = shell.dump();
    let texts = dump.iter().find(|line| line.starts_with("texts="));
    texts.expect("a sheet is on screen").clone()
}

#[test]
fn the_title_block_names_the_document_and_the_scale() {
    let _serial = serial();
    let mut shell = showing("Plate");
    shell.msg("newdrawing");
    shell.settle();
    let shown = texts(&shell);
    for text in ["Plate drawing 2", "1:1", "1/1", "A4", "mm"] {
        assert!(shown.contains(&format!("{text:?}")), "{text} in {shown}");
    }
    shell.workspace_msg("editsheet");
    shell.workspace_msg("scale:1:2");
    let shown = texts(&shell);
    assert!(shown.contains("\"1:2\""), "previewed: {shown}");
}

#[test]
fn a_new_drawing_of_an_assembly_shows_all_its_parts() {
    let _serial = serial();
    let mut shell = showing("Two plates");
    let assembly = shell.tab_data().unwrap();
    shell.msg("newdrawing");
    shell.settle();
    assert_eq!(views(&shell), [(assembly, Direction::Front, MIDDLE)]);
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
    // The assembly Two plates, then the part Plate.
    shell.workspace_msg("viewsource:1");
    shell.workspace_msg("viewfrom:top");
    shell.settle();
    let shown = line(&shell, "draft");
    assert!(shown.contains("size=(160.00, 100.00)"), "{shown}");
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(views(&shell), [(part, Direction::Top, MIDDLE)]);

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
        [153.5, 116.0 - 4.0 - 10.0 - 25.0],
        "below, since the border is too near on the right"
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
fn the_words_of_a_view_without_lines_follow_a_drag() {
    let _serial = serial();
    let mut shell = showing("Two plates");
    let assembly = shell.tab_data().unwrap();
    shell.msg("newdrawing");
    shell.settle();
    shell.workspace_msg("editview:0");
    shell.workspace_msg("viewpart:0");
    shell.workspace_msg("accept");
    shell.settle();
    let view = shell.project_view().unwrap();
    let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    let other = data.persistent.instances()[1].id;
    shell.change_assembly(assembly, AssemblyTransaction::RemoveInstance(other));
    shell.settle();
    let words = says::drawing_all_left_out_short();
    let before = shell.text_bounds(words).expect("the view says why");
    let from = on_screen(&shell, "Front");
    let by = [-1.5 * before.width, 40.0];
    let on = |share: f32| Point::new(from.x + by[0] * share, from.y + by[1] * share);
    let mut pointer = |event, at| shell.view_event(&iced::Event::Mouse(event), at);
    let left = mouse::Button::Left;
    pointer(mouse::Event::CursorMoved { position: from }, from);
    pointer(mouse::Event::ButtonPressed(left), from);
    for at in [on(0.4), on(1.0)] {
        pointer(mouse::Event::CursorMoved { position: at }, at);
    }
    let held = shell.text_bounds(words).expect("the words stay");
    let moved = held.position() - before.position();
    let off = [moved.x - by[0], moved.y - by[1]];
    assert!(
        off.iter().all(|off| off.abs() < 1.0),
        "{moved:?}, not {by:?}"
    );
    let up = mouse::Event::ButtonReleased(left);
    shell.view_event(&iced::Event::Mouse(up), on(1.0));
    shell.settle();
    let dropped = shell.text_bounds(words).expect("the words stay");
    assert!((dropped.x - held.x).abs() < 1.0 && (dropped.y - held.y).abs() < 1.0);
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
    let held = || Some("Press Accept or Cancel in the open dialog first".to_string());
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("deleteview:2");
    shell.workspace_msg("deleteview:1");
    shell.msg("undo");
    assert_eq!(shell.undo_tips(), [None, None]);
    shell.workspace_msg("editview:0");
    assert_eq!(shell.undo_tips(), [held(), held()]);
    shell.workspace_msg("viewfrom:left");
    assert_eq!(shell.undo_tips(), [None, held()], "the dialog has a step");
    shell.workspace_msg("cancel");
    shell.msg("redo");
    shell.workspace_msg("editview:0");
    assert_eq!(shell.undo_tips(), [held(), None], "nothing to redo");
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
    let tag = shell.history_dump().join("\n").to_lowercase();
    assert!(!tag.contains("did not build"), "{tag}");
    assert!(!tag.contains("building"), "{tag}");
    let at = on_screen(&shell, "Front");
    let dump = shell.dump();
    let shown = dump.iter().filter(|line| line.starts_with("view "));
    assert_eq!(shown.count(), 1, "{dump:#?}");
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

    shell.workspace_msg("fit");
    shell.workspace_msg("opensource:0");
    shell.settle();
    shell.msg("scrollinput:touchpad");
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
            joins_touching: true,
        };
        (part.expect("the project holds the part"))
            .apply_persistent(ModelingTransaction::Create(create), cb);
    });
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

#[test]
fn a_tap_with_two_fingers_beside_export_undoes_and_keeps_it_open() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("deleteview:0");
    shell.workspace_msg("export");
    shell.settle();
    shell.tap_with_two_fingers_at(Point::new(700.0, 500.0));
    assert_eq!(shell.notice().as_deref(), Some("Undid delete view"));
    assert_eq!(views(&shell).len(), 3);
    assert!(shell.shows_text("Format"), "Export stays open");
}

/// Width and height the dump gives the view `name`.
fn size(shell: &ShellHarness, name: &str) -> [f64; 2] {
    pair(&line(shell, name), "size=(")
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

/// The new drawing of the plate in a window of 1440 x 900.
fn new_drawing() -> ShellHarness {
    let mut shell = showing("Plate");
    shell.resize(1440.0, 900.0);
    shell.msg("newdrawing");
    shell.settle();
    shell
}

/// The new drawing with the dialog of a side view of its front open, laid out.
fn side_dialog() -> ShellHarness {
    let mut shell = new_drawing();
    shell.workspace_msg("sideview");
    lay_out(&mut shell);
    shell
}

/// Draws the window until the dialog has its height and the sheet lies as it asks.
fn lay_out(shell: &mut ShellHarness) {
    assert!(shell.comes_to_rest(), "the window comes to rest");
    shell.settle();
}

/// The left edge of the view `name` on screen.
fn left_edge(shell: &ShellHarness, name: &str) -> f64 {
    let half = size(shell, name)[0] / 2.0 * number(&shell.dump()[0], "zoom=");
    f64::from(on_screen(shell, name).x) - half
}

/// The right edge of the floating dialog, whose footer the two buttons fill.
fn dialog_edge(shell: &ShellHarness) -> f64 {
    let accept = shell.text_bounds("Accept").expect("the dialog is open");
    let cancel = shell.text_bounds("Cancel").expect("the dialog is open");
    f64::from(accept.center_x() + (accept.center_x() - cancel.center_x()) / 2.0)
}

#[test]
fn a_new_side_view_shows_beside_the_dialog_and_the_sheet_goes_back() {
    let _serial = serial();
    let mut shell = new_drawing();
    // Low enough that the view would lie under the dialog.
    shell.resize(1440.0, 760.0);
    lay_out(&mut shell);
    let (front, zoom) = (
        on_screen(&shell, "Front"),
        number(&shell.dump()[0], "zoom="),
    );
    shell.workspace_msg("sideview");
    lay_out(&mut shell);
    assert!(
        left_edge(&shell, "draft") >= dialog_edge(&shell),
        "{} under the dialog that ends at {}",
        left_edge(&shell, "draft"),
        dialog_edge(&shell)
    );
    let moved = on_screen(&shell, "Front");
    assert!(moved.x > front.x, "{moved:?} was {front:?}");
    assert_near([0.0, moved.y], [0.0, front.y], "only as far as needed");
    assert!((number(&shell.dump()[0], "zoom=") - zoom).abs() < 1e-9);

    // Another side moves it on, and closing the dialog takes all of it back.
    shell.workspace_msg("viewside:left");
    lay_out(&mut shell);
    for close in ["accept", "cancel"] {
        shell.workspace_msg(close);
        lay_out(&mut shell);
        assert_near(travel(&shell, "Front", front), [0.0, 0.0], close);
        shell.workspace_msg("sideview");
        lay_out(&mut shell);
    }
}

#[test]
fn a_new_view_clear_of_the_dialog_leaves_the_sheet_alone() {
    let _serial = serial();
    let mut shell = new_drawing();
    let front = on_screen(&shell, "Front");
    shell.workspace_msg("baseview");
    lay_out(&mut shell);
    assert!(left_edge(&shell, "draft") >= dialog_edge(&shell));
    assert_near(travel(&shell, "Front", front), [0.0, 0.0], "a base view");
}

#[test]
fn a_sheet_moved_or_a_view_dragged_beside_the_dialog_stays_where_it_was_put() {
    let _serial = serial();
    let mut shell = side_dialog();
    // Dropped half under the dialog.
    let from = on_screen(&shell, "draft");
    swipe(&mut shell, false, from, [-120.0, 0.0], false);
    lay_out(&mut shell);
    assert_near(travel(&shell, "draft", from), [-120.0, 0.0], "the view");

    let mut shell = side_dialog();
    let front = on_screen(&shell, "Front");
    let beside = Point::new(front.x, front.y - 100.0);
    swipe(&mut shell, false, beside, [-120.0, 0.0], false);
    lay_out(&mut shell);
    assert_near(travel(&shell, "Front", front), [-120.0, 0.0], "the sheet");
    let mut closed = side_dialog();
    swipe(&mut closed, false, beside, [-120.0, 0.0], false);
    closed.workspace_msg("accept");
    lay_out(&mut closed);
    assert_near(travel(&closed, "Front", front), [-120.0, 0.0], "Accept");
    // The view goes elsewhere and back, both times placed by the dialog.
    for side in ["above", "right"] {
        shell.workspace_msg(&format!("viewside:{side}"));
        lay_out(&mut shell);
    }
    assert_near(travel(&shell, "Front", front), [-120.0, 0.0], "the sheet");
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
        _ => panic!("the second view is a side view"),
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
fn a_view_with_its_own_scale_says_so_on_the_sheet_and_in_the_file() {
    let _serial = serial();
    let mut shell = with_side();
    let labelled = |shell: &ShellHarness, name: &str| line(shell, name).contains("label=1:2 ");
    let dxf = Written::new("dxf");
    dxf.export(&mut shell);
    assert!(!dxf.read().contains("\n1:2\n"));
    shell.workspace_msg("editview:0");
    shell.workspace_msg("scale:1:2");
    shell.settle();
    assert!(labelled(&shell, "Front"), "previewed");
    shell.workspace_msg("accept");
    assert!(labelled(&shell, "Front") && labelled(&shell, "Right"));
    dxf.export(&mut shell);
    assert_eq!(dxf.read().matches("\n1:2\n").count(), 2);

    // The scale of the sheet needs no label.
    shell.workspace_msg("editsheet");
    shell.workspace_msg("scale:1:2");
    shell.workspace_msg("accept");
    assert!(!labelled(&shell, "Front") && !labelled(&shell, "Right"));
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
    assert!(shell.shows_text("Iso is off, since this view has side views or sections."));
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
            _ => panic!("only side views were added"),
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

#[test]
fn a_short_sheet_offers_the_side_and_the_direction_of_a_view() {
    let _serial = serial();
    for (width, height) in [(390.0, 844.0), (820.0, 1180.0)] {
        let mut shell = showing("Plate");
        shell.msg("newdrawing");
        shell.settle();
        shell.resize(width, height);
        for (tool, choice) in [("sideview", "Above"), ("baseview", "Bottom")] {
            shell.workspace_msg(tool);
            shell.settle();
            shell.comes_to_rest();
            shell.click_text(choice);
            shell.settle();
            shell.workspace_msg("accept");
            shell.settle();
        }
        let shown: Vec<_> = (drawing(&shell).sheets()[0].views()[1..].iter())
            .map(|view| match view.shows {
                Shows::Side { side, .. } => format!("{side:?}"),
                Shows::Model { direction, .. } => format!("{direction:?}"),
                Shows::Section { .. } => panic!("no section was added"),
            })
            .collect();
        assert_eq!(shown, ["Above", "Bottom"], "{width} x {height}");
    }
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
            _ => None,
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
    const WRONG: &str = "Enter a scale like 3:4, with whole numbers from 1 to 1000. Decimals are converted, so 1:2.5 becomes 2:5.";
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
        let known = ["passes the border", "no room", "too large"];
        let mut texts = shell.texts().into_iter();
        texts.find(|text| known.iter().any(|known| text.contains(known)))
    };
    // The side view lies left of the front view, 80 and 50 mm wide on a sheet of 297.
    shell.workspace_msg("editview:0");
    assert_eq!(says(&mut shell, "1:1"), None);
    let side = Some("Right passes the border of the sheet.".to_owned());
    assert_eq!(says(&mut shell, "3:2"), side);
    let large = Some(
        "Front is too large for the sheet. Choose a smaller scale or a larger sheet.".to_owned(),
    );
    assert_eq!(says(&mut shell, "5:1"), large);
    shell.workspace_msg("cancel");
    shell.workspace_msg("editview:1");
    let own = Some("It passes the border of the sheet.".to_owned());
    assert_eq!(says(&mut shell, "2:1"), own);
    let room = "There is no room for Right next to Front. Choose a smaller scale or a larger sheet, or move Front.";
    assert_eq!(says(&mut shell, "3:1"), Some(room.to_owned()));
    shell.workspace_msg("cancel");
    shell.workspace_msg("editsheet");
    assert_eq!(says(&mut shell, "3:2"), side);
    assert_eq!(says(&mut shell, "1:1"), None);
}

/// A new drawing of the assembly of two plates at 1:2, its front view and the view from the right of
/// it, and a way to move the second plate until the front view is `wide` millimeters of paper.
fn with_growing_side() -> (ShellHarness, impl Fn(&mut ShellHarness, f64)) {
    let mut shell = showing("Two plates");
    let assembly = shell.tab_data().unwrap();
    shell.msg("newdrawing");
    shell.settle();
    add_side(&mut shell, 0, "right");
    let view = shell.project_view().unwrap();
    let data = view.open_data_by_id::<assembly_module::AssemblyModule>(assembly);
    let second = data.unwrap().persistent.instances()[1].clone();
    let widen = move |shell: &mut ShellHarness, wide: f64| {
        let mut placement = second.placement;
        // 180 mm of model take 90 mm of paper now.
        placement.translation[0] += (wide - 90.0) * 2.0;
        shell.change_assembly(
            assembly,
            AssemblyTransaction::EditInstance {
                id: second.id,
                change: InstanceChange::SetPlacement(placement),
            },
        );
        shell.settle();
    };
    (shell, widen)
}

#[test]
fn a_side_view_stays_on_the_sheet_when_the_assembly_grows() {
    let _serial = serial();
    let (mut shell, widen) = with_growing_side();
    let saved = drawing(&shell);
    let [front, right] = ["Front", "Right"].map(|name| at(&shell, name));
    let side = size(&shell, "Right")[0];
    assert!((right[0] - (front[0] - 45.0 - 20.0 - side / 2.0)).abs() < 1e-9);

    // Enough room for both, though not for the gap.
    let wide = 2.0 * (front[0] - side) - 10.0;
    widen(&mut shell, wide);
    let closer = at(&shell, "Right");
    assert!((closer[0] - side / 2.0).abs() < 1e-3, "{closer:?}");
    assert!((closer[1] - front[1]).abs() < 1e-9, "in line");
    assert!(!line(&shell, "Right").contains("misfit"));
    assert!(!shell.shows_text("There is no room"));

    widen(&mut shell, 280.0);
    let held = at(&shell, "Right");
    assert!(
        held[0].abs() < 1e-9 && (held[1] - front[1]).abs() < 1e-9,
        "{held:?}"
    );
    let says =
        "There is no room for Right next to Front. Choose a smaller scale or a larger sheet.";
    assert!(
        line(&shell, "Right").contains(says),
        "{}",
        line(&shell, "Right")
    );
    assert!(!line(&shell, "Front").contains("misfit"));
    assert!(
        shell.shows_text(says),
        "the sheet says so: {:#?}",
        shell.texts()
    );

    assert_eq!(drawing(&shell), saved, "none of it is written");
    widen(&mut shell, 90.0);
    let back = at(&shell, "Right");
    assert!(
        (0..2).all(|axis| (back[axis] - right[axis]).abs() < 1e-3),
        "{back:?}"
    );
    assert!(!line(&shell, "Right").contains("misfit"));
}

#[test]
fn a_view_larger_than_the_sheet_says_so_until_the_scale_is_smaller() {
    let _serial = serial();
    let (mut shell, widen) = with_growing_side();
    widen(&mut shell, 400.0);
    let says = "Front is too large for the sheet. Choose a smaller scale or a larger sheet.";
    assert!(shell.shows_text(says), "{:#?}", shell.texts());
    // The one selected comes before the first.
    shell.workspace_msg("selectview:1");
    assert!(shell.shows_text(
        "There is no room for Right next to Front. Choose a smaller scale or a larger sheet."
    ));

    shell.workspace_msg("editsheet");
    assert!(
        shell.shows_text(says),
        "the dialog says it: {:#?}",
        shell.texts()
    );
    shell.workspace_msg("scale:1:10");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    assert!(!shell.dump().iter().any(|line| line.contains("misfit")));
    assert!(!shell
        .texts()
        .iter()
        .any(|text| text.contains("smaller scale")));
}

#[test]
fn dragging_a_view_to_the_edge_keeps_its_side_view_on_the_sheet() {
    let _serial = serial();
    let mut shell = with_side();
    let zoom = number(&shell.dump()[0], "zoom=");
    let gap = |shell: &ShellHarness| match drawing(shell).sheets()[0].views()[1].shows {
        Shows::Side { gap, .. } => gap.get(),
        _ => panic!("the second view is a side view"),
    };
    let drag = |shell: &mut ShellHarness, name: &str, by: f64| {
        let from = on_screen(shell, name);
        #[expect(clippy::cast_possible_truncation, reason = "pixels")]
        let by = (by * zoom) as f32;
        let path = (0..=10u8).map(|n| Point::new(from.x + by * f32::from(n) / 10.0, from.y));
        shell.drag_view(&path.collect::<Vec<_>>());
        shell.settle();
    };
    // Toward the side view, which lies on the left in first angle.
    let start = at(&shell, "Front")[0];
    drag(&mut shell, "Front", -100.0);
    let (front, right) = (at(&shell, "Front"), at(&shell, "Right"));
    assert!((front[0] - (start - 100.0)).abs() < 0.2, "{front:?}");
    assert!((right[0] - 0.0).abs() < 1e-9, "{right:?}");
    let says = "There is no room for Right next to Front. Choose a smaller scale or a larger sheet, or move Front.";
    assert!(shell.shows_text(says), "{:#?}", shell.texts());

    // It has nowhere to go, so a drag of it writes nothing.
    let before = drawing(&shell);
    drag(&mut shell, "Right", -30.0);
    assert_eq!(drawing(&shell), before);
    drag(&mut shell, "Front", 100.0);
    assert!((gap(&shell) - 20.0).abs() < 1e-9);
    let (front, right) = (at(&shell, "Front"), at(&shell, "Right"));
    assert!(
        (front[0] - right[0] - 85.0).abs() < 1e-9,
        "20 mm apart again"
    );
    // A drag of the side view stops where its edge meets that of the paper.
    drag(&mut shell, "Right", -100.0);
    let right = at(&shell, "Right");
    assert!((right[0] - 25.0).abs() < 0.01, "{right:?}");
}

#[test]
fn a_dialog_names_the_view_on_the_title_block() {
    let _serial = serial();
    let mut shell = showing("Plate");
    shell.msg("newdrawing");
    shell.settle();
    let front = drawing(&shell).sheets()[0].views()[0].id;
    let [x, y] = [200.0, 30.0].map(|at| at.try_into().expect("finite"));
    change_drawing(
        &mut shell,
        DrawingTransaction::EditView {
            id: front,
            change: ViewChange::SetPlace([x, y]),
        },
    );
    shell.workspace_msg("editsheet");
    assert!(shell.shows_text("Front lies on the title block."));
    shell.workspace_msg("cancel");
    shell.workspace_msg("editview:0");
    assert!(shell.shows_text("It lies on the title block."));
}

#[test]
fn a_new_side_view_moves_its_view_up_from_the_title_block() {
    let _serial = serial();
    let mut shell = new_drawing();
    let front = drawing(&shell).sheets()[0].views()[0].id;
    // The view below it would reach down to 26 mm, and the title block goes up to 32 mm.
    let low = [153.5, 100.0];
    change_drawing(
        &mut shell,
        DrawingTransaction::EditView {
            id: front,
            change: ViewChange::SetPlace(low.map(|at| at.try_into().expect("finite"))),
        },
    );
    shell.workspace_msg("sideview");
    lay_out(&mut shell);
    assert_eq!(at(&shell, "Front"), low, "there is room on its left");
    shell.workspace_msg("viewside:above");
    lay_out(&mut shell);
    assert_eq!(at(&shell, "Front"), [153.5, 111.0], "5 mm of paper between");
    assert!(!shell.shows_text("It lies on the title block."));
    // It is part of the choice.
    shell.msg("undo");
    lay_out(&mut shell);
    assert_eq!(at(&shell, "Front"), low);
    shell.msg("redo");
    lay_out(&mut shell);

    // Dragged down the new view warns, and the front stays where it was moved.
    let from = on_screen(&shell, "draft");
    swipe(&mut shell, false, from, [0.0, 80.0], false);
    lay_out(&mut shell);
    assert_eq!(at(&shell, "Front"), [153.5, 111.0]);
    assert!(shell.shows_text("It lies on the title block."));
    shell.msg("undo");
    lay_out(&mut shell);

    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(at(&shell, "Front"), [153.5, 111.0]);
    shell.msg("undo");
    shell.settle();
    assert_eq!(drawing(&shell).sheets()[0].views().len(), 1);
    assert_eq!(at(&shell, "Front"), low, "one undo takes both back");
}

#[test]
fn the_dialog_warns_while_a_view_lies_on_another() {
    let _serial = serial();
    let mut shell = new_drawing();
    let says = "Iso lies on Front. Choose a smaller scale or drag it.";
    shell.workspace_msg("baseview");
    shell.workspace_msg("viewfrom:iso");
    lay_out(&mut shell);
    assert!(!shell.shows_text(says), "it has a place of its own");
    // No place is free for one this large.
    shell.workspace_msg("scale:2:1");
    lay_out(&mut shell);
    assert!(shell.shows_text(says), "{:#?}", shell.texts());
    shell.workspace_msg("scale:1:2");
    lay_out(&mut shell);
    assert!(!shell.shows_text(says));

    // Dropped on the front view, and beside it again.
    let [from, front] = ["draft", "Front"].map(|name| on_screen(&shell, name));
    let by = [front.x - from.x, front.y - from.y];
    swipe(&mut shell, false, from, by, false);
    lay_out(&mut shell);
    assert!(shell.shows_text(says), "{:#?}", shell.texts());
    let on_front = on_screen(&shell, "draft");
    swipe(&mut shell, false, on_front, by.map(|by| -by), false);
    lay_out(&mut shell);
    assert!(!shell.shows_text(says));
}

#[test]
fn on_a_phone_the_warning_stands_above_the_suggestion_bar() {
    let _serial = serial();
    let (mut shell, widen) = with_growing_side();
    widen(&mut shell, 280.0);
    let says =
        "There is no room for Right next to Front. Choose a smaller scale or a larger sheet.";
    shell.resize(390.0, 844.0);
    shell.key("Escape");
    lay_out(&mut shell);
    let note = shell.text_bounds(says).expect("the sheet says it");
    let bar = shell.text_bounds("Nothing selected").expect("the bar");
    let zoom = number(&shell.dump()[0], "zoom=");
    let views = ["Front", "Right"]
        .map(|name| f64::from(on_screen(&shell, name).y) + size(&shell, name)[1] / 2.0 * zoom);
    for bottom in views {
        assert!(f64::from(note.y) > bottom, "{note:?} covers {bottom}");
    }
    let below = bar.y - (note.y + note.height);
    assert!((0.0..60.0).contains(&below), "{note:?} over {bar:?}");
}

#[test]
fn other_paper_keeps_the_views_in_their_share_of_the_sheet() {
    let _serial = serial();
    let mut shell = with_side();
    let before = [at(&shell, "Front"), at(&shell, "Right")];
    let asked = asks(&shell);
    shell.workspace_msg("editsheet");
    shell.workspace_msg("paper:A3");
    let sheet = |shell: &ShellHarness| drawing(shell).sheets()[0].clone();
    // The room of landscape A4 goes from 20, 32 to 287, 200, that of A3 from 20, 32 to 410, 287.
    let share = |at: f64, from: f64, to: f64, low: f64| (at - low) / from * to + low;
    let wanted = [
        share(before[0][0], 267.0, 390.0, 20.0),
        share(before[0][1], 168.0, 255.0, 32.0),
    ];
    let front = at(&shell, "Front");
    assert!(
        (0..2).all(|axis| (front[axis] - wanted[axis]).abs() < 0.02),
        "{front:?}, not {wanted:?}"
    );
    // The side view keeps its gap.
    let gap = before[1][0] - before[0][0];
    assert!((at(&shell, "Right")[0] - front[0] - gap).abs() < 0.02);
    assert_eq!(sheet(&shell).paper, Paper::A4, "only previewed");

    shell.workspace_msg("landscape:off");
    assert!(shell.dump()[0].contains("shown=[297.0, 420.0]"));
    shell.workspace_msg("landscape:on");
    shell.workspace_msg("accept");
    assert_eq!(sheet(&shell).paper, Paper::A3);
    assert_eq!(at(&shell, "Front"), front);
    assert_eq!(asks(&shell), asked, "the lines stay the same");
    assert!(texts(&shell).contains("\"A3\""));
    shell.msg("undo");
    assert_eq!(sheet(&shell).paper, Paper::A4);
    assert_eq!(at(&shell, "Front"), before[0], "one undo takes all back");
}

#[test]
fn other_paper_leaves_the_angle() {
    use ProjectionAngle::{First, Third};
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    for (name, angle) in [("first", First), ("third", Third)] {
        shell.workspace_msg("editsheet");
        shell.workspace_msg(&format!("angle:{name}"));
        shell.workspace_msg("accept");
        for paper in ["ANSI B", "A3", "custom", "A4"] {
            shell.workspace_msg("editsheet");
            shell.workspace_msg("paper:ANSI A");
            shell.workspace_msg(&format!("paper:{paper}"));
            shell.workspace_msg("accept");
            assert_eq!(drawing(&shell).angle(), angle, "{paper}");
        }
    }
}

#[test]
fn paper_of_its_own_size_is_typed_in_millimeters() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let size = |shell: &ShellHarness| drawing(shell).sheets()[0].size();
    shell.workspace_msg("editsheet");
    shell.workspace_msg("paper:custom");
    assert!(
        shell.dump()[0].contains("shown=[297.0, 210.0]"),
        "as it was"
    );
    for typed in ["4", "40", "400", "400,5"] {
        shell.workspace_msg(&format!("typewidth:{typed}"));
        assert_eq!(
            shell.shows_text("A length from 50 to 5000 mm."),
            typed.len() < 3,
            "{typed}"
        );
    }
    assert!(shell.dump()[0].contains("shown=[400.5, 210.0]"));
    shell.workspace_msg("typeheight:5001");
    shell.workspace_msg("accept");
    assert_eq!(size(&shell), [297.0, 210.0], "the height is refused");
    shell.workspace_msg("typeheight:80");
    shell.workspace_msg("accept");
    assert_eq!(size(&shell), [400.5, 80.0]);
    assert!(shell.shows_text("400.5 x 80 mm 1:1"));

    // All typing of one side is one step.
    shell.workspace_msg("editsheet");
    shell.workspace_msg("typewidth:3");
    shell.workspace_msg("typewidth:300");
    shell.workspace_msg("typeheight:200");
    shell.msg("undo");
    assert!(shell.dump()[0].contains("shown=[300.0, 80.0]"));
    shell.msg("undo");
    assert!(shell.dump()[0].contains("shown=[400.5, 80.0]"));
    shell.workspace_msg("paper:A4");
    assert!(
        shell.dump()[0].contains("shown=[297.0, 210.0]"),
        "it lay wide"
    );
}

#[test]
fn a_double_click_on_the_title_block_edits_its_texts() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = drawing(&shell);
    let block = sheet_point(&shell, [120.0, 20.0]);
    shell.click_view(block);
    shell.click_view(block);
    assert!(shell.shows_text("Title block") && shell.shows_text("Author"));
    for typed in ["z", "zo", "zoë łukasz"] {
        shell.workspace_msg(&format!("typetitle:author={typed}"));
    }
    shell.workspace_msg("typetitle:number=PL-01");
    let shown = texts(&shell);
    assert!(
        shown.contains("\"zoë łukasz\"") && shown.contains("\"PL-01\""),
        "previewed: {shown}"
    );
    shell.msg("undo");
    let shown = texts(&shell);
    assert!(
        shown.contains("\"zoë łukasz\"") && !shown.contains("PL-01"),
        "a field is one step: {shown}"
    );
    shell.msg("redo");
    shell.workspace_msg("typetitle:title=Lid");
    shell.workspace_msg("typetitle:title=");
    assert!(texts(&shell).contains("\"Plate drawing\""), "its own name");
    shell.workspace_msg("typetitle:title=Lid");
    shell.workspace_msg("accept");
    let title = drawing(&shell).sheets()[0].title.clone();
    assert_eq!(
        [&title.title, &title.author, &title.number, &title.date],
        ["Lid", "zoë łukasz", "PL-01", ""]
    );
    shell.msg("undo");
    assert_eq!(drawing(&shell), before, "one change");
}

#[test]
fn the_title_dialog_names_letters_the_font_lacks() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("edittitle");
    shell.workspace_msg("typetitle:material=Größe Ł");
    let says = "The font of drawings has no 漢, so an empty box stands there.";
    assert!(!shell.shows_text(says));
    shell.workspace_msg("typetitle:material=漢漢 steel");
    assert!(shell.shows_text(says));
}

/// Width and height of what the DXF file `dxf` holds on the layer `VISIBLE`.
fn drawn_size(dxf: &str) -> [f64; 2] {
    let lines: Vec<_> = dxf.lines().map(str::trim).collect();
    let mut on_layer = false;
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let entities = lines.iter().position(|line| *line == "ENTITIES").unwrap();
    for pair in lines[entities + 1..].as_chunks::<2>().0 {
        let axis = match pair[0] {
            "8" => {
                on_layer = pair[1] == "VISIBLE";
                continue;
            }
            "10" | "11" => 0,
            "20" | "21" => 1,
            _ => continue,
        };
        if on_layer {
            let at: f64 = pair[1].parse().unwrap();
            low[axis] = low[axis].min(at);
            high[axis] = high[axis].max(at);
        }
    }
    [high[0] - low[0], high[1] - low[1]]
}

fn assert_size(got: [f64; 2], wanted: [f64; 2]) {
    let near = (0..2).all(|axis| (got[axis] - wanted[axis]).abs() < 1e-6);
    assert!(near, "{got:?}, not {wanted:?}");
}

/// The shell with a new drawing of the plate at 1:2 with its front view only, 80 x 8 mm.
fn at_half() -> ShellHarness {
    let mut shell = showing("Plate");
    shell.msg("newdrawing");
    shell.settle();
    shell.workspace_msg("editsheet");
    shell.workspace_msg("scale:1:2");
    shell.workspace_msg("accept");
    shell
}

#[test]
fn a_sheet_exports_in_paper_size_and_a_view_at_full_size() {
    let _serial = serial();
    let mut shell = at_half();
    let dxf = Written::new("dxf");
    dxf.export(&mut shell);
    let sheet = dxf.read();
    assert_size(drawn_size(&sheet), [40.0, 4.0]);
    assert!(sheet.contains("Plate drawing 2") && sheet.contains("BORDER"));

    shell.workspace_msg("export");
    shell.workspace_msg("exportformat:dxf");
    shell.workspace_msg("exporttext:lines");
    dxf.export(&mut shell);
    assert!(
        !dxf.read().contains("Plate drawing 2"),
        "its letters are lines"
    );

    shell.workspace_msg("export");
    shell.workspace_msg("exportformat:dxf");
    shell.workspace_msg("exportcontents:0");
    assert!(shell.shows_text("Plate drawing 2 Front.dxf, 80 x 8 mm at full size."));
    dxf.export(&mut shell);
    assert_size(drawn_size(&dxf.read()), [80.0, 8.0]);
    assert!(!dxf.read().contains("BORDER"));

    let pdf = Written::new("pdf");
    pdf.export(&mut shell);
    let written = std::fs::read(&pdf.0).expect("the file was written");
    assert!(written.starts_with(b"%PDF"));
    assert!(!shell.shows_text("Cancel"), "the dialog closes");
}

#[test]
fn export_names_a_view_without_lines_and_warns_of_a_failed_step() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let part = source_of(&shell, "Plate");
    shell.workspace_msg("export");
    assert!(shell.shows_text("Plate drawing.pdf, A4, 297 x 210 mm."));
    add_failing_hole(&mut shell, part);
    shell.settle();
    let warns = |shell: &mut ShellHarness, words: &str| {
        shell.texts().iter().any(|text| text.contains(words))
    };
    assert!(warns(&mut shell, "so the view may miss something"));
    let pdf = Written::new("pdf");
    delete(&mut shell, part);
    shell.settle();
    let refused = "Front shows no lines. What this view showed was deleted.";
    assert!(warns(&mut shell, refused));
    let marked = |shell: &ShellHarness, words: &str| {
        let line = format!("export error=\"{words}");
        shell.dump().iter().any(|l| l.starts_with(&line))
    };
    assert!(marked(&shell, refused), "with the mark of an error");
    pdf.export(&mut shell);
    assert!(!pdf.0.exists(), "a sheet that lacks a view is not written");
    assert!(warns(&mut shell, "Export failed. Front shows no lines."));
    assert!(marked(&shell, "Export failed. Front shows no lines."));
}

#[test]
fn export_names_the_failed_step_that_left_no_shape() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let part = source_of(&shell, "Plate");
    add_failing_hole(&mut shell, part);
    shell.change_project(|view, cb| {
        let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
        for step in part.persistent.steps().iter().rev() {
            if step.name != "Hole 1" {
                let (id, name) = (step.id, step.name.clone());
                part.apply_persistent(ModelingTransaction::Delete(Delete { id, name }), cb);
            }
        }
    });
    shell.settle();
    let said = "Hole 1 of Plate failed, so the view may miss something. Open Plate to see why.";
    shell.workspace_msg("export");
    let refused = format!("Front shows no lines. {said}");
    assert!(shell.shows_text(&refused), "{:#?}", shell.texts());
    shell.workspace_msg("cancel");
    shell.workspace_msg("editview:0");
    assert!(shell.shows_text(said), "as the view says it");
}

/// Opens the drawing on screen again and holds back its builds from then on. Only a document
/// opened after [`ShellHarness::hold_builds`] has them held back.
fn hold_builds_of_plate_drawing(shell: &mut ShellHarness) {
    shell.hold_builds();
    shell.msg("closetab:1");
    shell.msg("home");
    pick(shell, "Plate drawing");
    shell.land_builds();
    shell.settle();
}

#[test]
fn export_waits_for_the_lines() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let part = source_of(&shell, "Plate");
    hold_builds_of_plate_drawing(&mut shell);
    shell.workspace_msg("export");
    add_failing_hole(&mut shell, part);
    shell.settle_view();
    let waits = "The lines are still being worked out.";
    assert!(shell.shows_text(waits), "{:#?}", shell.texts());
    let pdf = Written::new("pdf");
    pdf.export(&mut shell);
    assert!(!pdf.0.exists() && shell.shows_text(waits));
    shell.land_builds();
    shell.settle();
    assert!(
        shell.shows_text("Plate drawing.pdf, A4, 297 x 210 mm."),
        "nothing is left of the wait: {:#?}",
        shell.texts()
    );
}

#[test]
fn esc_closes_the_open_list_of_views_first() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("export");
    shell.workspace_msg("exportformat:dxf");
    shell.workspace_msg("exportlist");
    assert!(shell.shows_text("Front, full size"));
    shell.msg("escape");
    assert!(!shell.shows_text("Front, full size") && shell.shows_text("Format"));
    shell.msg("escape");
    assert!(!shell.shows_text("Format"));
}

#[test]
fn export_waits_for_a_view_and_for_the_open_dialog() {
    let _serial = serial();
    let mut shell = showing("Plate");
    let tip = |shell: &ShellHarness| shell.export_tip();
    shell.msg("newemptydrawing");
    shell.settle();
    assert_eq!(tip(&shell), Some("Add a view first"));
    shell.msg("home");
    open(&mut shell, "Plate drawing");
    assert_eq!(tip(&shell), None);
    shell.workspace_msg("editview:0");
    assert_eq!(
        tip(&shell),
        Some("Press Accept or Cancel in the open dialog first")
    );
    shell.workspace_msg("export");
    shell.workspace_msg("cancel");
    assert!(!shell.shows_text("Cancel"), "only one dialog was open");
}

#[test]
fn enter_exports_while_the_export_button_does() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let pdf = Written::new("pdf");
    shell.workspace_msg("export");
    shell.workspace_msg(&format!("exportto:{}", pdf.0.display()));
    shell.key("b");
    shell.key("Delete");
    assert!(shell.shows_text("Format"), "other keys do nothing");
    shell.key("Enter");
    assert!(pdf.0.exists(), "{:?}", shell.texts());
    assert!(!shell.shows_text("Format"), "the dialog closed");
    let name = pdf.0.file_name().expect("it has one").to_string_lossy();
    assert_eq!(shell.notice(), Some(format!("Exported {name}")));

    std::fs::remove_file(&pdf.0).expect("it was written");
    let part = source_of(&shell, "Plate");
    hold_builds_of_plate_drawing(&mut shell);
    shell.workspace_msg("export");
    shell.workspace_msg(&format!("exportto:{}", pdf.0.display()));
    add_failing_hole(&mut shell, part);
    shell.settle_view();
    assert!(shell.shows_text("The lines are still being worked out."));
    shell.key("Enter");
    assert!(!pdf.0.exists() && shell.shows_text("Format"));
    shell.land_builds();
}

#[test]
fn an_earlier_state_exports_with_its_date() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = drawing(&shell);
    shell.msg("history");
    shell.msg("historypoint:1");
    shell.settle();
    shell.workspace_msg("export");
    let named = |text: &String| text.starts_with("Plate drawing 20") && text.contains(".pdf, A4");
    assert!(shell.texts().iter().any(named), "{:#?}", shell.texts());
    let pdf = Written::new("pdf");
    pdf.export(&mut shell);
    assert!(pdf.0.exists());
    shell.msg("historypoint:present");
    shell.settle();
    assert_eq!(drawing(&shell), before);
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

#[test]
fn a_text_of_the_title_block_ends_at_100_letters() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("edittitle");
    let says = "Material takes up to 100 letters.";
    shell.workspace_msg(&format!("typetitle:material={}", "ż".repeat(99)));
    assert!(!shell.shows_text(says));
    shell.workspace_msg(&format!("typetitle:material={}b", "ż".repeat(5000)));
    assert!(shell.shows_text(says));
    // A letter typed into a full text drops none from its end.
    shell.workspace_msg(&format!("typetitle:material=a{}", "ż".repeat(100)));
    shell.workspace_msg("accept");
    let material = drawing(&shell).sheets()[0].title.material.clone();
    assert_eq!(material, "ż".repeat(100));
}

#[test]
fn export_names_every_view_the_sheet_has_no_room_for() {
    let _serial = serial();
    let (mut shell, widen) = with_growing_side();
    shell.workspace_msg("export");
    let warned = |shell: &ShellHarness| {
        let texts = shell.texts().into_iter();
        let warned = texts.filter(|text| text.contains("a larger sheet"));
        warned.collect::<std::collections::BTreeSet<_>>().len()
    };
    assert_eq!(warned(&shell), 0, "{:#?}", shell.texts());
    // The sheet itself names one of the two.
    widen(&mut shell, 400.0);
    assert_eq!(warned(&shell), 2, "{:#?}", shell.texts());
}

#[test]
fn a_view_and_its_sides_show_an_exploded_view_and_follow_its_steps() {
    let _serial = serial();
    let (mut shell, assembly) = with_exploded_view();
    add_side(&mut shell, 0, "left");
    assert_eq!(size(&shell, "Front"), [90.0, 4.0]);
    assert!(!line(&shell, "Front").contains("exploded"));

    explode(&mut shell, "0");
    // The lower plate and the one 40 mm above it at 1:2.
    assert_eq!(size(&shell, "Front"), [90.0, 24.0]);
    assert_eq!(size(&shell, "Left")[1], 24.0);
    for name in ["Front", "Left"] {
        let shown = line(&shell, name);
        assert!(shown.contains(r#"exploded="Lid off" trails=1"#), "{shown}");
    }
    assert_eq!(at(&shell, "Front")[1], at(&shell, "Left")[1], "in line");
    assert!(
        shell.shows_text("Two plates, Lid off"),
        "{:#?}",
        shell.texts()
    );

    let saved = drawing(&shell);
    let asked = asks(&shell);
    let steps = lifted(&shell, assembly, 60.0);
    let change = ExplosionChange::SetSteps(steps);
    let change = AssemblyTransaction::EditExplosion {
        id: LID_OFF,
        change,
    };
    shell.change_assembly(assembly, change);
    shell.settle();
    assert_eq!(size(&shell, "Front"), [90.0, 34.0]);
    assert_eq!(size(&shell, "Left")[1], 34.0);
    assert_eq!(asks(&shell), asked + 2.0, "once for each view");
    assert_eq!(drawing(&shell), saved, "none of it is written");

    shell.workspace_msg("fit");
    shell.settle();
    assert_eq!(asks(&shell), asked + 2.0);
    explode(&mut shell, "off");
    assert_eq!(size(&shell, "Front"), [90.0, 4.0]);
    shell.msg("undo");
    shell.settle();
    assert_eq!(size(&shell, "Front"), [90.0, 34.0]);
}

#[test]
fn an_exploded_view_that_is_gone_shows_the_parts_together_and_says_so() {
    let _serial = serial();
    let (mut shell, assembly) = with_exploded_view();
    explode(&mut shell, "0");
    add_side(&mut shell, 0, "left");
    let says = "Front showed an exploded view that is gone, so its parts stand together. Edit it and choose another one or Assembled.";
    assert!(!shell.shows_text(says));

    shell.change_assembly(assembly, AssemblyTransaction::RemoveExplosion(LID_OFF));
    shell.settle();
    assert_eq!(size(&shell, "Front"), [90.0, 4.0]);
    for name in ["Front", "Left"] {
        let shown = line(&shell, name);
        assert!(shown.contains(r#"exploded="gone" trails=0"#), "{shown}");
        assert!(
            !shown.contains("trouble") && !shown.contains("misfit"),
            "{shown}"
        );
    }
    assert!(shell.shows_text(says), "{:#?}", shell.texts());
    shell.workspace_msg("export");
    assert!(shell.shows_text(says), "the Export dialog says it too");
    shell.workspace_msg("exportformat:dxf");
    shell.workspace_msg("exportcontents:1");
    let alone = "Left showed an exploded view that is gone, so its parts stand together. Edit Front and choose another one or Assembled.";
    assert!(shell.shows_text(alone), "{:#?}", shell.texts());
    shell.workspace_msg("cancel");

    shell.workspace_msg("editview:0");
    let inside = "The exploded view it showed is gone, so its parts stand together. Choose another one or Assembled.";
    assert!(shell.shows_text("Gone") && shell.shows_text(inside));
    shell.workspace_msg("viewexploded:off");
    shell.settle();
    assert!(!shell.shows_text(inside), "{:#?}", shell.texts());
    assert!(!shell.shows_text("Exploded view"), "it has none any more");
    shell.workspace_msg("accept");
    shell.settle();
    assert!(!shell.shows_text(says));
    assert!(!line(&shell, "Left").contains("exploded"));
}

#[test]
fn only_an_assembly_with_exploded_views_offers_them() {
    let _serial = serial();
    let (mut shell, assembly) = with_exploded_view();
    shell.workspace_msg("baseview");
    assert!(shell.shows_text("Exploded view") && shell.shows_text("Assembled"));
    shell.workspace_msg("viewlist:exploded");
    assert!(shell.shows_text("Lid off"));
    shell.workspace_msg("viewexploded:0");
    // The assembly Two plates, then the part Plate.
    shell.workspace_msg("viewsource:1");
    shell.settle();
    assert!(!shell.shows_text("Exploded view"), "a part has none");
    shell.workspace_msg("viewsource:0");
    shell.settle();
    assert!(shell.shows_text("Assembled"), "another source ends it");
    shell.workspace_msg("viewexploded:0");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    let saved = drawing(&shell);
    assert!(matches!(
        saved.sheets()[0].views()[1].shows,
        Shows::Model { source, explosion: Some(LID_OFF), .. } if source == assembly
    ));
}

#[test]
fn the_files_of_a_sheet_and_of_a_view_hold_the_trails() {
    let _serial = serial();
    let (mut shell, _) = with_exploded_view();
    let dxf = Written::new("dxf");
    dxf.export(&mut shell);
    assert!(!dxf.read().contains("TRAIL") && !dxf.read().contains("CHAIN"));
    explode(&mut shell, "0");
    dxf.export(&mut shell);
    let sheet = dxf.read();
    assert!(sheet.contains("AcDbLayerTableRecord\n  2\nTRAIL\n"));
    assert_size(drawn_size(&sheet), [90.0, 24.0]);

    shell.workspace_msg("export");
    shell.workspace_msg("exportformat:dxf");
    shell.workspace_msg("exportcontents:0");
    dxf.export(&mut shell);
    let view = dxf.read();
    assert!(view.contains("AcDbLayerTableRecord\n  2\nTRAIL\n"));
    assert_size(drawn_size(&view), [180.0, 48.0]);
}

/// The shell with a part modeled inside the assembly `Two plates` on screen: the plate again,
/// named `Rib`.
fn with_inline_part() -> (ShellHarness, DataId) {
    let mut shell = showing("Two plates");
    let assembly = shell.tab_data().unwrap();
    let plate = source_of(&shell, "Plate");
    shell.workspace_msg("newpart");
    // It starts in place, the drawing is made from its own tab. It is placed after the two plates.
    shell.msg("backtohost");
    shell.workspace_msg("partopen:2");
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
                joins_touching: true,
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
    assert_eq!(views(&shell), [(part, Direction::Front, MIDDLE)]);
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
    // Listed below its assembly, which comes before the plate.
    let texts = shell.texts();
    let at = |name: &str| texts.iter().rposition(|text| text == name);
    assert!(at("Two plates") < at("Rib"), "{texts:#?}");
    shell.workspace_msg("viewsource:1");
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

#[test]
fn s_opens_the_search_in_a_drawing_too() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let fields = shell.field_count();
    shell.key("s");
    assert_eq!(shell.field_count(), fields + 1, "the search has a field");
    assert!(!shell.shows_text("Seen from"), "no Side view dialog opens");
}

/// The names of the sheets in order.
fn sheet_names(shell: &ShellHarness) -> Vec<String> {
    let drawing = drawing(shell);
    let names = drawing.sheets().iter().map(|sheet| sheet.name.clone());
    names.collect()
}

/// Whether the title block on screen says that it is this sheet of so many, like `2/3`.
fn shows_sheet(shell: &ShellHarness, number: &str) -> bool {
    texts(shell).contains(&format!("{number:?}"))
}

/// The saved drawing of the plate with a second sheet, which shows the plate from above.
fn with_second_sheet() -> ShellHarness {
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("newsheet");
    shell.settle();
    shell.workspace_msg("viewfrom:top");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    shell
}

/// The place of the document `name` on the Projects page, which sorts them by name.
fn place_of(shell: &ShellHarness, name: &str) -> usize {
    let view = shell.project_view().expect("a project is open");
    let mut names: Vec<String> = view.documents().map(|d| d.name().into_owned()).collect();
    names.sort_by_key(|name| name.to_lowercase());
    let place = names.iter().position(|other| other == name);
    place.expect("the project has it")
}

#[test]
fn an_item_of_a_merge_review_selects_the_view_on_its_sheet() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.msg("branch:new:Tall");
    shell.workspace_msg("newsheet");
    shell.settle();
    shell.workspace_msg("viewfrom:top");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    shell.msg("branch:switch:Main");
    let plate = place_of(&shell, "Plate");
    shell.msg("home");
    shell.msg(&format!("deldoc:{plate}"));
    shell.msg("confirmdel");
    shell.msg("tab:1");
    shell.settle();
    shell.msg("history");
    shell.msg("branchpick:Tall");
    shell.settle_view();
    shell.msg("reviewmerge");
    shell.settle_review();
    assert!(shell.shows_text("Top on Sheet 2"), "{}", texts(&shell));
    let said = "Plate was deleted on Main, so this view shows nothing.";
    assert!(shell.shows_text(said), "{:?}", shell.texts());
    assert!(shows_sheet(&shell, "1/2"));
    shell.msg("reviewitem:1");
    shell.settle_review();
    shell.settle();
    assert!(shows_sheet(&shell, "2/2"), "{}", texts(&shell));
    assert!(line(&shell, "Top").contains(" selected"));
    assert!(shell.shows_text("Result preview"), "{:?}", shell.texts());
}

#[test]
fn another_sheet_starts_with_its_first_view() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = drawing(&shell);
    shell.workspace_msg("newsheet");
    shell.settle();
    assert!(shell.shows_text("New sheet"));
    assert!(shows_sheet(&shell, "2/2"), "previewed: {}", texts(&shell));
    shell.workspace_msg("cancel");
    shell.settle();
    assert_eq!(drawing(&shell), before);
    assert!(shows_sheet(&shell, "1/1"), "{}", texts(&shell));

    let shell = &mut with_second_sheet();
    let made = drawing(shell);
    let [first, second] = made.sheets() else {
        panic!("two sheets: {:?}", sheet_names(shell))
    };
    assert_eq!(first, &before.sheets()[0]);
    assert_eq!(second.name, "Sheet 2");
    assert_eq!((second.paper, &second.title), (first.paper, &first.title));
    assert_eq!((second.views().len(), second.dimensions().len()), (1, 0));
    assert!(shows_sheet(shell, "2/2"), "it stays on screen");

    shell.msg("undo");
    shell.settle();
    assert_eq!(drawing(shell), before, "one undo takes all of it back");
    assert!(shows_sheet(shell, "1/1"), "{}", texts(shell));
}

#[test]
fn sheets_get_names_and_places() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("editsheet");
    assert!(!shell.shows_text("Name"), "the only sheet needs no name");
    shell.workspace_msg("cancel");

    let mut shell = with_second_sheet();
    shell.workspace_msg("editsheet:1");
    assert!(shell.shows_text("Name"));
    for (typed, refused) in [
        ("  ", "Type a name for the sheet."),
        (" Sheet 1 ", "Another sheet has this name."),
    ] {
        shell.workspace_msg(&format!("typesheetname:{typed}"));
        assert!(shell.shows_text(refused), "{typed:?}");
        shell.workspace_msg("accept");
        assert_eq!(sheet_names(&shell), ["Sheet 1", "Sheet 2"]);
    }
    shell.workspace_msg("typesheetname: Hole pattern ");
    shell.workspace_msg("accept");
    assert_eq!(sheet_names(&shell), ["Sheet 1", "Hole pattern"]);

    // It stays on screen and is the first of them now.
    shell.workspace_msg("movesheet:0");
    shell.settle();
    assert_eq!(sheet_names(&shell), ["Hole pattern", "Sheet 1"]);
    assert!(shows_sheet(&shell, "1/2"), "{}", texts(&shell));
    shell.workspace_msg("movesheet:1");
    assert_eq!(sheet_names(&shell), ["Sheet 1", "Hole pattern"]);
    shell.msg("undo");
    assert_eq!(sheet_names(&shell), ["Hole pattern", "Sheet 1"]);
}

#[test]
fn deleting_the_sheet_on_screen_shows_the_one_beside_it() {
    let _serial = serial();
    let mut shell = with_second_sheet();
    shell.workspace_msg("deletesheet:1");
    shell.settle();
    assert_eq!(sheet_names(&shell), ["Sheet 1"]);
    assert!(shows_sheet(&shell, "1/1"), "{}", texts(&shell));
    shell.msg("undo");
    shell.settle();
    shell.workspace_msg("showsheet:0");
    shell.settle();
    shell.workspace_msg("deletesheet:0");
    shell.settle();
    assert_eq!(sheet_names(&shell), ["Sheet 2"]);
    assert!(shows_sheet(&shell, "1/1"), "{}", texts(&shell));

    // The last one leaves a drawing without a sheet, which its first view brings again.
    shell.workspace_msg("deletesheet:0");
    shell.settle();
    assert!(sheet_names(&shell).is_empty());
    assert!(shell.shows_text("Add a view of a part or an assembly."));
}

/// How many pages a PDF file has.
fn pages(pdf: &Written) -> usize {
    let written = std::fs::read(&pdf.0).expect("the file was written");
    let written = String::from_utf8_lossy(&written);
    let kinds = written.matches("/Type /Page").count();
    kinds - written.matches("/Type /Pages").count()
}

#[test]
fn a_pdf_holds_all_sheets_and_a_dxf_the_one_on_screen() {
    let _serial = serial();
    let mut shell = with_second_sheet();
    let pdf = Written::new("pdf");
    shell.workspace_msg("export");
    shell.settle();
    let both = "Plate drawing.pdf, 2 sheets, A4, 297 x 210 mm.";
    assert!(shell.shows_text(both), "{:#?}", shell.texts());
    shell.workspace_msg("exportsheets:shown");
    assert!(shell.shows_text("Plate drawing.pdf, A4, 297 x 210 mm."));
    shell.workspace_msg(&format!("exportto:{}", pdf.0.display()));
    shell.key("Enter");
    assert_eq!(pages(&pdf), 1);

    shell.workspace_msg("editsheet:1");
    shell.workspace_msg("paper:a3");
    shell.workspace_msg("accept");
    shell.workspace_msg("export");
    shell.settle();
    let both = "Plate drawing.pdf, 2 sheets.";
    assert!(shell.shows_text(both), "{:#?}", shell.texts());
    shell.workspace_msg(&format!("exportto:{}", pdf.0.display()));
    shell.key("Enter");
    assert_eq!(pages(&pdf), 2);

    // Only a PDF file has pages.
    shell.workspace_msg("export");
    shell.workspace_msg("exportformat:dxf");
    assert!(!shell.shows_text("Sheets") || !shell.shows_text("This one"));
    let dxf = Written::new("dxf");
    dxf.export(&mut shell);
    let first = dxf.read();
    assert!(first.contains("2/2") && !first.contains("1/2"));
}

#[test]
fn a_pdf_of_all_sheets_says_which_one_has_a_fault() {
    let _serial = serial();
    let mut shell = with_second_sheet();
    let part = source_of(&shell, "Plate");
    shell.workspace_msg("showsheet:0");
    shell.settle();
    add_failing_hole(&mut shell, part);
    shell.settle();
    shell.workspace_msg("export");
    shell.settle();
    let warned = shell.texts();
    for sheet in ["Sheet 1: ", "Sheet 2: "] {
        let of = |text: &&String| text.starts_with(sheet) && text.contains("may miss something");
        assert_eq!(warned.iter().filter(of).count(), 1, "{sheet}{warned:#?}");
    }
    delete(&mut shell, part);
    shell.settle();
    let pdf = Written::new("pdf");
    pdf.export(&mut shell);
    assert!(!pdf.0.exists());
    let refused = "Sheet 1: Front shows no lines. What this view showed was deleted.";
    let texts = shell.texts();
    assert!(
        texts.iter().any(|text| text.contains(refused)),
        "{texts:#?}"
    );
}

/// Clicks `off` millimeters of paper from the middle of the view `name`.
fn click_in(shell: &mut ShellHarness, name: &str, off: [f64; 2]) {
    let middle = on_screen(shell, name);
    let zoom = number(&shell.dump()[0], "zoom=");
    #[expect(clippy::cast_possible_truncation, reason = "pixels")]
    let [x, y] = off.map(|off| (off * zoom) as f32);
    shell.click_view(Point::new(middle.x + x, middle.y - y));
    shell.settle();
}

/// How many parts the first view leaves out as saved.
fn left_out(shell: &ShellHarness) -> usize {
    let drawing = drawing(shell);
    drawing.left_out(drawing.sheets()[0].views()[0].id).len()
}

#[test]
fn parts_are_left_out_by_a_click_on_the_sheet_and_come_back_from_the_list() {
    let _serial = serial();
    let (mut shell, _) = with_exploded_view();
    add_side(&mut shell, 0, "above");
    let whole = size(&shell, "Top");
    assert_eq!(whole[0], 90.0);

    shell.workspace_msg("editview:0");
    let hint = "Click a part here or on the sheet to leave it out.";
    assert!(shell.shows_text("Parts") && shell.shows_text("All"));
    assert!(!shell.shows_text(hint), "the list opens on demand");
    shell.workspace_msg("viewlist:parts");
    assert!(shell.shows_text(hint) && shell.shows_text("Show all"));
    // The second plate, by its lower edge, then nothing beside the view.
    click_in(&mut shell, "Front", [25.0, -2.0]);
    click_in(&mut shell, "Front", [0.0, -30.0]);
    assert!(shell.shows_text("1 left out"), "{:#?}", shell.texts());
    assert!(
        shell.shows_text(hint),
        "the list stays open for the next one"
    );
    assert_eq!(size(&shell, "Front"), [40.0, 4.0]);
    assert_eq!(left_out(&shell), 0, "nothing is written before Accept");

    // Without the last one there is no view.
    let nothing = "Every part is left out. Show at least one.";
    shell.workspace_msg("viewpart:0");
    shell.settle();
    assert!(shell.shows_text(nothing), "{:#?}", shell.texts());
    shell.workspace_msg("accept");
    assert!(shell.shows_text(nothing), "the dialog stays");
    assert_eq!(left_out(&shell), 0);
    shell.workspace_msg("viewpart:0");
    shell.settle();
    assert!(!shell.shows_text(nothing));
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(left_out(&shell), 1);
    for name in ["Front", "Top"] {
        assert_eq!(size(&shell, name)[0], 40.0, "a side leaves out the same");
        assert!(line(&shell, name).contains(" left out=1"));
    }

    shell.msg("undo");
    shell.settle();
    assert_eq!((left_out(&shell), size(&shell, "Top")), (0, whole));
    shell.msg("redo");
    shell.settle();
    shell.workspace_msg("editview:0");
    shell.workspace_msg("viewlist:parts");
    shell.click_text("Show all");
    shell.settle();
    assert!(shell.shows_text("All"));
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!((left_out(&shell), size(&shell, "Top")), (0, whole));
}

#[test]
fn only_an_assembly_has_parts_to_leave_out() {
    let _serial = serial();
    let (mut shell, assembly) = with_exploded_view();
    shell.workspace_msg("editview:0");
    shell.workspace_msg("viewpart:1");
    shell.settle();
    assert!(shell.shows_text("1 left out"));
    // The plate has none, and the assembly again shows all.
    shell.workspace_msg("viewsource:1");
    shell.settle();
    assert!(!shell.shows_text("Parts"), "{:#?}", shell.texts());
    shell.workspace_msg("viewsource:0");
    shell.settle();
    assert!(shell.shows_text("Parts") && shell.shows_text("All"));
    shell.workspace_msg("viewpart:1");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();

    // The assembly loses the part that was left, so the view has nothing to draw and says why.
    let view = shell.project_view().unwrap();
    let placed = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    let first = placed.persistent.instances()[0].id;
    shell.change_assembly(assembly, AssemblyTransaction::RemoveInstance(first));
    shell.settle();
    assert!(line(&shell, "Front").contains("trouble=LeftOut"));
    let texts = shell.texts();
    assert!(
        texts.iter().any(|text| text.contains("All parts left out")),
        "{texts:#?}"
    );
    shell.workspace_msg("editview:0");
    shell.workspace_msg("viewpart:0");
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(size(&shell, "Front"), [40.0, 4.0]);
}

#[test]
fn center_lines_run_through_the_holes_seen_from_the_side() {
    let _serial = serial();
    let mut shell = showing("Plate");
    shell.msg("newdrawing");
    shell.settle();
    let strokes = |shell: &ShellHarness, name: &str| number(&line(shell, name), "strokes=");
    let layers = |shell: &mut ShellHarness| {
        let dxf = Written::new("dxf");
        dxf.export(shell);
        (dxf.read().matches("\n  8\nAXIS\n").count(), dxf.read())
    };
    let (plain, shown) = (strokes(&shell, "Front"), size(&shell, "Front"));
    let (none, before) = layers(&mut shell);
    assert_eq!(none, 0);

    shell.workspace_msg("editview:0");
    assert!(shell.shows_text("Center lines"), "{:#?}", shell.texts());
    shell.workspace_msg("axes:on");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    // Two of the four holes lie behind the others.
    assert_eq!(strokes(&shell, "Front"), plain + 2.0);
    assert_eq!(size(&shell, "Front"), shown, "the view stays where it was");
    assert_eq!(layers(&mut shell).0, 2);

    add_side(&mut shell, 0, "right");
    assert!(drawing(&shell).sheets()[0].views()[1].axes, "a side too");
    assert_eq!(layers(&mut shell).0, 4);
    shell.msg("undo");
    shell.settle();

    // From above the holes are circles and have their marks instead.
    shell.workspace_msg("editview:0");
    shell.workspace_msg("viewfrom:top");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(layers(&mut shell).0, 0);
    shell.msg("undo");
    shell.settle();

    shell.workspace_msg("editview:0");
    shell.workspace_msg("axes:off");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(layers(&mut shell).1, before);
}

#[test]
fn a_view_at_full_size_leaves_its_center_lines_out() {
    let _serial = serial();
    let mut shell = at_half();
    let export = |shell: &mut ShellHarness| {
        let dxf = Written::new("dxf");
        shell.workspace_msg("export");
        shell.workspace_msg("exportformat:dxf");
        shell.workspace_msg("exportcontents:0");
        dxf.export(shell);
        dxf.read()
    };
    let before = export(&mut shell);
    shell.workspace_msg("editview:0");
    shell.workspace_msg("axes:on");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    let after = export(&mut shell);
    let cuts = |dxf: &str| dxf.matches("\n  8\nVISIBLE\n").count();
    assert!(cuts(&before) > 0);
    assert_eq!(cuts(&before), cuts(&after), "a cutter would follow them");
}

#[test]
fn a_full_size_dxf_keeps_a_hidden_chamfer_under_a_tangent() {
    use occara::geom::{Point as Corner, Vector};
    use occara::shape::{AddableToWire, Edge, Shape, Wire};
    use occara::step::{write, Content, Product};

    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1400., 900.);
    shell.msg("newproject:Personal");
    let corners = [(0., 0.), (40., 0.), (40., 30.), (0., 30.)];
    let corner = |i: usize| Corner::new(corners[i % 4].0, corners[i % 4].1, 0.);
    let edges: Vec<_> = (0..4)
        .map(|i| Edge::line(&corner(i), &corner(i + 1)).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    let block = Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0., 0., 20.))
        .unwrap();
    let at = |shape: &Shape, height: f64| {
        shape
            .edges()
            .find(|edge| {
                let center = edge.centroid().unwrap();
                center.x().abs() < 1e-6 && (center.z() - height).abs() < 1e-6
            })
            .unwrap()
    };
    let mut fillet = block.fillet().unwrap();
    fillet.add(5., &at(&block, 20.)).unwrap();
    let rounded = fillet.build().unwrap();
    let mut chamfer = rounded.chamfer().unwrap();
    chamfer.add(5., &at(&rounded, 0.)).unwrap();
    let product = Product {
        name: "Block".into(),
        content: Content::Part(chamfer.build().unwrap(), None),
    };
    let step = shell.projects_dir().join("Block.step");
    std::fs::write(&step, write(&product).unwrap()).unwrap();
    shell.import_step(&step);
    shell.settle();
    shell.msg("newdrawing");
    shell.settle();
    let [without, with] = ["off", "on"].map(|setting| {
        shell.workspace_msg("editview:0");
        shell.workspace_msg("viewfrom:top");
        shell.workspace_msg("hidden:on");
        shell.workspace_msg(&format!("tangent:{setting}"));
        shell.workspace_msg("accept");
        shell.settle();
        shell.workspace_msg("export");
        shell.workspace_msg("exportformat:dxf");
        shell.workspace_msg("exportcontents:0");
        shell.settle();
        let file = Written::new("dxf");
        file.export(&mut shell);
        file.read()
    });
    let (_, entities) = without.split_once("\nENTITIES\n").unwrap();
    assert_eq!(entities.matches("\nHIDDEN\n").count(), 1);
    assert_eq!(with, without);
}
