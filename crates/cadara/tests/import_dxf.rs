//! Importing a DXF drawing into a sketch of a Part, through its dialog.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use modeling_module::operation::sketch::{Sketch, SketchConstraint, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use std::fmt::Write;

/// Its kind, its layer and its other pairs.
type Entity<'a> = (&'a str, &'a str, &'a [(i32, f64)]);

/// A file of `entities`.
fn drawing(unit: Option<u8>, entities: &[Entity<'_>]) -> String {
    let mut text = String::from("0\nSECTION\n2\nHEADER\n");
    if let Some(unit) = unit {
        write!(text, "9\n$INSUNITS\n70\n{unit}\n").unwrap();
    }
    text += "0\nENDSEC\n0\nSECTION\n2\nENTITIES\n";
    for (kind, layer, pairs) in entities {
        write!(text, "0\n{kind}\n8\n{layer}\n").unwrap();
        for (code, value) in *pairs {
            write!(text, "{code}\n{value}\n").unwrap();
        }
    }
    text + "0\nENDSEC\n0\nEOF\n"
}

/// A plate of 4 by 2 with a hole on the layer `plate` and a loose line and a text on `notes`.
fn plate(unit: Option<u8>, at: f64) -> String {
    let side =
        |a: [f64; 2], b: [f64; 2]| [(10, a[0] + at), (20, a[1]), (11, b[0] + at), (21, b[1])];
    let corners = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [0.0, 2.0]];
    let sides: Vec<_> = (0..4)
        .map(|i| side(corners[i], corners[(i + 1) % 4]))
        .collect();
    let loose = side([0.0, 3.0], [4.0, 3.0]);
    let hole = [(10, 1.0 + at), (20, 1.0), (40, 0.25)];
    let mut entities: Vec<Entity<'_>> = sides
        .iter()
        .map(|side| ("LINE", "plate", &side[..]))
        .collect();
    entities.push(("CIRCLE", "plate", &hole));
    entities.push(("LINE", "notes", &loose));
    entities.push(("TEXT", "notes", &[]));
    drawing(unit, &entities)
}

