//! Dimensions and notes on the sheet of a drawing (`docs/specs/drawings.md`).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

mod common;

use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use assembly_module::explosion::ExplosionChange;
use cadara_lib::harness::ShellHarness;
use common::drawing::{
    at, change_drawing, drawing, explode, lifted, number, on_screen, pair, serial, showing,
    source_of, with_exploded_view, Written, LID_OFF,
};
use drawing_module::{
    Along, Dimension, Direction, DrawingTransaction, LengthUnit, Measures, Ray, Shows, Tolerance,
    View, ViewChange,
};
use iced::{mouse, touch, Point};
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, Delete, ModelingTransaction};
use modeling_module::ModelingModule;
use project::DataId;
use uuid::Uuid;

texts::area!(says, "drawing");

/// The number of a circle of 6 mm as a DXF file writes it.
const SIX: &str = "\\U+00D86";

/// The place on screen `off` millimeters of paper from the middle of the view `name`.
fn spot(shell: &ShellHarness, name: &str, off: [f64; 2]) -> Point {
    let middle = on_screen(shell, name);
    let zoom = number(&shell.dump()[0], "zoom=");
    #[expect(clippy::cast_possible_truncation, reason = "pixels")]
    let [x, y] = off.map(|off| (off * zoom) as f32);
    Point::new(middle.x + x, middle.y - y)
}

/// Clicks the places `off` millimeters of paper from the middle of the view `name`.
fn click(shell: &mut ShellHarness, name: &str, places: &[[f64; 2]]) {
    for off in places {
        let at = spot(shell, name, *off);
        shell.click_view(at);
    }
}

/// Adds the dimension the clicks at `places` make in the view `name`, and closes the dialog.
fn measure(shell: &mut ShellHarness, name: &str, places: &[[f64; 2]]) {
    shell.workspace_msg("dimension");
    click(shell, name, places);
    shell.key("Escape");
    assert!(!shell.shows_text("Decimals"), "{:#?}", shell.texts());
}

/// The dump lines that start with `start`.
fn dumped(shell: &ShellHarness, start: &str) -> Vec<String> {
    let dump = shell.dump();
    let lines = dump.into_iter().filter(|line| line.starts_with(start));
    lines.collect()
}

/// The numbers of the dimensions on the sheet.
fn numbers(shell: &ShellHarness) -> Vec<String> {
    let lines = dumped(shell, "dimension ");
    let words = lines.iter().map(|line| line.split('"').nth(1).unwrap());
    words.map(str::to_owned).collect()
}

/// How far the numbers can be trusted, by dimension.
fn trust(shell: &ShellHarness) -> Vec<String> {
    let lines = dumped(shell, "dimension ");
    let trust = lines.iter().map(|line| {
        let rest = line.split("trust=").nth(1).unwrap();
        rest.split(" at=").next().unwrap().to_owned()
    });
    trust.collect()
}

fn dimensions(shell: &ShellHarness) -> Vec<Dimension> {
    drawing(shell).sheets()[0].dimensions().to_vec()
}

fn change_part(shell: &mut ShellHarness, part: DataId, change: ModelingTransaction) {
    shell.change_project(|view, cb| {
        let part = view.open_data_by_id::<ModelingModule>(part);
        (part.expect("the project holds the part")).apply_persistent(change, cb);
    });
    shell.settle();
}

/// Drills a hole 6 mm wide through the middle of the plate as the step `step`.
fn drill(shell: &mut ShellHarness, part: DataId, step: u128) {
    let create = Create {
        id: Uuid::from_u128(step),
        before: None,
        name: "Hole 1".into(),
        operation: ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.0, 0.0)],
            extent: ExtrudeExtent::ThroughAll,
            drill: None,
            ..Hole::new(6.0)
        }),
        part_number: None,
        folder: None,
        joins_touching: true,
    };
    change_part(shell, part, ModelingTransaction::Create(create));
}

fn undrill(shell: &mut ShellHarness, part: DataId, step: u128) {
    let delete = Delete {
        id: Uuid::from_u128(step),
        name: "Hole 1".into(),
    };
    change_part(shell, part, ModelingTransaction::Delete(delete));
}

#[test]
fn clicks_measure_an_edge_a_circle_and_the_way_between_them() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = drawing(&shell);
    shell.workspace_msg("dimension");
    assert!(shell.shows_text("Click an edge, a circle or the outline of a round face."));
    // The lower edge of the plate, then where its number goes.
    click(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    assert_eq!(numbers(&shell), ["80"]);
    // The next one goes on in the same dialog: a circle, then the circle beside it and its place.
    click(&mut shell, "Top", &[[-21.0, -10.0], [-10.0, 30.0]]);
    click(&mut shell, "Top", &[[-21.0, 10.0], [21.0, 10.0]]);
    assert_eq!(
        numbers(&shell),
        ["80", "Ø8", "50"],
        "the third is previewed"
    );
    click(&mut shell, "Top", &[[0.0, 20.0]]);
    // Two edges with a corner between them.
    click(
        &mut shell,
        "Top",
        &[[10.0, 25.0], [40.0, 0.0], [30.0, 15.0]],
    );
    assert_eq!(numbers(&shell), ["80", "Ø8", "50", "90°"]);
    assert_eq!(trust(&shell), ["Sure"; 4]);
    let kinds = dimensions(&shell);
    assert!(matches!(
        kinds.iter().map(|d| &d.measures).collect::<Vec<_>>()[..],
        [
            Measures::Distance { to: None, .. },
            Measures::Diameter(_),
            Measures::Distance { to: Some(_), .. },
            Measures::Angle { .. },
        ]
    ));

    // Undo takes back one dimension at a time while the dialog waits for a pick.
    shell.msg("undo");
    assert_eq!(numbers(&shell).len(), 3);
    shell.key("Escape");
    assert!(!shell.shows_text("Decimals"), "nothing to lose");
    for _ in 0..3 {
        shell.msg("undo");
    }
    assert_eq!(drawing(&shell), before);
}

