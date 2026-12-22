//! The Export dialog of a Part and an Assembly with several parts, and the files it writes.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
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
    click(&mut part, "One file per part");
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
    click(&mut part, "OBJ");
    assert!(part.ui_text(note).is_some());
    click(&mut part, "Part 2");
    part.msg(&format!("export:obj:{}", folder.file("two.obj").display()));
    assert_eq!(objects("two.obj"), ["Part_1", "Part_3"]);

    part.msg("export");
    part.msg("exportfiles:each");
    part.msg(&format!("export:obj:{}", folder.0.display()));
    assert_eq!(
        folder.names(),
        ["Part 1.obj", "Part 2.obj", "Part 3.obj", "two.obj"]
    );
    assert_eq!(objects("Part 3.obj"), ["Part_3"]);
}

#[test]
fn the_selected_part_starts_checked_and_a_press_on_a_row_checks_another() {
    let folder = Folder::new();
    let mut part = boxes(3);
    part.msg("part:1");
    part.msg("export");
    assert!(part.ui_text("Parts, 1 of 3").is_some());
    assert!(part.ui_text("Writes Part 2.step.").is_some());

    click(&mut part, "Part 3");
    save(&mut part, &folder.file("two.stl"));

    assert_eq!(shells(&folder.file("two.stl")), [SECOND, THIRD]);
}

#[test]
fn the_part_of_a_face_picked_in_the_view_starts_checked() {
    let folder = Folder::new();
    let mut part = boxes(3);
    part.click_world([70.0, 5.0, 10.0]);
    part.msg("export");
    save(&mut part, &folder.file("picked.stl"));
    assert_eq!(shells(&folder.file("picked.stl")), [THIRD]);
}

#[test]
fn a_hidden_part_starts_unchecked_and_exports_once_checked() {
    let folder = Folder::new();
    let mut part = boxes(3);
    part.msg("parthide:0");
    part.msg("export");
    assert!(part.ui_text("Parts, 2 of 3").is_some());
    assert!(part.ui_text("hidden").is_some());
    save(&mut part, &folder.file("shown.stl"));
    assert_eq!(shells(&folder.file("shown.stl")), [SECOND, THIRD]);

    part.msg("export");
    click(&mut part, "All");
    save(&mut part, &folder.file("all.stl"));
    assert_eq!(shells(&folder.file("all.stl")), [FIRST, SECOND, THIRD]);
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
    assert!(part.ui_text("Parts, 0 of 2").is_some());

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
    assert!(assembly.ui_text("Parts, 0 of 2").is_some());
}

