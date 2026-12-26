//! DXF in the Export dialog of a Part and an Assembly, and the outlines it writes.
#![cfg(debug_driver)]

use cadara_lib::harness::{Kinds, WorkspaceHarness};
use modeling_module::operation::sketch::Point2D;
use modeling_workspace::viewport::camera::{Camera, StandardView};
use std::f64::consts::PI;
use std::sync::{Arc, Mutex};

const NOTHING: &str = "Select a flat face or a sketch, then open Export again.";

/// Holds the builds it is given until the test runs them.
#[derive(Default)]
struct Held(Mutex<Vec<Box<dyn FnOnce() + Send>>>);

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Held")
    }
}

impl model_cache::Background for Held {
    fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
        self.0.lock().unwrap().push(build);
    }

    fn landed(&self) {}
}

impl Held {
    fn run(&self) {
        loop {
            let next = self.0.lock().unwrap().pop();
            let Some(build) = next else { break };
            build();
        }
    }
}

/// The file a workspace exports, read back.
#[derive(Debug, PartialEq)]
struct Drawing {
    /// The millimeters its lines run in x and y.
    size: [f64; 2],
    lines: usize,
    /// Radii.
    circles: Vec<f64>,
    layers: Vec<String>,
}

fn read(text: &str) -> Drawing {
    let mut lines = text.lines();
    let mut records: Vec<Vec<(i32, String)>> = Vec::new();
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        let code = code.trim().parse().unwrap();
        if code == 0 {
            records.push(Vec::new());
        }
        if let Some(record) = records.last_mut() {
            record.push((code, value.trim().to_owned()));
        }
    }
    let from = records
        .iter()
        .position(|r| r.contains(&(2, "ENTITIES".into())))
        .unwrap();
    let mut drawing = Drawing {
        size: [0.0; 2],
        lines: 0,
        circles: Vec::new(),
        layers: Vec::new(),
    };
    let mut ends: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
    for record in records[from + 1..]
        .iter()
        .take_while(|r| r[0].1 != "ENDSEC")
    {
        let number = |code: i32| -> f64 {
            let (_, value) = record.iter().find(|(c, _)| *c == code).unwrap();
            value.parse().unwrap()
        };
        match record[0].1.as_str() {
            "LINE" => {
                drawing.lines += 1;
                ends[0].extend([number(10), number(11)]);
                ends[1].extend([number(20), number(21)]);
            }
            "CIRCLE" => {
                drawing.circles.push(number(40));
                for (axis, center) in [number(10), number(20)].into_iter().enumerate() {
                    ends[axis].extend([center - number(40), center + number(40)]);
                }
            }
            other => panic!("{other} is not expected here"),
        }
        let (_, layer) = record.iter().find(|(c, _)| *c == 8).unwrap();
        if !drawing.layers.contains(layer) {
            drawing.layers.push(layer.clone());
        }
    }
    drawing.size = ends.map(|along| {
        along.iter().copied().fold(f64::MIN, f64::max)
            - along.iter().copied().fold(f64::MAX, f64::min)
    });
    drawing
}

/// Exports DXF without asking, `None` when it made no file.
fn export(workspace: &mut WorkspaceHarness) -> Option<String> {
    let path = std::env::temp_dir().join(format!("cadara-{}.dxf", uuid::Uuid::new_v4()));
    workspace.msg(&format!("export:dxf:{}", path.display()));
    workspace.finish_export();
    let text = std::fs::read_to_string(&path).ok();
    let _ = std::fs::remove_file(&path);
    text
}

fn rectangle_and_circle(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(60.0, 30.0);
    part.msg("tool:circle");
    part.click_sketch(20.0, 15.0);
    part.click_sketch(25.0, 15.0);
    part.msg("finish");
}

/// A 60 by 30 mm plate, 10 mm thick, with a 10 mm hole.
fn plate() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    add_plate(&mut part);
    part
}

fn add_plate(part: &mut WorkspaceHarness) {
    rectangle_and_circle(part);
    part.click_region([50.0, 15.0, 0.0], Point2D::new(50.0, 15.0));
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("escape");
}

fn click(workspace: &mut WorkspaceHarness, text: &str) {
    let at = workspace
        .ui_text(text)
        .unwrap_or_else(|| panic!("the page shows no text {text}"))
        .center();
    workspace.ui_click(at);
}