#[test]
fn the_place_of_the_number_picks_level_upright_or_straight() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let circles = [[-21.0, -10.0], [21.0, 10.0]];
    for (place, along, reads) in [
        ([0.0, 32.0], Along::Horizontal, "50"),
        ([50.0, 0.0], Along::Vertical, "20"),
        ([0.0, 5.0], Along::Aligned, "53.85"),
    ] {
        measure(&mut shell, "Top", &[circles[0], circles[1], place]);
        let made = dimensions(&shell).pop().unwrap().measures;
        assert!(
            matches!(made, Measures::Distance { along: way, .. } if way == along),
            "{made:?}"
        );
        assert_eq!(numbers(&shell).pop().unwrap(), reads);
    }
    // The kind chosen in the dialog wins over the place.
    shell.workspace_msg("dimension");
    click(&mut shell, "Top", &circles);
    shell.workspace_msg("dimkind:vertical");
    click(&mut shell, "Top", &[[0.0, 40.0]]);
    assert_eq!(numbers(&shell).pop().unwrap(), "20");
}

#[test]
fn esc_drops_the_picks_before_it_closes_the_dialog() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("dimension");
    click(&mut shell, "Top", &[[0.0, -25.0]]);
    assert_eq!(numbers(&shell), ["80"], "previewed");
    shell.key("Escape");
    assert!(numbers(&shell).is_empty() && shell.shows_text("Decimals"));
    shell.key("Escape");
    assert!(!shell.shows_text("Decimals"));
    assert!(dimensions(&shell).is_empty());

    // A place without a line picks nothing, and another view is refused.
    shell.workspace_msg("dimension");
    click(&mut shell, "Top", &[[0.0, 0.0]]);
    assert!(shell.shows_text("Click an edge, a circle or the outline of a round face."));
    click(&mut shell, "Top", &[[0.0, -25.0]]);
    click(&mut shell, "Front", &[[0.0, 4.0]]);
    assert_eq!(
        shell.notice().as_deref(),
        Some("Pick in the view the dimension belongs to.")
    );
    assert!(dimensions(&shell).is_empty());
}

#[test]
fn an_iso_view_measures_true_lengths_and_circles_only() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let line = common::drawing::line(&shell, "Iso");
    let [width, height] = common::drawing::pair(&line, "size=(");
    // Up along the left side to the long lower edge, whose shortened length is 56.57 mm.
    shell.workspace_msg("dimension");
    for step in 0..120 {
        let y = height.mul_add(-0.5, f64::from(step) * 0.5);
        click(&mut shell, "Iso", &[[width.mul_add(-0.5, 10.0), y]]);
        if !numbers(&shell).is_empty() {
            break;
        }
    }
    assert_eq!(numbers(&shell), ["80"]);
    assert!(!shell.shows_text("Vertical"));
    // A second edge is none it could measure to, and the first one stays picked.
    click(&mut shell, "Iso", &[[width.mul_add(0.5, -10.0), 0.0]]);
    let says =
        "An Iso view shortens lengths, so only a radius, a diameter or one straight edge can \
                be measured there.";
    assert_eq!(shell.notice().as_deref(), Some(says));
    assert!(dimensions(&shell).is_empty() && numbers(&shell) == ["80"]);
    click(&mut shell, "Iso", &[[0.0, -45.0]]);
    let made = dimensions(&shell);
    assert!(matches!(
        made[0].measures,
        Measures::Distance {
            to: None,
            along: Along::Aligned,
            ..
        }
    ));
}

#[test]
fn accept_and_enter_put_the_number_beside_the_view_and_a_double_click_picks_once() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let beside = |shell: &ShellHarness| {
        let at = common::drawing::pair(&dumped(shell, "dimension ").pop().unwrap(), "at=(");
        at[1] < common::drawing::at(shell, "Top")[1] - 25.0
    };
    // Twice on the lower edge of the plate.
    for (count, enter) in [(1, false), (2, true)] {
        shell.workspace_msg("dimension");
        click(&mut shell, "Top", &[[0.0, -25.0], [0.0, -25.0]]);
        assert_eq!(dimensions(&shell).len(), count - 1, "nothing is placed yet");
        // The mouse rests in the view, away from the picked edge.
        let at = spot(&shell, "Top", [5.0, 10.0]);
        let moved = mouse::Event::CursorMoved { position: at };
        shell.view_event(&iced::Event::Mouse(moved), at);
        assert!(!beside(&shell), "it follows the mouse");
        if enter {
            shell.key("Enter");
        } else {
            shell.workspace_msg("accept");
        }
        shell.key("Escape");
        assert_eq!(dimensions(&shell).len(), count);
        assert!(beside(&shell));
    }
}

#[test]
fn a_number_that_would_start_on_the_title_block_goes_to_the_other_side() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let sheet = drawing(&shell).sheets()[0].clone();
    let place = |shell: &mut ShellHarness, looking: Direction, at: [f64; 2]| {
        let shown = |view: &&View| matches!(view.shows, Shows::Model { direction, .. } if direction == looking);
        let id = sheet.views().iter().find(shown).unwrap().id;
        let change = ViewChange::SetPlace(at.map(|at| at.try_into().unwrap()));
        change_drawing(shell, DrawingTransaction::EditView { id, change });
    };
    // The top view, 50 mm high, ends 2 mm above the title block, with room above it.
    let title = sheet.title_block();
    let top_at = [200.0, title.high[1] + 27.0];
    place(&mut shell, Direction::Top, top_at);
    place(&mut shell, Direction::Front, [70.0, 150.0]);
    place(&mut shell, Direction::Iso, [70.0, 80.0]);
    let accepted = |shell: &mut ShellHarness| {
        shell.workspace_msg("dimension");
        click(shell, "Top", &[[0.0, -25.0]]);
        shell.workspace_msg("accept");
        shell.key("Escape");
        pair(&dumped(shell, "dimension ").pop().unwrap(), "at=(")[1]
    };
    let above = accepted(&mut shell);
    assert!(above > top_at[1] + 25.0);

    // That dimension takes the room now.
    assert!(accepted(&mut shell) < title.high[1], "on the first one");
    shell.msg("undo");
    shell.msg("undo");
    assert!(dimensions(&shell).is_empty());

    // So does a note.
    shell.workspace_msg("note");
    shell.workspace_msg("typenote:1=Weld");
    let there = spot(&shell, "Top", [0.0, above - top_at[1]]);
    shell.click_view(there);
    shell.workspace_msg("accept");
    assert!(accepted(&mut shell) < title.high[1], "on the note");
    shell.msg("undo");
    shell.workspace_msg("deletenote:0");
    assert!(accepted(&mut shell) > top_at[1] + 25.0, "free again");
    shell.msg("undo");

    // And another view.
    place(
        &mut shell,
        Direction::Front,
        [200.0, top_at[1] + 25.0 + 8.0],
    );
    assert!(accepted(&mut shell) < title.high[1], "on the front view");
}