#[test]
fn export_is_greyed_while_no_part_is_checked() {
    let mut part = boxes(2);
    part.msg("export");
    click(&mut part, "None");
    assert!(part.ui_text("Check at least one part to export.").is_some());
    // The title reads Export too, so the footer's button is found from the one beside it.
    let cancel = part.ui_text("Cancel").unwrap().center();
    part.ui_click(iced::Point::new(cancel.x + 180.0, cancel.y));
    assert!(part.has_dialog(), "Export took no press");
    part.ui_click(cancel);
    assert!(!part.has_dialog());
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
    part.msg("export");
    part.msg("exportfiles:each");
    click(&mut part, "Part 1");
    let missing = folder.file("missing");
    save(&mut part, &missing);

    let error = std::fs::write(missing.join("Part 2.stl"), "").unwrap_err();
    let failed = format!("Export failed. Writing the file failed: {error}");
    assert!(part.ui_text("Parts, 2 of 3").is_some());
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
    assert!(part.ui_text("Parts, 2 of 2").is_some());
    assert!(part.ui_text("Part 3").is_none());
    assert!(part.ui_text(ROLLED_BACK).is_some());
    save(&mut part, &folder.file("shown.stl"));
    assert_eq!(shells(&folder.file("shown.stl")), [FIRST, SECOND]);

    let step = folder.file("shown.step");
    part.msg(&format!("export:step:{}", step.display()));
    let step = std::fs::read_to_string(step).unwrap();
    assert_eq!(step.matches("MANIFOLD_SOLID_BREP(").count(), 2);

    let mut one = boxes_rolled_back_to(1);
    one.msg("export");
    assert!(one.ui_text("Save as").is_none(), "one part lists none");
    assert!(one.ui_text(ROLLED_BACK).is_some());

    let mut none = boxes_rolled_back_to(0);
    assert_eq!(none.export_tip(), Some("Make a body first"));
    none.msg("menu:5");
    click(&mut none, "Roll to end");
    none.msg("export");
    assert!(none.ui_text("Parts, 3 of 3").is_some());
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
fn an_undone_part_leaves_the_list_and_one_part_lists_none() {
    let folder = Folder::new();
    let mut part = boxes(2);
    part.msg("export");
    part.msg("exportfiles:each");
    assert!(part.ui_text("Save as").is_some());
    // The extrude of the second box.
    part.msg("undo");
    assert!(part.ui_text("Save as").is_none());
    assert!(part.ui_text("Part 1").is_none());

    save(&mut part, &folder.file("lone.stl"));
    assert_eq!(shells(&folder.file("lone.stl")), [FIRST]);
}

#[test]
fn a_hovered_row_highlights_its_part_until_the_dialog_closes() {
    let mut part = boxes(2);
    part.msg("export");
    let row = part.ui_text("Part 2").unwrap().center();
    part.ui_move(row);
    let hovered = |part: &WorkspaceHarness| part.view_state().inbox.hovered_body.clone();
    let modeling_module::body::PartId::Body(second) = part.view_state().outbox.parts[1].0.clone();
    assert_eq!(hovered(&part), Some(second));
    part.ui_key("Escape");
    assert_eq!(hovered(&part), None);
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

    let bytes = std::fs::read(&file).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("'Box 3'") && !text.contains("'Assembly'"));
    let solids = occara::step::read(&bytes).unwrap().solids;
    assert_eq!(solids.len(), 1);
    let least = solids[0].shape.bounding_box().unwrap().0;
    assert!((least[0] - 80.0).abs() < 1e-6, "{least:?}");
}

#[test]
fn the_instance_of_a_picked_face_starts_checked_and_a_hovered_row_outlines_its_own() {
    let mut assembly = three_placed_boxes();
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
    let outlined = |assembly: &WorkspaceHarness| assembly.view_state().inbox.outlined_parts.clone();
    assert!(outlined(&assembly).is_empty());
    let row = assembly.ui_text("Box 3").unwrap().center();
    assembly.ui_move(row);
    assert_eq!(outlined(&assembly), [instances[2]]);
}

#[test]
fn an_assembly_writes_a_file_per_instance_where_it_is_placed() {
    let folder = Folder::new();
    let mut assembly = three_placed_boxes();
    // Accept leaves the inserted instance selected.
    assembly.msg("export");
    assert!(assembly.ui_text("Parts, 1 of 3").is_some());
    assembly.msg("escape");
    assembly.msg("escape");
    assembly.msg("export");
    assert!(assembly.ui_text("Parts, 3 of 3").is_some());
    click(&mut assembly, "Box 2");
    assembly.msg("exportfiles:each");
    save(&mut assembly, &folder.0);

    assert_eq!(folder.names(), ["Box 3.stl", "Box.stl"]);
    assert_eq!(shells(&folder.file("Box.stl")), [FIRST]);
    assert_eq!(shells(&folder.file("Box 3.stl")), [[80, 0, 0]]);
}

#[test]
fn a_low_window_keeps_what_export_writes_over_the_footer() {
    let mut shell = cadara_lib::harness::ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("tool:rect");
    shell.click_at(iced::Point::new(750.0, 450.0));
    shell.click_at(iced::Point::new(830.0, 520.0));
    shell.workspace_msg("finish");
    shell.workspace_msg("add:extrude");
    shell.workspace_msg("value:10");
    shell.workspace_msg("accept");
    shell.msg("newassembly");
    for x in [0, 100, 200] {
        shell.workspace_msg("insertsrc:0");
        shell.workspace_msg(&format!("value:x={x}"));
        shell.workspace_msg("accept");
    }
    shell.key("Escape");
    // The shell does not wait for builds, and the dialog stays closed until the assembly is built.
    let deadline = std::time::Instant::now() + std::time::Duration::from_mins(2);
    while !shell.shows_text("Parts, 3 of 3") {
        assert!(
            std::time::Instant::now() < deadline,
            "the dialog never listed the instances: {:#?}",
            shell.texts()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        shell.workspace_msg("export");
    }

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
