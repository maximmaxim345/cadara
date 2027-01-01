//! The Print dialog of a Part and an Assembly, the file it makes and the program that gets it.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use std::path::PathBuf;

/// The least and the greatest corner of a body in the file, in whole millimetres.
type Extent = [[i32; 3]; 2];

/// The project folder of the harness, which the file of a print goes into.
fn project() -> PathBuf {
    PathBuf::from(std::env::var("CADARA_PROJECTS_DIR").unwrap()).join("Project")
}

/// The objects of the printed `file` with their corners.
fn objects(file: &std::path::Path) -> Vec<(String, Vec<[f64; 3]>)> {
    let bytes = std::fs::read(file).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut model = String::new();
    let mut file = archive.by_name("3D/3dmodel.model").unwrap();
    std::io::Read::read_to_string(&mut file, &mut model).unwrap();
    assert!(model.contains("unit=\"millimeter\""));
    let value = |text: &str, key: &str| -> String {
        let rest = text.split_once(&format!("{key}=\"")).unwrap().1;
        rest.split('"').next().unwrap().to_owned()
    };
    let objects = model.split("<object ").skip(1);
    objects
        .map(|object| {
            let corners = object.split("<vertex ").skip(1);
            let corners = corners
                .map(|vertex| ["x", "y", "z"].map(|key| value(vertex, key).parse().unwrap()));
            (value(object, "name"), corners.collect())
        })
        .collect()
}

/// The objects of the printed file `name`, sorted by where they stand.
fn printed(name: &str) -> Vec<(String, Extent)> {
    let objects = objects(&project().join("prints").join(name)).into_iter();
    let mut objects: Vec<_> = objects
        .map(|(name, corners)| {
            let mut extent = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
            for corner in corners {
                for (axis, at) in corner.into_iter().enumerate() {
                    extent[0][axis] = extent[0][axis].min(at);
                    extent[1][axis] = extent[1][axis].max(at);
                }
            }
            (name, extent.map(|corner| corner.map(|v| v.round() as i32)))
        })
        .collect();
    objects.sort_by_key(|(_, extent)| *extent);
    objects
}

fn add_box(part: &mut WorkspaceHarness, x: f64, [width, depth, height]: [f64; 3]) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(x, 0.0);
    part.click_sketch(x + width, depth);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

/// A part document with `parts` boxes of 20 x 10 x 10 mm in a row, 30 mm apart along X.
fn boxes(parts: u32) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for n in 0..parts {
        add_box(&mut part, 30.0 * f64::from(n), [20.0, 10.0, 10.0]);
    }
    part
}

fn click(workspace: &mut WorkspaceHarness, text: &str) {
    let at = workspace
        .ui_text(text)
        .unwrap_or_else(|| panic!("the page shows no text {text}"))
        .center();
    workspace.ui_click(at);
}

/// The size a dumped body lies with.
fn size(workspace: &WorkspaceHarness, body: &str) -> String {
    let lines = workspace.dump();
    let start = format!("debug dump print body: {body:?} ");
    let line = lines.iter().find(|line| line.starts_with(&start));
    let line = line.unwrap_or_else(|| panic!("no body {body} in {lines:?}"));
    let rest = line.split_once("size=").unwrap().1;
    rest.split_once(" at=").unwrap().0.to_owned()
}

fn warnings(workspace: &WorkspaceHarness) -> Vec<String> {
    let lines = workspace.dump().into_iter();
    lines
        .filter_map(|line| {
            line.strip_prefix("debug dump print warning: ")
                .map(str::to_owned)
        })
        .collect()
}

/// Puts down the first face that has body 0 lie `size` large.
fn put_down(workspace: &mut WorkspaceHarness, body: &str, wanted: &str) {
    let found = (0..12).any(|face| {
        workspace.msg(&format!("printface:0:{face}"));
        size(workspace, body) == wanted
    });
    assert!(found, "no side of {body} lies {wanted}");
}

/// A program that writes down which file it got, in place of a slicer.
#[cfg(unix)]
struct Slicer {
    program: PathBuf,
    got: PathBuf,
}

#[cfg(unix)]
impl Slicer {
    fn new(name: &str, end: &str) -> Self {
        Self::within(&project(), name, end)
    }

    fn within(folder: &std::path::Path, name: &str, end: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let program = folder.join(name);
        let got = folder.join(format!("{name}.got"));
        let script = format!(
            "#!/bin/sh\nprintf '%s' \"$1\" > '{}'\n{end}\n",
            got.display()
        );
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { program, got }
    }