#[test]
fn an_angle_stays_the_same_one_at_another_scale() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    // The angle outside the upper right corner of the plate, whose number lies past both edges.
    measure(
        &mut shell,
        "Top",
        &[[10.0, 25.0], [40.0, 0.0], [50.0, 15.0]],
    );
    let made = dimensions(&shell);
    let Measures::Angle { rays, .. } = &made[0].measures else {
        panic!("two edges have an angle: {made:?}");
    };
    assert!(matches!(rays, [Ray::Away(_), Ray::Toward(_)]), "{rays:?}");
    let place = |shell: &ShellHarness| {
        let at = common::drawing::pair(&dumped(shell, "dimension ")[0], "at=(");
        let view = common::drawing::at(shell, "Top");
        [0, 1].map(|axis| at[axis] - view[axis])
    };
    let before = place(&shell);
    shell.workspace_msg("editsheet");
    shell.workspace_msg("scale:1:2");
    shell.workspace_msg("accept");
    shell.settle();
    assert_eq!(numbers(&shell), ["90°"]);
    assert_eq!(dimensions(&shell), made);
    // The corner came closer to the middle of the view by half, and the number went with it.
    let after = place(&shell);
    let moved = [0, 1].map(|axis| before[axis] - after[axis]);
    assert!(
        (moved[0] - 20.0).abs() < 0.1 && (moved[1] - 12.5).abs() < 0.1,
        "{moved:?}"
    );
}

#[test]
fn the_number_follows_the_part_and_a_view_takes_it_along() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    measure(&mut shell, "Front", &[[40.0, 0.0], [50.0, 0.0]]);
    assert_eq!(numbers(&shell), ["8"]);
    let saved = dimensions(&shell);
    shell.workspace_msg("opensource:0");
    shell.settle();
    shell.workspace_msg("edit:1");
    shell.workspace_msg("value:12");
    shell.workspace_msg("accept");
    shell.settle();
    shell.msg("tab:1");
    shell.settle();
    assert_eq!(numbers(&shell), ["12"]);
    assert_eq!(trust(&shell), ["Sure"]);
    assert_eq!(dimensions(&shell), saved, "it stores what it measures");

    let place =
        |shell: &ShellHarness| common::drawing::pair(&dumped(shell, "dimension ")[0], "at=(");
    let before = place(&shell);
    let from = on_screen(&shell, "Front");
    shell.drag_view(&[
        from,
        Point::new(from.x - 20.0, from.y),
        Point::new(from.x - 60.0, from.y),
    ]);
    shell.settle();
    let zoom = number(&shell.dump()[0], "zoom=");
    let moved = place(&shell)[0] - before[0];
    assert!((moved + 60.0 / zoom).abs() < 0.05, "moved by {moved}");
    assert_eq!(dimensions(&shell), saved);
}

#[test]
fn a_hole_drilled_anew_is_doubted_until_it_looks_right() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let part = source_of(&shell, "Plate");
    drill(&mut shell, part, 7);
    measure(&mut shell, "Top", &[[3.0, 0.0], [10.0, 12.0]]);
    assert_eq!(
        (numbers(&shell), trust(&shell)),
        (vec!["Ø6".into()], vec!["Sure".into()])
    );
    undrill(&mut shell, part, 7);
    drill(&mut shell, part, 8);
    assert_eq!(trust(&shell), ["Repaired"]);
    shell.workspace_msg("selectdimension:0");
    let short = "May be of another edge now.";
    assert!(shell.shows_text(short), "{:#?}", shell.texts());

    shell.workspace_msg("export");
    let warns = "1 dimension may measure something else now. Check before you export.";
    assert!(shell.shows_text(warns), "{:#?}", shell.texts());
    let dxf = Written::new("dxf");
    dxf.export(&mut shell);
    assert!(dxf.read().contains(SIX));

    shell.workspace_msg("looksright:0");
    assert_eq!(trust(&shell), ["Sure"]);
    shell.msg("undo");
    assert_eq!(trust(&shell), ["Repaired"]);
    shell.workspace_msg("editdimension:0");
    let says = "What it measured changed, so Ø6 may be of another edge now.";
    assert!(shell.shows_text(says) && shell.shows_text("Pick again"));
    shell.workspace_msg("looksright");
    shell.workspace_msg("accept");
    assert_eq!(trust(&shell), ["Sure"]);
}

