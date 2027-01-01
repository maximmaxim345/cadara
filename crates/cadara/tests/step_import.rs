//! Importing a STEP file: it is read away from the drawing thread, and the project changes only
//! once it is read.
// Reading from a pipe holds a read until the test writes the file.
#![cfg(all(debug_driver, unix))]

#[path = "common/pipe.rs"]
mod pipe;

use cadara_lib::harness::ShellHarness;
use pipe::Pipe;

const PLATE: &[u8] = include_bytes!("../../occara/tests/data/plate.step");
/// A frame of 4 parts, 2 of them in a leg placed twice.
const FRAME: &[u8] = include_bytes!("../../occara/tests/data/frame-shared.step");

fn import(pipe: &Pipe, shell: &mut ShellHarness) {
    shell.import_step(&pipe.0);
}

fn shell_with_project() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell
}

fn wait_for_notice(shell: &ShellHarness, notice: &str) {
    while !shell.shows_text(notice) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A project whose page asks how to import the frame.
fn asked_about_the_frame() -> ShellHarness {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "frame.step");
    import(&pipe, &mut shell);
    pipe.feed(FRAME);
    shell.settle();
    shell
}

fn documents(shell: &ShellHarness) -> usize {
    shell.project_view().unwrap().documents().count()
}

#[test]
fn an_imported_file_opens_as_a_part_with_its_body() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "plate.step");
    import(&pipe, &mut shell);
    assert_eq!(
        documents(&shell),
        0,
        "nothing changes before the file is read"
    );

    pipe.feed(PLATE);
    shell.settle();

    assert_eq!(shell.tab_kind(), Some("Part"));
    for text in ["plate", "Plate"] {
        assert!(shell.shows_text(text), "{text}: {:#?}", shell.texts());
    }
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn a_stopped_read_leaves_the_project_as_it_was() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "plate.step");
    import(&pipe, &mut shell);
    wait_for_notice(&shell, "Reading plate.step, 0 %");

    shell.click_text("Stop");
    pipe.feed(PLATE);
    workspace_kit::background::finish();
    shell.settle();

    let view = shell.project_view().unwrap();
    assert_eq!(view.documents().count(), 0);
    assert!(view.attachment(project::AttachmentId::of(PLATE)).is_none());
    assert!(!shell.shows_text("Reading plate.step, 0 %"));
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn a_file_that_is_no_step_file_adds_nothing_and_says_so() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "notes.step");
    import(&pipe, &mut shell);
    pipe.feed(b"no STEP file");
    shell.settle();

    assert_eq!(documents(&shell), 0);
    assert_eq!(
        shell.file_banner(),
        Some("Importing notes.step failed. The imported file is not a readable STEP or STL file.")
    );
}

#[test]
fn a_file_read_while_the_user_works_elsewhere_leaves_the_tab_on_screen() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "plate.step");
    import(&pipe, &mut shell);
    shell.msg("newdoc");
    let working = shell.tab_data();
    wait_for_notice(&shell, "Reading plate.step, 0 %");

    pipe.feed(PLATE);
    shell.settle();

    assert_eq!(shell.tab_data(), working);
    assert_eq!(documents(&shell), 2);
    assert_eq!(
        shell.file_banner(),
        Some("plate.step was imported into New project.")
    );
}

#[test]
fn a_project_left_while_a_file_is_read_for_it_still_gets_the_file() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "plate.step");
    import(&pipe, &mut shell);
    shell.msg("nav:0");

    pipe.feed(PLATE);
    shell.settle();
    assert_eq!(
        shell.file_banner(),
        Some("plate.step was imported into New project.")
    );

    shell.msg("openproject:0");
    assert_eq!(documents(&shell), 1);
}

#[test]
fn a_file_read_into_a_folder_follows_its_new_name() {
    let mut shell = shell_with_project();
    shell.msg("newfolder:Parts");
    shell.msg("openfolder:Parts");
    let pipe = Pipe::new(&shell, "plate.step");
    import(&pipe, &mut shell);
    shell.msg("nav:2");
    shell.click_text("0 items");
    shell.key("F2");
    shell.msg("draft:Bought");
    shell.msg("submitdraft");

    pipe.feed(PLATE);
    shell.settle();

    let view = shell.project_view().unwrap();
    let paths: Vec<String> = view
        .documents()
        .filter_map(|document| document.path().map(ToString::to_string))
        .collect();
    assert_eq!(paths, ["/Bought/plate"]);
    let folders: Vec<String> = view.folders().iter().map(ToString::to_string).collect();
    assert_eq!(folders, ["/Bought"], "no folder of the old name");
}

#[test]
fn a_file_with_several_parts_asks_and_imports_as_an_assembly_with_one_undo() {
    let mut shell = asked_about_the_frame();
    assert_eq!(documents(&shell), 0, "nothing changes before the answer");
    for text in [
        "Import frame.step",
        "4 parts, placed 6 times, 1 subassembly",
        "Makes the folder \"frame\" with 4 Parts and 2 Assemblies.",
    ] {
        assert!(shell.shows_text(text), "{text}: {:#?}", shell.texts());
    }

    shell.click_top_text("Import");
    shell.settle();

    assert_eq!(shell.tab_kind(), Some("Assembly"));
    assert_eq!(documents(&shell), 6);
    assert_eq!(shell.file_banner(), None);

    shell.msg("home");
    shell.msg("undo");
    assert_eq!(documents(&shell), 0, "one Undo takes the whole import back");
    shell.msg("redo");
    assert_eq!(documents(&shell), 6);
}

