//! The Export dialog of a Part and an Assembly with several parts, and the files it writes.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("cadara-prints-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// The names of the files inside, sorted.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The least corner of each closed shell of a binary STL file, in whole millimetres and sorted.
fn shells(path: &Path) -> Vec<[i32; 3]> {
    fn root(parents: &mut [usize], mut at: usize) -> usize {
        while parents[at] != at {
            parents[at] = parents[parents[at]];
            at = parents[at];
        }
        at
    }
    let bytes = std::fs::read(path).unwrap();
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(bytes.len(), 84 + 50 * count, "a whole binary STL");
    let mut corners: HashMap<[u32; 3], usize> = HashMap::new();
    let mut points: Vec<[f32; 3]> = Vec::new();
    let mut parents: Vec<usize> = Vec::new();
    for triangle in bytes[84..].as_chunks::<50>().0 {
        let [a, b, c] = [12, 24, 36].map(|start| {
            let point: [f32; 3] = std::array::from_fn(|axis| {
                let at = start + 4 * axis;
                f32::from_le_bytes(triangle[at..at + 4].try_into().unwrap())
            });
            *corners
                .entry(point.map(|v| (v + 0.0).to_bits()))
                .or_insert_with(|| {
                    points.push(point);
                    parents.push(points.len() - 1);
                    points.len() - 1
                })
        });
        for other in [b, c] {
            let (from, to) = (root(&mut parents, other), root(&mut parents, a));
            parents[from] = to;
        }
    }
    let mut least: HashMap<usize, [f32; 3]> = HashMap::new();
    for (at, point) in points.iter().enumerate() {
        let shell = least.entry(root(&mut parents, at)).or_insert(*point);
        *shell = std::array::from_fn(|axis| shell[axis].min(point[axis]));
    }
    let mut least: Vec<[i32; 3]> = least
        .into_values()
        .map(|corner| corner.map(|v| v.round() as i32))
        .collect();
    least.sort_unstable();
    least
}

/// A part document with `parts` boxes in a row, 30 mm apart along X.
fn boxes(parts: u32) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    add_boxes(&mut part, parts);
    part
}

fn add_boxes(part: &mut WorkspaceHarness, parts: u32) {
    for n in 0..parts {
        let x = 30.0 * f64::from(n);
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg("tool:rect");
        part.click_sketch(x, 0.0);
        part.click_sketch(x + 20.0, 10.0);
        part.msg("finish");
        part.msg("add:extrude");
        part.msg("value:10");
        part.msg("accept");
    }
}

fn save(workspace: &mut WorkspaceHarness, to: &Path) {
    workspace.msg(&format!("export:stl:{}", to.display()));
    workspace.finish_export();
}

fn click(workspace: &mut WorkspaceHarness, text: &str) {
    let at = workspace
        .ui_text(text)
        .unwrap_or_else(|| panic!("the page shows no text {text}"))
        .center();
    workspace.ui_click(at);
}

const FIRST: [i32; 3] = [0, 0, 0];
const SECOND: [i32; 3] = [30, 0, 0];
const THIRD: [i32; 3] = [60, 0, 0];

#[test]
fn every_shown_part_goes_into_one_file_or_into_a_file_each() {
    let folder = Folder::new();
    let mut part = boxes(3);
    part.msg("export");
    save(&mut part, &folder.file("all.stl"));
    assert_eq!(shells(&folder.file("all.stl")), [FIRST, SECOND, THIRD]);

    part.msg("export");
    click(&mut part, "One per part");
    save(&mut part, &folder.0);
    assert_eq!(
        folder.names(),
        ["Part 1.stl", "Part 2.stl", "Part 3.stl", "all.stl"]
    );
    assert_eq!(shells(&folder.file("Part 1.stl")), [FIRST]);
    assert_eq!(shells(&folder.file("Part 2.stl")), [SECOND]);
    assert_eq!(shells(&folder.file("Part 3.stl")), [THIRD]);
    let to = folder.0.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        part.take_notices().last().cloned(),
        Some(format!(
            "Exported Part 1.stl, Part 2.stl and Part 3.stl to {to}"
        ))
    );
    assert!(!part.has_dialog());
}

#[test]
fn obj_says_its_unit_and_keeps_the_parts_apart_in_one_file_or_a_file_each() {
    let folder = Folder::new();
    let objects = |name: &str| -> Vec<String> {
        let text = std::fs::read_to_string(folder.file(name)).unwrap();
        let names = text.lines().filter_map(|line| line.strip_prefix("o "));
        names.map(str::to_owned).collect()
    };
    let note = "OBJ has no unit. The numbers are millimeters, with Z up.";
    let mut part = boxes(3);
    part.msg("export");
    assert!(part.ui_text(note).is_none());
    click(&mut part, "STEP");
    click(&mut part, "OBJ");
    assert!(part.ui_text(note).is_some());
    part.msg("exportpart:1");
    part.msg(&format!("export:obj:{}", folder.file("two.obj").display()));
    part.finish_export();
    assert_eq!(objects("two.obj"), ["Part_1", "Part_3"]);

    part.msg("export");
    part.msg("exportfiles:each");
    part.msg(&format!("export:obj:{}", folder.0.display()));
    part.finish_export();
    assert_eq!(
        folder.names(),
        ["Part 1.obj", "Part 2.obj", "Part 3.obj", "two.obj"]
    );
    assert_eq!(objects("Part 3.obj"), ["Part_3"]);
}

#[test]
fn the_selected_part_starts_picked_and_a_press_on_a_row_adds_another() {
    let folder = Folder::new();
    let mut part = boxes(3);
    part.show_side_panels();
    part.msg("part:1");
    part.msg("export");
    assert!(part.ui_text("Export 1 file").is_some());
    assert!(part.ui_text("Writes Part 2.step.").is_some());

    click(&mut part, "Part 3");
    assert!(part.ui_text("2 of 3 parts").is_some());
    save(&mut part, &folder.file("two.stl"));

    assert_eq!(shells(&folder.file("two.stl")), [SECOND, THIRD]);
}

#[test]
fn the_part_of_a_face_picked_in_the_view_starts_picked() {
    let folder = Folder::new();
    let mut part = boxes(3);
    part.click_world([70.0, 5.0, 10.0]);
    part.msg("export");
    save(&mut part, &folder.file("picked.stl"));
    assert_eq!(shells(&folder.file("picked.stl")), [THIRD]);
}

#[test]
fn a_hidden_part_starts_left_out_and_exports_once_added() {
    let folder = Folder::new();
    let mut part = boxes(3);
    part.show_side_panels();
    part.msg("parthide:0");
    part.msg("export");
    assert!(part.ui_text("2 of 3 parts").is_some());
    save(&mut part, &folder.file("shown.stl"));
    assert_eq!(shells(&folder.file("shown.stl")), [SECOND, THIRD]);

    part.msg("export");
    click(&mut part, "Add 1 hidden part");
    assert!(part.ui_text("All 3 parts").is_some());
    assert!(part.ui_text("Add 1 hidden part").is_none());
    save(&mut part, &folder.file("all.stl"));
    assert_eq!(shells(&folder.file("all.stl")), [FIRST, SECOND, THIRD]);

    // Its row adds it too.
    part.msg("export");
    click(&mut part, "Part 1");
    assert!(part.ui_text("All 3 parts").is_some());
}