#[test]
fn a_lost_edge_keeps_its_old_number_struck_and_out_of_the_file() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let part = source_of(&shell, "Plate");
    drill(&mut shell, part, 7);
    measure(&mut shell, "Top", &[[3.0, 0.0], [10.0, 12.0]]);
    measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    undrill(&mut shell, part, 7);
    assert_eq!(numbers(&shell), ["Ø6", "80"]);
    assert_eq!(trust(&shell), ["Lost(Gone)", "Sure"]);

    shell.workspace_msg("export");
    let says = "1 dimension lost what it measured, so the file has no number there.";
    assert!(shell.shows_text(says), "{:#?}", shell.texts());
    let dxf = Written::new("dxf");
    dxf.export(&mut shell);
    let file = dxf.read();
    let has = |words: &str| file.lines().any(|line| line.trim() == words);
    assert!(has("80") && !has(SIX));

    // Pick again measures another circle, and the number stays where it was.
    let at = dimensions(&shell)[0].at;
    shell.workspace_msg("pickagain:0");
    assert!(shell.shows_text("Click an edge, a circle or the outline of a round face."));
    click(&mut shell, "Top", &[[-21.0, 10.0]]);
    shell.workspace_msg("accept");
    assert_eq!(
        (numbers(&shell), trust(&shell)),
        (vec!["Ø8".into(), "80".into()], vec!["Sure".into(); 2])
    );
    assert_eq!(dimensions(&shell)[0].at, at);
}

#[test]
fn a_part_moved_in_its_assembly_keeps_its_dimensions() {
    let _serial = serial();
    let mut shell = showing("Two plates drawing");
    let assembly = source_of(&shell, "Two plates");
    // The top of each plate, 80 mm long at the scale of the sheet.
    let line = common::drawing::line(&shell, "Front");
    let [width, height] = common::drawing::pair(&line, "size=(");
    let up = height / 2.0;
    let plate = 40.0 * width / 180.0;
    for side in [-1.0, 1.0] {
        let x = side * (width / 2.0 - plate);
        measure(&mut shell, "Front", &[[x, up], [x, up + 10.0]]);
    }
    assert_eq!(numbers(&shell), ["80", "80"]);
    let paths: Vec<_> = (dimensions(&shell).iter())
        .map(|d| d.measures.items().next().unwrap().path.clone())
        .collect();
    assert!(paths[0].len() == 1 && paths[0] != paths[1], "{paths:?}");

    let view = shell.project_view().unwrap();
    let instances = view.open_data_by_id::<assembly_module::AssemblyModule>(assembly);
    let instance = instances.unwrap().persistent.instances()[1].clone();
    let mut placement = instance.placement;
    placement.translation[0] += 30.0;
    placement.translation[2] += 15.0;
    let change = InstanceChange::SetPlacement(placement);
    let id = instance.id;
    shell.change_assembly(assembly, AssemblyTransaction::EditInstance { id, change });
    shell.settle();
    assert_eq!(numbers(&shell), ["80", "80"]);
    assert_eq!(trust(&shell), ["Sure", "Sure"]);

    shell.change_assembly(assembly, AssemblyTransaction::RemoveInstance(id));
    shell.settle();
    assert_eq!(
        trust(&shell).iter().filter(|t| *t == "Lost(Gone)").count(),
        1
    );
}

#[test]
fn a_dimension_drags_by_its_number_and_keeps_its_digits() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    let views = drawing(&shell).sheets()[0].views().to_vec();
    let before = dimensions(&shell)[0].at;
    let from = spot(&shell, "Top", [0.0, -33.0]);
    let to = Point::new(from.x + 30.0, from.y + 45.0);
    shell.drag_view(&[from, Point::new(from.x + 10.0, from.y + 10.0), to]);
    shell.settle();
    let zoom = number(&shell.dump()[0], "zoom=");
    let after = dimensions(&shell)[0].at;
    let moved = [0, 1].map(|axis| after[axis].get() - before[axis].get());
    assert!((moved[0] - 30.0 / zoom).abs() < 0.05 && (moved[1] + 45.0 / zoom).abs() < 0.05);
    assert_eq!(drawing(&shell).sheets()[0].views(), views, "the view stays");

    // A double click on the number opens it.
    let at = spot(&shell, "Top", [30.0 / zoom, -33.0 - 45.0 / zoom]);
    shell.click_view(at);
    shell.click_view(at);
    shell.workspace_msg("decimals:3");
    assert_eq!(numbers(&shell), ["80"], "without zeros it says nothing by");
    shell.workspace_msg("accept");
    assert_eq!(dimensions(&shell)[0].decimals, Some(3));
    shell.workspace_msg("editsheet");
    shell.workspace_msg("lengths:inch");
    assert_eq!(numbers(&shell), ["3.150"]);
    shell.workspace_msg("accept");
    assert_eq!(drawing(&shell).length(), LengthUnit::Inches);
    let texts = dumped(&shell, "texts=");
    assert!(texts[0].contains("\"inch\""), "{texts:?}");

    shell.key("Delete");
    assert!(dimensions(&shell).is_empty(), "the selected one goes");
}

#[test]
fn a_finger_picks_and_places() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.resize(390.0, 844.0);
    shell.workspace_msg("dimension");
    shell.settle();
    let tap = |shell: &mut ShellHarness, off: [f64; 2]| {
        let position = spot(shell, "Top", off);
        let id = touch::Finger(1);
        for event in [
            touch::Event::FingerPressed { id, position },
            touch::Event::FingerLifted { id, position },
        ] {
            shell.view_event(&iced::Event::Touch(event), position);
        }
        shell.settle();
    };
    tap(&mut shell, [0.0, -27.0]);
    assert_eq!(numbers(&shell), ["80"]);
    let beside = common::drawing::pair(&dumped(&shell, "dimension ")[0], "at=(");
    let view = common::drawing::at(&shell, "Top");
    assert!(
        beside[1] < view[1] - 25.0,
        "without a pointer it lies beside the view: {beside:?}"
    );
    tap(&mut shell, [0.0, -45.0]);
    assert_eq!(dimensions(&shell).len(), 1);
}

