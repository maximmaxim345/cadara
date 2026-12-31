//! `Replace file…` of an imported Assembly: the dialog counts what stays, changes, comes and goes,
//! and Accept and Undo take all of it together.
#![cfg(debug_driver)]

use assembly_module::assembly::Instance;
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use model_io::mesh_export::{stl, Refinement, Triangles};
use model_io::step_import::add_assembly;
use modeling_module::expression::LengthUnit;
use modeling_module::operation::import::read_ahead;
use occara::geom::{Direction, Point, Vector};
use occara::shape::{AddableToWire, Edge, Shape, Wire};
use occara::step::{Content, Location, Product, ReadWatch, IDENTITY};
use project::{Attachment, AttachmentId, ChangeBuilder, FolderPath, Project};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

fn rod(x: f64, radius: f64) -> Shape {
    let axis = Point::new(x, 10.0, -5.0).plane_axis_with(&Direction::z());
    Shape::cylinder(&axis, radius, 20.0).unwrap()
}

/// A rig of parts placed at X.
fn rig(parts: Vec<(&str, Shape, f64)>) -> Product {
    let parts = parts.into_iter().map(|(name, shape, x)| {
        let mut at: Location = IDENTITY;
        at[0][3] = x;
        let part = Product {
            name: name.into(),
            content: Content::Part(shape, None),
        };
        (at, part)
    });
    Product {
        name: "Rig".into(),
        content: Content::Assembly(parts.collect()),
    }
}

fn revision_a() -> Product {
    rig(vec![
        ("Slab", slab(), 0.0),
        ("Pin", rod(0.0, 2.0), 60.0),
        ("Lid", rod(0.0, 4.0), 80.0),
    ])
}

/// The slab got a hole, the pin moved, the lid went and a cap came.
fn revision_b() -> Product {
    rig(vec![
        ("Slab", slab().subtract(&rod(20.0, 2.0)).unwrap(), 0.0),
        ("Pin", rod(0.0, 2.0), 65.0),
        ("Cap", rod(0.0, 6.0), 100.0),
    ])
}