/// Picks `format` out of the list of the open dialog.
fn choose(workspace: &mut WorkspaceHarness, format: &str) {
    workspace.msg("exportformats");
    click(workspace, format);
}

/// Picks the side a view is drawn from out of the list of the open dialog.
fn side(workspace: &mut WorkspaceHarness, side: &str) {
    workspace.msg("exportviews");
    click(workspace, side);
}

fn plate_outline() -> Drawing {
    Drawing {
        size: [60.0, 30.0],
        lines: 4,
        circles: vec![5.0],
        layers: vec!["CUT".into()],
    }
}

#[test]
fn a_selected_face_is_written_with_its_hole_at_full_size() {
    let mut part = plate();
    part.click_world([50.0, 15.0, 10.0]);
    part.msg("export");
    choose(&mut part, "DXF");
    assert!(part.ui_text("60 x 30 mm, 1 hole").is_some());
    let line = "Writes Untitled 1.dxf in millimeters at full size.";
    assert!(part.ui_text(line).is_some());
    assert!(part.ui_text("Quality").is_none(), "a DXF has no mesh");
    assert_eq!(read(&export(&mut part).unwrap()), plate_outline());
    assert!(!part.has_dialog());

    // The next export starts with the format of the last one, and the others still write the part.
    part.msg("export");
    assert!(part.ui_text("60 x 30 mm, 1 hole").is_some());
    part.msg("exportformat:step");
    assert!(part.ui_text("60 x 30 mm, 1 hole").is_none());
}

#[test]
fn the_size_of_an_outline_reads_in_the_unit_of_the_document() {
    let mut part = plate();
    part.msg("units:in");
    part.click_world([50.0, 15.0, 10.0]);
    part.msg("export");
    choose(&mut part, "DXF");
    assert!(part.ui_text("2.3622 x 1.1811 in, 1 hole").is_some());
    // The file itself stays in millimeters.
    let line = "Writes Untitled 1.dxf in millimeters at full size.";
    assert!(part.ui_text(line).is_some());
    assert_eq!(read(&export(&mut part).unwrap()), plate_outline());
}

#[test]
fn a_face_of_a_rolled_back_part_is_written_as_it_is_shown() {
    let mut part = plate();
    // A cut through the plate, from 40 to 50 mm along X and 10 to 20 mm along Y.
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(40.0, 10.0);
    part.click_sketch(50.0, 20.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("emode:subtract");
    part.msg("value:10");
    part.msg("accept");
    part.msg("escape");
    part.click_world([55.0, 5.0, 10.0]);
    assert_eq!(read(&export(&mut part).unwrap()).lines, 8);

    part.msg("escape");
    part.msg("menu:1");
    click(&mut part, "Roll back to here");
    part.msg("escape");
    // Away from the first click, since a second one there opens the step.
    part.click_world([5.0, 25.0, 10.0]);
    part.msg("export");
    choose(&mut part, "DXF");
    assert!(part.ui_text("60 x 30 mm, 1 hole").is_some());
    let line = "The model is rolled back. Steps below the marker are not in the file.";
    assert!(part.ui_text(line).is_some());
    assert_eq!(read(&export(&mut part).unwrap()), plate_outline());
}

#[test]
fn without_one_flat_face_or_sketch_dxf_says_what_to_select() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 0.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("escape");
    let refused = |part: &mut WorkspaceHarness, why: &str| {
        part.msg("export");
        choose(part, "DXF");
        click(part, "Selection");
        assert!(part.ui_text(why).is_some(), "{why}");
        assert_eq!(export(part), None);
        assert!(part.has_dialog(), "the dialog keeps the choice");
        part.msg("cancel");
    };
    refused(&mut part, NOTHING);
    part.click_world([0.0, -20.0, 5.0]);
    refused(
        &mut part,
        "This face is not flat. Select a flat face or a sketch, then open Export again.",
    );
    part.click_world_holding([0.0, 0.0, 10.0], iced::keyboard::Modifiers::SHIFT);
    refused(
        &mut part,
        "Select only one flat face or one sketch, then open Export again.",
    );
}

