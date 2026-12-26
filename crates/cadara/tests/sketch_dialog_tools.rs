//! While a dialog of the sketch is open the drawing tools, drags and dimensions wait, no tool
//! goes on from a point that is gone, and Esc closes a dialog nothing was picked in.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::session_data::SketchTool;
use modeling_module::ModelingModule;
use uuid::Uuid;

/// The messages opening each dialog that needs no curve of the sketch first.
const DIALOGS: [&str; 6] = [
    "spattern:mirror",
    "spattern:linear",
    "spattern:circular",
    "spattern:offset",
    "sfillet:fillet",
    "sfillet:chamfer",
];

fn new_sketch() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

/// The open sketch and the active tool, `None` without an open sketch.
fn open(part: &WorkspaceHarness) -> Option<(Sketch, SketchTool)> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data())?;
    match data.session_data.draft.clone()?.item.operation {
        ModelingOperation::Sketch(sketch) => Some((sketch, data.session_data.active_tool)),
        _ => None,
    }
}

fn drafted(part: &WorkspaceHarness) -> Sketch {
    open(part).expect("the sketch is open").0
}

fn dialog_open(part: &WorkspaceHarness) -> bool {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.session_data.sketch_pattern.is_some() || data.session_data.sketch_fillet.is_some()
}

#[test]
fn no_tool_draws_while_a_dialog_of_the_sketch_is_open() {
    for dialog in DIALOGS {
        let mut part = new_sketch();
        part.msg("tool:rect");
        part.click_sketch(0.0, 0.0);
        part.click_sketch(20.0, 10.0);
        part.msg("tool:select");
        part.msg(dialog);
        assert!(dialog_open(&part), "{dialog}");
        let before = drafted(&part);

        for arm in ["l", "c", "x", "d"] {
            part.key(arm);
        }
        for arm in ["tool:line", "toolbutton:line", "constraint:dimension"] {
            part.msg(arm);
            assert_eq!(
                open(&part).map(|(_, tool)| tool),
                Some(SketchTool::Select),
                "{dialog} {arm}"
            );
        }
        part.click_sketch(-30.0, -30.0);
        part.click_sketch(-30.0, -40.0);

        assert_eq!(drafted(&part), before, "{dialog}");
    }
}

/// A sketch with a 20 by 10 rectangle whose lower side is dimensioned.
fn dimensioned() -> WorkspaceHarness {
    let mut part = new_sketch();
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 10.0);
    part.msg("tool:select");
    part.click_sketch(10.0, 0.0);
    part.key("d");
    part.msg("dimcommit");
    assert!((width(&part) - 20.0).abs() < 1e-6);
    part
}

/// How far the sketch reaches along X.
fn width(part: &WorkspaceHarness) -> f64 {
    let sketch = drafted(part);
    let along = sketch.points.iter().map(|(_, point)| point.pos.x);
    along.clone().fold(f64::MIN, f64::max) - along.fold(f64::MAX, f64::min)
}

fn drag(part: &mut WorkspaceHarness, from: iced::Point, by: iced::Vector) {
    part.move_to(from);
    part.press();
    for step in 1..=5u8 {
        part.wait(30);
        part.move_to(from + by * (f32::from(step) / 5.0));
    }
    part.wait(400);
    part.release();
}

#[test]
fn a_dialog_of_the_sketch_holds_its_curves_dimensions_and_constraints() {
    for dialog in DIALOGS {
        let mut part = dimensioned();
        part.msg(dialog);
        assert!(dialog_open(&part), "{dialog}");
        let before = drafted(&part);

        for (x, y) in [(20.0, 10.0), (20.0, 5.0)] {
            let camera = part.view_state().view.camera.clone();
            let from = part.sketch_on_screen(x, y);
            drag(&mut part, from, iced::Vector::new(60.0, -40.0));
            assert_eq!(drafted(&part), before, "{dialog}: a drag from {x} {y}");
            assert_ne!(part.view_state().view.camera, camera, "{dialog}: it pans");
        }
        for message in ["dim:0", "dimval:50", "dimcommit", "dimdrag:0:400:300"] {
            part.msg(message);
        }
        for message in ["selcon:1", "delcon", "selcon:1", "delete"] {
            part.msg(message);
        }
        assert_eq!(drafted(&part), before, "{dialog}");

        part.msg("cancel");
        assert!(!dialog_open(&part), "{dialog}");
        let from = part.sketch_on_screen(20.0, 10.0);
        drag(&mut part, from, iced::Vector::new(0.0, -40.0));
        assert_ne!(drafted(&part), before, "{dialog}: drags work again");
    }
}