#[test]
fn export_opens_with_every_part_hidden() {
    let mut part = WorkspaceHarness::part();
    assert_eq!(part.export_tip(), Some("Make a body first"));
    add_boxes(&mut part, 2);
    part.msg("parthide:0");
    part.msg("parthide:1");
    assert_eq!(part.export_tip(), None);
    part.msg("escape");
    part.msg("export");
    assert!(part.ui_text("Pick parts").is_some());
    assert!(part.ui_text("Add 2 hidden parts").is_some());

    let mut assembly = WorkspaceHarness::assembly();
    assert_eq!(assembly.export_tip(), Some("Insert a part first"));
    let home = assembly.data();
    let source = assembly.create_tab(cadara_lib::workspaces::PART, "/Box");
    assembly.show_tab_of(home);
    for _ in 0..2 {
        assembly.msg("insertsrc:1");
        assembly.msg("accept");
    }
    assembly.msg("parthide:0");
    assembly.msg("parthide:1");
    assert_eq!(assembly.export_tip(), Some("Model a placed part first"));
    assembly.show_tab_of(source);
    add_boxes(&mut assembly, 1);
    assembly.show_tab_of(home);
    assert_eq!(assembly.export_tip(), None);
    assembly.msg("escape");
    assembly.msg("export");
    assert!(assembly.ui_text("Pick parts").is_some());
}

#[test]
fn export_is_greyed_while_no_part_is_picked() {
    let mut part = boxes(2);
    part.msg("export");
    part.msg("exportparts:none");
    assert!(part.ui_text("Pick at least one part to export.").is_some());
    // The title reads Export too, so the footer's button is found from the one beside it.
    let cancel = part.ui_text("Cancel").unwrap().center();
    part.ui_click(iced::Point::new(cancel.x + 180.0, cancel.y));
    assert!(part.has_dialog(), "Export took no press");
    click(&mut part, "Add all 2");
    assert!(part.ui_text("Export 1 file").is_some());
    click(&mut part, "One per part");
    assert!(part.ui_text("Export 2 files").is_some());
    click(&mut part, "Cancel");
    assert!(!part.has_dialog());
}

#[test]
fn a_click_in_the_view_adds_or_drops_the_part_and_leaves_the_selection_alone() {
    let mut part = boxes(3);
    part.click_world([10.0, 5.0, 10.0]);
    let selected = part.view_state().view.selected.clone();
    part.msg("export");
    assert!(part.ui_text("Writes Part 1.step.").is_some());

    part.click_world([70.0, 5.0, 10.0]);
    assert!(part.ui_text("2 of 3 parts").is_some());
    let picks = |part: &WorkspaceHarness| part.view_state().inbox.part_picks.clone().unwrap();
    assert_eq!(picks(&part).bodies.len(), 2);
    part.click_world([10.0, 5.0, 10.0]);
    assert!(part.ui_text("Writes Part 3.step.").is_some());
    // Behind the boxes.
    part.click_world([45.0, 60.0, 0.0]);
    assert!(part.ui_text("Writes Part 3.step.").is_some());
    part.click_world([70.0, 5.0, 10.0]);
    assert!(part.ui_text("Pick parts").is_some());

    part.ui_key("Escape");
    assert!(!part.has_dialog());
    assert_eq!(part.view_state().inbox.part_picks, None);
    assert_eq!(part.view_state().view.selected, selected);
}

#[test]
fn rows_show_only_where_they_apply() {
    let mut part = boxes(2);
    part.show_side_panels();
    part.msg("export");
    assert!(part.ui_text("Quality").is_none());
    assert!(part.ui_text("Files").is_some());
    click(&mut part, "Part 2");
    assert!(part.ui_text("Files").is_none());

    click(&mut part, "STEP");
    click(&mut part, "3D printing, keeps every part");
    assert!(part.ui_text("Quality").is_some());
    assert!(part.ui_text("Writes Part 1.3mf.").is_some());

    let mut lone = boxes(1);
    lone.msg("export");
    assert!(lone.ui_text("Export 1 file").is_some());
    assert!(lone.ui_text("Files").is_none());
    assert!(lone.ui_text("Click parts to add or remove them").is_none());
}

#[test]
fn a_line_says_what_the_chosen_format_is_for() {
    let mut part = boxes(1);
    part.msg("export");
    for (format, line) in [
        ("step", "For other CAD programs. Keeps the exact shape."),
        ("3mf", "For 3D printing. Keeps every part and its color."),
        ("obj", "For rendering and 3D art. Keeps no colors."),
        (
            "stl",
            "For 3D printing with older programs. Keeps no colors.",
        ),
        (
            "dxf",
            "For laser cutters and 2D drawings. Holds flat lines, no solid.",
        ),
    ] {
        part.msg(&format!("exportformat:{format}"));
        assert!(part.ui_text(line).is_some(), "{format}");
    }
}

#[test]
fn cancelling_either_picker_keeps_the_format_only_in_the_open_dialog() {
    use workspace_kit::export::{Files, NEXT_PICKER};
    let mut part = boxes(2);
    for files in [Files::One, Files::PerPart] {
        part.msg("export");
        part.msg("exportformat:stl");
        match files {
            Files::One => NEXT_PICKER.set(Some(|kind| {
                assert_eq!(kind, Files::One);
                None
            })),
            Files::PerPart => {
                part.msg("exportfiles:each");
                NEXT_PICKER.set(Some(|kind| {
                    assert_eq!(kind, Files::PerPart);
                    None
                }));
            }
        }
        part.msg("exportreplace");
        assert!(NEXT_PICKER.take().is_none());
        assert!(part
            .ui_text("For 3D printing with older programs. Keeps no colors.")
            .is_some());
        part.msg("cancel");
        part.msg("export");
        assert!(part
            .ui_text("For other CAD programs. Keeps the exact shape.")
            .is_some());
        part.msg("cancel");
    }

    // A retry after cancelling still remembers the choice once a file is accepted.
    let folder = Folder::new();
    part.msg("export");
    part.msg("exportformat:stl");
    NEXT_PICKER.set(Some(|_| None));
    part.msg("exportreplace");
    save(&mut part, &folder.file("retry.stl"));
    part.msg("export");
    assert!(part
        .ui_text("For 3D printing with older programs. Keeps no colors.")
        .is_some());
}