    /// The file it was started with.
    fn got(&self) -> String {
        let start = std::time::Instant::now();
        loop {
            match std::fs::read_to_string(&self.got) {
                Ok(got) if !got.is_empty() => return got,
                _ => assert!(start.elapsed().as_secs() < 10, "it was never started"),
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[cfg(unix)]
#[test]
fn a_print_lays_the_parts_side_by_side_and_opens_the_file_in_the_chosen_slicer() {
    let mut part = boxes(2);
    let model = part.view().clone();
    let slicer = Slicer::new("My Slicer", "sleep 1");
    part.msg("print");
    assert!(part
        .ui_text("Opens Untitled 1.3mf in your slicer.")
        .is_some());
    part.msg(&format!("printslicer:{}", slicer.program.display()));
    assert!(part.ui_text("My Slicer").is_some());
    part.msg("printsize:height:200");
    click(&mut part, "Open in slicer");
    part.finish_export();

    let file = project().join("prints/Untitled 1.3mf");
    assert_eq!(slicer.got(), file.display().to_string());
    assert_eq!(part.take_notices(), ["Opened Untitled 1.3mf in My Slicer."]);
    assert!(!part.has_dialog());
    // 20 + 5 + 20 mm in the middle of 220 x 220 mm.
    assert_eq!(
        printed("Untitled 1.3mf"),
        [
            ("Part 1".into(), [[88, 105, 0], [108, 115, 10]]),
            ("Part 2".into(), [[113, 105, 0], [133, 115, 10]]),
        ]
    );
    assert!(
        std::sync::Arc::ptr_eq(&model, part.view()),
        "nothing in the project changed"
    );
    part.msg("print");
    let printer = "debug dump print: printer=220 x 220 x 200 ";
    assert!(part.dump().iter().any(|line| line.starts_with(printer)));
}

#[test]
fn a_long_name_of_a_slicer_stays_on_one_line() {
    let mut part = boxes(1);
    part.msg("print");
    part.msg(
        "printslicer:/opt/PrusaSlicer-2.8.1+linux-x64-newer-distros-GTK3-202409181416.AppImage",
    );
    let named = |part: &mut WorkspaceHarness| {
        let texts = part.ui_texts().into_iter();
        let named = texts.filter(|(text, _)| text.starts_with("PrusaSlicer"));
        let mut named: Vec<_> = named.map(|(_, at)| at).collect();
        // A shortened text is told in full and as drawn.
        named.dedup();
        named
    };
    let closed = named(&mut part);
    part.msg("printslicers");
    let open = named(&mut part);
    assert_eq!((closed.len(), open.len()), (1, 2), "{open:?}");
    for name in open {
        assert!(name.height <= closed[0].height + 1.0, "{name:?}");
        assert!(name.width > 100.0, "{name:?}");
    }
}

#[cfg(unix)]
#[test]
fn the_file_opens_in_the_systems_program_unless_it_has_none() {
    let mut part = boxes(1);
    part.msg("print");
    click(&mut part, "Open in slicer");
    part.finish_export();
    let file = project().join("prints/Untitled 1.3mf");
    let none = format!(
        "No program for 3MF files was found. A slicer gets the parts ready for your 3D printer. \
         Install one, then choose it under Slicer. The file is {}.",
        file.display()
    );
    assert!(part.has_dialog() && part.ui_text(&none).is_some());
    assert!(file.exists(), "opening it was tried");

    let system = Slicer::new("system", "");
    part.msg(&format!("printsystem:{}", system.program.display()));
    click(&mut part, "Open in slicer");
    part.finish_export();
    assert!(system.got().ends_with("prints/Untitled 1.3mf"));
    assert_eq!(
        part.take_notices(),
        ["Opened Untitled 1.3mf in your slicer."]
    );
}

#[cfg(unix)]
#[test]
fn a_slicer_that_does_not_start_is_named_with_the_place_of_the_file() {
    let mut part = boxes(1);
    let file = project().join("prints/Untitled 1.3mf");
    part.msg("print");
    part.msg("printslicer:/nowhere/OldSlicer");
    click(&mut part, "Open in slicer");
    part.finish_export();
    let missing = format!(
        "OldSlicer could not be started: No such file or directory (os error 2). The file is {}.",
        file.display()
    );
    assert!(part.has_dialog() && part.ui_text(&missing).is_some());

    let fails = Slicer::new("Fails", "exit 3");
    part.msg(&format!("printslicer:{}", fails.program.display()));
    click(&mut part, "Open in slicer");
    part.finish_export();
    let ended = format!(
        "Fails ended at once with an error. The file is {}.",
        file.display()
    );
    assert!(part.ui_text(&ended).is_some());
    assert!(file.exists() && part.take_notices().is_empty());

    click(&mut part, "Fails");
    click(&mut part, "System default");
    assert!(part.ui_text("Fails").is_none() && part.ui_text("System default").is_some());
    // It stays in the list, one press away.
    click(&mut part, "System default");
    click(&mut part, "Fails");
    assert!(part.ui_text("System default").is_none() && part.ui_text("Fails").is_some());
    assert!(part.ui_text("Opens Untitled 1.3mf in Fails.").is_some());
}

#[test]
fn the_size_fields_show_only_for_a_printer_of_another_size() {
    let mut part = boxes(1);
    part.msg("print");
    assert!(part
        .ui_text("Lays parts flat on the plate of your 3D printer.")
        .is_some());
    assert!(part.ui_text("220 x 220 x 250 mm").is_some() && part.ui_text("Width").is_none());
    click(&mut part, "220 x 220 x 250 mm");
    click(&mut part, "Custom size");
    for shown in ["Custom size", "Width", "Depth", "Height"] {
        assert!(part.ui_text(shown).is_some(), "{shown}");
    }
    assert!(part.ui_text("Prusa MK4").is_none(), "the list closed");
    // Typing a size of the list takes no field away, a dialog opened later names it.
    part.msg("printsize:width:256");
    part.msg("printsize:depth:256");
    part.msg("printsize:height:256");
    assert!(part.ui_text("Height").is_some());
    part.msg("escape");
    part.msg("print");
    assert!(part.ui_text("256 x 256 x 256 mm").is_some() && part.ui_text("Height").is_none());

    // Esc closes the list and not the dialog.
    part.msg("printsizes");
    assert!(part.ui_text("Prusa MK4").is_some());
    part.msg("escape");
    assert!(part.has_dialog() && part.ui_text("Prusa MK4").is_none());

    part.msg("printsize:width:123");
    part.msg("escape");
    part.msg("print");
    assert!(part.ui_text("Custom size").is_some() && part.ui_text("Width").is_some());
}

#[cfg(unix)]
#[test]
fn cancel_stops_a_print_before_the_slicer_starts() {
    let mut part = boxes(1);
    let slicer = Slicer::new("Slicer", "");
    let prints = project().join("prints");
    std::fs::create_dir(&prints).unwrap();
    let pipe = prints.join("Untitled 1.3mf");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    part.msg("print");
    part.msg(&format!("printslicer:{}", slicer.program.display()));
    click(&mut part, "Open in slicer");
    let start = std::time::Instant::now();
    while !(0..60).any(|s| {
        part.ui_text(&format!("Exporting Untitled 1.3mf, {s} s"))
            .is_some()
    }) {
        assert!(start.elapsed().as_secs() < 60, "the dialog never says so");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    click(&mut part, "Cancel");
    let _ = std::fs::read(&pipe);
    part.finish_export();
    assert!(part.has_dialog());
    assert!(!slicer.got.exists() && part.take_notices().is_empty());
}

#[test]
fn a_face_put_down_turns_its_part_until_lay_flat() {
    let mut part = boxes(2);
    part.msg("print");
    assert!(part.ui_text("Lay flat").is_none());
    assert_eq!(size(&part, "Part 1"), "20 x 10 x 10");
    put_down(&mut part, "Part 1", "10 x 10 x 20");
    assert_eq!(size(&part, "Part 2"), "20 x 10 x 10");

    // The side stays while the part is not picked.
    part.msg("part:0");
    part.msg("part:0");
    assert_eq!(size(&part, "Part 1"), "10 x 10 x 20");
    click(&mut part, "Lay flat");
    assert_eq!(size(&part, "Part 1"), "20 x 10 x 10");
    assert!(part.ui_text("Lay flat").is_none());
}

#[test]
fn lay_flat_comes_without_moving_the_rows_below() {
    for (width, height, touch) in [(1440.0, 900.0, false), (390.0, 844.0, true)] {
        let mut part = boxes(2);
        part.resize(width, height, touch);
        part.msg("print");
        let rows = |part: &mut WorkspaceHarness| {
            ["Printer", "Cancel"].map(|row| part.ui_text(row).unwrap_or_else(|| panic!("{row}")))
        };
        let before = rows(&mut part);
        put_down(&mut part, "Part 1", "10 x 10 x 20");
        assert!(part.ui_text("Lay flat").is_some(), "at {width}");
        assert_eq!(rows(&mut part), before, "at {width}");
    }
}

#[test]
fn a_nut_lies_flat_with_its_printable_thread_upright() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("snap:off");
    part.msg("tool:polygon");
    // 16 mm across the flats.
    part.click_sketch(0.0, 0.0);
    part.click_sketch(16.0 / 3.0_f64.sqrt(), 0.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:8");
    part.msg("accept");
    part.msg("add:hole");
    part.msg("value:diameter=8.5");
    part.click_world([0.0, 0.0, 8.0]);
    part.msg("accept");
    part.msg("add:thread");
    part.click_world([-3.005, 3.005, 7.3]);
    part.msg("tsize:m10");
    part.msg("accept");
    assert!(!part.has_dialog(), "{:#?}", part.dump());
    part.msg("print");
    let size = size(&part, "Part 1");
    assert!(size.ends_with(" x 8"), "{size}");
}

/// Models a bar through a block, which no pull takes apart, and a box beside them.
fn add_held(part: &mut WorkspaceHarness) {
    add_body(part, [0.0, 0.0], [20.0, 20.0], 10);
    add_body(part, [5.0, 5.0], [15.0, 15.0], 30);
    add_body(part, [40.0, 0.0], [50.0, 10.0], 5);
}

/// Models a box as a body of its own.
fn add_body(part: &mut WorkspaceHarness, from: [f64; 2], to: [f64; 2], height: u32) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("snap:off");
    part.msg("tool:rect");
    part.click_sketch(from[0], from[1]);
    part.click_sketch(to[0], to[1]);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("emode:newbody");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

/// The piece of others that hold the dumped `body`, if any.
fn held_in(workspace: &WorkspaceHarness, body: &str) -> Option<String> {
    let lines = workspace.dump();
    let start = format!("debug dump print body: {body:?} ");
    let line = lines.iter().find(|line| line.starts_with(&start)).unwrap();
    let piece = line.split_once(" in=\"")?.1;
    Some(piece.trim_end_matches('"').to_owned())
}

/// The names of the objects in the printed file `name`, each with its bodies, after a look at
/// where the bodies of [`add_held`] stand.
#[cfg(unix)]
fn printed_names(name: &str) -> Vec<(String, Vec<String>)> {
    let file = project().join("prints").join(name);
    let objects = common::three_mf::read(&std::fs::read(file).unwrap());
    let mut taken: Vec<Extent> = Vec::new();
    for object in &objects {
        let extents = object.bodies.iter();
        let extents: Vec<Extent> = extents
            .map(|(_, extent)| extent.map(|corner| corner.map(|v| v.round() as i32)))
            .collect();
        let [[x, y, z], _] = extents[0];
        assert_eq!(z, 0, "{} stands on the plate", object.name);
        // The bar goes through the middle of the block, as modeled.
        let around = if extents.len() == 2 {
            let block = [[x, y, 0], [x + 20, y + 20, 10]];
            let bar = [[x + 5, y + 5, 0], [x + 15, y + 15, 30]];
            assert_eq!(extents, [block, bar], "{}", object.name);
            block
        } else {
            assert_eq!(extents, [[[x, y, 0], [x + 10, y + 10, 5]]]);
            extents[0]
        };
        let apart = |[from, to]: &Extent| {
            (0..2).any(|axis| to[axis] <= around[0][axis] || from[axis] >= around[1][axis])
        };
        assert!(taken.iter().all(apart), "{} stands on another", object.name);
        taken.push(around);
    }
    objects
        .into_iter()
        .map(|object| {
            let bodies = object.bodies.into_iter().map(|(name, _)| name);
            (object.name, bodies.collect())
        })
        .collect()
}

#[test]
fn bodies_that_hold_each_other_lie_as_one_while_both_are_picked() {
    let mut part = WorkspaceHarness::part();
    add_held(&mut part);
    part.msg("print");
    part.msg("exportparts:all");
    let piece = Some("Part 1, Part 2".to_owned());
    for body in ["Part 1", "Part 2"] {
        assert_eq!(held_in(&part, body), piece);
        assert_eq!(size(&part, body), "20 x 20 x 30");
    }
    assert_eq!(held_in(&part, "Part 3"), None);
    assert_eq!(size(&part, "Part 3"), "10 x 10 x 5");

    // A side of either turns both.
    let lies = |part: &WorkspaceHarness| {
        let size = size(part, "Part 2");
        assert_eq!(self::size(part, "Part 1"), size);
        size.ends_with(" x 20")
    };
    for body in 0..2 {
        assert!(!lies(&part));
        let turned = (0..6).any(|face| {
            part.msg(&format!("printface:{body}:{face}"));
            lies(&part)
        });
        assert!(turned, "no side of body {body} turns the piece");
        click(&mut part, "Lay flat");
    }
    assert!(part.ui_text("Lay flat").is_none());

    part.msg("exportpart:1");
    assert_eq!(held_in(&part, "Part 1"), None);
    assert_eq!(size(&part, "Part 1"), "20 x 20 x 10");
    part.msg("exportpart:1");
    assert_eq!(held_in(&part, "Part 1"), piece);
}

#[test]
fn a_lid_that_snaps_into_its_box_lies_beside_it() {
    let bodies = |workspace: &WorkspaceHarness| -> Vec<String> {
        let lines = workspace.dump().into_iter();
        lines
            .filter(|line| line.starts_with("debug dump print body: "))
            .collect()
    };
    let assert_apart = |workspace: &WorkspaceHarness| {
        let bodies = bodies(workspace);
        assert_eq!(bodies.len(), 2, "{bodies:?}");
        assert!(
            !bodies.iter().any(|line| line.contains(" in=")),
            "{bodies:?}"
        );
    };
    let mut workspace = WorkspaceHarness::assembly();
    let home = workspace.data();
    workspace.create_tab(cadara_lib::workspaces::PART, "/Case");
    add_box(&mut workspace, 0.0, [80.0, 50.0, 30.0]);
    workspace.msg("view:iso");
    workspace.msg("fit");
    workspace.click_world([40.0, 25.0, 30.0]);
    workspace.msg("add:shell");
    workspace.msg("value:2");
    workspace.msg("accept");
    workspace.msg("escape");
    workspace.click_world([40.0, 1.0, 30.0]);
    workspace.msg("add:lid");
    workspace.msg("snapfit");
    // Far enough into the wall for Print to see that no pull opens it.
    workspace.msg("value:snap_size=0.8");
    workspace.msg("accept");
    workspace.msg("print");
    assert_apart(&workspace);
    assert_eq!(size(&workspace, "Part 1"), "80 x 50 x 30");
    assert_eq!(size(&workspace, "Part 2"), "80 x 50 x 6");

    workspace.show_tab_of(home);
    workspace.msg("insertsrc:1");
    workspace.msg("accept");
    workspace.msg("print");
    assert_apart(&workspace);
}

#[test]
fn a_piece_lies_apart_until_it_is_kept_together_again() {
    let mut part = WorkspaceHarness::part();
    add_held(&mut part);
    part.msg("print");
    part.msg("exportparts:all");
    assert!(part.ui_text("Kept together: Part 1, Part 2").is_some());
    click(&mut part, "Lay apart");
    assert_eq!(held_in(&part, "Part 1"), None);
    assert_eq!(size(&part, "Part 1"), "20 x 20 x 10");
    assert!(part.ui_text("Laid apart: Part 1, Part 2").is_some());

    // It stays while a body is not picked, and after the model is built again.
    part.msg("exportpart:1");
    assert!(part.ui_text("Laid apart: Part 1, Part 2").is_none());
    part.msg("exportpart:1");
    assert_eq!(held_in(&part, "Part 1"), None);
    part.msg("undo");
    part.msg("redo");
    assert_eq!(held_in(&part, "Part 1"), None);

    click(&mut part, "Keep together");
    assert_eq!(held_in(&part, "Part 1").as_deref(), Some("Part 1, Part 2"));
    assert_eq!(size(&part, "Part 1"), "20 x 20 x 30");
}

#[test]
fn the_last_choice_to_lay_a_piece_apart_counts_for_a_body_picked_later() {
    let mut part = WorkspaceHarness::part();
    add_held(&mut part);
    // A knob held by the bar, like the one of a lid.
    add_body(&mut part, [7.0, 7.0], [13.0, 13.0], 40);
    part.msg("print");
    part.msg("exportparts:all");
    let all = Some("Part 1, Part 2, Part 4".to_owned());
    assert_eq!(held_in(&part, "Part 1"), all);

    part.msg("exportpart:3");
    click(&mut part, "Lay apart");
    part.msg("exportpart:3");
    let apart = |part: &mut WorkspaceHarness| {
        assert_eq!(held_in(part, "Part 1"), None);
        let line = "Laid apart: Part 1, Part 2, Part 4";
        assert!(part.ui_text(line).is_some());
    };
    apart(&mut part);
    part.msg("undo");
    part.msg("redo");
    apart(&mut part);

    part.msg("exportpart:3");
    click(&mut part, "Keep together");
    part.msg("exportpart:3");
    assert_eq!(held_in(&part, "Part 4"), all);
}

#[test]
fn a_side_put_down_leaves_the_ones_of_other_bodies_and_the_last_one_turns_a_piece() {
    let mut part = WorkspaceHarness::part();
    add_held(&mut part);
    part.msg("print");
    part.msg("exportparts:all");
    click(&mut part, "Lay apart");
    // The first face of each body that turns it.
    let turn = |part: &mut WorkspaceHarness, body: usize, name: &str| {
        let before = size(part, name);
        let found = (0..6).find(|face| {
            part.msg(&format!("printface:{body}:{face}"));
            size(part, name) != before
        });
        (found.expect("a side turns it"), size(part, name))
    };
    for order in [[0, 1], [1, 0]] {
        let names = ["Part 1", "Part 2"];
        let first = turn(&mut part, order[0], names[order[0]]);
        let second = turn(&mut part, order[1], names[order[1]]);
        assert_eq!(size(&part, names[order[0]]), first.1, "it keeps its side");

        click(&mut part, "Keep together");
        let together = size(&part, "Part 1");
        part.msg(&format!("printface:{}:{}", order[1], second.0));
        assert_eq!(size(&part, "Part 1"), together, "the last click counts");
        click(&mut part, "Lay flat");
        part.msg(&format!("printface:{}:{}", order[1], second.0));
        assert_eq!(size(&part, "Part 1"), together);
        click(&mut part, "Lay flat");
        click(&mut part, "Lay apart");
    }
}

#[test]
fn parts_that_take_too_long_to_check_lie_apart_and_the_dialog_says_so() {
    use occara::geom::{Axis, Direction, Point, Transformation};
    use occara::shape::Shape;
    use occara::step::{Content, Product};

    let cylinder = |from: f64, radius: f64, height: f64| {
        let base = Point::new(0.0, 0.0, from).plane_axis_with(&Direction::z());
        Shape::cylinder(&base, radius, height).unwrap()
    };
    // A pin with a head at both ends, and bores in more directions than are tried.
    let mut ring = cylinder(-12.0, 14.0, 24.0)
        .subtract(&cylinder(-12.0, 4.0, 24.0))
        .unwrap();
    let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::x());
    for bore in 1..14 {
        let turn = Transformation::rotation(&axis, f64::from(bore) * std::f64::consts::PI / 14.0);
        let bore = cylinder(-30.0, 0.5, 60.0).transform_op(&turn);
        ring = ring.subtract(&bore.shape().unwrap()).unwrap();
    }
    let pin = [-15.0, 12.2]
        .into_iter()
        .fold(cylinder(-15.0, 4.0, 30.0), |pin, head| {
            pin.fuse(&cylinder(head, 8.0, 2.8)).unwrap()
        });
    let bodies = [("Ring", ring), ("Pin", pin)].map(|(name, shape)| Product {
        name: name.into(),
        content: Content::Part(shape, None),
    });
    let part = Product {
        name: "Lamp".into(),
        content: Content::Bodies {
            placed: None,
            bodies: bodies.into(),
        },
    };
    let file = occara::step::write(&part).unwrap();

    let reg = modules::registry();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let root = project::FolderPath::Root;
    let lamp = std::path::Path::new("Lamp.step");
    let file = std::sync::Arc::new(project::Attachment::new(file));
    let format = modeling_module::operation::import::FileFormat::Step;
    let length = modeling_module::expression::LengthUnit::Millimeter;
    let (document, _) =
        model_io::step_import::add_document(&view, &mut cb, &root, lamp, file, format, length)
            .unwrap();
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let document = view.documents().find(|d| d.id == document).unwrap();
    let data = *document.data().first().unwrap();
    let archive = storage::files::archive_project(
        &storage::files::serialize_project(&project, &reg).unwrap(),
        project.attachments().map(|(id, bytes)| (id, &bytes[..])),
    );
    let mut part = WorkspaceHarness::import(&archive.unwrap(), data);
    part.msg("print");
    part.msg("exportparts:all");
    assert_eq!(
        warnings(&part),
        ["Some parts could not be checked for holding each other, so they lie apart."]
    );
    assert!(!part.dump().iter().any(|line| line.contains(" in=")));
}

#[cfg(unix)]
#[test]
fn a_piece_of_bodies_is_one_object_in_the_file_for_each_placed_part() {
    let mut assembly = WorkspaceHarness::assembly();
    let home = assembly.data();
    assembly.create_tab(cadara_lib::workspaces::PART, "/Lock");
    add_held(&mut assembly);
    let slicer = Slicer::new("Slicer", "");
    let print = |workspace: &mut WorkspaceHarness| {
        workspace.msg("print");
        workspace.msg("exportparts:all");
        workspace.msg(&format!("printslicer:{}", slicer.program.display()));
        click(workspace, "Open in slicer");
        workspace.finish_export();
        let got = slicer.got();
        std::fs::remove_file(&slicer.got).unwrap();
        let name = std::path::Path::new(&got).file_name().unwrap();
        printed_names(&name.to_string_lossy())
    };
    let named = |name: &str, bodies: &[&str]| {
        let bodies = bodies.iter().map(ToString::to_string);
        (name.to_owned(), bodies.collect::<Vec<_>>())
    };
    let pair = ["Part 1", "Part 2"];
    assert_eq!(
        print(&mut assembly),
        [named("Part 1, Part 2", &pair), named("Part 3", &["Part 3"])]
    );

    assembly.show_tab_of(home);
    // One inside the other, which joins nothing between them, and on its side.
    for (x, turn) in [(0, 0), (5, 90)] {
        assembly.msg("insertsrc:1");
        assembly.msg(&format!("value:x={x}"));
        assembly.msg(&format!("value:rotate_x={turn}"));
        assembly.msg("accept");
    }
    assert_eq!(
        print(&mut assembly),
        [
            named("Lock, Part 1, Part 2", &pair),
            named("Part 3", &["Part 3"]),
            named("Lock 2, Part 1, Part 2", &pair),
            named("Part 3", &["Part 3"]),
        ]
    );
}

#[test]
fn a_click_and_a_tap_in_the_picture_put_the_face_there_down() {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, 0.0, [10.0, 10.0, 40.0]);
    part.msg("print");
    // It lies on a long side, and its short end faces the eye.
    assert_eq!(size(&part, "Part 1"), "10 x 40 x 10");
    let under = part.ui_text(UNDER_PICTURE).unwrap();
    let mut stood = 0;
    for tap in [false, true] {
        let hit = (0..30)
            .flat_map(|x| (0..20).map(move |y| (x, y)))
            .any(|(x, y)| {
                let at =
                    iced::Point::new(under.x + 10.0 * x as f32, under.y - 10.0 - 10.0 * y as f32);
                if tap {
                    part.ui_tap(at);
                } else {
                    part.ui_click(at);
                }
                size(&part, "Part 1") == "10 x 10 x 40"
            });
        stood += u32::from(hit);
        part.msg("printflat");
    }
    assert_eq!(stood, 2);
}

/// The line right under the picture.
const UNDER_PICTURE: &str = "Click a face to lay the part on it";

/// Where a press in the picture has body 0 lie `wanted`, the lowest such place, found by clicks.
fn place_to_press(part: &mut WorkspaceHarness, wanted: &str) -> iced::Point {
    let under = part.ui_text(UNDER_PICTURE).unwrap();
    let places = (0..20).flat_map(|y| (0..30).map(move |x| (x, y)));
    let mut places = places.map(|(x, y)| {
        iced::Point::new(under.x + 10.0 * x as f32, under.y - 10.0 - 10.0 * y as f32)
    });
    let found = places.find(|at| {
        part.ui_click(*at);
        size(part, "Part 1") == wanted
    });
    part.msg("printflat");
    found.unwrap()
}

#[test]
fn a_finger_in_a_scrolled_dialog_presses_what_shows_under_it() {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, 0.0, [10.0, 10.0, 40.0]);
    for n in 1..5 {
        add_box(&mut part, 30.0 * f64::from(n), [10.0, 10.0, 10.0]);
    }
    part.resize(1280.0, 900.0, false);
    part.msg("print");
    // Alone it shows large.
    for n in 2..=5 {
        part.msg(&format!("exportpart:{}", n - 1));
    }
    let end = place_to_press(&mut part, "10 x 10 x 40");
    // So low that the dialog scrolls.
    part.resize(1280.0, 480.0, false);
    let line = part
        .ui_text("Lays parts flat on the plate of your 3D printer.")
        .unwrap();
    let sizes = part.ui_text("220 x 220 x 250 mm").unwrap().center();
    let by = 150.0;
    part.ui_wheel(line.center(), -by);
    let up = |at: iced::Point| at - iced::Vector::new(0.0, by);

    part.ui_tap(up(end));
    assert_eq!(size(&part, "Part 1"), "10 x 10 x 40", "the face under it");
    part.msg("printflat");
    // The row now shows where the picture was.
    assert!(up(sizes).y < end.y + 30.0, "{sizes:?} {end:?}");
    part.ui_tap(up(sizes));
    assert!(part.ui_text("Creality K1 Max").is_some(), "the row took it");
    assert_eq!(size(&part, "Part 1"), "10 x 40 x 10", "and no face");
}

#[test]
fn a_drag_in_the_picture_turns_it_and_puts_nothing_down() {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, 0.0, [10.0, 10.0, 40.0]);
    part.msg("print");
    let end = place_to_press(&mut part, "10 x 10 x 40");
    part.ui_drag(end, end + iced::Vector::new(3.0, 1.0));
    assert_eq!(size(&part, "Part 1"), "10 x 10 x 40", "a shaky click");
    part.msg("printflat");
    // Half around, so another side shows there.
    part.ui_drag(end, end + iced::Vector::new(314.0, 0.0));
    assert_eq!(size(&part, "Part 1"), "10 x 40 x 10", "a drag");
    assert!(part.ui_text("Lay flat").is_none());
    part.ui_click(end);
    assert_eq!(size(&part, "Part 1"), "10 x 40 x 10", "it turned");
}

/// Two bodies of `corners` are one within a hundredth of a millimetre.
#[cfg(unix)]
fn same(corners: &[[f64; 3]], others: &[[f64; 3]]) -> bool {
    let near = |a: &[f64; 3], b: &[f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 0.01);
    corners.iter().all(|a| others.iter().any(|b| near(a, b)))
        && others.iter().all(|a| corners.iter().any(|b| near(a, b)))
}

#[cfg(unix)]
#[test]
fn a_printed_body_is_the_one_modeled_turned_and_not_mirrored() {
    let mut part = WorkspaceHarness::part();
    // An angle with a narrower post in its corner, which no mirror image fits on.
    add_box(&mut part, 0.0, [40.0, 10.0, 10.0]);
    add_box(&mut part, 0.0, [5.0, 4.0, 30.0]);
    let slicer = Slicer::new("Slicer", "");
    part.msg("print");
    part.msg(&format!("printslicer:{}", slicer.program.display()));
    let post = [[0.0, 0.0], [5.0, 0.0], [5.0, 4.0], [0.0, 4.0]];
    let foot = [[0.0, 0.0], [40.0, 0.0], [40.0, 10.0], [0.0, 10.0]];
    let raised = [
        [5.0, 0.0],
        [40.0, 0.0],
        [40.0, 10.0],
        [0.0, 10.0],
        [0.0, 4.0],
        [5.0, 4.0],
    ];
    let at = |z: f64| move |[x, y]: [f64; 2]| [x, y, z];
    let modeled: Vec<[f64; 3]> = (foot.map(at(0.0)).into_iter())
        .chain(raised.map(at(10.0)))
        .chain(post.map(at(30.0)))
        .collect();
    // As modeled, then turned by hand so that the face at Y = 0 or the one at Y = 10 looks down.
    type Turn = fn([f64; 3]) -> [f64; 3];
    let sides: [(&str, [f64; 2], &[Turn]); 2] = [
        ("40 x 10 x 30", [40.0, 10.0], &[|corner| corner]),
        (
            "40 x 30 x 10",
            [40.0, 30.0],
            &[|[x, y, z]| [x, 30.0 - z, y], |[x, y, z]| [x, z, 10.0 - y]],
        ),
    ];
    for (lies, [width, depth], turns) in sides {
        let files = (0..9).filter_map(|face| {
            part.msg("print");
            part.msg(&format!("printface:0:{face}"));
            let size = size(&part, "Part 1");
            if size != lies || !warnings(&part).is_empty() {
                return None;
            }
            part.msg("printopen");
            part.finish_export();
            let mut objects = objects(&project().join("prints/Untitled 1.3mf"));
            assert_eq!(objects.len(), 1);
            Some(objects.remove(0).1)
        });
        let mut files: Vec<_> = files.collect();
        for turned in turns {
            // Which end is on the left is free.
            let by_hand = [false, true].map(|half| {
                let corners = modeled.iter().map(|corner| {
                    let [mut x, mut y, z] = turned(*corner);
                    if half {
                        (x, y) = (width - x, depth - y);
                    }
                    [x + (220.0 - width) / 2.0, y + (220.0 - depth) / 2.0, z]
                });
                corners.collect::<Vec<_>>()
            });
            let tried = files.len();
            files.retain(|corners| !by_hand.iter().any(|by_hand| same(corners, by_hand)));
            assert_eq!(files.len() + 1, tried, "one face each lies {lies}");
        }
        assert!(files.is_empty(), "{lies}: {files:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_body_that_can_not_be_meshed_is_named_and_the_others_print() {
    let mut part = boxes(3);
    let slicer = Slicer::new("Slicer", "");
    part.msg("print");
    part.msg(&format!("printslicer:{}", slicer.program.display()));
    part.msg("printbreak:1");
    part.finish_export();
    let one = "Part 2 can't be meshed, so it is left out of the print.";
    assert_eq!(warnings(&part), [one]);
    assert!(part.ui_text(one).is_some());
    click(&mut part, "Open in slicer");
    part.finish_export();
    slicer.got();
    let printed = printed("Untitled 1.3mf").into_iter().map(|(name, _)| name);
    assert_eq!(printed.collect::<Vec<_>>(), ["Part 1", "Part 3"]);

    // Not picked it is none of the dialog's business, and alone it leaves nothing to print.
    part.msg("print");
    part.msg("exportpart:1");
    part.msg("printbreak:1");
    assert!(warnings(&part).is_empty());
    part.msg("exportparts:none");
    part.msg("exportpart:1");
    let nothing = "None of the picked parts can be printed.";
    assert!(part.ui_text(nothing).is_some());
    part.msg("printopen");
    part.finish_export();
    assert!(part.has_dialog() && part.take_notices().len() == 1);
    part.msg("printbreak:0");
    part.msg("exportpart:0");
    let two = "Part 1 and Part 2 can't be meshed, so they are left out of the print.";
    assert_eq!(warnings(&part), [two]);
}

#[cfg(unix)]
#[test]
fn a_folder_that_takes_no_files_sends_the_print_to_a_temporary_one() {
    let mut part = boxes(1);
    let slicer = Slicer::new("Slicer", "");
    std::fs::write(project().join("prints"), "no folder").unwrap();
    part.msg("print");
    part.msg(&format!("printslicer:{}", slicer.program.display()));
    click(&mut part, "Open in slicer");
    part.finish_export();
    let file = PathBuf::from(slicer.got());
    assert!(file.starts_with(std::env::temp_dir()), "{file:?}");
    assert_eq!(objects(&file).len(), 1);
    assert_eq!(
        part.take_notices(),
        [
            "Opened Untitled 1.3mf in Slicer. The project's folder takes no files, so it lies in \
          the system's temporary folder."
        ]
    );
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[cfg(unix)]
#[test]
fn a_file_that_can_not_be_replaced_is_named_with_what_to_do() {
    let mut part = boxes(1);
    let slicer = Slicer::new("Slicer", "");
    std::fs::create_dir_all(project().join("prints/Untitled 1.3mf")).unwrap();
    part.msg("print");
    part.msg(&format!("printslicer:{}", slicer.program.display()));
    click(&mut part, "Open in slicer");
    part.finish_export();
    let taken = "Untitled 1.3mf could not be written: Is a directory (os error 21). Close it in \
                 your slicer if it is open there, or use Export to save it elsewhere.";
    assert!(part.has_dialog() && part.ui_text(taken).is_some());
    assert!(!slicer.got.exists());
}

#[test]
fn a_size_that_can_not_be_kept_is_said_before_the_dialog_closes() {
    let mut part = boxes(1);
    part.msg("print");
    part.msg("printsize:height:200");
    // The settings can't be written where a file has the name of their folder.
    let library = storage::layout::projects_root().join(".library");
    let _ = std::fs::remove_dir_all(&library);
    std::fs::write(&library, "no folder").unwrap();
    click(&mut part, "Cancel");
    assert!(part.has_dialog(), "it says why");
    click(&mut part, "Cancel");
    assert!(!part.has_dialog());
    std::fs::remove_file(&library).unwrap();
}

#[cfg(unix)]
#[test]
fn closing_the_window_asks_nothing_once_the_slicer_has_the_file() {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    let root = storage::layout::projects_root();
    let slicer = Slicer::within(&root, "Slicer", "sleep 3");
    shell.workspace_msg("print");
    shell.settle();
    shell.workspace_msg(&format!("printsystem:{}", slicer.program.display()));
    shell.workspace_msg("printopen");
    slicer.got();
    // The slicer can write that down before the export notes that it runs.
    let watched = loop {
        let watched = workspace_kit::export::running();
        if shell.closes_window() {
            break watched;
        }
        shell.click_text("Keep open");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(watched, "it closes while the slicer can still fail");
}

#[test]
fn the_tool_says_that_it_prints_in_3d_and_is_found_by_that() {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    assert!(shell.shows_text("3D print"));
    for search in ["3d print", "print", "slicer"] {
        let found = shell.found_tools(search);
        assert_eq!(found[0], ("3D print".into(), true), "{search}: {found:?}");
    }
    let print = shell.text_bounds("3D print").unwrap();
    assert_eq!(shell.tips_at(print.center()).len(), 1);
}

#[test]
fn undo_ends_the_choice_of_a_part_it_changes() {
    let mut part = boxes(1);
    part.msg("print");
    put_down(&mut part, "Part 1", "10 x 10 x 20");
    part.msg("escape");
    part.msg("print");
    assert_eq!(
        size(&part, "Part 1"),
        "20 x 10 x 10",
        "a new dialog lays flat"
    );

    part.msg("escape");
    add_box(&mut part, 40.0, [20.0, 10.0, 10.0]);
    part.msg("print");
    put_down(&mut part, "Part 1", "10 x 10 x 20");
    part.msg("undo");
    assert_eq!(size(&part, "Part 1"), "10 x 10 x 20", "its shape stayed");
    assert!(!part.dump().iter().any(|line| line.contains("\"Part 2\"")));

    // A second box makes the body longer, and Undo takes it off again.
    part.msg("escape");
    add_box(&mut part, 10.0, [20.0, 5.0, 5.0]);
    part.msg("print");
    let changed = size(&part, "Part 1");
    assert_eq!(changed, "30 x 10 x 10", "one body now");
    put_down(&mut part, "Part 1", "10 x 10 x 30");
    part.msg("undo");
    assert_eq!(size(&part, "Part 1"), "20 x 10 x 10", "lies flat again");
    assert!(part.ui_text("Lay flat").is_none());
}

#[cfg(unix)]
#[test]
fn what_the_printer_has_no_room_for_is_said_and_still_prints() {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, 0.0, [260.0, 20.0, 10.0]);
    part.msg("print");
    let wide = "Part 1 is 260 mm wide, your printer takes 220 mm.";
    assert_eq!(warnings(&part), [wide]);
    assert!(part.ui_text(wide).is_some());
    let slicer = Slicer::new("Slicer", "");
    part.msg(&format!("printslicer:{}", slicer.program.display()));
    click(&mut part, "Open in slicer");
    part.finish_export();
    assert_eq!(
        printed("Untitled 1.3mf"),
        [("Part 1".into(), [[-20, 100, 0], [240, 120, 10]])]
    );

    // It fits a larger printer, until that is not deep enough.
    part.msg("print");
    click(&mut part, "220 x 220 x 250 mm");
    click(&mut part, "Creality K1 Max");
    assert!(warnings(&part).is_empty());
    assert!(part.ui_text("300 x 300 x 300 mm").is_some());
    part.msg("printsize:depth:15");
    assert_eq!(
        warnings(&part),
        ["Part 1 is 20 mm deep, your printer takes 15 mm."]
    );
}

#[test]
fn more_than_one_plate_takes_is_said() {
    let mut part = boxes(4);
    part.msg("print");
    part.msg("printsize:width:22");
    part.msg("printsize:depth:50");
    let crowded = "These parts need more room than one plate has. Pick fewer, or move them in \
                   your slicer.";
    assert_eq!(warnings(&part), [crowded]);
    part.msg("part:0");
    assert!(warnings(&part).is_empty());
    part.msg("exportparts:none");
    assert!(part.ui_text("Pick at least one part to print.").is_some());
}

#[test]
fn a_side_that_tips_or_does_not_touch_is_said() {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, 0.0, [40.0, 10.0, 10.0]);
    // A foot on top, narrow and at one end.
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(5.0, 10.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:30");
    part.msg("accept");
    part.msg("print");
    assert!(warnings(&part).is_empty());
    let mut said: Vec<String> = Vec::new();
    for face in 0..12 {
        part.msg(&format!("printface:0:{face}"));
        said.extend(warnings(&part));
    }
    said.sort();
    said.dedup();
    assert_eq!(
        said,
        [
            "Part 1 may tip over on this side.",
            "Something on Part 1 reaches past this face, so the face does not touch the plate."
        ]
    );
}

#[test]
fn the_printer_stays_for_the_next_document_and_a_wrong_size_changes_nothing() {
    let mut assembly = WorkspaceHarness::assembly();
    let home = assembly.data();
    assembly.create_tab(cadara_lib::workspaces::PART, "/Box");
    add_box(&mut assembly, 0.0, [20.0, 10.0, 10.0]);
    assembly.msg("print");
    for wrong in ["", "5", "2001", "wide"] {
        assembly.msg(&format!("printsize:height:{wrong}"));
        assembly.msg("printtyped");
    }
    assert!(assembly.dump()[..]
        .iter()
        .any(|line| line.starts_with("debug dump print: printer=220 x 220 x 250 ")));
    assembly.msg("printsize:height:182,5");
    assembly.msg("escape");
    assert!(!assembly.has_dialog());

    assembly.show_tab_of(home);
    for x in [0, 40] {
        assembly.msg("insertsrc:1");
        assembly.msg(&format!("value:x={x}"));
        assembly.msg("accept");
    }
    assembly.msg("print");
    assert!(assembly
        .dump()
        .iter()
        .any(|line| line.starts_with("debug dump print: printer=220 x 220 x 182.5 ")));
    let kept = workspace_kit::ui::library::load_state(&storage::layout::projects_root());
    assert!((kept.print.height - 182.5).abs() < 1e-9);
}

#[cfg(unix)]
#[test]
fn an_assembly_prints_each_placed_part_flat_wherever_it_stands() {
    let mut assembly = WorkspaceHarness::assembly();
    let home = assembly.data();
    assembly.create_tab(cadara_lib::workspaces::PART, "/Box");
    add_box(&mut assembly, 0.0, [20.0, 10.0, 10.0]);
    assembly.show_tab_of(home);
    for x in [0, 5] {
        assembly.msg("insertsrc:1");
        assembly.msg(&format!("value:x={x}"));
        assembly.msg("value:z=70");
        assembly.msg("accept");
    }
    let model = assembly.view().clone();
    assembly.msg("print");
    // The part inserted last is still selected and starts picked alone.
    assembly.msg("exportparts:all");
    let slicer = Slicer::new("Slicer", "");
    assembly.msg(&format!("printslicer:{}", slicer.program.display()));
    click(&mut assembly, "Open in slicer");
    assembly.finish_export();
    let got = slicer.got();
    let name = std::path::Path::new(&got).file_name().unwrap();
    let extents: Vec<Extent> = printed(&name.to_string_lossy())
        .into_iter()
        .map(|(_, extent)| extent)
        .collect();
    assert_eq!(
        extents,
        [
            [[88, 105, 0], [108, 115, 10]],
            [[113, 105, 0], [133, 115, 10]]
        ]
    );
    assert!(std::sync::Arc::ptr_eq(&model, assembly.view()));
}

#[test]
fn print_waits_for_a_body() {
    let part = WorkspaceHarness::part();
    assert_eq!(part.print_tip(), Some("Make a body first"));
    let assembly = WorkspaceHarness::assembly();
    assert_eq!(assembly.print_tip(), Some("Insert a part first"));
    assert_eq!(boxes(1).print_tip(), None);
}

#[test]
fn a_changed_model_prints_once_it_is_built() {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.hold_builds();
    shell.msg("opendoc:1");
    shell.settle();
    shell.land_builds();
    shell.workspace_msg("print");
    shell.settle();
    let opens = |shell: &ShellHarness| shell.texts().iter().any(|text| text.starts_with("Opens "));
    assert!(opens(&shell));
    let shown = |shell: &ShellHarness| {
        let lines = shell.dump().into_iter();
        let bodies = lines.filter(|line| line.starts_with("debug dump print body: "));
        bodies.collect::<Vec<_>>()
    };
    let before = shown(&shell);
    assert!(before.len() > 1);
    let assembly = shell.tab_data().unwrap();
    let view = shell.project_view().unwrap();
    let data = view.open_data_by_id::<assembly_module::AssemblyModule>(assembly);
    let instances = data.unwrap().persistent.instances().to_vec();
    let third = assembly_module::assembly::Instance {
        id: uuid::Uuid::new_v4(),
        number: 3,
        ..instances[0].clone()
    };
    shell.change_assembly(
        assembly,
        assembly_module::assembly::AssemblyTransaction::AddInstance(third),
    );
    assert!(shell.shows_text("The model is still building.") && !opens(&shell));
    assert_eq!(shown(&shell), before, "the last parts stay in the picture");
    shell.land_builds();
    shell.settle();
    assert!(opens(&shell) && shown(&shell).len() == before.len() + 1);
}

#[test]
fn a_placed_part_turned_under_the_open_dialog_lies_flat_again_or_on_its_chosen_side() {
    use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
    let mut assembly = WorkspaceHarness::assembly();
    let home = assembly.data();
    assembly.create_tab(cadara_lib::workspaces::PART, "/Box");
    add_box(&mut assembly, 0.0, [20.0, 10.0, 30.0]);
    assembly.show_tab_of(home);
    assembly.msg("insertsrc:1");
    assembly.msg("accept");
    let data = (assembly.view()).open_data_by_id::<assembly_module::AssemblyModule>(home);
    let id = data.unwrap().persistent.instances()[0].id;
    let turn = |assembly: &mut WorkspaceHarness, degrees| {
        let change = InstanceChange::SetPlacement(modeling_module::placement::Placement {
            rotation_deg: [degrees, 0.0, 0.0],
            ..Default::default()
        });
        assembly.change_assembly(AssemblyTransaction::EditInstance { id, change });
    };
    let height = |assembly: &WorkspaceHarness| {
        let size = size(assembly, "Box");
        size.rsplit_once(' ').unwrap().1.to_owned()
    };
    assembly.msg("print");
    assert_eq!(height(&assembly), "10");
    turn(&mut assembly, 90.0);
    assert_eq!(height(&assembly), "10");
    let stands = (0..6).any(|face| {
        assembly.msg(&format!("printface:0:{face}"));
        height(&assembly) == "30"
    });
    assert!(stands, "no side of the box has it stand");
    turn(&mut assembly, 45.0);
    assert_eq!(height(&assembly), "30");
}
