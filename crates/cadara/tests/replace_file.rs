//! `Replace file…` in the dialog of an Import step: it says what the new file does to the part
//! before anything is saved, and Accept and Undo take the file and its names together.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use modeling_module::operation::import::Import;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use occara::geom::{Direction, Point, Vector};
use occara::shape::{AddableToWire, Edge, Shape, Wire};
use occara::step::{Content, Product, IDENTITY};
use project::AttachmentId;
use std::path::PathBuf;

/// A block of 40 by 20 by 5 mm.
fn slab() -> Shape {
    let corners = [(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)];
    let at = |n: usize| Point::new(corners[n % 4].0, corners[n % 4].1, 0.0);
    let edges: Vec<Edge> = (0..4)
        .map(|n| Edge::line(&at(n), &at(n + 1)).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    let outline = Wire::new(&edges).unwrap().face().unwrap();
    outline.extrude(&Vector::new(0.0, 0.0, 5.0)).unwrap()
}

fn drilled() -> Shape {
    let axis = Point::new(20.0, 10.0, -5.0).plane_axis_with(&Direction::z());
    let drill = Shape::cylinder(&axis, 2.0, 20.0).unwrap();
    slab().subtract(&drill).unwrap()
}

fn part(name: &str, shape: Shape) -> Product {
    Product {
        name: name.into(),
        content: Content::Part(shape, None),
    }
}

fn together(parts: Vec<Product>) -> Product {
    let parts = parts.into_iter().map(|part| (IDENTITY, part)).collect();
    Product {
        name: "Rig".into(),
        content: Content::Assembly(parts),
    }
}

struct Files(PathBuf);

impl Files {
    fn new(shell: &ShellHarness) -> Self {
        let folder = shell.projects_dir().with_extension("files");
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn write(&self, name: &str, product: &Product) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, occara::step::write(product).unwrap()).unwrap();
        path
    }
}

/// A tab with a Part that imports the slab, its Import dialog open.
fn dialog_of_a_slab() -> (ShellHarness, Files) {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    let files = Files::new(&shell);
    shell.import_step(&files.write("slab.step", &part("Slab", slab())));
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    shell.driver_msg("edit:0");
    (shell, files)
}

fn replace_with(shell: &mut ShellHarness, file: &std::path::Path) {
    shell.driver_msg(&format!("replacefile:{}", file.display()));
    shell.settle();
}

/// The first step of the tab on screen, its name and its import.
fn import(shell: &ShellHarness) -> (String, Import) {
    let view = shell.project_view().unwrap();
    let data = shell.tab_data().unwrap();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let step = &part.persistent.steps()[0];
    let ModelingOperation::Import(import) = &step.operation else {
        panic!("the first step is no import");
    };
    (step.name.clone(), import.clone())
}

fn assert_shows(shell: &ShellHarness, texts: &[&str]) {
    for text in texts {
        assert!(shell.shows_text(text), "{text}: {:#?}", shell.texts());
    }
}

#[test]
fn a_new_file_is_saved_with_accept_and_taken_back_with_one_undo() {
    let (mut shell, files) = dialog_of_a_slab();
    let before = import(&shell);
    assert_eq!(before.0, "slab.step");
    let file = files.write("slab_b.step", &part("Slab", drilled()));
    let id = AttachmentId::of(&std::fs::read(&file).unwrap());

    replace_with(&mut shell, &file);
    assert_shows(&shell, &["was slab.step", "6 of 6 faces kept", "1 new"]);
    assert_eq!(import(&shell), before, "nothing is saved before Accept");
    assert!(shell.project_view().unwrap().attachment(id).is_none());

    shell.click_text("Accept");
    shell.settle();
    let (name, after) = import(&shell);
    assert_eq!(name, "slab_b.step", "the step follows its file");
    assert_eq!(
        (after.attachment, after.file_name.as_str()),
        (id, "slab_b.step")
    );
    assert!(shell.project_view().unwrap().attachment(id).is_some());

    shell.driver_msg("undo");
    shell.settle();
    assert_eq!(import(&shell), before);
    shell.driver_msg("redo");
    shell.settle();
    assert_eq!(import(&shell), (name, after));
}