#[test]
fn the_format_of_the_last_export_is_the_first_choice_of_the_next() {
    let folder = Folder::new();
    let step = "For other CAD programs. Keeps the exact shape.";
    let printing = "For 3D printing. Keeps every part and its color.";
    let mut part = boxes(1);
    part.msg("export");
    assert!(part.ui_text(step).is_some());
    part.msg("exportformat:3mf");
    part.msg("cancel");
    part.msg("export");
    assert!(
        part.ui_text(step).is_some(),
        "a cancelled choice is dropped"
    );

    part.msg("exportformat:3mf");
    part.msg(&format!("export:3mf:{}", folder.file("a.3mf").display()));
    part.finish_export();
    assert_eq!(folder.names(), ["a.3mf"]);

    // Closing the dialog leaves nothing of it but the state on disk.
    part.msg("cancel");
    part.msg("export");
    assert!(part.ui_text(printing).is_some());
    part.msg("cancel");

    // Export DXF opens on DXF by itself, which is no choice.
    part.msg(&format!("export:dxf:{}", folder.file("a.dxf").display()));
    part.finish_export();
    part.msg("export");
    assert!(part.ui_text(printing).is_some());
}

#[test]
fn a_press_beside_the_formats_or_esc_closes_only_them() {
    let formats = "Other CAD programs, exact shape";
    let mut part = boxes(2);
    part.show_side_panels();
    part.msg("export");
    click(&mut part, "STEP");
    assert!(part.ui_text(formats).is_some());
    let row = part.ui_text("Part 2").unwrap().center();
    part.ui_click(row);
    assert!(part.ui_text(formats).is_none());
    assert!(
        part.ui_text("All 2 parts").is_some(),
        "the press only closed the list"
    );

    click(&mut part, "STEP");
    part.ui_key("Escape");
    assert!(part.ui_text(formats).is_none() && part.has_dialog());

    click(&mut part, "STEP");
    click(&mut part, "Format");
    assert!(part.ui_text(formats).is_none(), "its label closes it too");
    part.ui_key("Escape");
    assert!(!part.has_dialog());
}

#[test]
fn an_open_step_and_measure_get_none_of_the_clicks_and_show_again() {
    let mut part = boxes(2);
    part.msg("add:fillet");
    let edges = |part: &WorkspaceHarness| part.view_state().view.selected.len();
    let before = edges(&part);
    part.msg("export");
    part.click_world([10.0, 5.0, 10.0]);
    let line = "Writes Part 2.step. Accept Fillet 1 first to export it too.";
    assert!(part.ui_text(line).is_some());
    assert_eq!(edges(&part), before);
    part.ui_key("Escape");
    assert!(part.ui_text("Edges").is_some() && part.has_dialog());
    part.msg("cancel");

    part.msg("measure");
    part.click_world([10.0, 5.0, 10.0]);
    part.msg("export");
    part.click_world([40.0, 5.0, 10.0]);
    assert!(part.ui_text("Writes Part 1.step.").is_some());
    assert_eq!(edges(&part), 1);
    part.ui_key("Escape");
    assert_eq!(edges(&part), 1);
    assert!(part.ui_text("Measure").is_some());
}

#[test]
fn the_line_says_to_accept_the_open_step_first() {
    let mut part = boxes(1);
    part.msg("edit:1");
    part.msg("export");
    assert!(part.ui_text("Writes Untitled 1.step.").is_some());
    part.ui_key("Escape");
    part.msg("value:25");
    part.msg("export");
    let line = "Writes Untitled 1.step. Accept Extrude 1 first to export its changes.";
    assert!(part.ui_text(line).is_some());
    part.ui_key("Escape");
    part.msg("accept");
    part.msg("export");
    assert!(part.ui_text("Writes Untitled 1.step.").is_some());
    part.ui_key("Escape");

    part.msg("add:shell");
    part.msg("export");
    let line = "Writes Untitled 1.step. Accept Shell 1 first to export it too.";
    assert!(part.ui_text(line).is_some());

    // The view hides the second box while the first one is edited, no file does.
    let mut part = boxes(2);
    part.msg("edit:1");
    part.msg("export");
    let line = "Writes Untitled 1.step with 2 separate parts. Accept Extrude 1 first to see the whole model and export its changes.";
    assert!(part.ui_text(line).is_some());
}

#[test]
fn a_double_click_adds_or_drops_a_part_once() {
    let mut part = boxes(2);
    part.msg("export");
    part.double_click_world([10.0, 5.0, 10.0]);
    assert!(part.ui_text("Writes Part 2.step.").is_some());
}

