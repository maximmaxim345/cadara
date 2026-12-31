//! What a guest with view only access can still close, open and look at
//! (`docs/specs/sessions.md` section 3).
#![cfg(debug_driver)]

#[path = "common/drawing.rs"]
#[allow(dead_code)]
mod drawing;
#[path = "common/fillets.rs"]
#[allow(dead_code)]
mod fillets;

use assembly_module::AssemblyModule;
use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use project::Access;

/// Whether `tool`, or the tool it is an entry of, opens the file window of the system.
fn asks_for_a_file(tool: &str) -> bool {
    let files = ["Image", "Import", "Import DXF"];
    tool.split(", ").any(|name| files.contains(&name))
}

/// Presses the button of the open dialog that gives it up.
#[track_caller]
fn press_cancel(tab: &mut WorkspaceHarness, dialog: &str) {
    let button = ["Cancel", "Close"]
        .into_iter()
        .find_map(|label| tab.ui_text(label));
    let button = button.unwrap_or_else(|| panic!("{dialog} has no Cancel: {:?}", tab.ui_texts()));
    tab.ui_click(button.center());
}

/// Waits until an open Interference panel lists every pair, since its rows move its Close.
fn wait_for_the_pairs(tab: &mut WorkspaceHarness) {
    let start = std::time::Instant::now();
    let pairs = |line: &String| line.starts_with("debug dump interference:");
    while let Some(line) = tab.dump().into_iter().find(pairs) {
        if line.contains("running=false") {
            break;
        }
        assert!(start.elapsed().as_secs() < 60, "{line}");
        std::thread::sleep(std::time::Duration::from_millis(5));
        // Any message runs a frame, which takes over what the check found.
        tab.msg("fit");
    }
    tab.settle();
}

/// Lowers the access while `dialog` is open and presses its Cancel, which has to close it without a
/// word.
#[track_caller]
fn cancels_when_lowered(tab: &mut WorkspaceHarness, dialog: &str) {
    tab.set_access(Access::View);
    wait_for_the_pairs(tab);
    assert!(tab.has_dialog(), "{dialog} stays open");
    tab.take_notices();
    press_cancel(tab, dialog);
    assert_eq!(tab.take_notices(), [""; 0], "Cancel in {dialog}");
}

fn close_all(tab: &mut WorkspaceHarness) {
    for _ in 0..8 {
        tab.msg("escape");
    }
    assert!(!tab.has_dialog(), "Esc closes everything");
}

/// Opens the dialog of every tool in the toolbar and cancels it with view only access. Gives the
/// tools that opened one.
fn every_tool_cancels(tab: &mut WorkspaceHarness) -> Vec<String> {
    let mut opened = Vec::new();
    for (tool, press) in tab.tools() {
        if asks_for_a_file(&tool) {
            continue;
        }
        tab.send(press);
        if tab.has_dialog() {
            cancels_when_lowered(tab, &tool);
            assert!(!tab.has_dialog(), "Cancel closes {tool}");
            opened.push(tool);
        }
        tab.set_access(Access::Edit);
        close_all(tab);
    }
    opened
}

#[test]
fn every_dialog_a_tool_of_a_part_opens_cancels_with_view_only_access() {
    let mut part = fillets::block();
    let opened = every_tool_cancels(&mut part);
    for tool in ["Extrude", "Hole", "Measure", "Flat pattern", "Section"] {
        assert!(opened.iter().any(|o| o == tool), "{tool}: {opened:?}");
    }
}

/// Two plates held together by a revolute joint.
fn pair() -> WorkspaceHarness {
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place/Pair");
    let registry = modules::registry();
    let log = std::fs::read(folder.join("project.log")).unwrap();
    let project = storage::files::deserialize_project(&log, &registry).unwrap();
    let view = project.create_view(&registry).unwrap();
    let assembly = view
        .documents()
        .map(|document| document.primary())
        .find(|data| view.open_data_by_id::<AssemblyModule>(*data).is_some());
    WorkspaceHarness::load(&folder, assembly.unwrap())
}

#[test]
fn every_dialog_a_tool_of_an_assembly_opens_cancels_with_view_only_access() {
    let mut assembly = pair();
    let opened = every_tool_cancels(&mut assembly);
    for tool in ["Joint", "Pattern", "Explode", "Measure"] {
        assert!(opened.iter().any(|o| o == tool), "{tool}: {opened:?}");
    }
}

/// A sketch with a square.
fn sketching() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 30.0);
    part.msg("tool:select");
    part
}

