//! What the dialogs that write files say those will lack, since a step of a part fails or a STEP file
//! it imports was damaged (`docs/specs/export.md`).
#![cfg(debug_driver)]

#[path = "common/gift.rs"]
mod gift;

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use gift::{assert_shows, open_a_part_of, PLATE};
use occara::geom::{Direction, Point};
use occara::shape::{Compound, Shape};
use occara::step::{Content, Product, IDENTITY};

const RODS: [(&str, f64, f64); 3] = [
    ("Slab", 9.125, 0.0),
    ("Pin", 2.375, 60.0),
    ("Lid", 4.625, 80.0),
];
const DAMAGED: &str = "Damaged in gift.step, so missing from the exported file: Pin. Replace gift.step with a repaired file to get them.";

/// A STEP file of three rods, whose Pin has a number no shape can have.
fn with_a_damaged_pin() -> String {
    let placed = RODS.map(|(name, radius, x)| {
        let axis = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
        let rod = Shape::cylinder(&axis, radius, 20.0).unwrap();
        let mut place = IDENTITY;
        place[0][3] = x;
        let part = Product {
            name: name.into(),
            content: Content::Part(rod, None),
        };
        (place, part)
    });
    let rig = Product {
        name: "Rig".into(),
        content: Content::Assembly(placed.to_vec()),
    };
    let file = String::from_utf8(occara::step::write(&rig).unwrap()).unwrap();
    assert!(file.contains("(2.375,"));
    file.replace("(2.375,", "(2E11,")
}

/// The part with the damaged file on screen, with nothing open.
fn imported() -> ShellHarness {
    let mut shell = gift::shell();
    open_a_part_of(&mut shell, &with_a_damaged_pin());
    shell.driver_msg("cancel");
    shell.settle();
    shell
}