#[test]
fn a_note_is_typed_line_by_line_and_goes_where_a_click_says() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let before = drawing(&shell);
    shell.workspace_msg("note");
    shell.workspace_msg("accept");
    assert_eq!(drawing(&shell), before, "an empty note is none");
    shell.workspace_msg("typenote:1=Break sharp");
    shell.workspace_msg("typenote:1=Break sharp edges");
    shell.workspace_msg("typenote:2=漢");
    assert!(shell.shows_text("The font of drawings has no 漢, so an empty box stands there."));
    shell.workspace_msg("typenote:2=Deburr");
    let at = spot(&shell, "Top", [-60.0, -50.0]);
    shell.click_view(at);
    shell.workspace_msg("accept");
    let note = drawing(&shell).sheets()[0].notes()[0].clone();
    assert_eq!(note.text, "Break sharp edges\nDeburr");
    let middle = common::drawing::at(&shell, "Top");
    let near = [0, 1].map(|axis| note.at[axis].get() - middle[axis]);
    assert!(
        (near[0] + 60.0).abs() < 0.5 && (near[1] + 50.0).abs() < 0.5,
        "{near:?}"
    );
    let dxf = Written::new("dxf");
    dxf.export(&mut shell);
    assert!(dxf.read().contains("Break sharp edges"));

    shell.workspace_msg("editnote:0");
    shell.workspace_msg("typenote:2=");
    shell.workspace_msg("accept");
    assert_eq!(
        drawing(&shell).sheets()[0].notes()[0].text,
        "Break sharp edges"
    );
    shell.workspace_msg("deletenote:0");
    assert!(drawing(&shell).sheets()[0].notes().is_empty());
    shell.msg("undo");
    shell.msg("undo");
    shell.msg("undo");
    assert_eq!(drawing(&shell), before);
}

#[test]
fn center_marks_come_with_new_views_and_leave_with_the_switch() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let strokes = |shell: &ShellHarness| number(&common::drawing::line(shell, "Top"), "strokes=");
    let saved = strokes(&shell);
    shell.workspace_msg("editview:1");
    shell.workspace_msg("centers:on");
    // Three lines each way in each of four circles.
    assert!(
        (strokes(&shell) - saved - 24.0).abs() < 0.5,
        "{}",
        strokes(&shell)
    );
    shell.workspace_msg("accept");
    shell.workspace_msg("sideview");
    shell.settle();
    shell.workspace_msg("accept");
    shell.settle();
    let made = drawing(&shell).sheets()[0].views().to_vec();
    assert_eq!(
        made.iter().map(|view| view.centers).collect::<Vec<_>>(),
        [false, true, false, true]
    );
    let dxf = Written::new("dxf");
    dxf.export(&mut shell);
    assert!(dxf.read().contains("CENTER"));
}

/// How far the numbers lie from the middle of the view `name`.
fn beside(shell: &ShellHarness, name: &str) -> Vec<[f64; 2]> {
    let middle = at(shell, name);
    let places = dumped(shell, "dimension ").into_iter();
    let places = places.map(|line| pair(&line, "at=("));
    places
        .map(|at| [0, 1].map(|axis| ((at[axis] - middle[axis]) * 100.0).round() / 100.0))
        .collect()
}

#[test]
fn dimensions_follow_a_part_of_an_exploded_view_and_none_spans_two_that_stand_apart() {
    let _serial = serial();
    let (mut shell, assembly) = with_exploded_view();
    // At 1:2 each plate is 40 mm wide and 4 mm high here, the second one at the right.
    measure(&mut shell, "Front", &[[25.0, 2.0], [25.0, 10.0]]);
    measure(
        &mut shell,
        "Front",
        &[[30.0, 2.0], [30.0, -2.0], [50.0, 0.0]],
    );
    measure(
        &mut shell,
        "Front",
        &[[-45.0, 0.0], [45.0, 0.0], [0.0, -10.0]],
    );
    let together = numbers(&shell);
    assert_eq!(together, ["80", "8", "180"]);
    assert_eq!(trust(&shell), ["Sure"; 3]);
    let places = beside(&shell, "Front");

    explode(&mut shell, "0");
    assert_eq!(numbers(&shell), ["80", "8", "?"]);
    assert_eq!(trust(&shell), ["Sure", "Sure", "Lost(Apart)"]);
    let up = |shell: &ShellHarness, by: f64| {
        for (now, was) in beside(shell, "Front").iter().zip(&places).take(2) {
            assert_eq!(*now, [was[0], was[1] + by], "both move with their plate");
        }
    };
    // The second plate stands 20 mm higher on paper, and the middle of the view 10 mm.
    up(&shell, 10.0);
    shell.workspace_msg("export");
    assert!(shell.shows_text("1 dimension lost what it measured, so the file has no number there."));
    shell.workspace_msg("cancel");
    let change = ExplosionChange::SetSteps(lifted(&shell, assembly, 60.0));
    let change = AssemblyTransaction::EditExplosion {
        id: LID_OFF,
        change,
    };
    shell.change_assembly(assembly, change);
    shell.settle();
    assert_eq!(numbers(&shell), ["80", "8", "?"]);
    up(&shell, 15.0);

    explode(&mut shell, "off");
    assert_eq!(numbers(&shell), together);
    assert_eq!(trust(&shell), ["Sure"; 3]);
    assert_eq!(beside(&shell, "Front"), places);
}

#[test]
fn an_exploded_view_measures_its_parts_and_no_trail() {
    let _serial = serial();
    let (mut shell, _) = with_exploded_view();
    explode(&mut shell, "0");
    let ask = "Click an edge, a circle or the outline of a round face.";
    shell.workspace_msg("dimension");
    // The trail runs up to the middle of the second plate.
    click(&mut shell, "Front", &[[25.0, 0.0]]);
    assert!(shell.shows_text(ask), "{:#?}", shell.texts());
    // The upper edge of the first plate, then the lower one of the second.
    click(&mut shell, "Front", &[[-25.0, -8.0], [30.0, 8.0]]);
    let refused =
        "These two parts stand apart in the exploded view, so no dimension fits between them.";
    assert!(shell.shows_text(refused), "{:#?}", shell.texts());
    click(&mut shell, "Front", &[[-25.0, -15.0]]);
    assert_eq!(numbers(&shell), ["80"], "the first one stays picked");
}