#[test]
fn a_value_typed_as_a_dialog_opens_survives_its_cancel() {
    for dialog in DIALOGS {
        let mut part = dimensioned();
        part.msg("dim:0");
        part.msg("dimval:30");
        part.msg(dialog);
        assert!(dialog_open(&part), "{dialog}");

        part.msg("cancel");

        assert!((width(&part) - 30.0).abs() < 1e-6, "{dialog}");
    }
}

#[test]
fn the_polygon_dialog_holds_the_polygon_it_edits() {
    let mut part = new_sketch();
    part.msg("tool:polygon");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 0.0);
    part.msg("tool:select");
    part.msg("editpoly:0");
    let before = drafted(&part);

    let from = part.sketch_on_screen(20.0, 0.0);
    drag(&mut part, from, iced::Vector::new(60.0, -40.0));

    assert_eq!(drafted(&part), before);
}

#[test]
fn a_value_that_does_not_read_keeps_its_field_and_opens_no_dialog() {
    let mut part = dimensioned();
    part.msg("dim:0");
    part.msg("dimval:30 +");
    part.msg("spattern:mirror");
    assert!(!dialog_open(&part));

    part.msg("dimval:30");
    part.msg("dimcommit");

    assert!((width(&part) - 30.0).abs() < 1e-6, "the field stayed open");
}

#[test]
fn a_dialog_takes_the_curve_whose_length_is_being_typed() {
    let mut part = new_sketch();
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 0.0);
    part.msg("tool:select");
    part.click_sketch(10.0, 0.0);
    part.key("d");
    part.msg("dimval:30");

    part.msg("spattern:offset");
    part.msg("accept");

    assert_eq!(drafted(&part).entities.len(), 2, "the line and its copy");
    assert!((width(&part) - 30.0).abs() < 1e-6);
}

#[test]
fn the_toolbar_greys_the_drawing_tools_while_a_dialog_of_the_sketch_is_open() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Greyed tools");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    // Whether each entry the tool search lists for a tool takes a press, its variants included.
    let assert_takes_press = |shell: &ShellHarness, expected: bool, when: &str| {
        for tool in ["slot", "circle", "trim", "construction", "dimension"] {
            let found = shell.found_tools(tool);
            assert!(!found.is_empty(), "no tool {tool} {when}");
            assert!(
                found.iter().all(|(_, takes)| *takes == expected),
                "{tool} {when}: {found:?}"
            );
        }
    };
    assert_takes_press(&shell, true, "before the dialog");

    shell.workspace_msg("spattern:circular");
    assert_takes_press(&shell, false, "in the dialog");

    shell.workspace_msg("cancel");
    assert_takes_press(&shell, true, "after Cancel");
}

#[test]
fn a_dialog_ends_the_line_chain_it_opens_over() {
    for dialog in DIALOGS {
        let mut part = new_sketch();
        part.msg("tool:line");
        part.click_sketch(0.0, 0.0);
        part.click_sketch(20.0, 5.0);
        let drawn = drafted(&part);
        part.msg(dialog);
        assert!(part.view_state().tools.tool_state.pending.is_empty());
        part.msg("cancel");

        part.msg("tool:line");
        part.click_sketch(40.0, 30.0);

        assert_eq!(drafted(&part), drawn, "{dialog}: the click starts a line");
    }
}

#[test]
fn a_line_chain_ends_with_the_point_it_goes_on_from() {
    let mut part = new_sketch();
    part.msg("tool:line");
    part.click_sketch(10.0, 5.0);
    part.click_sketch(20.0, 5.0);
    part.msg("tool:select");
    part.click_sketch(15.0, 5.0);
    part.msg("spattern:circular");
    part.msg("value:count=2");
    part.msg("accept");
    assert_eq!(drafted(&part).entities.len(), 2, "the line and its copy");
    part.msg("tool:line");
    part.click_sketch(-20.0, -5.0);
    assert_eq!(part.view_state().tools.tool_state.pending.len(), 1);
    part.msg("selpat:0");
    part.msg("delcon");
    assert_eq!(drafted(&part).entities.len(), 1, "the copy went");

    part.click_sketch(-40.0, 30.0);
    part.click_sketch(-50.0, 10.0);

    let sketch = drafted(&part);
    assert_eq!(sketch.missing_a_point(), Vec::<Uuid>::new());
    assert_eq!(sketch.entities.len(), 2, "the two clicks draw one line");
}

