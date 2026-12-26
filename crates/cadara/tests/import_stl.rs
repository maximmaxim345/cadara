//! Importing an STL file: it names no unit, so a dialog asks for it and shows the size, and the
//! step keeps the answer.
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use model_io::mesh_export::{stl, Refinement, Triangles};
use modeling_module::expression::LengthUnit;
use modeling_module::operation::import::{FileFormat, Import};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use occara::geom::{Direction, Point};
use occara::shape::Shape;
use std::path::PathBuf;

const INCH: FileFormat = FileFormat::Stl(LengthUnit::Inch);

fn shell() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell
}

fn write(shell: &ShellHarness, name: &str, bytes: &[u8]) -> PathBuf {
    let folder = shell.projects_dir().with_extension("files");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The mesh of a pin of `height` and radius 2 around the Z axis, whose corners reach almost that far.
fn pin(height: f64) -> Triangles {
    let axis = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let pin = Shape::cylinder(&axis, 2.0, height).unwrap();
    Triangles::of(&pin, Refinement::Medium).unwrap()
}

fn assert_shows(shell: &ShellHarness, texts: &[&str]) {
    for text in texts {
        assert!(shell.shows_text(text), "{text}: {:#?}", shell.texts());
    }
}

/// The names of the steps of the Part on screen and the import of its last one.
fn steps(shell: &ShellHarness) -> (Vec<String>, Import) {
    let view = shell.project_view().unwrap();
    let part = view.open_data_by_id::<ModelingModule>(shell.tab_data().unwrap());
    let part = part.unwrap();
    let steps = part.persistent.steps();
    let ModelingOperation::Import(import) = &steps.last().unwrap().operation else {
        panic!("the last step is no import");
    };
    let names = steps.iter().map(|step| step.name.clone()).collect();
    (names, import.clone())
}

fn documents(shell: &ShellHarness) -> usize {
    shell.project_view().unwrap().documents().count()
}

#[test]
fn the_page_asks_for_the_unit_and_the_part_has_the_size_it_shows() {
    let mut shell = shell();
    let file = write(&shell, "pin.stl", &stl(&[pin(10.0)]));
    shell.import_step(&file);
    shell.settle();
    assert_eq!(documents(&shell), 0, "nothing changes before the answer");
    let made = "Makes one Part with 1 body.";
    assert_shows(&shell, &["Import pin.stl", "Size 4 x 4 x 10 mm", made]);

    shell.click_text("in");
    assert_shows(&shell, &["Size 101.5 x 101.5 x 254 mm"]);
    shell.click_top_text("Import");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    let (names, import) = steps(&shell);
    assert_eq!(names, ["pin.stl"]);
    assert_eq!(import.format, INCH);

    shell.driver_msg("edit:0");
    assert_shows(&shell, &["Unit: Inches"]);
}

#[test]
fn the_dialog_says_when_a_surface_is_left_out() {
    let mut shell = shell();
    let mut flat = pin(20.0);
    for vertex in &mut flat.vertices {
        vertex[2] = 20.0;
    }
    let file = write(&shell, "pin.stl", &stl(&[pin(10.0), flat]));
    shell.import_step(&file);
    shell.settle();
    let left_out = "Surfaces too thin for a body are left out.";
    assert_shows(&shell, &["Size 4 x 4 x 10 mm", left_out]);
}

#[test]
fn cancel_and_an_open_mesh_add_nothing() {
    let mut shell = shell();
    let file = write(&shell, "pin.stl", &stl(&[pin(10.0)]));
    shell.import_step(&file);
    shell.settle();
    shell.key("Escape");
    assert!(!shell.shows_text("Import pin.stl"));

    let mut open = pin(10.0);
    open.triangles.pop();
    let file = write(&shell, "open.stl", &stl(&[open]));
    shell.import_step(&file);
    shell.settle();
    let banner = shell.file_banner().unwrap();
    assert!(
        banner.starts_with("Importing open.stl failed. The mesh is not closed"),
        "{banner}"
    );
    assert_eq!(documents(&shell), 0);
}

#[test]
fn a_part_takes_the_file_as_a_step_with_one_undo() {
    let mut shell = shell();
    shell.import_step(&write(&shell, "pin.stl", &stl(&[pin(10.0)])));
    shell.settle();
    shell.click_top_text("Import");
    shell.settle();

    let file = write(&shell, "peg.stl", &stl(&[pin(1.0)]));
    shell.import_into(&file);
    shell.settle();
    assert_shows(&shell, &["Import peg.stl", "Adds 1 body to this Part."]);
    shell.msg("stepimport:unit=in");
    shell.key("Enter");
    shell.settle();
    let (names, import) = steps(&shell);
    assert_eq!(names, ["pin.stl", "peg.stl"]);
    assert_eq!(import.format, INCH);

    shell.driver_msg("undo");
    shell.settle();
    assert_eq!(steps(&shell).0, ["pin.stl"]);
}

#[test]
fn bodies_of_a_part_that_touch_go_out_and_come_back_as_they_were() {
    let mut shell = shell();
    let cylinder = |z: f64, height: f64| {
        let axis = Point::new(0.0, 0.0, z).plane_axis_with(&Direction::z());
        let shape = Shape::cylinder(&axis, 2.0, height).unwrap();
        Triangles::of(&shape, Refinement::Medium).unwrap()
    };
    let stack = [cylinder(0.0, 3.0), cylinder(3.0, 5.0)];
    let file = write(&shell, "stack.stl", &stl(&stack));
    shell.import_step(&file);
    shell.settle();
    assert_shows(&shell, &["Makes one Part with 2 bodies."]);
    shell.click_top_text("Import");
    shell.settle();

    let back = file.with_file_name("back.stl");
    shell.workspace_msg(&format!("export:stl:{}", back.display()));
    shell.finish_export();
    shell.import_into(&back);
    shell.settle();
    assert_shows(
        &shell,
        &["Size 4 x 4 x 8 mm", "Adds 2 bodies to this Part."],
    );
    shell.click_top_text("Import");
    shell.settle();
    assert_eq!(steps(&shell).0, ["stack.stl", "back.stl"]);
}

#[test]
fn an_assembly_takes_the_file_as_a_part_placed_once() {
    let mut shell = shell();
    shell.msg("newassembly");
    let assembly = shell.tab_data().unwrap();
    let file = write(&shell, "pin.stl", &stl(&[pin(10.0)]));
    shell.import_into(&file);
    shell.settle();
    shell.click_top_text("Import");
    shell.settle();
    assert_eq!(documents(&shell), 2);
    let view = shell.project_view().unwrap();
    let assembly = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    assert_eq!(assembly.persistent.instances().len(), 1);
}

#[test]
fn a_new_file_keeps_the_unit_of_the_one_it_replaces() {
    let mut shell = shell();
    shell.import_step(&write(&shell, "pin.stl", &stl(&[pin(10.0)])));
    shell.settle();
    shell.msg("stepimport:unit=in");
    shell.key("Enter");
    shell.settle();
    shell.driver_msg("edit:0");
    let file = write(&shell, "pin_b.stl", &stl(&[pin(12.0)]));
    shell.driver_msg(&format!("replacefile:{}", file.display()));
    shell.settle();
    assert_shows(&shell, &["was pin.stl", "Unit: Inches"]);
    shell.click_text("Accept");
    shell.settle();
    let (names, import) = steps(&shell);
    assert_eq!(names, ["pin_b.stl"]);
    assert_eq!(import.format, INCH);
}