#[test]
fn a_new_view_keeps_clear_of_notes_and_dimensions() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    // The height of the plate, its number right of the view, and a note further right.
    measure(&mut shell, "Top", &[[40.0, 0.0], [52.0, 0.0]]);
    shell.workspace_msg("note");
    shell.workspace_msg("typenote:1=Weld");
    let beside = spot(&shell, "Top", [62.0, -15.0]);
    shell.click_view(beside);
    shell.workspace_msg("accept");
    let number = pair(&dumped(&shell, "dimension ")[0], "at=(");
    let note = drawing(&shell).sheets()[0].notes()[0].at;
    let note = note.map(drawing_module::Finite::get);

    shell.workspace_msg("baseview");
    shell.workspace_msg("viewfrom:front");
    shell.settle();
    let view = &dumped(&shell, "view draft")[0];
    let (at, size) = (pair(view, "at=("), pair(view, "size=("));
    for mark in [number, note] {
        let away = [0, 1].map(|axis| (mark[axis] - at[axis]).abs() - size[axis] / 2.0);
        assert!(
            away[0].max(away[1]) > 4.9,
            "the view at {at:?} of {size:?} lies on {mark:?}"
        );
    }
}

#[test]
fn the_scale_below_a_new_view_keeps_clear_of_a_note() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    let new_view = |shell: &mut ShellHarness| {
        for message in ["baseview", "viewfrom:front", "scale:1:2"] {
            shell.workspace_msg(message);
        }
        shell.settle();
        let view = &dumped(shell, "view draft")[0];
        (pair(view, "at=("), pair(view, "size=("))
    };
    let (free, size) = new_view(&mut shell);
    shell.workspace_msg("cancel");

    // The scale is written up to 5 mm below the view, the note starts 7 mm below it.
    let note = [free[0], free[1] - size[1] / 2.0 - 7.0 - 3.5];
    let top = at(&shell, "Top");
    shell.workspace_msg("note");
    shell.workspace_msg("typenote:1=Weld");
    let place = spot(&shell, "Top", [0, 1].map(|axis| note[axis] - top[axis]));
    shell.click_view(place);
    shell.workspace_msg("accept");
    let (moved, _) = new_view(&mut shell);
    assert_ne!(moved, free);
}

#[test]
fn editing_dimension_text_keeps_an_arriving_tolerance_and_vice_versa() {
    use drawing_module::{DimensionChange, DimensionText, Finite, GivenTolerance, Quantity};

    let _serial = serial();
    let text = DimensionText::Around {
        before: "REF ".into(),
        after: String::new(),
    };
    let tolerance = GivenTolerance {
        on: Quantity::Size,
        off: Tolerance::Symmetric(Finite::try_from(0.1).unwrap()),
    };
    for (messages, change) in [
        (
            &["typedimension:before=REF "][..],
            DimensionChange::SetTolerance(Some(tolerance.clone())),
        ),
        (
            &["tolerance:symmetric", "typedimension:symmetric=0.1"],
            DimensionChange::SetText(Some(text.clone())),
        ),
    ] {
        let mut shell = showing("Plate drawing");
        measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
        let id = dimensions(&shell)[0].id;
        shell.workspace_msg("editdimension:0");
        for message in messages {
            shell.workspace_msg(message);
        }
        change_drawing(&mut shell, DrawingTransaction::EditDimension { id, change });
        assert_eq!(numbers(&shell), ["REF 80 ±0.1"]);
        shell.workspace_msg("accept");
        let saved = &dimensions(&shell)[0];
        assert_eq!(saved.text.as_ref(), Some(&text));
        assert_eq!(saved.tolerance.as_ref(), Some(&tolerance));
    }
}

#[test]
fn a_typed_deviation_keeps_its_size_when_the_drawing_changes_units() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    shell.workspace_msg("editdimension:0");
    shell.workspace_msg("tolerance:symmetric");
    shell.workspace_msg("typedimension:symmetric=0.1");
    change_drawing(
        &mut shell,
        DrawingTransaction::SetLength(LengthUnit::Inches),
    );
    shell.workspace_msg("accept");
    let saved = &dimensions(&shell)[0];
    assert!(
        matches!(
            saved.applied_tolerance(),
            Some(Tolerance::Symmetric(off)) if (off.get() - 0.1).abs() < 1e-9
        ),
        "{saved:?}"
    );
}

#[test]
fn typed_limits_keep_their_unit_through_undo_and_redo() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    shell.workspace_msg("editdimension:0");
    shell.workspace_msg("tolerance:limits");
    shell.workspace_msg("typedimension:upper=0.3");
    shell.workspace_msg("typedimension:lower=-0.2");
    change_drawing(
        &mut shell,
        DrawingTransaction::SetLength(LengthUnit::Inches),
    );
    shell.msg("undo");
    shell.msg("redo");
    shell.workspace_msg("accept");
    let saved = &dimensions(&shell)[0];
    assert!(
        matches!(
            saved.applied_tolerance(),
            Some(Tolerance::Limits { upper, lower })
                if (upper.get() - 0.3).abs() < 1e-9 && (lower.get() + 0.2).abs() < 1e-9
        ),
        "{saved:?}"
    );
}

#[test]
fn an_inch_deviation_keeps_its_precision_when_the_sheet_goes_metric() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    change_drawing(
        &mut shell,
        DrawingTransaction::SetLength(LengthUnit::Inches),
    );
    measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    shell.workspace_msg("editdimension:0");
    shell.workspace_msg("tolerance:symmetric");
    shell.workspace_msg("typedimension:symmetric=0.00025");
    change_drawing(
        &mut shell,
        DrawingTransaction::SetLength(LengthUnit::Millimeters),
    );
    shell.workspace_msg("accept");
    let saved = &dimensions(&shell)[0];
    assert!(
        matches!(
            saved.applied_tolerance(),
            Some(Tolerance::Symmetric(off)) if (off.get() - 0.00635).abs() < 1e-9
        ),
        "{saved:?}"
    );
}