#[test]
fn every_dialog_inside_a_sketch_cancels_with_view_only_access() {
    let tools = sketching().tools();
    assert!(tools.iter().any(|(tool, _)| tool == "Fillet"), "{tools:?}");
    for (tool, press) in tools {
        if asks_for_a_file(&tool) {
            continue;
        }
        let mut part = sketching();
        part.send(press);
        if part.has_dialog() {
            cancels_when_lowered(&mut part, &tool);
        }
    }

    let mut part = sketching();
    part.msg("tool:text");
    part.wait(600);
    part.click_sketch(40.0, 40.0);
    part.msg("text:Shelf");
    cancels_when_lowered(&mut part, "Text");
    let left = part.dump();
    assert!(!left.iter().any(|line| line.contains("Shelf")), "{left:?}");

    let file = std::env::temp_dir().join(format!("cadara-{}.dxf", uuid::Uuid::new_v4()));
    let circle =
        "0\nSECTION\n2\nENTITIES\n0\nCIRCLE\n8\n0\n10\n5\n20\n5\n40\n2\n0\nENDSEC\n0\nEOF\n";
    std::fs::write(&file, circle).unwrap();
    let mut part = sketching();
    part.msg(&format!("dxf:{}", file.display()));
    std::fs::remove_file(&file).unwrap();
    assert!(!part.dump().contains(&"debug dump drawing: none".into()));
    cancels_when_lowered(&mut part, "Import drawing");
    assert!(part.dump().contains(&"debug dump drawing: none".into()));
}

/// Sets the access to the project on screen, which the window takes over with its next message.
fn set_access(shell: &mut ShellHarness, access: Access) {
    shell.set_access(access);
    shell.settle();
}

const VIEW_ONLY: &str = "You have view only access to this project.";

#[test]
fn a_dialog_of_a_drawing_keeps_its_changes_with_view_only_access() {
    let _serial = drawing::serial();
    let dialogs: [&[&str]; 9] = [
        &["editview:0", "scale:1:5"],
        &["baseview"],
        &["newsheet", "viewfrom:top"],
        &["section", "sectionline:1 0,-40 0,40"],
        &["partslist", "balloons:off"],
        &["editsheet", "landscape:off"],
        &["edittitle", "typetitle:Number=17-4"],
        &["note", "typenote:1=Break all edges"],
        &["dimension"],
    ];
    for changes in dialogs {
        let dialog = changes[0];
        let document = if dialog == "partslist" {
            "Two plates drawing"
        } else {
            "Plate drawing"
        };
        let mut shell = drawing::showing(document);
        for change in changes {
            shell.workspace_msg(change);
        }
        assert!(shell.shows_text("Cancel"), "{dialog} opens");
        set_access(&mut shell, Access::View);
        assert!(shell.shows_text("Cancel"), "{dialog} stays open");
        shell.click_text("Cancel");
        assert!(!shell.shows_text("Cancel"), "Cancel closes {dialog}");
        assert!(!shell.shows_text(VIEW_ONLY), "without a word");
    }
}

#[test]
fn accept_in_a_drawing_says_why_it_cannot_store_and_keeps_the_dialog() {
    let _serial = drawing::serial();
    let mut shell = drawing::showing("Plate drawing");
    let before = drawing::drawing(&shell);
    for message in ["note", "typenote:1=Break all edges"] {
        shell.workspace_msg(message);
    }
    set_access(&mut shell, Access::View);
    shell.click_text("Accept");
    assert!(shell.shows_text(VIEW_ONLY), "{:#?}", shell.texts());
    assert!(shell.shows_text("Cancel"), "the dialog stays");
    assert_eq!(drawing::drawing(&shell), before);
    // Raised again, it stores what was typed.
    set_access(&mut shell, Access::Edit);
    shell.click_text("Accept");
    assert!(!shell.shows_text("Cancel"));
    let notes = drawing::drawing(&shell).sheets()[0].notes().len();
    assert_eq!(notes, before.sheets()[0].notes().len() + 1);
}

#[test]
fn a_new_sheet_that_cannot_be_stored_stays_in_its_dialog() {
    let _serial = drawing::serial();
    let mut shell = drawing::showing("Plate drawing");
    let before = drawing::drawing(&shell);
    shell.workspace_msg("newsheet");
    shell.workspace_msg("viewfrom:top");
    set_access(&mut shell, Access::View);
    shell.click_text("Accept");
    assert!(shell.shows_text(VIEW_ONLY), "{:#?}", shell.texts());
    assert_eq!(drawing::drawing(&shell), before);
    shell.click_text("Cancel");
    assert!(!shell.shows_text("Sheet 2"), "{:#?}", shell.texts());

    set_access(&mut shell, Access::Edit);
    shell.workspace_msg("newsheet");
    set_access(&mut shell, Access::View);
    shell.click_text("Accept");
    set_access(&mut shell, Access::Edit);
    shell.click_text("Accept");
    assert_eq!(drawing::drawing(&shell).sheets().len(), 2);
    // The new sheet is on screen, which holds one view.
    let dump = shell.dump();
    let views = dump.iter().filter(|line| line.starts_with("view "));
    assert_eq!(views.count(), 1, "{dump:#?}");
}

#[test]
fn a_dialog_of_a_drawing_closes_in_history() {
    let _serial = drawing::serial();
    let mut shell = drawing::showing("Plate drawing");
    shell.workspace_msg("editview:0");
    assert!(shell.shows_text("Accept"));
    shell.msg("history");
    shell.msg("historypoint:1");
    shell.settle();
    assert!(!shell.shows_text("Accept"), "{:#?}", shell.texts());
}
