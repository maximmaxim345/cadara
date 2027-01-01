//! Importing a file into the document on screen: a step where the history marker of a Part
//! stands, or documents placed once in an Assembly, each as one entry of that document's Undo.
#![cfg(debug_driver)]

use assembly_module::assembly::Instance;
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use modeling_module::ModelingModule;
use occara::geom::{Direction, Point};
use occara::shape::Shape;
use occara::step::{Content, Product};
use project::{AttachmentId, DataId};
use std::path::PathBuf;

/// A frame of 4 parts, 2 of them in a leg placed twice.
const FRAME: &[u8] = include_bytes!("../../occara/tests/data/frame-shared.step");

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

/// A file with a pin of `radius` around the Z axis.
fn pin(shell: &ShellHarness, name: &str, radius: f64) -> PathBuf {
    let axis = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let product = Product {
        name: "Pin".into(),
        content: Content::Part(Shape::cylinder(&axis, radius, 20.0).unwrap(), None),
    };
    write(shell, name, &occara::step::write(&product).unwrap())
}

fn import(shell: &mut ShellHarness, file: &std::path::Path) {
    shell.import_into(file);
    shell.settle();
}

fn steps(shell: &ShellHarness) -> Vec<String> {
    let view = shell.project_view().unwrap();
    let part = view.open_data_by_id::<ModelingModule>(shell.tab_data().unwrap());
    let steps = part.unwrap().persistent.steps().iter();
    steps.map(|step| step.name.clone()).collect()
}

fn instances(shell: &ShellHarness, assembly: DataId) -> Vec<Instance> {
    let view = shell.project_view().unwrap();
    let assembly = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    assembly.persistent.instances().to_vec()
}

fn documents(shell: &ShellHarness) -> usize {
    shell.project_view().unwrap().documents().count()
}

fn name_of(shell: &ShellHarness, data: DataId) -> String {
    let view = shell.project_view().unwrap();
    let document = view.owner_of(data).and_then(|id| view.open_document(id));
    document.unwrap().name().into_owned()
}

fn assert_shows(shell: &ShellHarness, texts: &[&str]) {
    for text in texts {
        assert!(shell.shows_text(text), "{text}: {:#?}", shell.texts());
    }
}

#[test]
fn a_file_becomes_a_step_where_the_marker_stands_and_one_undo_takes_it_back() {
    let mut shell = shell();
    shell.msg("newdoc");
    let files = ["a.step", "c.step", "b.step"].map(|name| pin(&shell, name, 3.0));
    import(&mut shell, &files[0]);
    import(&mut shell, &files[1]);
    shell.click_text("a.step");
    shell.click_text("Roll back to here");

    import(&mut shell, &files[2]);
    assert_eq!(steps(&shell), ["a.step", "b.step", "c.step"]);
    let after_marker = pin(&shell, "b2.step", 4.0);
    import(&mut shell, &after_marker);
    assert_eq!(
        steps(&shell),
        ["a.step", "b.step", "b2.step", "c.step"],
        "the marker moved past the new step"
    );
    assert_eq!(documents(&shell), 1);

    shell.driver_msg("undo");
    shell.driver_msg("undo");
    assert_eq!(steps(&shell), ["a.step", "c.step"]);
    shell.driver_msg("redo");
    assert_eq!(steps(&shell), ["a.step", "b.step", "c.step"]);
}

#[test]
fn a_part_takes_a_file_with_several_parts_as_bodies() {
    let mut shell = shell();
    shell.msg("newdoc");
    let frame = write(&shell, "frame.step", FRAME);
    import(&mut shell, &frame);

    assert!(!shell.shows_text("Import frame.step"), "nothing is asked");
    assert_eq!(steps(&shell), ["frame.step"]);
    assert_eq!(documents(&shell), 1);
}

#[test]
fn a_bad_file_adds_no_step_and_no_attachment() {
    let mut shell = shell();
    shell.msg("newdoc");
    let bytes = b"no STEP file";
    let notes = write(&shell, "notes.step", bytes);
    import(&mut shell, &notes);

    assert!(steps(&shell).is_empty());
    assert!(!shell
        .project_view()
        .unwrap()
        .attachment(AttachmentId::of(bytes))
        .is_some());
    assert_eq!(
        shell.file_banner(),
        Some("Importing notes.step failed. The imported file is not a readable STEP or STL file.")
    );
}