#[test]
fn a_tolerance_cannot_replace_text_that_arrived_in_place_of_the_number() {
    use drawing_module::{DimensionChange, DimensionText};

    let _serial = serial();
    let mut shell = showing("Plate drawing");
    measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    let id = dimensions(&shell)[0].id;
    shell.workspace_msg("editdimension:0");
    shell.workspace_msg("tolerance:symmetric");
    let text = DimensionText::Instead("See note".into());
    let change = DimensionChange::SetText(Some(text.clone()));
    change_drawing(&mut shell, DrawingTransaction::EditDimension { id, change });
    shell.workspace_msg("accept");
    assert!(shell.shows_text("A text in place of the number takes no tolerance."));
    let saved = &dimensions(&shell)[0];
    assert_eq!(saved.text.as_ref(), Some(&text));
    assert!(saved.tolerance.is_none());
}

#[test]
fn a_tolerance_and_own_text_stay_folded_until_they_are_needed() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("dimension");
    click(&mut shell, "Top", &[[0.0, -25.0]]);
    let more = says::drawing_more_dimension();
    assert!(shell.shows_text(more) && !shell.shows_text(says::drawing_tolerance()));
    shell.workspace_msg("dimensionmore");
    assert!(shell.shows_text(says::drawing_tolerance()));
    shell.workspace_msg("tolerance:limits");
    assert_eq!(numbers(&shell), ["80 ±0.1"], "with a usual one");
    shell.workspace_msg("typedimension:upper=0.3");
    shell.workspace_msg("typedimension:after= typ.");
    assert_eq!(numbers(&shell), ["80 +0.3/-0.1 typ."]);
    click(&mut shell, "Top", &[[0.0, -35.0]]);
    let made = dimensions(&shell).pop().unwrap();
    let given = made.applied_tolerance();
    assert!(matches!(given, Some(Tolerance::Limits { .. })));

    // The next one starts without, its rows in sight.
    assert!(shell.shows_text(says::drawing_tolerance()));
    click(&mut shell, "Top", &[[-21.0, -10.0], [-10.0, 30.0]]);
    assert_eq!(numbers(&shell), ["80 +0.3/-0.1 typ.", "Ø8"]);
    shell.key("Escape");

    // Typing in one field is one step.
    let saved = drawing(&shell);
    shell.workspace_msg("editdimension:0");
    for typed in ["0", "0.", "0.0", "0.05"] {
        shell.workspace_msg(&format!("typedimension:upper={typed}"));
    }
    shell.workspace_msg("typedimension:lower=0");
    assert_eq!(numbers(&shell)[0], "80 +0.05/0 typ.");
    shell.msg("undo");
    assert_eq!(numbers(&shell)[0], "80 +0.05/-0.1 typ.");
    shell.msg("undo");
    assert_eq!(numbers(&shell)[0], "80 +0.3/-0.1 typ.");
    shell.key("Escape");
    assert_eq!(drawing(&shell), saved);
}

#[test]
fn what_no_tolerance_can_be_blocks_accept_and_says_why() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    let saved = drawing(&shell);
    for (messages, says) in [
        (
            &["tolerance:symmetric", "typedimension:symmetric=0"][..],
            says::drawing_deviation(),
        ),
        (
            &["tolerance:symmetric", "typedimension:symmetric=0.12345"],
            says::drawing_deviation_digits(),
        ),
        (
            &["typedimension:before=\u{202e}2x"],
            says::drawing_hidden_letters(),
        ),
        (
            &["tolerance:limits", "typedimension:lower=5"],
            says::drawing_limits_order(),
        ),
        (
            &["tolerance:fit", "typedimension:fit=H"],
            says::drawing_no_fit(),
        ),
        (&["dimnumber:own"], says::drawing_no_own_text()),
    ] {
        shell.workspace_msg("editdimension:0");
        for message in messages {
            shell.workspace_msg(message);
        }
        assert!(shell.shows_text(says), "{says}: {:#?}", shell.texts());
        assert_eq!(numbers(&shell), ["80"], "the sheet leaves it out");
        shell.workspace_msg("accept");
        assert!(shell.shows_text("Decimals"), "the dialog stays open");
        assert_eq!(drawing(&shell), saved);
        shell.workspace_msg("cancel");
    }
}

#[test]
fn a_text_in_place_of_the_number_says_that_it_is_not_measured() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    let warning = says::drawing_own_text_warning("80 mm");
    let short = says::drawing_own_text_short();
    shell.workspace_msg("selectdimension:0");
    assert!(!shell.shows_text(short));
    for message in [
        "editdimension:0",
        "tolerance:symmetric",
        "dimnumber:own",
        "typedimension:text=see note",
    ] {
        shell.workspace_msg(message);
    }
    assert!(shell.shows_text(&warning), "{:#?}", shell.texts());
    assert!(!shell.shows_text(says::drawing_tolerance()));
    assert_eq!(numbers(&shell), ["see note"]);
    shell.workspace_msg("accept");
    shell.workspace_msg("selectdimension:0");
    assert!(shell.shows_text(short), "{:#?}", shell.texts());
    assert_eq!(dimensions(&shell)[0].tolerance, None);

    // Edited again the rows and the warning are there at once, and one click goes back.
    shell.workspace_msg("editdimension:0");
    assert!(shell.shows_text(&warning));
    shell.workspace_msg("dimnumber:measured");
    assert!(!shell.shows_text(&warning));
    shell.workspace_msg("accept");
    assert_eq!(numbers(&shell), ["80"]);
}