#[test]
fn a_sketch_exports_from_its_row_before_any_body_is_made() {
    let mut part = WorkspaceHarness::part();
    rectangle_and_circle(&mut part);
    part.msg("escape");
    assert_eq!(part.export_tip(), Some("Make a body first"));

    part.msg("row:0");
    assert_eq!(part.export_tip(), None);
    part.msg("export");
    assert!(part.ui_text("Sketch 1, 60 x 30 mm").is_some());
    let line = "Writes Untitled 1 Sketch 1.dxf in millimeters at full size.";
    assert!(part.ui_text(line).is_some());
    assert_eq!(read(&export(&mut part).unwrap()), plate_outline());

    part.msg("escape");
    part.msg("escape");
    part.msg("menu:0");
    click(&mut part, "Export DXF…");
    assert!(part.ui_text(line).is_some());
    choose(&mut part, "STL");
    let line = "Make a body first to export it as STL.";
    assert!(part.ui_text(line).is_some());
}

/// Presses the tile `label` of the suggestion bar.
fn press_tile(part: &mut WorkspaceHarness, label: &str) {
    let dump = part.dump();
    let mut lines = dump.iter();
    let bar = lines.find(|line| line.starts_with("debug dump suggestions:"));
    let bar = bar.expect("the suggestion bar shows");
    let tiles = bar.split(" [").nth(1).expect("the bar lists its tiles");
    let mut names = tiles.split('"').skip(1).step_by(2);
    let place = names.position(|name| name == label);
    let place = place.unwrap_or_else(|| panic!("no tile {label} in {bar}"));
    part.msg(&format!("suggest:{}", place + 1));
}

#[test]
fn the_suggestion_of_one_flat_face_opens_the_dialog_on_dxf() {
    let mut part = plate();
    part.click_world([50.0, 15.0, 10.0]);
    press_tile(&mut part, "Export DXF");
    assert!(part.ui_text("60 x 30 mm, 1 hole").is_some());
}

#[test]
fn a_face_of_a_placed_part_exports_as_the_part_has_it() {
    let mut assembly = WorkspaceHarness::assembly();
    let home = assembly.data();
    assembly.create_tab(cadara_lib::workspaces::PART, "/Plate");
    add_plate(&mut assembly);
    assembly.click_world([50.0, 15.0, 10.0]);
    let own = export(&mut assembly).unwrap();
    assembly.show_tab_of(home);
    for (x, y, turn) in [(5, 0, 0), (40, -65, 90)] {
        assembly.msg("insertsrc:2");
        assembly.msg(&format!("value:rotate_z={turn}"));
        assembly.msg(&format!("value:x={x}"));
        assembly.msg(&format!("value:y={y}"));
        assembly.msg("accept");
    }
    assembly.msg("escape");
    assembly.msg("escape");
    assembly.msg("export");
    choose(&mut assembly, "DXF");
    click(&mut assembly, "Selection");
    let line = "Select a part, then a flat face of it, and open Export again.";
    assert!(assembly.ui_text(line).is_some());
    assembly.msg("cancel");

    // The first click selects the whole part, a double click would not pick its face.
    assembly.click_world([55.0, 15.0, 10.0]);
    assembly.wait(400);
    assembly.click_world([55.0, 15.0, 10.0]);
    assembly.msg("export");
    choose(&mut assembly, "DXF");
    let line = "Writes Plate.dxf in millimeters at full size.";
    assert!(assembly.ui_text(line).is_some());
    assert_eq!(export(&mut assembly), Some(own.clone()));

    // The turned one covers x 10 to 40 and y -65 to -5.
    assembly.msg("escape");
    assembly.msg("escape");
    assembly.click_world([25.0, -15.0, 10.0]);
    assembly.wait(400);
    assembly.click_world([25.0, -15.0, 10.0]);
    assert_eq!(export(&mut assembly), Some(own));
}

#[test]
fn the_area_inside_the_outline_is_that_of_the_face() {
    let mut part = plate();
    part.click_world([50.0, 15.0, 10.0]);
    let drawing = read(&export(&mut part).unwrap());
    let area = 25.0f64.mul_add(-PI, drawing.size[0] * drawing.size[1]);
    let state = part.view_state();
    let face = state.view.selected.iter().next().unwrap().fingerprint.size;
    assert!((area - face).abs() < 1e-6, "{area} and {face}");
}