fn import(part: &mut WorkspaceHarness, name: &str, text: &str) {
    let folder = std::env::temp_dir().join(format!("cadara-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    part.msg(&format!("dxf:{}", path.display()));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// What the dump says about the import.
fn state(part: &WorkspaceHarness) -> String {
    let lines = part.dump();
    let line = lines
        .iter()
        .find_map(|line| line.strip_prefix("debug dump drawing: "));
    line.unwrap().to_owned()
}

/// The open sketch.
fn sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().unwrap();
    match &draft.item.operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// How many points the open sketch has.
fn points(part: &WorkspaceHarness) -> usize {
    sketch(part).points.len()
}

#[test]
fn a_drawing_comes_into_a_new_sketch_at_its_size() {
    let mut part = WorkspaceHarness::part();
    // Inches, and at the coordinates of a large sheet.
    import(&mut part, "plate.dxf", &plate(Some(1), 500.0));
    assert!(part.has_dialog(), "the sketch asks for its plane first");
    assert_eq!(points(&part), 0);
    part.msg("plane:xy");
    assert!(part.ui_text("Import DXF").is_some());
    assert!(
        part.ui_text("101.6 mm \u{d7} 76.2 mm").is_some(),
        "4 by 3 inches"
    );
    assert!(part
        .ui_text("2 ends stay loose. An outline with a gap can't be extruded.")
        .is_some());
    let shown = state(&part);
    assert!(shown.contains("unit=in centered=true"), "{shown}");
    assert!(shown.contains("curves=6 loose=2"), "{shown}");
    assert!(shown.contains("1 text is left out."), "{shown}");

    part.msg("drawinglayer:notes");
    let shown = state(&part);
    assert!(shown.contains("curves=5 loose=0 left_out=None"), "{shown}");
    part.msg("drawingunit:mm");
    assert!(part.ui_text("4 mm \u{d7} 2 mm").is_some());
    // The four corners and the middle of the hole, each once.
    assert_eq!(points(&part), 5);

    part.msg("accept");
    assert_eq!(state(&part), "none");
    assert_eq!(points(&part), 5);
    part.msg("undo");
    assert_eq!(points(&part), 0, "one undo step takes all of it back");
}

#[test]
fn a_file_without_a_unit_says_so_and_cancel_leaves_the_sketch_as_it_was() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(-20.0, 0.0);
    part.click_sketch(-15.0, 0.0);
    let before = points(&part);
    for close in ["cancel", "undo", "escape"] {
        import(&mut part, "plate.dxf", &plate(None, 0.0));
        assert!(part
            .ui_text("The file doesn't say its unit. Check the size.")
            .is_some());
        assert!(state(&part).contains("unit=mm centered=false"));
        assert_eq!(points(&part), before + 7);
        part.msg(close);
        assert_eq!(state(&part), "none", "{close}");
        assert_eq!(points(&part), before, "{close}");
    }
}

#[test]
fn cancel_closes_the_sketch_the_import_opened() {
    let mut part = WorkspaceHarness::part();
    import(&mut part, "plate.dxf", &plate(Some(4), 0.0));
    part.msg("plane:xy");
    part.msg("cancel");
    assert!(!part.has_dialog());
}

/// `count` lines side by side, `on` naming the layer of each.
fn many(count: u16, on: impl Fn(u16) -> &'static str) -> String {
    let lines: Vec<[(i32, f64); 4]> = (0..count)
        .map(f64::from)
        .map(|x| [(10, x), (20, 0.0), (11, x), (21, 5.0)])
        .collect();
    let entities: Vec<Entity<'_>> = (0..count)
        .zip(&lines)
        .map(|(at, line)| ("LINE", on(at), &line[..]))
        .collect();
    drawing(Some(4), &entities)
}

#[test]
fn too_many_curves_ask_to_uncheck_a_layer() {
    let mut part = WorkspaceHarness::part();
    let on = |at| if at < 900 { "few" } else { "more" };
    import(&mut part, "many.dxf", &many(1200, on));
    part.msg("plane:xy");
    part.msg("accept");
    let shown = state(&part);
    assert!(
        shown.contains("The checked layers have 1200 curves, and a sketch takes 1000 at most."),
        "{shown}"
    );
    assert_eq!(points(&part), 0);
    assert!(part.can_undo(), "Undo is a way out");
    part.msg("drawinglayer:more");
    let shown = state(&part);
    assert!(shown.contains("curves=900"), "{shown}");
    assert!(shown.contains("blocker=None"), "{shown}");
    part.msg("accept");
    assert_eq!(points(&part), 1800);
    // The next one comes on top of these.
    import(&mut part, "more.dxf", &many(101, |_| "more"));
    let shown = state(&part);
    assert!(
        shown.contains("have 101 curves, the sketch has 900 already, and a sketch takes 1000"),
        "{shown}"
    );
    part.msg("cancel");
    import(&mut part, "last.dxf", &many(100, |_| "more"));
    assert!(state(&part).contains("blocker=None"));
}

#[test]
fn a_drawing_with_every_curve_twice_counts_them_once() {
    let mut part = WorkspaceHarness::part();
    let once = many(700, |_| "cut");
    let lines = once.split_once("ENTITIES\n").unwrap().1;
    let lines = lines.strip_suffix("0\nENDSEC\n0\nEOF\n").unwrap();
    let twice = once.replace(lines, &lines.repeat(2));
    import(&mut part, "twice.dxf", &twice);
    let shown = state(&part);
    assert!(shown.contains("curves=700"), "{shown}");
    assert!(shown.contains("blocker=None"), "{shown}");
}

#[test]
fn gestures_leave_the_sketch_alone_while_the_dialog_is_open() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(50.0, 0.0);
    part.msg("done");
    part.msg("constraint:dimension");
    part.click_sketch(35.0, 0.0);
    part.click_sketch(35.0, -10.0);
    part.msg("dimval:30");
    part.msg("dimcommit");
    part.msg("escape");
    part.msg("tool:polygon");
    part.click_sketch(30.0, 30.0);
    part.click_sketch(40.0, 30.0);
    part.msg("tool:select");

    // The middle of a side of the hexagon, the end of the line and the value of its dimension.
    let double_click = |part: &mut WorkspaceHarness| part.double_click_world([37.5, 34.33, 0.0]);
    let drag = |part: &mut WorkspaceHarness| {
        for (at, step) in [(20.0, 0), (22.0, 1), (25.0, 2)] {
            let at = part.sketch_on_screen(at, f64::from(step) * 2.0);
            part.move_to(at);
            if step == 0 {
                part.press();
            }
        }
        part.release();
    };
    let click_value = |part: &mut WorkspaceHarness| {
        let value = part.ui_text("30 mm").expect("the dimension shows");
        part.ui_click(value.center());
        part.ui_field("ruler-input").is_some()
    };

    import(&mut part, "plate.dxf", &plate(Some(4), 0.0));
    let before = sketch(&part);
    drag(&mut part);
    assert_eq!(sketch(&part), before, "the drag");
    double_click(&mut part);
    assert!(state(&part).starts_with("plate.dxf"));
    assert_eq!(part.ui_text("Sides"), None, "the double click");
    assert!(!click_value(&mut part), "the value box");
    part.msg("accept");
    assert_eq!(state(&part), "none");
    assert_eq!(sketch(&part), before);

    // The same gestures work once it is closed.
    drag(&mut part);
    assert_ne!(sketch(&part), before);
    part.msg("undo");
    assert!(click_value(&mut part));
    part.msg("escape");
    double_click(&mut part);
    assert!(part.ui_text("Sides").is_some());
}

#[test]
fn a_drawing_too_far_out_for_the_solver_is_centered() {
    let mut part = WorkspaceHarness::part();
    import(&mut part, "map.dxf", &plate(Some(4), 5e7));
    part.msg("plane:xy");
    let why = "The file has the drawing too far from the origin for a sketch, so it is centered.";
    assert!(part.ui_text(why).is_some());
    part.msg("drawingplace:file");
    assert!(state(&part).contains("centered=true"));
    let far = |part: &WorkspaceHarness| {
        let sketch = sketch(part);
        let mut points = sketch.points.iter();
        points.any(|(_, point)| point.pos.x.abs() > 10.0)
    };
    assert!(!far(&part));
    part.msg("accept");
    assert_eq!(part.ui_text("Constraints conflict"), None);

    // At 50 m it can stay where it is.
    let mut part = WorkspaceHarness::part();
    import(&mut part, "hall.dxf", &plate(Some(4), 5e4));
    part.msg("plane:xy");
    part.msg("drawingplace:file");
    assert!(state(&part).contains("centered=false"));
    assert_eq!(part.ui_text(why), None);
    assert!(far(&part));
}

#[test]
fn a_unit_seldom_drawn_in_is_offered_for_the_file_that_names_it() {
    let mut part = WorkspaceHarness::part();
    import(&mut part, "board.dxf", &plate(Some(9), 0.0));
    part.msg("plane:xy");
    assert!(state(&part).contains("unit=mil"));
    assert!(part.ui_text("mil").is_some());
    let unsaid = "The file doesn't say its unit. Check the size.";
    assert_eq!(part.ui_text(unsaid), None);
    part.msg("drawingunit:mm");
    assert!(part.ui_text("mil").is_some(), "it stays on offer");
    part.msg("cancel");
    import(&mut part, "odd.dxf", &plate(Some(99), 0.0));
    part.msg("plane:xy");
    assert!(part
        .ui_text("The file names a unit Hinagata doesn't know. Check the size.")
        .is_some());
    assert_eq!(part.ui_text("mil"), None);
}

/// Draws a rough line from (-30, -10) to (-10, -10) in a new sketch on XY.
fn rough_line(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(-30.0, -10.0);
    part.click_sketch(-10.0, -10.0);
    part.msg("done");
    part.msg("tool:select");
}

/// The plate of 40 by 20 mm with its hole of 5 mm at (10, 10), accepted into the open sketch or a new one.
fn accept_plate(part: &mut WorkspaceHarness) {
    import(part, "plate.dxf", &plate(Some(5), 0.0));
    if part.ui_text("Import DXF").is_none() {
        part.msg("plane:xy");
    }
    part.msg("accept");
    assert_eq!(state(part), "none");
}

/// Gives the curve at `on` a first dimension of `value` with its value at `at`.
fn dimension(part: &mut WorkspaceHarness, on: (f64, f64), at: (f64, f64), value: &str) {
    part.msg("constraint:dimension");
    part.click_sketch(on.0, on.1);
    part.click_sketch(at.0, at.1);
    part.msg(&format!("dimval:{value}"));
    part.msg("dimcommit");
    part.msg("escape");
    let lengths = sketch(part).constraints;
    let lengths = lengths.iter().filter(|(_, constraint)| {
        matches!(
            constraint,
            SketchConstraint::Distance { .. } | SketchConstraint::Radius { .. }
        )
    });
    assert_eq!(lengths.count(), 1, "it has its dimension");
}

/// The x and y of every point in micrometers, and the radius of every circle, in the order they came.
fn places(sketch: &Sketch) -> (Vec<[i64; 2]>, Vec<i64>) {
    let rounded = |v: f64| (v * 1e3).round() as i64;
    let points = sketch.points.iter();
    let radii = sketch.entities.iter();
    (
        points
            .map(|(_, p)| [rounded(p.pos.x), rounded(p.pos.y)])
            .collect(),
        radii
            .filter_map(|(_, entity)| match entity {
                SketchEntity::Circle { radius, .. } => Some(rounded(*radius)),
                _ => None,
            })
            .collect(),
    )
}

#[test]
fn the_first_dimension_moves_only_what_it_measures() {
    let mut part = WorkspaceHarness::part();
    accept_plate(&mut part);
    let (points, radii) = places(&sketch(&part));
    assert_eq!(radii, [2_500]);
    dimension(&mut part, (12.5, 10.0), (18.0, 14.0), "6");
    assert_eq!(places(&sketch(&part)), (points, vec![3_000]));
}

#[test]
fn an_import_keeps_its_size_in_a_sketch_opened_again() {
    let mut part = WorkspaceHarness::part();
    accept_plate(&mut part);
    part.msg("finish");
    part.reopen();
    part.msg("edit:0");
    let (points, _) = places(&sketch(&part));
    dimension(&mut part, (12.5, 10.0), (18.0, 14.0), "6");
    assert_eq!(places(&sketch(&part)), (points, vec![3_000]));
}

#[test]
fn an_import_keeps_the_curves_drawn_before_it_too() {
    let mut part = WorkspaceHarness::part();
    rough_line(&mut part);
    accept_plate(&mut part);
    let (before, radii) = places(&sketch(&part));
    dimension(&mut part, (-20.0, -10.0), (-20.0, -16.0), "30");
    let (after, now) = places(&sketch(&part));
    assert_eq!(after[2..], before[2..], "the plate stays");
    assert_eq!(now, radii);
    assert_eq!((after[1][0] - after[0][0]).abs(), 30_000);
}

#[test]
fn undoing_an_import_lets_the_first_dimension_scale_again() {
    let mut part = WorkspaceHarness::part();
    rough_line(&mut part);
    let drawn = sketch(&part);
    accept_plate(&mut part);
    let imported = sketch(&part);
    assert!(imported.real_size);
    part.msg("undo");
    assert_eq!(sketch(&part), drawn);
    part.msg("redo");
    assert_eq!(sketch(&part), imported);
    part.msg("undo");
    dimension(&mut part, (-20.0, -10.0), (-20.0, -16.0), "40");
    let (points, _) = places(&sketch(&part));
    assert_eq!(points[..2], [[-60_000, -20_000], [-20_000, -20_000]]);
}

/// Picks the plate's curves and deletes them.
fn delete_plate(part: &mut WorkspaceHarness) {
    let middles = [
        (20.0, 0.0),
        (40.0, 10.0),
        (20.0, 20.0),
        (0.0, 10.0),
        (12.5, 10.0),
        (20.0, 30.0),
    ];
    for (x, y) in middles {
        part.click_sketch(x, y);
        part.ui_key("Delete");
    }
}

#[test]
fn a_sketch_keeps_its_size_until_everything_in_it_is_deleted() {
    let mut part = WorkspaceHarness::part();
    accept_plate(&mut part);
    delete_plate(&mut part);
    assert_eq!(sketch(&part).entities, []);
    assert!(!sketch(&part).real_size);

    // What was drawn beside a drawing keeps the size it was drawn at.
    let mut part = WorkspaceHarness::part();
    rough_line(&mut part);
    accept_plate(&mut part);
    delete_plate(&mut part);
    assert_eq!(sketch(&part).entities.len(), 1);
    dimension(&mut part, (-20.0, -10.0), (-20.0, -16.0), "40");
    let (points, _) = places(&sketch(&part));
    assert!(points.iter().all(|[_, y]| *y == -10_000), "{points:?}");
}

#[test]
fn a_drawing_that_opens_ends_the_error_of_the_one_before() {
    let folder = std::env::temp_dir().join(format!("cadara-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    let whole = plate(Some(4), 0.0);
    let write = |name: &str, text: &str| {
        let path = folder.join(name);
        std::fs::write(&path, text).unwrap();
        format!("dxf:{}", path.display())
    };
    let broken = write("broken.dxf", &whole[..whole.len() / 2]);
    let good = write("plate.dxf", &whole);

    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    let failed = |shell: &ShellHarness| {
        let banner = shell.file_banner();
        banner.is_some_and(|text| text.starts_with("Importing the drawing failed."))
    };
    shell.workspace_msg(&broken);
    assert!(failed(&shell));
    shell.workspace_msg(&good);
    assert_eq!(shell.file_banner(), None);
    shell.workspace_msg("accept");
    shell.workspace_msg(&broken);
    assert!(failed(&shell), "the same error shows again");
    std::fs::remove_dir_all(&folder).unwrap();
}