#[test]
fn a_file_of_one_part_is_placed_beside_the_others_and_one_undo_takes_both_back() {
    let mut shell = shell();
    shell.msg("newassembly");
    let assembly = shell.tab_data().unwrap();
    let first = pin(&shell, "pin.step", 3.0);
    import(&mut shell, &first);
    let second = pin(&shell, "stud.step", 5.0);
    import(&mut shell, &second);

    assert_eq!(shell.tab_data(), Some(assembly), "the assembly stays");
    assert_eq!(documents(&shell), 3);
    let placed = instances(&shell, assembly);
    let shown = placed
        .iter()
        .map(|i| (i.grounded, i.placement.translation))
        .collect::<Vec<_>>();
    let [(true, first), (false, second)] = shown.as_slice() else {
        panic!("the first part is grounded: {shown:?}");
    };
    assert_eq!(*first, [0.0; 3]);
    // The first pin ends at 3, then comes the gap of 10, and the second one starts at -5.
    assert!((second[0] - 18.0).abs() < 0.01, "{second:?}");
    assert_eq!(name_of(&shell, placed[0].source), "pin");
    assert_eq!(name_of(&shell, placed[1].source), "stud");

    shell.driver_msg("undo");
    shell.settle();
    assert_eq!(documents(&shell), 2);
    assert_eq!(instances(&shell, assembly).len(), 1);
    shell.driver_msg("redo");
    shell.settle();
    assert_eq!(documents(&shell), 3);
    assert_eq!(instances(&shell, assembly), placed);
}

#[test]
fn a_file_with_several_parts_asks_and_is_placed_as_one_assembly() {
    let mut shell = shell();
    shell.msg("newassembly");
    let assembly = shell.tab_data().unwrap();
    let frame = write(&shell, "frame.step", FRAME);
    import(&mut shell, &frame);
    assert_eq!(documents(&shell), 1, "nothing changes before the answer");
    assert_shows(
        &shell,
        &[
            "Import frame.step",
            "Makes the folder \"frame\" with 4 Parts and 2 Assemblies, placed here once.",
        ],
    );

    shell.key("Escape");
    assert!(!shell.shows_text("Import frame.step"));
    assert_eq!(documents(&shell), 1);
    assert!(shell
        .project_view()
        .unwrap()
        .attachment(AttachmentId::of(FRAME))
        .is_none());

    import(&mut shell, &frame);
    shell.click_top_text("Import");
    shell.settle();
    assert_eq!(shell.tab_data(), Some(assembly));
    assert_eq!(documents(&shell), 7);
    let [placed] = instances(&shell, assembly).try_into().unwrap();
    let view = shell.project_view().unwrap();
    let top = view.open_data_by_id::<AssemblyModule>(placed.source);
    assert!(top.is_some(), "the instance shows the file's top Assembly");

    shell.driver_msg("undo");
    shell.settle();
    assert_eq!(documents(&shell), 1, "one Undo takes the whole import back");
    assert!(instances(&shell, assembly).is_empty());
}