#[test]
fn a_rod_in_a_hole_and_a_foot_on_the_other_side_are_said() {
    let mut part = plate();
    let mut add = |plane: &str, tool: &str, clicks: [[f64; 2]; 2], height: i32| {
        part.msg("add:sketch");
        part.msg(plane);
        part.msg(tool);
        for [x, y] in clicks {
            part.click_sketch(x, y);
        }
        part.msg("finish");
        part.msg("add:extrude");
        part.msg(&format!("value:{height}"));
        part.msg("emode:add");
        part.msg("accept");
        part.msg("escape");
    };
    add("plane:xz", "tool:circle", [[20.0, 5.0], [22.0, 5.0]], -30);
    add("plane:xy", "tool:rect", [[0.0, 0.0], [10.0, 30.0]], -5);
    part.click_world([50.0, 15.0, 10.0]);
    part.msg("export");
    choose(&mut part, "DXF");
    for line in [
        "60 x 30 mm, 1 hole",
        "1 hole is not clear all the way. Check it before cutting.",
        "The other side is not flat. What is on it is left out.",
    ] {
        assert!(part.ui_text(line).is_some(), "{line}");
    }
    assert_eq!(read(&export(&mut part).unwrap()), plate_outline());
}

#[test]
fn a_face_of_one_part_of_several_names_the_file_after_that_part() {
    let mut part = plate();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-30.0, 0.0);
    part.click_sketch(-10.0, 10.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("escape");
    part.click_world([-20.0, 5.0, 10.0]);
    part.msg("export");
    choose(&mut part, "DXF");
    let line = "Writes Part 2.dxf in millimeters at full size.";
    assert!(part.ui_text(line).is_some());
    assert!(part.ui_text("20 x 10 mm").is_some());
}

#[test]
fn dxf_takes_no_clicks_on_parts_and_leaves_the_picked_ones_as_they_were() {
    let mut part = plate();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-30.0, 0.0);
    part.click_sketch(-10.0, 10.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("escape");
    part.click_world([50.0, 15.0, 10.0]);
    part.msg("export");
    let hint = "Click parts to add or remove them";
    assert!(part.ui_text(hint).is_some());
    choose(&mut part, "DXF");
    assert!(part.ui_text(hint).is_none());
    assert!(part.ui_text("Files").is_none());
    part.click_world([-20.0, 5.0, 10.0]);
    part.msg("part:1");
    assert!(part.ui_text("60 x 30 mm, 1 hole").is_some());
    choose(&mut part, "STEP");
    assert!(part.ui_text("Writes Part 1.step.").is_some());
}