/// The frame with its bolts in the file `bolt.step`.
fn frame_without_its_bolts() -> Vec<u8> {
    let text = std::str::from_utf8(FRAME).unwrap();
    let solid = "ADVANCED_BREP_SHAPE_REPRESENTATION('',(#11,#1028),";
    assert!(text.contains(solid) && text.contains("#1022 = PRODUCT_DEFINITION("));
    let text = text.replace(solid, "SHAPE_REPRESENTATION('',(#11),");
    let end = text.rfind("ENDSEC;").unwrap();
    let reference = "#90001 = DOCUMENT_TYPE('geometry');\n\
        #90002 = DOCUMENT_FILE('bolt.step','','',#90001,'',$);\n\
        #90003 = APPLIED_DOCUMENT_REFERENCE(#90002,'',(#1022));\n";
    format!("{}{reference}{}", &text[..end], &text[end..]).into_bytes()
}

#[test]
fn an_assembly_keeps_which_files_its_import_lacked() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "frame.step");
    import(&pipe, &mut shell);
    pipe.feed(&frame_without_its_bolts());
    shell.settle();
    let left_out = "Parts in other files are left out: bolt.step.";
    assert!(shell.shows_text(left_out), "{:#?}", shell.texts());
    shell.click_top_text("Import");
    shell.settle();

    let note = "Left out, since they lie in other files: bolt.step";
    assert!(shell.shows_text(note), "{:#?}", shell.texts());
}

#[test]
fn a_parts_list_withholds_quantities_for_a_whole_file_import_without_its_bolts() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "frame.step");
    import(&pipe, &mut shell);
    pipe.feed(&frame_without_its_bolts());
    shell.settle();
    shell.click_text("One Part");
    shell.click_top_text("Import");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    shell.msg("newassembly");
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
    shell.settle();
    shell.workspace_msg("partslist");
    shell.settle();
    assert!(!shell.shows_text("Quantity"));
    assert!(
        shell.shows_text(
            "Check the import warning in frame before counting. The list needs a complete import."
        ),
        "{:#?}",
        shell.texts()
    );
}

#[test]
fn one_part_makes_a_single_part_of_a_file_with_several() {
    let mut shell = asked_about_the_frame();
    shell.click_text("One Part");
    assert!(
        shell.shows_text("Makes one Part with 6 bodies."),
        "{:#?}",
        shell.texts()
    );

    shell.click_top_text("Import");
    shell.settle();

    assert_eq!(shell.tab_kind(), Some("Part"));
    assert_eq!(documents(&shell), 1);
}

#[test]
fn cancel_and_esc_leave_the_project_as_it_was() {
    let mut shell = asked_about_the_frame();
    shell.click_text("Cancel");
    assert!(!shell.shows_text("Import frame.step"));
    assert_eq!(documents(&shell), 0);

    let mut shell = asked_about_the_frame();
    shell.key("Escape");
    assert!(!shell.shows_text("Import frame.step"));
    assert_eq!(documents(&shell), 0);
}

#[test]
fn a_file_with_several_parts_waits_in_a_notice_while_the_user_works_elsewhere() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "frame.step");
    import(&pipe, &mut shell);
    shell.msg("newdoc");
    let working = shell.tab_data();
    pipe.feed(FRAME);
    shell.settle();

    assert_eq!(shell.tab_data(), working);
    assert_eq!(documents(&shell), 1);
    assert!(shell.shows_text("frame.step is ready to import."));

    shell.click_text("Import\u{2026}");
    assert!(shell.shows_text("Import frame.step"));
    assert!(!shell.shows_text("frame.step is ready to import."));
    shell.click_top_text("Import");
    shell.settle();
    assert_eq!(documents(&shell), 7);
}

#[test]
fn a_part_read_while_a_copy_is_named_leaves_the_dialog_open() {
    let mut shell = shell_with_project();
    shell.msg("newdoc");
    shell.msg("tab:0");
    let pipe = Pipe::new(&shell, "plate.step");
    import(&pipe, &mut shell);
    shell.msg("copyto:0");
    shell.msg("copydialog:new");
    shell.msg("copydialog:name=Bench");
    pipe.feed(PLATE);
    shell.settle();

    assert_eq!(documents(&shell), 2);
    assert!(shell.copy_dialog().unwrap().contains("New project: Bench"));
    assert!(shell
        .file_banner()
        .unwrap()
        .contains("plate.step was imported into"));
}

#[test]
fn a_file_read_during_a_delete_question_waits_for_its_answer() {
    let mut shell = shell_with_project();
    shell.msg("newdoc");
    shell.msg("tab:0");
    let pipe = Pipe::new(&shell, "frame.step");
    import(&pipe, &mut shell);
    shell.msg("deldoc:0");
    pipe.feed(FRAME);
    shell.settle();

    assert!(shell.shows_text("Delete Untitled 1?"));
    assert!(shell.shows_text("frame.step is ready to import."));
    assert!(!shell.shows_text("Import frame.step"));
    shell.window_key("Escape", None);
    assert_eq!(shell.delete_question(), None);
    shell.click_text("Import…");
    assert!(shell.shows_text("Import frame.step"));
    shell.window_key("Enter", None);
    shell.settle();
    assert_eq!(documents(&shell), 7);
    assert!(shell
        .project_view()
        .unwrap()
        .documents()
        .any(|doc| doc.name() == "Untitled 1"));
}