#[test]
fn esc_closes_a_dialog_of_the_sketch_nothing_was_picked_in() {
    for dialog in DIALOGS {
        let mut part = new_sketch();
        part.msg(dialog);
        assert!(dialog_open(&part), "{dialog}");

        part.msg("escape");

        assert!(!dialog_open(&part), "{dialog}");
        assert!(open(&part).is_some(), "{dialog}: the sketch stays open");
    }
}

#[test]
fn esc_keeps_a_pattern_whose_curves_are_picked() {
    let mut part = new_sketch();
    part.msg("tool:line");
    part.click_sketch(10.0, 0.0);
    part.click_sketch(20.0, 5.0);
    part.msg("tool:select");
    part.msg("spattern:mirror");
    part.click_sketch(15.0, 2.5);
    part.msg("spfield:line");

    part.msg("escape");

    assert!(dialog_open(&part));
    assert_eq!(
        part.notice().as_deref(),
        Some("Press Cancel to discard the changes")
    );
}

#[test]
fn esc_keeps_a_changed_polygon_and_says_what_discards_it() {
    let mut part = new_sketch();
    part.msg("tool:polygon");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 0.0);
    part.msg("tool:select");
    part.msg("editpoly:0");
    part.msg("value:sides=8");

    part.msg("escape");

    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    assert!(data.session_data.sketch_polygon.is_some());
    assert_eq!(
        part.notice().as_deref(),
        Some("Press Cancel to discard the changes")
    );
}

/// A saved Part with a sketch holding a good line and one whose end point is gone.
fn saved_with_a_lost_end() -> WorkspaceHarness {
    let id = Uuid::from_u128;
    let point = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    let line = |start, end| SketchEntity::Line {
        start: id(start),
        end: id(end),
    };
    let sketch = Sketch {
        points: vec![(id(1), point(0.0, 0.0)), (id(2), point(10.0, 5.0))],
        entities: vec![(id(11), line(1, 2)), (id(12), line(2, 3))],
        ..Sketch::default()
    };
    let reg = modules::registry();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).expect("an empty project");
    let mut cb = project::ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/Plate".try_into().expect("a path"))
        .primary;
    project.apply_changes(cb, &reg).expect("a new document");
    let view = project.create_view(&reg).expect("the project");
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .expect("the part");
    let mut cb = project::ChangeBuilder::from(&part);
    part.apply_persistent(
        ModelingTransaction::Create(Create {
            id: id(100),
            before: None,
            name: "Sketch 1".into(),
            operation: ModelingOperation::Sketch(sketch),
            part_number: None,
            folder: None,
            joins_touching: true,
        }),
        &mut cb,
    );
    project.apply_changes(cb, &reg).expect("a new step");
    let folder = std::env::temp_dir().join(format!("cadara-lost-end-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("a scratch folder");
    storage::files::write_project(&storage::layout::log_path(&folder), &project, &reg)
        .expect("the project saves");
    let part = WorkspaceHarness::load(&folder, data);
    let _ = std::fs::remove_dir_all(folder);
    part
}

#[test]
fn a_saved_line_without_its_end_opens_and_goes_with_the_next_edit() {
    let mut part = saved_with_a_lost_end();
    part.msg("edit:0");
    assert_eq!(drafted(&part).missing_a_point(), [Uuid::from_u128(12)]);

    part.click_sketch(5.0, 2.5);
    part.msg("tool:line");
    part.click_sketch(-10.0, 0.0);
    part.click_sketch(-10.0, 20.0);

    let sketch = drafted(&part);
    assert_eq!(sketch.missing_a_point(), Vec::<Uuid>::new());
    assert_eq!(sketch.entities.len(), 2, "the good line and the drawn one");
}