/// The document of `made` opened again, its builds run by `held`.
fn reopened(made: &WorkspaceHarness, held: &Arc<Held>) -> WorkspaceHarness {
    let kinds = Kinds {
        background: Some(held.clone()),
        ..Kinds::default()
    };
    let folder = std::env::temp_dir().join(format!("cadara-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    made.save(&folder);
    let reopened = WorkspaceHarness::load_with(kinds, &folder, made.data());
    std::fs::remove_dir_all(&folder).unwrap();
    reopened
}

/// Makes the change `redo` brings back with the dialog open, which needs a build.
fn says_it_builds(workspace: &mut WorkspaceHarness, held: &Held) {
    workspace.msg("export");
    choose(workspace, "DXF");
    assert!(workspace.ui_text("60 x 30 mm, 1 hole").is_some());
    workspace.msg("redo");
    assert!(workspace.ui_text("The model is still building.").is_some());
    assert_eq!(export(workspace), None);
    let line = "Export failed. The model is still building. Export again once it shows.";
    assert!(workspace.ui_text(line).is_some());
    held.run();
    workspace.msg("undo");
    assert_eq!(read(&export(workspace).unwrap()), plate_outline());
}

#[test]
fn while_the_part_builds_dxf_says_so_and_writes_no_older_outline() {
    let held = Arc::new(Held::default());
    let mut part = reopened(&plate(), &held);
    part.msg("suppress:1");
    part.msg("undo");
    part.click_world([50.0, 15.0, 10.0]);
    says_it_builds(&mut part, &held);
}

#[test]
fn while_the_assembly_builds_dxf_says_so_and_writes_no_older_outline() {
    let mut made = WorkspaceHarness::assembly();
    let home = made.data();
    made.create_tab(cadara_lib::workspaces::PART, "/Plate");
    add_plate(&mut made);
    made.show_tab_of(home);
    made.msg("insertsrc:2");
    for msg in ["value:x=0", "accept", "escape", "escape"] {
        made.msg(msg);
    }
    let held = Arc::new(Held::default());
    let mut assembly = reopened(&made, &held);
    assembly.msg("insertsrc:2");
    assembly.msg("value:x=100");
    assembly.msg("accept");
    assembly.msg("undo");
    assembly.msg("escape");
    assembly.msg("escape");
    assembly.click_world([50.0, 15.0, 10.0]);
    assembly.wait(400);
    assembly.click_world([50.0, 15.0, 10.0]);
    says_it_builds(&mut assembly, &held);
}

#[test]
fn a_sketch_says_what_its_file_has_beyond_closed_outlines() {
    let mut part = plate();
    part.click_world([50.0, 15.0, 10.0]);
    part.msg("add:sketch");
    part.msg("tool:project");
    part.click_world([60.0, 10.0, 10.0]);
    part.click_world([30.0, 0.0, 10.0]);
    part.msg("finish");
    part.msg("escape");
    part.msg("row:2");
    part.msg("export");
    choose(&mut part, "DXF");
    assert!(part.ui_text("2 projected edges are in the file.").is_some());
    let open = "1 line or outline is open. It is cut as drawn.";
    assert!(part.ui_text(open).is_some());
    assert_eq!(read(&export(&mut part).unwrap()).lines, 2);

    part.msg("row:2");
    part.msg("suppress:2");
    part.msg("row:2");
    part.msg("export");
    choose(&mut part, "DXF");
    let line = "This sketch is suppressed. Unsuppress it to export it.";
    assert!(part.ui_text(line).is_some());
    assert_eq!(export(&mut part), None);
}

#[test]
fn with_nothing_selected_dxf_writes_the_part_from_the_side_chosen() {
    let mut part = plate();
    part.msg("export");
    choose(&mut part, "DXF");
    let line = "Writes Untitled 1 Top.dxf, 60 x 30 mm at full size.";
    assert!(part.ui_text(line).is_some());
    let top = Drawing {
        layers: vec!["VISIBLE".into()],
        ..plate_outline()
    };
    let file = export(&mut part).unwrap();
    assert_eq!(read(&file), top);

    part.msg("export");
    choose(&mut part, "DXF");
    side(&mut part, "Front");
    let line = "Writes Untitled 1 Front.dxf, 60 x 10 mm at full size.";
    assert!(part.ui_text(line).is_some());
    click(&mut part, "Hidden lines");
    let front = Drawing {
        size: [60.0, 10.0],
        lines: 6,
        circles: Vec::new(),
        layers: vec!["VISIBLE".into(), "HIDDEN".into()],
    };
    assert_eq!(read(&export(&mut part).unwrap()), front);
}

#[test]
fn a_view_of_a_selected_face_is_one_press_away() {
    let mut part = plate();
    part.click_world([50.0, 15.0, 10.0]);
    part.msg("export");
    choose(&mut part, "DXF");
    assert!(part.ui_text("60 x 30 mm, 1 hole").is_some());
    click(&mut part, "View");
    side(&mut part, "Left");
    let line = "Writes Untitled 1 Left.dxf, 30 x 10 mm at full size.";
    assert!(part.ui_text(line).is_some());
}

#[test]
fn a_view_shows_the_picked_parts_where_they_are_placed() {
    let mut assembly = WorkspaceHarness::assembly();
    let home = assembly.data();
    assembly.create_tab(cadara_lib::workspaces::PART, "/Plate");
    add_plate(&mut assembly);
    assembly.show_tab_of(home);
    for x in [0, 100] {
        assembly.msg("insertsrc:2");
        assembly.msg(&format!("value:x={x}"));
        assembly.msg("accept");
    }
    assembly.msg("escape");
    assembly.msg("escape");
    assembly.msg("export");
    choose(&mut assembly, "DXF");
    let line = "Writes Assembly Top.dxf, 160 x 30 mm at full size.";
    assert!(assembly.ui_text(line).is_some());
    assert!(assembly.ui_text("Files").is_none());
    assembly.msg("exportpart:1");
    let line = "Writes Plate Top.dxf, 60 x 30 mm at full size.";
    assert!(assembly.ui_text(line).is_some());
    assembly.msg("exportparts:none");
    let line = "Pick at least one part to export.";
    assert!(assembly.ui_text(line).is_some());
    assert_eq!(export(&mut assembly), None);
}

#[test]
fn a_view_says_it_works_out_its_lines_and_another_side_starts_over() {
    let held = Arc::new(Held::default());
    let mut part = reopened(&plate(), &held);
    let waiting = |held: &Held| held.0.lock().unwrap().len();
    part.msg("export");
    choose(&mut part, "DXF");
    held.run();
    assert!(part
        .ui_text("Writes Untitled 1 Top.dxf, 60 x 30 mm at full size.")
        .is_some());

    side(&mut part, "Front");
    assert!(part.ui_text("Working out the lines…").is_some());
    click(&mut part, "Hidden lines");
    assert!(part.ui_text("Working out the lines…").is_some());
    click(&mut part, "Hidden lines");
    assert_eq!(waiting(&held), 1, "hidden lines come with the others");
    click(&mut part, "Export 1 file");
    assert!(part.has_dialog(), "Export is greyed until they are there");
    held.run();
    let line = "Writes Untitled 1 Front.dxf, 60 x 10 mm at full size.";
    assert!(part.ui_text(line).is_some());

    side(&mut part, "Left");
    assert!(part.ui_text("Working out the lines…").is_some());
    held.run();
    let line = "Writes Untitled 1 Left.dxf, 30 x 10 mm at full size.";
    assert!(part.ui_text(line).is_some());
}

/// The ends of the lines in the file `text`.
fn line_ends(text: &str) -> Vec<[f64; 2]> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let (pairs, _) = lines.as_chunks::<2>();
    let starts = pairs.iter().enumerate();
    let lines = starts.filter(|(_, pair)| **pair == ["0", "LINE"]);
    lines
        .flat_map(|(at, _)| {
            let number = |code| -> f64 {
                let pair = pairs[at..].iter().find(|pair| pair[0] == code);
                pair.unwrap()[1].parse().unwrap()
            };
            [[number("10"), number("20")], [number("11"), number("21")]]
        })
        .collect()
}

#[test]
fn each_side_lies_on_the_sheet_as_the_view_cube_turns_the_part() {
    let sides = [
        ("Top", StandardView::Top),
        ("Bottom", StandardView::Bottom),
        ("Front", StandardView::Front),
        ("Back", StandardView::Back),
        ("Left", StandardView::Left),
        ("Right", StandardView::Right),
    ];
    let mut part = plate();
    for (name, view) in sides {
        part.msg("export");
        choose(&mut part, "DXF");
        side(&mut part, name);
        let ends = line_ends(&export(&mut part).unwrap());

        let mut camera = Camera::default();
        camera.set_view(view);
        let seen = |corner: [f32; 3]| {
            let corner = glam::Vec3::from(corner);
            [camera.right().dot(corner), camera.up().dot(corner)].map(f64::from)
        };
        // It reaches 60, 30 and 10 mm from the origin, so no turned or mirrored view has both.
        for corner in [[60.0, 30.0, 10.0], [0.0, 0.0, 0.0]].map(seen) {
            let near = |end: &[f64; 2]| (0..2).all(|i| (end[i] - corner[i]).abs() < 1e-3);
            assert!(ends.iter().any(near), "{name} has no {corner:?}: {ends:?}");
        }
    }
}

#[test]
fn a_view_ends_at_the_rollback_marker() {
    let mut part = plate();
    part.click_world([50.0, 15.0, 10.0]);
    part.msg("add:sketch");
    part.msg("tool:rect");
    part.click_sketch(40.0, 5.0);
    part.click_sketch(50.0, 25.0);
    part.msg("finish");
    part.click_region([45.0, 15.0, 10.0], Point2D::new(45.0, 15.0));
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.msg("escape");
    for (marker, size) in [("end", "60 x 30 mm"), ("1", "60 x 10 mm")] {
        part.msg(&format!("rollback:{marker}"));
        part.msg("export");
        choose(&mut part, "DXF");
        side(&mut part, "Front");
        let line = format!("Writes Untitled 1 Front.dxf, {size} at full size.");
        assert!(part.ui_text(&line).is_some(), "{line}");
        part.msg("cancel");
    }
}