#[test]
fn files_the_folder_has_are_replaced_only_after_asking() {
    let folder = Folder::new();
    std::fs::write(folder.file("Part 2.stl"), "an older one").unwrap();
    std::fs::write(folder.file("notes.txt"), "keep").unwrap();
    let to = folder.0.file_name().unwrap().to_string_lossy().into_owned();
    let question = format!("The folder {to} already has Part 2.stl. Replace it?");
    let mut part = boxes(2);
    part.msg("export");
    part.msg("exportfiles:each");
    save(&mut part, &folder.0);

    assert!(part.ui_text(&question).is_some());
    assert_eq!(folder.names(), ["Part 2.stl", "notes.txt"]);
    click(&mut part, "Back");
    assert!(part.ui_text(&question).is_none() && part.has_dialog());

    // Esc answers like Back, the next one closes the dialog.
    save(&mut part, &folder.0);
    part.ui_key("Escape");
    assert!(part.ui_text(&question).is_none() && part.has_dialog());

    save(&mut part, &folder.0);
    click(&mut part, "Replace");
    part.finish_export();
    assert!(!part.has_dialog());
    assert_eq!(folder.names(), ["Part 1.stl", "Part 2.stl", "notes.txt"]);
    assert_eq!(shells(&folder.file("Part 2.stl")), [SECOND]);
    assert_eq!(
        std::fs::read_to_string(folder.file("notes.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn a_failed_export_keeps_the_dialog_with_every_choice() {
    let folder = Folder::new();
    let mut part = boxes(3);
    part.show_side_panels();
    part.msg("export");
    part.msg("exportfiles:each");
    click(&mut part, "Part 1");
    let missing = folder.file("missing");
    save(&mut part, &missing);

    let error = std::fs::write(missing.join("Part 2.stl"), "").unwrap_err();
    let failed = format!("Export failed. Writing the file failed: {error}");
    assert!(part.ui_text("2 of 3 parts").is_some());
    assert!(part.ui_text(&failed).is_some());
    click(&mut part, "Low");
    assert!(part.ui_text(&failed).is_none());
    save(&mut part, &folder.0);
    assert!(!part.has_dialog());
    assert_eq!(folder.names(), ["Part 2.stl", "Part 3.stl"]);

    let mut lone = boxes(1);
    lone.msg("export");
    save(&mut lone, &missing.join("lone.stl"));
    assert!(lone.has_dialog() && lone.ui_text(&failed).is_some());
}

const ROLLED_BACK: &str = "The model is rolled back. Steps below the marker are not in the file.";

/// Three boxes rolled back to the step at `row`, counting a sketch and an extrude for each.
fn boxes_rolled_back_to(row: usize) -> WorkspaceHarness {
    let mut part = boxes(3);
    part.msg(&format!("menu:{row}"));
    click(&mut part, "Roll back to here");
    part.msg("escape");
    part
}

#[test]
fn a_rolled_back_part_exports_what_it_shows() {
    let folder = Folder::new();
    let mut part = boxes_rolled_back_to(3);
    part.msg("export");
    assert!(part.ui_text("All 2 parts").is_some());
    assert!(part.ui_text("Part 3").is_none());
    assert!(part.ui_text(ROLLED_BACK).is_some());
    save(&mut part, &folder.file("shown.stl"));
    assert_eq!(shells(&folder.file("shown.stl")), [FIRST, SECOND]);

    let step = folder.file("shown.step");
    part.msg(&format!("export:step:{}", step.display()));
    part.finish_export();
    let step = std::fs::read_to_string(step).unwrap();
    assert_eq!(step.matches("MANIFOLD_SOLID_BREP(").count(), 2);

    let mut one = boxes_rolled_back_to(1);
    one.msg("export");
    assert!(one.ui_text("Click parts to add or remove them").is_none());
    assert!(one.ui_text(ROLLED_BACK).is_some());

    let mut none = boxes_rolled_back_to(0);
    assert_eq!(none.export_tip(), Some("Make a body first"));
    none.msg("menu:5");
    click(&mut none, "Roll to end");
    none.msg("export");
    assert!(none.ui_text("All 3 parts").is_some());
    assert!(none.ui_text(ROLLED_BACK).is_none(), "the marker is last");
}

#[test]
fn an_export_while_rolled_back_leaves_out_the_open_step() {
    let folder = Folder::new();
    let mut part = boxes_rolled_back_to(4);
    part.msg("add:extrude");
    part.msg("value:10");
    save(&mut part, &folder.file("new.stl"));
    assert_eq!(shells(&folder.file("new.stl")), [FIRST, SECOND]);
    part.msg("cancel");

    part.msg("edit:1");
    save(&mut part, &folder.file("edited.stl"));
    assert_eq!(shells(&folder.file("edited.stl")), [FIRST, SECOND]);
}

#[test]
fn undoing_the_initial_selection_keeps_a_cleared_export_empty() {
    let mut part = boxes(3);
    part.click_world([70.0, 5.0, 10.0]);
    part.msg("export");
    assert!(part.ui_text("Writes Part 3.step.").is_some());
    // Like the field's cross, remove only what was picked.
    part.msg("exportpart:2");
    assert!(part.ui_text("Pick parts").is_some());
    part.msg("undo");
    assert!(part.ui_text("Pick at least one part to export.").is_some());
    assert!(part.ui_text("Add all 2").is_some());
}

#[test]
fn an_undone_part_leaves_the_field_and_one_part_shows_none() {
    let folder = Folder::new();
    let mut part = boxes(2);
    part.msg("export");
    part.msg("exportfiles:each");
    assert!(part.ui_text("Files").is_some());
    // The extrude of the second box.
    part.msg("undo");
    assert!(part.ui_text("Files").is_none());
    assert!(part.ui_text("All 2 parts").is_none());

    save(&mut part, &folder.file("lone.stl"));
    assert_eq!(shells(&folder.file("lone.stl")), [FIRST]);
}

#[test]
fn a_hovered_row_and_the_part_under_the_pointer_light_up() {
    let mut part = boxes(2);
    part.show_side_panels();
    part.msg("export");
    let row = part.ui_text("Part 2").unwrap().center();
    part.ui_move(row);
    let modeling_module::body::PartId::Body(second) = part.view_state().outbox.parts[1].0.clone();
    assert_eq!(part.view_state().inbox.hovered_body, Some(second));

    let over = part.on_screen([10.0, 5.0, 10.0]);
    part.ui_move(over);
    part.move_to(over);
    assert_eq!(part.view_state().inbox.hovered_body, None);
    assert!(part.view_state().view.hovered.is_some());
}

/// An assembly with a box placed 0, 40 and 80 mm along X, the last one selected.
fn three_placed_boxes() -> WorkspaceHarness {
    let mut assembly = WorkspaceHarness::assembly();
    let home = assembly.data();
    assembly.create_tab(cadara_lib::workspaces::PART, "/Box");
    add_boxes(&mut assembly, 1);
    assembly.show_tab_of(home);
    for x in [0, 40, 80] {
        assembly.msg("insertsrc:1");
        assembly.msg(&format!("value:x={x}"));
        assembly.msg("accept");
    }
    assembly
}

#[test]
fn one_instance_of_several_goes_into_a_step_file_named_after_it_inside_too() {
    let folder = Folder::new();
    let mut assembly = three_placed_boxes();
    assembly.msg("export");
    assert!(assembly.ui_text("Writes Box 3.step.").is_some());
    let file = folder.file("one.step");
    assembly.msg(&format!("export:step:{}", file.display()));
    assembly.finish_export();

    let bytes = std::fs::read(&file).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("'Box 3'") && !text.contains("'Assembly'"));
    let solids = occara::step::read(&bytes).unwrap().solids;
    assert_eq!(solids.len(), 1);
    let least = solids[0].shape.bounding_box().unwrap().0;
    assert!((least[0] - 80.0).abs() < 1e-6, "{least:?}");
}

#[test]
fn the_instance_of_a_picked_face_starts_picked_and_clicks_change_the_set() {
    let mut assembly = three_placed_boxes();
    assembly.show_side_panels();
    assembly.msg("escape");
    assembly.msg("escape");
    assembly.click_world([50.0, 5.0, 10.0]);
    assembly.msg("export");
    assert!(assembly.ui_text("Writes Box 2.step.").is_some());

    let instances: Vec<uuid::Uuid> = assembly
        .view()
        .open_data_by_id::<assembly_module::AssemblyModule>(assembly.data())
        .unwrap()
        .persistent
        .instances()
        .iter()
        .map(|instance| instance.id)
        .collect();
    let picked = |assembly: &WorkspaceHarness| {
        let picks = assembly.view_state().inbox.part_picks.clone();
        picks.unwrap().instances
    };
    assert_eq!(picked(&assembly), [instances[1]]);
    assembly.click_world([90.0, 5.0, 10.0]);
    assert_eq!(picked(&assembly), [instances[1], instances[2]]);
    assembly.click_world([50.0, 5.0, 10.0]);
    assert_eq!(picked(&assembly), [instances[2]]);
    assembly.click_world([45.0, 60.0, 0.0]);
    assert_eq!(picked(&assembly), [instances[2]]);
    click(&mut assembly, "Box");
    assert_eq!(picked(&assembly), [instances[0], instances[2]]);
}

#[test]
fn an_assembly_writes_a_file_per_instance_where_it_is_placed() {
    let folder = Folder::new();
    let mut assembly = three_placed_boxes();
    assembly.show_side_panels();
    // Accept leaves the inserted instance selected.
    assembly.msg("export");
    assert!(assembly.ui_text("Export 1 file").is_some());
    assembly.msg("escape");
    assembly.msg("escape");
    assembly.msg("export");
    assert!(assembly.ui_text("All 3 parts").is_some());
    click(&mut assembly, "Box 2");
    assembly.msg("exportfiles:each");
    save(&mut assembly, &folder.0);

    assert_eq!(folder.names(), ["Box 3.stl", "Box.stl"]);
    assert_eq!(shells(&folder.file("Box.stl")), [FIRST]);
    assert_eq!(shells(&folder.file("Box 3.stl")), [[80, 0, 0]]);
}

#[test]
fn a_low_window_keeps_what_export_writes_over_the_footer() {
    // An assembly placing a part twice, which the test places once more.
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
    shell.key("Escape");
    shell.settle();
    shell.workspace_msg("export");
    assert!(shell.shows_text("All 3 parts"), "{:#?}", shell.texts());

    for format in ["step", "stl", "obj"] {
        shell.workspace_msg(&format!("exportformat:{format}"));
        shell.workspace_msg("exportfiles:each");
        let writes = shell
            .texts()
            .into_iter()
            .find(|text| text.starts_with("Writes 3 files into a folder"))
            .expect("the dialog says what Export writes");
        for touch in [false, true] {
            shell.density(touch);
            for height in [480.0, 500.0, 520.0, 540.0, 560.0, 600.0, 700.0, 900.0] {
                shell.resize(1440.0, height);
                let line = shell.text_bounds(&writes).expect("the line shows");
                let footer = shell.text_bounds("Cancel").expect("the footer shows");
                assert!(
                    line.height > 10.0
                        && line.y + line.height <= footer.y
                        && footer.y + footer.height < height,
                    "{format} at {height}, touch {touch}: the line at {line:?}, Cancel at {footer:?}"
                );
            }
        }
    }
}

#[test]
fn a_phone_shows_every_input_at_once_over_the_view() {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(390.0, 844.0);
    shell.density(true);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    shell.workspace_msg("export");
    for format in ["step", "stl"] {
        shell.workspace_msg(&format!("exportformat:{format}"));
        shell.settle();
        assert!(shell.shows_text("One per part"), "{:#?}", shell.texts());
        assert!(!shell.shows_text("All inputs"), "{:#?}", shell.texts());
    }
    let title = shell
        .text_bounds("Export")
        .expect("the sheet has its title");
    assert!(
        title.y > 844.0 / 2.0,
        "the view keeps the upper half: {title:?}"
    );
}

#[test]
fn the_model_moves_over_the_export_sheet_whatever_the_sheet_behind_it_was() {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let window = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(390.0, 844.0));
    // The sketch shows as a chip, the step as a sheet folded to its title.
    for (doc, step) in [(0, Some("edit:0")), (0, Some("edit:1")), (1, None)] {
        let mut shell = ShellHarness::with_projects(&projects);
        shell.resize(window.width, window.height);
        shell.density(true);
        shell.msg("openproject:0");
        shell.msg(&format!("opendoc:{doc}"));
        rest(&mut shell);
        if let Some(step) = step {
            shell.workspace_msg(step);
            rest(&mut shell);
        }
        shell.msg("sheet:collapse");
        shell.workspace_msg("export");
        rest(&mut shell);
        let title = shell
            .text_bounds("Export")
            .expect("the sheet has its title");
        let camera = shell.camera().expect("the view has a camera");
        for corner in [[-40.0, -25.0], [40.0, -25.0], [-40.0, 25.0], [40.0, 25.0]] {
            let at = camera
                .world_to_screen([corner[0], corner[1], 0.0], window)
                .expect("the plate lies in front of the camera");
            assert!(at.y < title.y, "{doc} {step:?}: {at:?} {title:?}");
        }
    }
}

/// The shell showing document `doc` of a saved project at `size`: the Part of a plate, or the
/// Assembly placing it twice.
fn opened(doc: usize, size: iced::Size) -> ShellHarness {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(size.width, size.height);
    shell.msg("openproject:0");
    shell.msg(&format!("opendoc:{doc}"));
    rest(&mut shell);
    shell
}

fn rest(shell: &mut ShellHarness) {
    for _ in 0..3 {
        shell.comes_to_rest();
        shell.settle();
    }
}

#[test]
fn clicks_on_the_page_pick_parts_and_leave_the_rest_of_it_alone() {
    let size = iced::Size::new(1440.0, 900.0);
    let window = iced::Rectangle::with_size(size);
    // On the plate's top, clear of its holes.
    let plate = |shell: &ShellHarness| {
        let camera = shell.camera().expect("the view has a camera");
        camera
            .world_to_screen([-35.0, -20.0, 8.0], window)
            .expect("the plate lies in front of the camera")
    };
    let mut part = opened(0, size);
    part.click_text("Extrude 1");
    // A press on Export itself takes the keys from the tree.
    part.workspace_msg("export");
    rest(&mut part);
    part.click_at(plate(&part));
    part.click_text("Sketch 1");
    part.click_text("Fillet");
    assert!(part.shows_text("Format") && !part.shows_text("Edges"));
    part.click_text("Cancel");
    // Enter opens the selected row.
    part.key("Enter");
    let open = part.dump();
    assert!(
        open.iter()
            .any(|line| line.contains("draft: Some((\"Extrude 1\"")),
        "{open:#?}"
    );

    let mut assembly = opened(1, size);
    assembly.click_text("Export");
    rest(&mut assembly);
    assert!(assembly.shows_text("All 2 parts"));
    assembly.click_view(plate(&assembly));
    assert!(assembly.shows_text("Pick parts") || !assembly.shows_text("All 2 parts"));
    assert!(
        assembly.shows_text("Export 1 file"),
        "{:#?}",
        assembly.texts()
    );
}

#[test]
fn the_eye_of_a_row_leaves_its_part_out_and_a_double_click_picks_it_once() {
    let mut shell = opened(1, iced::Size::new(1440.0, 900.0));
    shell.click_text("Export");
    rest(&mut shell);
    let row = shell
        .text_bounds("Untitled 1 (2)")
        .expect("the panel lists it")
        .center();
    shell.click_at(iced::Point::new(282.0, row.y));
    assert!(
        shell.shows_text("Add 1 hidden part"),
        "{:#?}",
        shell.texts()
    );
    assert!(!shell.shows_text("All 2 parts"));
    shell.double_click_text("Untitled 1 (2)");
    assert!(shell.shows_text("All 2 parts"), "{:#?}", shell.texts());
}

#[test]
fn a_phone_opens_the_parts_panel_over_the_dialog() {
    let mut shell = opened(1, iced::Size::new(390.0, 844.0));
    shell.density(true);
    shell.workspace_msg("export");
    rest(&mut shell);
    let title = shell
        .text_bounds("Export")
        .expect("the sheet has its title");
    // The button of the panels rests on the sheet's edge.
    shell.click_at(iced::Point::new(34.0, title.y - 56.0));
    assert!(shell.panels_shown());
    shell.click_text("Untitled 1 (2)");
    assert!(shell.panels_shown(), "the row keeps the panels open");
    assert!(!shell.shows_text("All 2 parts"), "{:#?}", shell.texts());
    shell.click_text("+ Insert");
    shell.key("Escape");
    assert!(!shell.panels_shown() && shell.shows_text("Export 1 file"));
}

/// A saved assembly placing a part twice, opened while its builds are held back.
fn opened_while_it_builds() -> ShellHarness {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    shell.hold_first_builds();
    shell.msg("opendoc:1");
    shell
}

#[test]
fn export_of_an_assembly_says_its_first_model_builds() {
    let mut shell = opened_while_it_builds();
    assert_eq!(shell.export_tip(), Some("The model is building"));
    assert_eq!(shell.found_tools("Export"), [("Export".into(), false)]);
    shell.workspace_msg("export");
    assert!(!shell.shows_text("Cancel"), "{:#?}", shell.texts());

    shell.land_builds();
    assert_eq!(shell.export_tip(), None);
    assert!(!shell.shows_text("Cancel"), "a press while it built waits");
    shell.workspace_msg("export");
    assert!(shell.shows_text("All 2 parts"), "{:#?}", shell.texts());
}

#[test]
fn export_of_an_assembly_says_its_first_placed_part_builds() {
    let mut shell = opened_while_it_builds();
    shell.land_builds();
    shell.msg("newassembly");
    shell.land_builds();
    assert_eq!(shell.export_tip(), Some("Insert a part first"));
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
    assert_eq!(shell.export_tip(), Some("The model is building"));
    shell.land_builds();
    assert_eq!(shell.export_tip(), None);
}

/// A pipe that holds an export into it until it is read, at the latest when this is dropped. Made
/// after the harness, whose end waits for the export, it lets a failed test end.
#[cfg(unix)]
struct Pipe(PathBuf);

#[cfg(unix)]
impl Pipe {
    fn new(folder: &Folder) -> Self {
        Self::named(folder, "pipe.stl")
    }

    fn named(folder: &Folder, name: &str) -> Self {
        let pipe = folder.file(name);
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        Self(pipe)
    }
}

#[cfg(unix)]
impl Drop for Pipe {
    fn drop(&mut self) {
        written_until_the_end(&self.0);
    }
}

/// What every export into `pipe` writes until none runs.
#[cfg(unix)]
fn written_until_the_end(pipe: &Path) -> Vec<u8> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let mut pipe = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(pipe)
        .unwrap();
    let mut written = Vec::new();
    while workspace_kit::export::running() {
        // Nothing is there yet while the export still meshes.
        let _ = pipe.read_to_end(&mut written);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let _ = pipe.read_to_end(&mut written);
    written
}

#[cfg(unix)]
#[test]
fn a_running_export_says_so_and_cancel_stops_it_and_leaves_the_dialog_open() {
    let folder = Folder::new();
    let mut part = boxes(3);
    let pipe = Pipe::new(&folder);
    part.msg("export");
    part.msg("exportpart:0");
    part.msg(&format!("export:stl:{}", pipe.0.display()));
    let says_so = |part: &mut WorkspaceHarness| {
        (0..60).any(|s| {
            let line = format!("Exporting pipe.stl, body 2 of 2, {s} s");
            part.ui_text(&line).is_some()
        })
    };
    let start = std::time::Instant::now();
    while !says_so(&mut part) {
        assert!(start.elapsed().as_secs() < 60, "the dialog never says so");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    part.click_world([10.0, 5.0, 10.0]);
    part.msg("part:0");
    click(&mut part, "STL");
    assert!(part.ui_text("2 of 3 parts").is_some(), "takes no choice");
    assert!(part.ui_text("Rendering and 3D art").is_none());
    let second = folder.file("second.stl");
    part.msg(&format!("export:stl:{}", second.display()));
    click(&mut part, "Cancel");
    let writes = "Writes Untitled 1.stl, its 2 parts in one mesh.";
    assert!(part.ui_text(writes).is_some());
    assert!(part.ui_text("2 of 3 parts").is_some() && !says_so(&mut part));

    assert!(written_until_the_end(&pipe.0).is_empty());
    part.finish_export();
    assert!(part.has_dialog());
    assert!(part.take_notices().is_empty());
    assert!(!second.exists(), "one export at a time");
    save(&mut part, &second);
    assert_eq!(shells(&second), [SECOND, THIRD]);
}

#[cfg(unix)]
#[test]
fn a_running_dxf_export_says_so_and_cancel_stops_it() {
    let folder = Folder::new();
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 10.0);
    part.msg("finish");
    part.msg("escape");
    part.msg("row:0");
    let pipe = Pipe::new(&folder);
    part.msg("export");
    part.msg(&format!("export:dxf:{}", pipe.0.display()));
    let start = std::time::Instant::now();
    while !(0..60).any(|s| {
        let line = format!("Exporting pipe.stl, {s} s");
        part.ui_text(&line).is_some()
    }) {
        assert!(start.elapsed().as_secs() < 60, "the dialog never says so");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    click(&mut part, "DXF");
    assert!(part.ui_text("Laser cutting and 2D drawings").is_none());
    click(&mut part, "Cancel");
    let writes = "Writes Untitled 1 Sketch 1.dxf in millimeters at full size.";
    assert!(part.ui_text(writes).is_some());
    assert!(written_until_the_end(&pipe.0).is_empty());
    part.finish_export();
    assert!(part.has_dialog() && part.take_notices().is_empty());
}

#[cfg(unix)]
#[test]
fn an_export_writes_the_parts_of_its_start_though_an_undo_took_them() {
    let folder = Folder::new();
    let mut part = boxes(1);
    let pipe = Pipe::new(&folder);
    part.msg("export");
    part.msg(&format!("export:stl:{}", pipe.0.display()));
    part.msg("undo");
    assert!(part.has_dialog(), "it still shows the export");
    let copy = folder.file("copy.stl");
    std::fs::write(&copy, std::fs::read(&pipe.0).unwrap()).unwrap();
    part.finish_export();
    assert_eq!(shells(&copy), [FIRST]);
    assert!(!part.has_dialog());
    let notice = part.take_notices().pop();
    assert_eq!(notice.as_deref(), Some("Exported pipe.stl"));
}

/// The shell showing an Assembly in the first tab.
#[cfg(unix)]
fn assembly_tab() -> ShellHarness {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    shell
}

/// Starts to export the tab on screen into `pipe` and waits for the notice to take over.
#[cfg(unix)]
fn export_into(shell: &mut ShellHarness, pipe: &Pipe) {
    shell.workspace_msg(&format!("export:stl:{}", pipe.0.display()));
    let start = std::time::Instant::now();
    while running_line(shell).is_none() || shell.shows_text("Cancel") {
        assert!(start.elapsed().as_secs() < 60, "no notice shows");
        std::thread::sleep(std::time::Duration::from_millis(5));
        shell.poll();
    }
}

/// What the page says of the export that runs.
#[cfg(unix)]
fn running_line(shell: &ShellHarness) -> Option<String> {
    // A line that was cut reads as it shows first, then whole.
    let mut texts = shell.texts().into_iter();
    texts.rfind(|text| text.starts_with("Exporting "))
}

/// The STL file `pipe` takes, copied into `folder` to read it more than once.
#[cfg(unix)]
fn copied(pipe: &Pipe, folder: &Folder) -> PathBuf {
    let copy = folder.file("copy.stl");
    std::fs::write(&copy, std::fs::read(&pipe.0).unwrap()).unwrap();
    copy
}

#[cfg(unix)]
const STOPPED: &str = "The export of pipe.stl stopped. No file was written.";

#[cfg(unix)]
#[test]
fn a_long_export_leaves_its_dialog_and_writes_the_model_of_its_start() {
    let folder = Folder::new();
    let mut shell = assembly_tab();
    let before = folder.file("before.stl");
    shell.workspace_msg(&format!("export:stl:{}", before.display()));
    shell.finish_export();
    let pipe = Pipe::new(&folder);
    shell.workspace_msg("export");
    assert!(shell.shows_text("Cancel"));
    export_into(&mut shell, &pipe);

    // The page takes edits again.
    let assembly = shell.tab_data().unwrap();
    let view = shell.project_view().unwrap();
    let data = view.open_data_by_id::<assembly_module::AssemblyModule>(assembly);
    let instances = data.unwrap().persistent.instances().to_vec();
    shell.change_assembly(
        assembly,
        assembly_module::assembly::AssemblyTransaction::RemoveInstance(instances[1].id),
    );
    shell.settle();
    assert!(running_line(&shell).is_some(), "it goes on beside the edit");

    let copy = copied(&pipe, &folder);
    shell.finish_export();
    assert!(shell.shows_text("Exported pipe.stl"));
    let bytes = |file: &Path| std::fs::read(file).unwrap();
    assert!(
        bytes(&copy) == bytes(&before),
        "it holds the model of its start"
    );
    let after = folder.file("after.stl");
    shell.workspace_msg(&format!("export:stl:{}", after.display()));
    shell.finish_export();
    assert!(
        bytes(&after) != bytes(&before),
        "the edit changed the model"
    );
}

#[cfg(unix)]
#[test]
fn stop_ends_the_export_without_a_file() {
    let folder = Folder::new();
    let mut shell = assembly_tab();
    let pipe = Pipe::new(&folder);
    export_into(&mut shell, &pipe);
    shell.click_text("Stop");
    assert!(running_line(&shell).is_none());
    assert!(shell.shows_text(STOPPED));
    assert!(written_until_the_end(&pipe.0).is_empty());
    assert_eq!(folder.names(), ["pipe.stl"]);
}

#[cfg(unix)]
#[test]
fn a_second_export_is_refused_until_the_first_ended() {
    let folder = Folder::new();
    let mut shell = assembly_tab();
    let pipe = Pipe::new(&folder);
    export_into(&mut shell, &pipe);
    let second = folder.file("second.stl");
    let busy = "pipe.stl is still being exported. Export again once it is done.";
    shell.workspace_msg("export");
    assert!(shell.shows_text(busy));
    shell.workspace_msg(&format!("export:stl:{}", second.display()));
    shell.settle();
    assert!(shell.shows_text("Cancel") && !second.exists());
    shell.workspace_msg("cancel");
    // Another tab says the same.
    shell.msg("home");
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    shell.workspace_msg("export");
    assert!(shell.shows_text(busy));

    copied(&pipe, &folder);
    shell.finish_export();
    assert!(!shell.shows_text(busy));
    shell.workspace_msg(&format!("export:stl:{}", second.display()));
    shell.finish_export();
    assert!(!shells(&second).is_empty());
}

#[cfg(unix)]
#[test]
fn an_export_goes_on_after_its_tab_closed_and_the_projects_page_shows_it() {
    let folder = Folder::new();
    let mut shell = assembly_tab();
    let pipe = Pipe::new(&folder);
    shell.workspace_msg(&format!("export:stl:{}", pipe.0.display()));
    shell.msg("closetab:1");
    assert_eq!(shell.tab_kind(), None);
    let start = std::time::Instant::now();
    while running_line(&shell).is_none() {
        assert!(start.elapsed().as_secs() < 60, "no notice shows");
        std::thread::sleep(std::time::Duration::from_millis(5));
        shell.poll();
    }
    assert!(shell.shows_text("Stop"));
    assert!(!shells(&copied(&pipe, &folder)).is_empty());
    shell.finish_export();
    assert!(shell.shows_text("Exported pipe.stl"));
}

#[cfg(unix)]
#[test]
fn a_long_export_that_fails_says_why_on_the_page_in_view() {
    let folder = Folder::new();
    // The Axle of the example, whose triangles don't fit into a pipe nobody reads.
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    let pipe = Pipe::new(&folder);
    export_into(&mut shell, &pipe);
    shell.msg("home");
    drop(std::fs::File::open(&pipe.0).unwrap());
    shell.finish_export();
    let banner = shell.file_banner().map(str::to_owned);
    assert!(
        banner.is_some_and(|text| text.starts_with("Export failed. Writing the file failed: ")),
        "{:?}",
        shell.texts()
    );
    assert!(running_line(&shell).is_none());
}

#[cfg(unix)]
#[test]
fn closing_the_window_asks_while_an_export_runs() {
    let folder = Folder::new();
    let mut shell = assembly_tab();
    assert!(shell.closes_window(), "nothing runs");
    let pipe = Pipe::new(&folder);
    let question = "pipe.stl is still being exported. Closing Hinagata now stops the export. It writes no file, and a file it would replace stays as it is.";
    // An export its dialog still shows counts too.
    shell.workspace_msg(&format!("export:stl:{}", pipe.0.display()));
    assert!(!shell.closes_window() && shell.shows_text(question));
    shell.click_text("Keep open");
    assert!(!shell.shows_text(question));
    assert!(!shell.closes_window());
    shell.key("Escape");
    assert!(!shell.shows_text(question));
    shell.msg("home");
    assert!(!shell.closes_window() && shell.shows_text(question));
    assert!(shell.closes_window(), "asking to close again closes");

    assert!(!shell.closes_window());
    copied(&pipe, &folder);
    shell.finish_export();
    assert!(!shell.shows_text(question), "nothing is left to ask");
    assert!(shell.closes_window());
}

#[cfg(unix)]
#[test]
fn a_long_file_name_leaves_stop_its_room() {
    let folder = Folder::new();
    let mut shell = assembly_tab();
    let name = "Desk lamp left arm with both springs 2026-12-16 10-38.stl";
    let pipe = Pipe::named(&folder, name);
    export_into(&mut shell, &pipe);
    // The second it shows can change between the two reads.
    let line = |shell: &ShellHarness| loop {
        let line = running_line(shell).unwrap();
        assert!(line.starts_with(&format!("Exporting {name}, ")), "{line}");
        if let Some(bounds) = shell.text_bounds(&line) {
            break bounds;
        }
    };
    let (whole, stop) = (line(&shell), shell.text_bounds("Stop").unwrap());
    for page in ["", "home"] {
        shell.resize(390.0, 844.0);
        if !page.is_empty() {
            shell.msg(page);
        }
        let (cut, narrow) = (line(&shell), shell.text_bounds("Stop").unwrap());
        assert_eq!(narrow.width, stop.width);
        assert!(cut.width < whole.width && cut.x >= 16.0, "{cut:?}");
        assert!(cut.x + cut.width + 12.0 <= narrow.x, "{cut:?} {narrow:?}");
        assert!(narrow.x + narrow.width <= 390.0 - 16.0, "{narrow:?}");
        assert_eq!(cut.height, whole.height, "one line");
    }
    shell.click_text("Stop");
    assert!(running_line(&shell).is_none());
}

#[cfg(unix)]
#[test]
fn the_question_before_closing_keeps_every_key_from_the_page_behind_it() {
    const HELD: Option<&str> = Some(if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    });
    let folder = Folder::new();
    let mut shell = assembly_tab();
    let pipe = Pipe::new(&folder);
    export_into(&mut shell, &pipe);
    let asks = |shell: &ShellHarness| shell.shows_text("Export running");
    for (key, held) in [
        ("w", HELD),
        ("Tab", Some("ctrl")),
        ("s", None),
        ("Delete", None),
    ] {
        assert!(asks(&shell) || !shell.closes_window());
        assert!(!shell.window_key(key, held));
        assert!(
            asks(&shell) && shell.tab_kind() == Some("Assembly"),
            "{key}"
        );
    }
    assert!(!shell.window_key("Escape", None) && !asks(&shell));

    shell.msg("settings");
    assert!(!shell.closes_window() && asks(&shell));
    assert!(!shell.window_key("Escape", None) && !asks(&shell));
    assert!(shell.shows_text("App settings"));
    shell.window_key("Escape", None);

    // A document selected on the Projects page.
    shell.msg("home");
    shell.click_text("Untitled 1");
    assert!(!shell.closes_window());
    shell.window_key("Delete", None);
    assert_eq!(shell.delete_question(), None);
    assert!(shell.window_key("Enter", None), "Enter closes the window");
    assert_eq!(shell.tab_kind(), None, "and opens nothing");
    // Without the question it opens the document.
    assert!(!asks(&shell) && !shell.window_key("Enter", None));
    assert_eq!(shell.tab_kind(), Some("Part"));
}

#[cfg(unix)]
#[test]
fn an_export_goes_on_when_history_ends_and_when_its_project_is_deleted() {
    let folder = Folder::new();
    let mut shell = assembly_tab();
    shell.msg("history");
    shell.settle();
    let pipe = Pipe::new(&folder);
    shell.workspace_msg(&format!("export:stl:{}", pipe.0.display()));
    shell.msg("present");
    let copy = copied(&pipe, &folder);
    assert!(!shells(&copy).is_empty());
    shell.finish_export();
    assert!(shell.shows_text("Exported pipe.stl"));

    shell.workspace_msg(&format!("export:stl:{}", pipe.0.display()));
    shell.msg("home");
    shell.msg("nav:0");
    shell.msg("delproject:0");
    shell.msg("confirmdelproject");
    assert!(shell.project_view().is_none() || shell.tab_kind().is_none());
    assert!(!shells(&copied(&pipe, &folder)).is_empty());
    shell.finish_export();
    assert!(shell.shows_text("Exported pipe.stl"));
}

#[cfg(unix)]
#[test]
fn an_export_of_several_files_names_them_and_a_question_of_it_holds_up_no_other() {
    let folder = Folder::new();
    let to = folder.0.file_name().unwrap().to_string_lossy().into_owned();
    let mut shell = assembly_tab();
    let each = format!("export:stl:{}", folder.0.display());
    shell.workspace_msg("export");
    shell.workspace_msg("exportfiles:each");
    shell.workspace_msg(&each);
    let busy = format!("files are still being exported to {to}.");
    if !shell.closes_window() {
        let texts = shell.texts();
        // The export can end before its question is read.
        assert!(
            texts.iter().any(|text| text.contains(&busy)) || !workspace_kit::export::running(),
            "{texts:?}"
        );
        shell.window_key("Escape", None);
    }
    shell.finish_export();
    let files = folder.names();
    assert!(files.len() > 1, "{files:?}");

    // The folder has them now, and the tab goes before its dialog can ask.
    shell.workspace_msg("export");
    shell.workspace_msg("exportfiles:each");
    shell.workspace_msg(&each);
    shell.msg("newdoc");
    shell.finish_export();
    let one = folder.file("one.stl");
    shell.msg("tab:1");
    assert!(shell.shows_text("Replace"));
    shell.msg("tab:2");
    shell.msg("home");
    shell.msg("opendoc:0");
    shell.settle();
    shell.workspace_msg(&format!("export:stl:{}", one.display()));
    shell.finish_export();
    assert!(!shells(&one).is_empty());
}

#[cfg(unix)]
#[test]
fn quitting_with_an_export_leaves_the_folder_as_it_was() {
    let folder = Folder::new();
    let mut shell = assembly_tab();
    let pipe = Pipe::new(&folder);
    export_into(&mut shell, &pipe);
    assert!(!shell.closes_window() && shell.closes_window());
    // The app goes with its window.
    shell.restart();
    assert!(written_until_the_end(&pipe.0).is_empty());
    assert_eq!(folder.names(), ["pipe.stl"]);
}

#[cfg(unix)]
#[test]
fn an_export_goes_on_when_the_placement_edited_in_place_is_removed() {
    let folder = Folder::new();
    let mut shell = assembly_tab();
    let view = shell.project_view().unwrap();
    let assembly = shell.tab_data().unwrap();
    let data = view.open_data_by_id::<assembly_module::AssemblyModule>(assembly);
    let second = data.unwrap().persistent.instances()[1].id;
    shell.workspace_msg("partinplace:1");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    let pipe = Pipe::new(&folder);
    shell.workspace_msg(&format!("export:stl:{}", pipe.0.display()));
    // As another person's change or a merge does.
    shell.change_assembly(
        assembly,
        assembly_module::assembly::AssemblyTransaction::RemoveInstance(second),
    );
    shell.settle();
    assert_eq!(
        shell.notice().as_deref(),
        Some("Untitled 1 (2) was removed, so editing in place ended.")
    );
    assert!(!shells(&copied(&pipe, &folder)).is_empty());
    shell.finish_export();
    assert!(shell.shows_text("Exported pipe.stl"));
}

#[cfg(unix)]
#[test]
fn an_export_that_ends_while_another_tab_shows_says_so_there() {
    let folder = Folder::new();
    let mut shell = assembly_tab();
    let pipe = Pipe::new(&folder);
    shell.workspace_msg(&format!("export:stl:{}", pipe.0.display()));
    shell.msg("newdoc");
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert!(std::fs::read(&pipe.0).unwrap().len() > 84);
    shell.finish_export();
    assert!(shell.shows_text("Exported pipe.stl"));
}