#[test]
fn cancel_undo_and_a_bad_file_keep_the_file_the_step_has() {
    let (mut shell, files) = dialog_of_a_slab();
    let before = import(&shell);
    let file = files.write("slab_b.step", &part("Slab", drilled()));

    replace_with(&mut shell, &file);
    shell.driver_msg("undo");
    assert!(
        !shell.shows_text("was slab.step"),
        "Undo drops the new file"
    );
    assert_shows(&shell, &["Accept"]);

    let notes = files.0.join("notes.step");
    std::fs::write(&notes, b"no STEP file").unwrap();
    replace_with(&mut shell, &notes);
    assert_shows(
        &shell,
        &["notes.step can't be used. The imported file is not a readable STEP or STL file."],
    );

    replace_with(&mut shell, &file);
    shell.key("Escape");
    assert_shows(&shell, &["was slab.step"]);
    shell.click_text("Cancel");
    shell.settle();
    assert_eq!(import(&shell), before);
    assert!(!shell.shows_text("Replace file\u{2026}"));
}

#[test]
fn a_file_without_the_part_asks_which_one_takes_its_place() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    let files = Files::new(&shell);
    let rig = |names: [&str; 2]| {
        let far = |shape: Shape| {
            let moved = occara::geom::Transformation::translation(&Vector::new(0.0, 0.0, 50.0));
            shape.transform_op(&moved).shape().unwrap()
        };
        together(vec![part(names[0], slab()), part(names[1], far(slab()))])
    };
    shell.import_step(&files.write("rig.step", &rig(["Slab", "Lid"])));
    shell.settle();
    shell.msg("stepimport:assembly");
    shell.msg("stepimport:accept");
    shell.settle();
    // Lid, Rig and Slab, by name.
    shell.msg("opendoc:2");
    shell.settle();
    shell.driver_msg("edit:0");

    replace_with(
        &mut shell,
        &files.write("rig_b.step", &rig(["Plate", "Lid"])),
    );
    assert_shows(
        &shell,
        &["rig_b.step has no part of this name. Pick the one that takes its place."],
    );
    shell.click_text("Accept");
    assert_eq!(import(&shell).1.file_name, "rig.step", "Accept waits");

    shell.driver_msg("replacepart:0");
    shell.settle();
    assert_shows(&shell, &["Plate", "6 of 6 faces kept"]);
    shell.click_text("Accept");
    shell.settle();
    let (_, import) = import(&shell);
    assert_eq!(import.part.unwrap().product, "Plate");
}

/// A rig of a slab and a lid beside it, which holds a number no shape can have when `broken`.
fn slab_and_lid(files: &Files, name: &str, broken: bool) -> PathBuf {
    let lid = Shape::cylinder(
        &Point::new(80.0, 0.0, 0.0).plane_axis_with(&Direction::z()),
        7.375,
        5.0,
    );
    let path = files.write(
        name,
        &together(vec![part("Slab", slab()), part("Lid", lid.unwrap())]),
    );
    if broken {
        let file = std::fs::read_to_string(&path).unwrap();
        assert!(file.contains("(87.375,"));
        std::fs::write(&path, file.replace("(87.375,", "(1E400,")).unwrap();
    }
    path
}

const NOT_COMPARED: &str = "Damaged in the file before, so not compared: Lid. Steps and joints that use their faces or edges say so and need a new pick.";

/// The dialog of the Import step of a rig with a broken lid, as one Part or of the lid alone.
fn dialog_of_a_broken_lid(alone: bool) -> (ShellHarness, Files) {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    let files = Files::new(&shell);
    shell.import_step(&slab_and_lid(&files, "rig.step", true));
    shell.settle();
    shell.msg(if alone {
        "stepimport:assembly"
    } else {
        "stepimport:part"
    });
    shell.msg("stepimport:accept");
    shell.settle();
    if alone {
        // Lid, Rig and Slab, by name.
        shell.msg("opendoc:0");
        shell.settle();
    }
    assert_eq!(shell.tab_kind(), Some("Part"));
    shell.driver_msg("edit:0");
    (shell, files)
}