#[test]
fn an_assembly_placed_in_another_takes_a_file_too() {
    let mut shell = shell();
    let frame = write(&shell, "frame.step", FRAME);
    shell.import_step(&frame);
    shell.settle();
    shell.click_top_text("Import");
    shell.settle();
    let outer = shell.tab_data().unwrap();
    let inner = {
        let view = shell.project_view().unwrap();
        let nested = instances(&shell, outer)
            .into_iter()
            .map(|instance| instance.source)
            .find(|source| view.open_data_by_id::<AssemblyModule>(*source).is_some());
        nested.expect("the frame places an assembly")
    };
    let before = instances(&shell, inner).len();
    shell.open_data(inner);
    shell.settle();
    let file = pin(&shell, "pin.step", 3.0);
    import(&mut shell, &file);

    assert_eq!(shell.tab_data(), Some(inner));
    assert_eq!(instances(&shell, inner).len(), before + 1);
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn a_file_read_while_a_dialog_is_open_leaves_its_draft_which_a_restart_keeps() {
    let mut shell = shell();
    shell.msg("newdoc");
    let file = pin(&shell, "pin.step", 3.0);
    shell.driver_msg("add:datum");
    assert_shows(&shell, &["Accept"]);
    import(&mut shell, &file);
    assert_eq!(steps(&shell), ["pin.step"]);
    assert_shows(&shell, &["Accept"]);

    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    assert_eq!(steps(&shell), ["pin.step"]);
    assert_shows(&shell, &["Accept"]);
}

#[test]
fn a_file_with_several_parts_waits_in_a_notice_while_a_dialog_is_open() {
    let mut shell = shell();
    shell.msg("newassembly");
    let assembly = shell.tab_data().unwrap();
    for (name, radius) in [("pin.step", 3.0), ("stud.step", 5.0)] {
        let file = pin(&shell, name, radius);
        import(&mut shell, &file);
    }
    let frame = write(&shell, "frame.step", FRAME);
    shell.driver_msg("move:1");
    import(&mut shell, &frame);
    assert_shows(&shell, &["Accept", "frame.step is ready to import."]);
    assert!(!shell.shows_text("Import frame.step"));

    shell.driver_msg("cancel");
    shell.click_text("Import\u{2026}");
    assert_shows(&shell, &["Import frame.step"]);
    shell.click_top_text("Import");
    shell.settle();
    assert_eq!(instances(&shell, assembly).len(), 3);
}

#[test]
fn import_in_the_notice_leaves_history_and_shows_the_dialog() {
    let mut shell = shell();
    shell.msg("newassembly");
    let assembly = shell.tab_data().unwrap();
    let file = pin(&shell, "pin.step", 3.0);
    import(&mut shell, &file);
    let frame = write(&shell, "frame.step", FRAME);
    shell.import_into(&frame);
    shell.msg("history");
    shell.settle();
    assert!(!shell.history_dump().is_empty(), "History is open");
    assert_shows(&shell, &["frame.step is ready to import."]);

    shell.click_text("Import\u{2026}");
    assert!(shell.history_dump().is_empty(), "History is closed");
    assert_shows(&shell, &["Import frame.step"]);
    shell.click_top_text("Import");
    shell.settle();
    assert_eq!(instances(&shell, assembly).len(), 2);
}

#[test]
fn a_part_waits_for_the_assembly_to_build_and_goes_beside_the_others() {
    let mut shell = shell();
    shell.msg("newassembly");
    shell.hold_builds();
    shell.msg("newassembly");
    let assembly = shell.tab_data().unwrap();
    let first = pin(&shell, "pin.step", 3.0);
    let second = pin(&shell, "stud.step", 5.0);
    for file in [&first, &second] {
        shell.import_into(file);
        for _ in 0..40 {
            shell.settle_view();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    let placed = instances(&shell, assembly).len();
    assert!(placed < 2, "the second part waits for the first");
    shell.land_builds();
    shell.land_builds();
    let placed = instances(&shell, assembly);
    let at: Vec<f64> = placed.iter().map(|i| i.placement.translation[0]).collect();
    let [first, second] = at.as_slice() else {
        panic!("both are placed: {at:?}");
    };
    assert!(first.abs() < 1e-9 && (second - 18.0).abs() < 0.01, "{at:?}");
}

#[test]
fn a_file_for_a_document_the_user_left_goes_into_it_with_a_banner() {
    let mut shell = shell();
    shell.msg("newdoc");
    let part = shell.tab_data().unwrap();
    let file = pin(&shell, "pin.step", 3.0);
    shell.import_into(&file);
    shell.msg("home");
    shell.settle();

    let view = shell.project_view().unwrap();
    let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
    assert_eq!(part.persistent.steps().len(), 1);
    let name = view.documents().next().unwrap().name().into_owned();
    assert_eq!(
        shell.file_banner(),
        Some(format!("pin.step was imported into {name}.").as_str())
    );
}

#[test]
fn tab_reaches_the_import_choices_in_an_assembly() {
    let mut shell = shell();
    shell.msg("newassembly");
    let frame = write(&shell, "frame.step", FRAME);
    import(&mut shell, &frame);
    shell.ui_key("Tab");
    assert_eq!(shell.ui_ring().as_deref(), Some("Assembly"));
    shell.ui_key("Tab");
    assert_eq!(shell.ui_ring().as_deref(), Some("One Part"));
    shell.ui_key("Space");
    assert!(shell.shows_text("Makes one Part with 6 bodies, placed here once."));
}