fn write(shell: &ShellHarness, name: &str, bytes: &[u8]) -> PathBuf {
    let folder = shell.projects_dir().with_extension("files");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The rig imported as an Assembly, its tab on screen.
fn imported() -> ShellHarness {
    imported_from(&revision_a())
}

fn imported_from(product: &Product) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    let bytes = occara::step::write(product).unwrap();
    let file = write(&shell, "rig.step", &bytes);
    shell.import_step(&file);
    shell.settle();
    shell.msg("stepimport:accept");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

fn replace(shell: &mut ShellHarness, bytes: &[u8]) {
    let file = write(shell, "rig_b.step", bytes);
    shell.replace_assembly(&file);
    shell.settle();
}

fn instances(shell: &ShellHarness) -> Vec<Instance> {
    let view = shell.project_view().unwrap();
    let data = shell.tab_data().unwrap();
    let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    assembly.persistent.instances().to_vec()
}

fn x_of(shell: &ShellHarness) -> Vec<f64> {
    let instances = instances(shell).into_iter();
    instances.map(|i| i.placement.translation[0]).collect()
}

fn names(shell: &ShellHarness) -> Vec<String> {
    let view = shell.project_view().unwrap();
    let mut names: Vec<_> = view.documents().map(|d| d.name().into_owned()).collect();
    names.sort();
    names
}

fn assert_shows(shell: &ShellHarness, texts: &[&str]) {
    for text in texts {
        assert!(shell.shows_text(text), "{text}: {:#?}", shell.texts());
    }
}

#[test]
fn the_dialog_counts_the_changes_and_one_undo_takes_them_back() {
    let mut shell = imported();
    let bytes = occara::step::write(&revision_b()).unwrap();
    replace(&mut shell, &bytes);
    assert_shows(
        &shell,
        &[
            "Replace file",
            "was rig.step",
            "1 part unchanged, 1 changed, 1 new, 1 gone",
            "1 placement new, 1 moved",
            "Lid",
        ],
    );
    assert_eq!(names(&shell), ["Lid", "Pin", "Rig", "Slab"]);
    assert_eq!(
        x_of(&shell),
        [0.0, 60.0, 80.0],
        "nothing changes before Accept"
    );

    shell.click_top_text("Accept");
    shell.settle();
    assert_eq!(names(&shell), ["Cap", "Pin", "Rig", "Slab"]);
    assert_eq!(x_of(&shell), [0.0, 65.0, 100.0]);
    assert_eq!(shell.file_banner(), None);

    shell.driver_msg("undo");
    shell.settle();
    assert_eq!(names(&shell), ["Lid", "Pin", "Rig", "Slab"]);
    assert_eq!(x_of(&shell), [0.0, 60.0, 80.0]);
    shell.driver_msg("redo");
    shell.settle();
    assert_eq!(x_of(&shell), [0.0, 65.0, 100.0]);
}

#[test]
fn an_unchecked_part_stays_and_cancel_changes_nothing() {
    let mut shell = imported();
    let bytes = occara::step::write(&revision_b()).unwrap();
    replace(&mut shell, &bytes);
    shell.key("Escape");
    assert!(!shell.shows_text("Replace file"));
    assert_eq!(names(&shell), ["Lid", "Pin", "Rig", "Slab"]);

    replace(&mut shell, &bytes);
    shell.msg("stepimport:gone=0");
    shell.key("Enter");
    shell.settle();
    assert_eq!(names(&shell), ["Cap", "Lid", "Pin", "Rig", "Slab"]);
    assert_eq!(x_of(&shell), [0.0, 65.0, 80.0, 100.0]);
    assert_eq!(instances(&shell)[2].origin, None);
}

#[test]
fn a_file_that_is_no_step_file_is_refused() {
    let mut shell = imported();
    replace(&mut shell, b"no STEP file");
    assert!(!shell.shows_text("Replace file"));
    assert_eq!(
        shell.file_banner(),
        Some("rig_b.step can't be used. The imported file is not a readable STEP or STL file.")
    );
    assert_eq!(names(&shell), ["Lid", "Pin", "Rig", "Slab"]);
}

#[test]
fn a_mesh_is_refused_in_place_of_an_assembly() {
    let mut shell = imported();
    let mesh = Triangles::of(&slab(), Refinement::Low).unwrap();
    replace(&mut shell, &stl(&[mesh]));
    assert!(!shell.shows_text("Replace file"));
    assert_eq!(
        shell.file_banner(),
        Some("rig_b.step can't be used. Pick a STEP file, an STL file holds no assembly.")
    );
    assert_eq!(names(&shell), ["Lid", "Pin", "Rig", "Slab"]);
}

#[test]
fn a_change_made_while_the_dialog_is_open_is_planned_again() {
    let mut shell = imported();
    let bytes = occara::step::write(&revision_b()).unwrap();
    replace(&mut shell, &bytes);
    shell.driver_msg("undo");
    shell.settle();
    assert_shows(&shell, &["Replace file"]);
    shell.driver_msg("partdelete:2");
    shell.settle();
    assert!(
        !shell.shows_text("Lid"),
        "the lid the user removed is not listed: {:#?}",
        shell.texts()
    );
}

#[test]
fn keeping_an_assembly_that_is_gone_keeps_what_it_places() {
    let leg = |parts| Product {
        name: "Leg".into(),
        ..rig(parts)
    };
    let mut with_leg = rig(vec![("Slab", slab(), 0.0)]);
    let Content::Assembly(places) = &mut with_leg.content else {
        panic!("the rig is an assembly");
    };
    places.push((IDENTITY, leg(vec![("Foot", rod(60.0, 3.0), 0.0)])));
    let mut shell = imported_from(&with_leg);
    let without = occara::step::write(&rig(vec![
        ("Slab", slab(), 0.0),
        ("Cap", rod(0.0, 6.0), 100.0),
    ]));
    replace(&mut shell, &without.unwrap());
    assert_shows(&shell, &["Leg", "Foot"]);

    shell.click_top_text("Leg");
    shell.click_top_text("Accept");
    shell.settle();
    assert_eq!(names(&shell), ["Cap", "Foot", "Leg", "Rig", "Slab"]);
    let view = shell.project_view().unwrap();
    let leg = view.documents().find(|d| d.name() == "Leg").unwrap();
    let leg = view.open_data_by_id::<AssemblyModule>(leg.primary());
    assert_eq!(leg.unwrap().persistent.instances().len(), 1);
}

#[test]
fn the_latest_click_decides_over_what_an_assembly_places() {
    let placing = |name: &str, place: Product| Product {
        name: name.into(),
        content: Content::Assembly(vec![(IDENTITY, place)]),
    };
    let foot = Product {
        name: "Foot".into(),
        content: Content::Part(rod(60.0, 3.0), None),
    };
    let mut with_arm = rig(vec![("Slab", slab(), 0.0)]);
    let Content::Assembly(places) = &mut with_arm.content else {
        panic!("the rig is an assembly");
    };
    places.push((IDENTITY, placing("Arm", placing("Leg", foot))));
    let without = occara::step::write(&rig(vec![("Slab", slab(), 0.0)])).unwrap();
    for (clicks, left) in [
        (&["Arm"][..], &["Arm", "Foot", "Leg", "Rig", "Slab"][..]),
        (&["Arm", "Leg"], &["Arm", "Rig", "Slab"]),
        (
            &["Arm", "Leg", "Arm", "Arm", "Foot"],
            &["Arm", "Leg", "Rig", "Slab"],
        ),
    ] {
        let mut shell = imported_from(&with_arm);
        replace(&mut shell, &without);
        for name in clicks {
            shell.click_top_text(name);
            shell.settle();
        }
        shell.click_top_text("Accept");
        shell.settle();
        assert_eq!(names(&shell), left, "{clicks:?}");
    }
}

/// The rig whose slab got a file of its own that names it differently, and the slab's data.
fn with_own_slab() -> (ShellHarness, project::DataId) {
    let mut shell = imported();
    let assembly = shell.tab_data().unwrap();
    let view = shell.project_view().unwrap();
    let data = view.documents().find(|d| d.name() == "Slab").unwrap();
    let data = data.primary();
    shell.open_data(data);
    shell.settle();
    shell.driver_msg("edit:0");
    let own = occara::step::write(&Product {
        name: "Slab v2".into(),
        content: Content::Part(slab().subtract(&rod(10.0, 2.0)).unwrap(), None),
    });
    let own = write(&shell, "slab_v2.step", &own.unwrap());
    shell.driver_msg(&format!("replacefile:{}", own.display()));
    shell.settle();
    shell.driver_msg("accept");
    shell.settle();
    shell.open_data(assembly);
    shell.settle();
    (shell, data)
}

#[test]
fn a_part_that_cannot_be_compared_can_be_unchecked_again() {
    let (mut shell, _) = with_own_slab();
    shell.msg("save");
    let assembly = shell.tab_data().unwrap();
    let own = shell.projects_dir().with_extension("files");
    let own = std::fs::read(own.join("slab_v2.step")).unwrap();
    let stored = storage::layout::attachment_path(shell.projects_dir(), AttachmentId::of(&own));
    std::fs::remove_file(stored).unwrap();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.open_data(assembly);
    shell.settle();

    let bytes = occara::step::write(&revision_b()).unwrap();
    replace(&mut shell, &bytes);
    shell.click_text("Slab keeps slab_v2.step");
    shell.settle();
    assert_shows(&shell, &["Slab takes rig_b.step", "Lid"]);
    shell.click_top_text("Accept");
    assert_shows(&shell, &["Replace file"]);

    shell.click_text("Slab takes rig_b.step");
    shell.settle();
    shell.click_top_text("Accept");
    shell.settle();
    assert_eq!(names(&shell), ["Cap", "Pin", "Rig", "Slab"]);
}

#[test]
fn a_part_with_a_file_of_its_own_name_says_that_it_keeps_it() {
    let (mut shell, data) = with_own_slab();
    let bytes = occara::step::write(&revision_b()).unwrap();
    replace(&mut shell, &bytes);
    assert_shows(&shell, &["Slab keeps slab_v2.step"]);
    shell.click_text("Slab keeps slab_v2.step");
    shell.settle();
    assert_shows(&shell, &["Slab takes rig_b.step"]);
    shell.click_text("Slab takes rig_b.step");
    shell.settle();
    shell.click_top_text("Accept");
    shell.settle();

    let view = shell.project_view().unwrap();
    let part = view.open_data_by_id::<modeling_module::ModelingModule>(data);
    let step = part.unwrap().persistent.steps()[0].clone();
    let modeling_module::operation::ModelingOperation::Import(import) = step.operation else {
        panic!("the slab is imported");
    };
    assert_eq!(import.file_name, "slab_v2.step");
}

/// A STEP file with the names of revision A and round parts, `broken` ones with a number no shape can
/// have.
fn with_broken(broken: &[&str]) -> Vec<u8> {
    let parts = [
        ("Slab", 9.125, 0.0),
        ("Pin", 2.375, 60.0),
        ("Lid", 4.625, 80.0),
    ];
    let rig = rig(parts
        .map(|(name, radius, x)| (name, rod(0.0, radius), x))
        .to_vec());
    let mut file = String::from_utf8(occara::step::write(&rig).unwrap()).unwrap();
    for (name, radius, _) in parts {
        let number = format!("({radius},");
        assert!(file.contains(&number), "{name}");
        if broken.contains(&name) {
            file = file.replace(&number, "(2E11,");
        }
    }
    file.into_bytes()
}

const NOT_COMPARED: &str = "Damaged in the file before, so not compared: Pin. Steps and joints that use their faces or edges say so and need a new pick.";

fn imported_broken(broken: &[&str]) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    let file = write(&shell, "rig.step", &with_broken(broken));
    shell.import_step(&file);
    shell.settle();
    shell.msg("stepimport:accept");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

#[test]
fn a_repaired_file_takes_the_place_of_one_with_a_damaged_part() {
    let mut shell = imported_broken(&["Pin"]);
    let before = instances(&shell);
    replace(&mut shell, &with_broken(&[]));
    assert_shows(&shell, &["2 parts unchanged, 1 changed", NOT_COMPARED]);
    shell.click_text("Accept");
    shell.settle();
    assert_eq!(names(&shell), ["Lid", "Pin", "Rig", "Slab"]);
    let ids = |instances: &[Instance]| instances.iter().map(|i| i.id).collect::<Vec<_>>();
    assert_eq!(ids(&instances(&shell)), ids(&before));
    // Lid, Pin, Rig and Slab, by name.
    shell.msg("opendoc:1");
    shell.settle_drawn();
    assert!(!shell.drawn_mesh().unwrap().mesh.indices.is_empty());
}

#[test]
fn a_file_that_repairs_one_of_two_damaged_parts_names_the_other() {
    let mut shell = imported_broken(&["Pin", "Lid"]);
    replace(&mut shell, &with_broken(&["Lid"]));
    assert_shows(
        &shell,
        &["Parts of the file come in without a shape, as a number in them is broken or beyond 100,000 km: Lid. Move them closer to the origin or export the file again in the program it comes from."],
    );
    shell.click_text("Accept");
    shell.settle();
    assert!(!shell.shows_text("Replace file"), "Accept took it");
}

/// Such a file comes in no more, but a project saved before the limit may hold one.
#[test]
fn an_assembly_of_damaged_parts_alone_takes_the_repaired_file() {
    let bytes = with_broken(&["Slab", "Pin", "Lid"]);
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    let archive = write(&shell, "Old.cadara", &project_with_an_assembly_of(&bytes));
    shell.import_archive(&archive);
    shell.settle();
    // Lid, Pin, Rig and Slab, by name.
    shell.msg("opendoc:2");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    replace(&mut shell, &with_broken(&[]));
    assert_shows(
        &shell,
        &[
            "3 parts changed",
            &NOT_COMPARED.replace("Pin", "Lid, Pin, Slab"),
        ],
    );
    shell.click_text("Accept");
    shell.settle_drawn();
    assert_eq!(instances(&shell).len(), 3);
    assert!(!shell.drawn_mesh().unwrap().mesh.indices.is_empty());
}

fn project_with_an_assembly_of(bytes: &[u8]) -> Vec<u8> {
    let reg = modules::registry();
    let file = Arc::new(Attachment::new(bytes.to_vec()));
    let outline = read_ahead(&file, &ReadWatch::new()).unwrap().unwrap();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let id = file.id();
    add_assembly(
        &view,
        &mut changes,
        &FolderPath::Root,
        Path::new("rig.step"),
        file,
        &outline,
        LengthUnit::Millimeter,
    )
    .unwrap();
    project.apply_changes(changes, &reg).unwrap();
    let log = storage::files::serialize_project(&project, &reg).unwrap();
    storage::files::archive_project(&log, [(id, bytes)]).unwrap()
}

#[test]
fn a_file_of_damaged_parts_alone_does_not_come_in() {
    let mut shell = imported();
    replace(&mut shell, &with_broken(&["Slab", "Pin", "Lid"]));
    let told = shell.file_banner().unwrap_or_default().to_owned();
    assert!(
        told.contains("beyond 100,000 km"),
        "{told} {:?}",
        shell.texts()
    );
}