#[test]
fn a_repaired_file_takes_the_place_of_one_with_a_damaged_part() {
    for (alone, faces) in [(true, "3 new"), (false, "6 of 6 faces kept")] {
        let (mut shell, files) = dialog_of_a_broken_lid(alone);
        let repaired = slab_and_lid(&files, "rig_b.step", false);
        replace_with(&mut shell, &repaired);
        assert_shows(&shell, &["was rig.step", faces, NOT_COMPARED]);
        assert!(!shell.shows_text("Nothing lies where it lay. The file may use another origin."));
        shell.click_text("Accept");
        shell.settle_drawn();
        assert_eq!(import(&shell).1.file_name, "rig_b.step", "alone: {alone}");
        assert!(!shell.drawn_mesh().unwrap().mesh.indices.is_empty());
    }
}

#[test]
fn a_new_file_with_the_part_still_damaged_is_refused_for_what_is_wrong_with_it() {
    let (mut shell, files) = dialog_of_a_broken_lid(true);
    let same = slab_and_lid(&files, "rig_b.step", true);
    let mut text = std::fs::read_to_string(&same).unwrap();
    text.push('\n');
    std::fs::write(&same, text).unwrap();
    replace_with(&mut shell, &same);
    assert_shows(
        &shell,
        &["rig_b.step can't be used. Nothing can be imported, as a number in the shape is broken or beyond 100,000 km. Move it closer to the origin or export the file again in the program it comes from."],
    );
    shell.click_text("Accept");
    assert_eq!(import(&shell).1.file_name, "rig.step");
}

/// Parts that two placements together move beyond what the kernel works with, though each of them
/// and the parts themselves are fine.
fn far_parts(parts: &[&str]) -> Product {
    let mut far = IDENTITY;
    far[0][3] = 6e10;
    let parts = parts.iter().map(|name| (far, part(name, slab())));
    let inner = Product {
        name: "Inner".into(),
        content: Content::Assembly(parts.collect()),
    };
    Product {
        name: "Far".into(),
        content: Content::Assembly(vec![(far, inner)]),
    }
}

const NOTHING: &str = "Nothing can be imported, as a number in the shape is broken or beyond 100,000 km. Move it closer to the origin or export the file again in the program it comes from.";

#[test]
fn a_new_file_that_leaves_nothing_is_refused() {
    let (mut shell, files) = dialog_of_a_slab();
    replace_with(&mut shell, &files.write("far.step", &far_parts(&["Slab"])));
    assert_shows(&shell, &[&format!("far.step can't be used. {NOTHING}")]);
    shell.click_text("Accept");
    assert_eq!(import(&shell).1.file_name, "slab.step");
}

#[test]
fn a_file_with_nothing_for_one_part_comes_in_as_an_assembly_alone() {
    for parts in [&["Plate", "Cover"][..], &["Plate"]] {
        let mut shell = ShellHarness::new();
        shell.resize(1440.0, 900.0);
        shell.msg("newproject:Personal");
        let files = Files::new(&shell);
        let far = files.write("far.step", &far_parts(parts));
        shell.import_step(&far);
        shell.settle();
        shell.msg("stepimport:part");
        shell.msg("stepimport:accept");
        shell.settle();
        assert_eq!(shell.tab_kind(), Some("Assembly"), "{parts:?}");
    }
}

#[test]
fn a_part_takes_no_file_that_has_nothing_for_it() {
    let (mut shell, files) = dialog_of_a_slab();
    shell.workspace_msg("cancel");
    shell.import_into(&files.write("far.step", &far_parts(&["Plate", "Cover"])));
    shell.settle();
    assert_eq!(
        shell.file_banner(),
        Some(&*format!("Importing far.step failed. {NOTHING}"))
    );
}