fn add_box(part: &mut WorkspaceHarness, x: f64, height: &str) {
    for msg in ["add:sketch", "plane:xy", "tool:rect"] {
        part.msg(msg);
    }
    part.click_sketch(x, 0.0);
    part.click_sketch(x + 20.0, 10.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

/// A box, and `failing` others whose height is 0, which no Extrude can make.
fn part_with(failing: u32) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:thick=8");
    add_box(&mut part, 0.0, "8");
    for n in 1..=failing {
        add_box(&mut part, 30.0 * f64::from(n), "thick");
    }
    part.msg("editparamvalue:thick");
    part.msg("paramexpr:0");
    part.msg("paramcommit");
    part
}

fn gaps(part: &WorkspaceHarness) -> Vec<String> {
    let lines = part.dump().into_iter();
    lines
        .filter_map(|l| l.strip_prefix("debug dump export gap: ").map(str::to_owned))
        .collect()
}

#[test]
fn export_and_print_name_a_failing_step_of_a_part() {
    let mut part = part_with(1);
    assert_eq!(gaps(&part), Vec::<String>::new(), "no dialog is open");
    for dialog in ["export", "print"] {
        part.msg(dialog);
        let said = gaps(&part);
        assert_eq!(said.len(), 1, "{said:?}");
        let start = "Extrude 2 fails, so what it does will be missing from the file. ";
        assert!(said[0].starts_with(start), "{said:?}");
        assert!(part.ui_text(&said[0]).is_some(), "{dialog} shows it");
        part.msg("cancel");
    }
}

#[test]
fn a_part_that_builds_names_nothing() {
    let mut part = part_with(0);
    part.msg("export");
    assert_eq!(gaps(&part), Vec::<String>::new());
}

#[test]
fn many_failing_steps_leave_room_for_the_dialog() {
    let mut part = part_with(5);
    part.msg("export");
    let said = gaps(&part);
    assert_eq!(said.len(), 4, "{said:?}");
    assert_eq!(said[3], "And 2 more, see the marked steps in Design.");
}

#[test]
fn a_dxf_of_a_sketch_lacks_nothing_and_one_of_a_face_names_the_failing_step() {
    let mut part = part_with(1);
    part.msg("menu:0");
    let entry = part.ui_text("Export DXF…").expect("the menu has it");
    part.ui_click(entry.center());
    assert!(part.ui_text("Sketch 1, 20 x 10 mm").is_some());
    assert_eq!(gaps(&part), Vec::<String>::new());
    part.msg("cancel");
    part.msg("escape");
    part.msg("view:iso");
    part.msg("fit");
    part.click_world([10.0, 5.0, 8.0]);
    part.msg("export");
    part.msg("exportformat:dxf");
    assert_eq!(gaps(&part).len(), 1, "{:?}", gaps(&part));
}

#[test]
fn export_and_print_name_the_damaged_parts_of_an_imported_file() {
    let mut shell = imported();
    for dialog in ["export", "print"] {
        shell.driver_msg(dialog);
        shell.settle();
        assert_shows(&shell, DAMAGED);
        shell.driver_msg("cancel");
        shell.settle();
    }
}

#[test]
fn a_part_with_a_whole_file_names_nothing() {
    let mut shell = gift::shell();
    open_a_part_of(&mut shell, PLATE);
    shell.driver_msg("cancel");
    shell.driver_msg("export");
    shell.settle();
    assert_shows(&shell, "Export 1 file");
    let texts = shell.texts();
    let missing = texts.iter().find(|text| text.contains("missing"));
    assert_eq!(missing, None);
}

#[test]
fn an_assembly_names_the_damaged_parts_of_a_file_its_part_imports() {
    let mut shell = imported();
    shell.msg("newassembly");
    shell.driver_msg("insertsrc:0");
    shell.driver_msg("accept");
    shell.settle();
    for dialog in ["export", "print"] {
        shell.driver_msg(dialog);
        shell.settle();
        assert_shows(&shell, DAMAGED);
        shell.driver_msg("cancel");
        shell.settle();
    }
}

/// Each part of an imported Assembly has a step of its own, which knows only the bodies of that part.
#[test]
fn an_imported_assembly_names_the_part_that_lacks_one_of_its_bodies() {
    let rod = |radius: f64, x: f64| {
        let axis = Point::new(x, 0.0, 0.0).plane_axis_with(&Direction::z());
        Shape::cylinder(&axis, radius, 20.0).unwrap()
    };
    let pair = Compound::builder()
        .add(&rod(9.125, 0.0))
        .add(&rod(2.375, 60.0))
        .build();
    let parts = [("Pair", pair), ("Lid", rod(4.625, 100.0))].map(|(name, shape)| {
        let part = Product {
            name: name.into(),
            content: Content::Part(shape, None),
        };
        (IDENTITY, part)
    });
    let rig = Product {
        name: "Rig".into(),
        content: Content::Assembly(parts.to_vec()),
    };
    let file = String::from_utf8(occara::step::write(&rig).unwrap()).unwrap();
    assert!(file.contains("(62.375,"));
    let mut shell = gift::shell();
    shell.msg("newproject:Personal");
    let folder = shell.projects_dir().with_extension("files");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("rig.step");
    std::fs::write(&path, file.replace("(62.375,", "(2E11,")).unwrap();
    shell.import_step(&path);
    shell.settle();
    shell.msg("stepimport:accept");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell.driver_msg("export");
    shell.settle();
    assert_shows(&shell, "Damaged in rig.step, so missing from the exported file: Pair (1 of 2 bodies). Replace rig.step with a repaired file to get them.");
}

#[test]
fn a_drawing_names_the_damaged_parts_of_a_file_its_view_shows() {
    let mut shell = imported();
    shell.msg("newdrawing");
    shell.settle_drawn();
    shell.driver_msg("export");
    shell.settle();
    assert_shows(&shell, DAMAGED);
}

#[test]
fn a_drawing_names_no_damaged_parts_of_a_part_its_view_leaves_out() {
    let mut shell = imported();
    shell.msg("newdoc");
    for msg in ["add:sketch", "plane:xy", "tool:rect"] {
        shell.driver_msg(msg);
        shell.settle_page();
    }
    for (x, y) in [(0.0, 0.0), (40.0, 25.0)] {
        let at = shell.sketch_on_screen(x, y);
        shell.click_view(at);
        shell.settle_page();
    }
    for msg in ["accept", "add:extrude", "accept"] {
        shell.driver_msg(msg);
        shell.settle_page();
    }
    shell.msg("newassembly");
    for source in ["insertsrc:0", "insertsrc:1"] {
        shell.driver_msg(source);
        shell.driver_msg("accept");
        shell.settle();
    }
    shell.msg("newdrawing");
    shell.settle_drawn();
    let mut says = |leave_out: &str| {
        for msg in ["editview:0", "viewpart:all", leave_out, "accept", "export"] {
            shell.driver_msg(msg);
            shell.settle_drawn();
        }
        assert_shows(&shell, "Export");
        let said = shell.shows_text(DAMAGED);
        shell.driver_msg("cancel");
        said
    };
    assert_eq!([says("viewpart:0"), says("viewpart:1")], [false, true]);
}