#[test]
fn a_tolerance_leaves_with_the_kind_it_belongs_to() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    measure(&mut shell, "Top", &[[-21.0, -10.0], [-10.0, 30.0]]);
    for message in ["editdimension:0", "tolerance:fit", "accept"] {
        shell.workspace_msg(message);
    }
    assert_eq!(numbers(&shell), ["Ø8 H7"]);
    let gone = says::drawing_tolerance_dropped();
    for message in ["editdimension:0", "dimkind:radius"] {
        assert!(!shell.shows_text(gone));
        shell.workspace_msg(message);
    }
    assert_eq!(numbers(&shell), ["R4"]);
    assert!(shell.shows_text(gone), "{:#?}", shell.texts());
    // It is back while the dialog is open, and for good once another is given.
    shell.workspace_msg("dimkind:diameter");
    assert_eq!(numbers(&shell), ["Ø8 H7"]);
    assert!(!shell.shows_text(gone));
    shell.workspace_msg("dimkind:radius");
    shell.workspace_msg("accept");
    assert_eq!(dimensions(&shell)[0].tolerance, None);

    for message in ["editdimension:0", "tolerance:symmetric"] {
        shell.workspace_msg(message);
    }
    assert_eq!(numbers(&shell), ["R4 ±0.1"]);
    assert!(!shell.shows_text(gone));
    // Half of a diameter is half as far off.
    shell.workspace_msg("dimkind:diameter");
    assert_eq!(numbers(&shell), ["Ø8"]);
    assert!(shell.shows_text(gone));
    shell.workspace_msg("cancel");
}

#[test]
fn a_number_rounded_further_than_its_tolerance_says_so() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    for message in ["editsheet", "lengths:inch", "accept"] {
        shell.workspace_msg(message);
    }
    measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    for message in [
        "editdimension:0",
        "tolerance:symmetric",
        "typedimension:symmetric=0.0002",
    ] {
        shell.workspace_msg(message);
    }
    assert_eq!(numbers(&shell), ["3.1496 ±0.0002"], "Auto takes them all");
    let coarse = says::drawing_number_coarse("3.1496 in");
    assert!(!shell.shows_text(&coarse));
    shell.workspace_msg("decimals:2");
    assert_eq!(numbers(&shell), ["3.15 ±0.0002"], "it stays as chosen");
    assert!(shell.shows_text(&coarse), "{:#?}", shell.texts());
    shell.workspace_msg("accept");
    let saved = dimensions(&shell)[0].tolerance.clone();
    assert!(saved.is_some());

    // Another text leaves the tolerance as it is, to the last digit.
    shell.workspace_msg("editdimension:0");
    shell.workspace_msg("typedimension:after= typ.");
    shell.workspace_msg("accept");
    assert_eq!(numbers(&shell), ["3.15 ±0.0002 typ."]);
    assert_eq!(dimensions(&shell)[0].tolerance, saved);
}

#[test]
fn a_typed_number_warns_before_an_export() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    measure(&mut shell, "Top", &[[0.0, -25.0], [0.0, -35.0]]);
    let warning = says::drawing_typed_numbers(1_usize);
    for (text, warns) in [("see note", false), ("80", true)] {
        let typed = format!("typedimension:text={text}");
        for message in ["editdimension:0", "dimnumber:own", &typed, "accept"] {
            shell.workspace_msg(message);
        }
        assert_eq!(numbers(&shell), [text]);
        shell.workspace_msg("export");
        shell.settle();
        assert_eq!(
            shell.shows_text(&warning),
            warns,
            "{text}: {:#?}",
            shell.texts()
        );
        shell.workspace_msg("cancel");
    }
}

#[test]
fn a_dimension_on_a_part_left_out_waits_for_it() {
    let _serial = serial();
    let (mut shell, _) = with_exploded_view();
    // The height of the first plate and of the second one, at 1:2.
    measure(
        &mut shell,
        "Front",
        &[[-25.0, 2.0], [-25.0, -2.0], [-55.0, 0.0]],
    );
    measure(
        &mut shell,
        "Front",
        &[[25.0, 2.0], [25.0, -2.0], [55.0, 0.0]],
    );
    assert_eq!(numbers(&shell), ["8", "8"]);
    let leave = |shell: &mut ShellHarness| {
        shell.workspace_msg("editview:0");
        shell.workspace_msg("viewpart:1");
        shell.workspace_msg("accept");
        shell.settle();
    };
    leave(&mut shell);
    // Its number stays on the sheet, red and struck through, as for one whose edge is gone.
    assert_eq!(numbers(&shell), ["8", "8"]);
    assert_eq!(trust(&shell), ["Sure", "Lost(LeftOut)"]);
    shell.workspace_msg("selectdimension:1");
    assert!(
        shell.shows_text("Its part is left out here."),
        "{:#?}",
        shell.texts()
    );
    shell.workspace_msg("export");
    assert!(shell.shows_text("1 dimension lost what it measured, so the file has no number there."));
    shell.workspace_msg("cancel");
    leave(&mut shell);
    assert_eq!(numbers(&shell), ["8", "8"]);
    assert_eq!(trust(&shell), ["Sure"; 2]);
}

#[test]
fn the_sheet_refuses_a_unit_that_would_make_two_limits_equal() {
    let _serial = serial();
    let mut shell = showing("Plate drawing");
    for message in ["editsheet", "lengths:inch", "accept"] {
        shell.workspace_msg(message);
    }
    measure(&mut shell, "Top", &[[0., -25.], [0., -35.]]);
    for message in [
        "editdimension:0",
        "tolerance:limits",
        "typedimension:upper=0.001001",
        "typedimension:lower=0.001000",
        "accept",
    ] {
        shell.workspace_msg(message);
    }
    let before = numbers(&shell);
    assert!(before[0].contains("+0.001001/+0.001000"), "{before:?}");
    for message in ["editsheet", "lengths:mm", "accept"] {
        shell.workspace_msg(message);
    }
    assert_eq!(numbers(&shell), before);
    assert!(shell.shows_text("Lengths in"));
    let saved = drawing(&shell);
    assert_eq!(saved.length(), LengthUnit::Inches);
    let label = format!("{} in", before[0]);
    assert!(shell.shows_text(&says::drawing_equal_limits(label, &saved.sheets()[0].name)));
}
