//! The texts of the app name no mouse and no key while it is used by finger
//! (`docs/specs/ux-core.md` section 6.1).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use common::drawing::{serial, showing};

/// The first word of `text` that needs a mouse or a keyboard.
fn mouse_word(text: &str) -> Option<&str> {
    const WORDS: [&str; 12] = [
        "click", "clicks", "clicked", "clicking", "hover", "hovers", "hovering", "mouse", "esc",
        "shift", "ctrl", "cmd",
    ];
    const KEYS: [&str; 4] = ["press Enter", "Press Enter", "Enter to", "the wheel"];
    const DOES: [&str; 5] = ["saves", "adds", "creates", "renames", "puts"];
    let key = |does: &&str| text.contains(&format!("Enter {does}"));
    let word = text
        .split(|c: char| !c.is_alphanumeric())
        .find(|word| WORDS.contains(&word.to_lowercase().as_str()));
    word.or_else(|| KEYS.into_iter().find(|key| text.contains(key)))
        .or_else(|| DOES.into_iter().find(key))
}

#[track_caller]
fn speaks_to_a_finger(at: &str, texts: impl IntoIterator<Item = String>) {
    for text in texts {
        let word = mouse_word(&text);
        assert!(word.is_none(), "`{}` in {at}: {text}", word.unwrap_or(""));
    }
}

#[test]
fn a_mouse_word_is_found() {
    for text in [
        "Click a plane, then Sketch",
        "Double-click it.",
        "Type 6 and press Enter.",
        "Enter creates it, Esc cancels.",
        "Hold Ctrl to draw without snapping.",
    ] {
        assert!(mouse_word(text).is_some(), "{text}");
    }
    for text in ["Enter a length, like 5 mm.", "Tap Done on the keyboard."] {
        assert_eq!(mouse_word(text), None, "{text}");
    }
}

/// The tools that open a file dialog of the system, which no test can.
const ASK_FOR_A_FILE: [&str; 3] = ["Import", "Import DXF", "Image"];

/// Runs every tool `make` offers, each in a document of its own, and reads the page after it.
fn every_tool(make: impl Fn() -> WorkspaceHarness) {
    let mut opened = Vec::new();
    let mut tools = make().tools_to_run();
    tools.retain(|tool| !ASK_FOR_A_FILE.contains(&tool.as_str()));
    for tool in tools {
        let mut harness = make();
        harness.run_tool(&tool);
        let texts = harness.ui_texts().into_iter().map(|(text, _)| text);
        let mut shown: Vec<String> = texts.collect();
        shown.extend(harness.ui_tips());
        shown.extend(harness.take_notices());
        shown.extend(harness.notice());
        opened.push((tool, shown));
    }
    assert!(opened.len() > 4, "{opened:?}");
    for (tool, shown) in opened {
        speaks_to_a_finger(&tool, shown);
    }
}

/// On a phone no finger touched yet, which gives the app no other sign of one.
fn on_a_phone(mut harness: WorkspaceHarness) -> WorkspaceHarness {
    harness.resize(390.0, 844.0, true);
    harness
}

#[test]
fn every_tool_of_a_part_speaks_to_a_finger() {
    let _serial = serial();
    every_tool(|| on_a_phone(WorkspaceHarness::part()));
    every_tool(|| {
        let mut part = WorkspaceHarness::part();
        for message in ["add:sketch", "plane:xy", "tool:rect"] {
            part.msg(message);
        }
        part.click_sketch(-20.0, -10.0);
        part.click_sketch(20.0, 10.0);
        for message in ["finish", "add:extrude", "value:10", "accept"] {
            part.msg(message);
        }
        on_a_phone(part)
    });
    icara::density::set_forced(false);
}

#[test]
fn every_tool_of_a_sketch_speaks_to_a_finger() {
    let _serial = serial();
    every_tool(|| {
        let mut part = on_a_phone(WorkspaceHarness::part());
        part.msg("add:sketch");
        part.msg("plane:xy");
        part
    });
    icara::density::set_forced(false);
}

#[test]
fn every_tool_of_an_assembly_speaks_to_a_finger() {
    let _serial = serial();
    let assembly = || on_a_phone(WorkspaceHarness::assembly());
    for tool in assembly().tools_to_run() {
        let mut harness = assembly();
        harness.run_tool(&tool);
        speaks_to_a_finger(&tool, harness.ui_texts().into_iter().map(|(text, _)| text));
        speaks_to_a_finger(&tool, harness.ui_tips());
        speaks_to_a_finger(&tool, harness.take_notices());
    }
    icara::density::set_forced(false);
}

#[test]
fn the_lessons_and_the_goals_speak_to_a_finger() {
    let _serial = serial();
    icara::density::set_forced(true);
    for file in ["lessons", "goals"] {
        let path = format!("{}/assets/{file}/en.json", env!("CARGO_MANIFEST_DIR"));
        let texts = std::fs::read_to_string(path).expect("the texts are there");
        let texts = serde_json::from_str(&texts).expect("the texts are valid");
        speaks_to_a_finger(file, for_a_finger(&texts));
    }
    icara::density::set_forced(false);
}

/// The texts of `value` as a finger reads them, without the ones for a mouse and the words the
/// search finds a goal by.
fn for_a_finger(value: &serde_json::Value) -> Vec<String> {
    use serde_json::Value::{Array, Object, String};
    match value {
        String(text) => vec![icara::pointer::tap_word(text).into_owned()],
        Array(values) => values.iter().flat_map(for_a_finger).collect(),
        Object(fields) => {
            let has_own = fields.contains_key("touch");
            let read = fields
                .iter()
                .filter(|(name, _)| !(*name == "mouse" && has_own) && *name != "words");
            read.flat_map(|(_, value)| for_a_finger(value)).collect()
        }
        _ => Vec::new(),
    }
}

/// The dialogs of a part and of a drawing of it, with the ones that write files.
#[test]
fn the_dialogs_of_a_part_and_its_drawing_speak_to_a_finger() {
    let _serial = serial();
    let mut shell = showing("Plate");
    shell.resize(390.0, 844.0);
    // The project was opened with clicks.
    icara::pointer::note_kind(icara::pointer::Kind::Touch);
    let read = |shell: &mut ShellHarness, message: &str| {
        shell.workspace_msg(message);
        shell.settle();
        speaks_to_a_finger(message, shell.texts());
    };
    for message in ["export", "cancel", "print", "cancel"] {
        read(&mut shell, message);
    }
    shell.msg("newdrawing");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Drawing"));
    let dialogs = [
        "baseview",
        "sideview",
        "dimension",
        "note",
        "editsheet",
        "edittitle",
        "export",
    ];
    for message in dialogs {
        read(&mut shell, message);
        assert!(shell.shows_text("Cancel"), "{message} opens");
        read(&mut shell, "cancel");
    }
    icara::density::start(false);
}

/// The Projects page, a project and its fields.
#[test]
fn the_pages_of_the_shell_speak_to_a_finger() {
    let _serial = serial();
    let mut shell = ShellHarness::first_launch();
    shell.resize(390.0, 844.0);
    let read = |shell: &mut ShellHarness, messages: &[&str]| {
        for message in messages {
            shell.driver_msg(message);
        }
        shell.settle_page();
        speaks_to_a_finger(&format!("{messages:?}"), shell.texts());
    };
    read(&mut shell, &[]);
    read(&mut shell, &["newproject:Personal"]);
    read(&mut shell, &["editdescription"]);
    read(&mut shell, &["newdoc"]);
    read(&mut shell, &["docrename"]);
    icara::density::start(false);
}

#[test]
fn the_name_of_a_document_is_typed_with_keys_once_the_mouse_is_used() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.driver_msg("newproject:Personal");
    shell.driver_msg("newdoc");
    shell.driver_msg("docrename");
    for (kind, hint) in [
        (icara::pointer::Kind::Touch, "Tap outside to rename it."),
        (
            icara::pointer::Kind::Mouse,
            "Enter renames it, Esc cancels.",
        ),
    ] {
        icara::pointer::note_kind(kind);
        shell.settle();
        assert!(shell.shows_text(hint), "{hint}: {:?}", shell.texts());
    }
}

#[test]
fn a_new_window_forgets_what_the_one_before_was_used_with() {
    let _serial = serial();
    for kind in [icara::pointer::Kind::Mouse, icara::pointer::Kind::Touch] {
        icara::pointer::note_kind(kind);
        let mut shell = ShellHarness::new();
        shell.resize(390.0, 844.0);
        assert!(icara::pointer::words_for_finger(), "a phone, {kind:?}");
        icara::pointer::note_kind(kind);
        let mut shell = ShellHarness::new();
        shell.resize(1440.0, 900.0);
        assert!(!icara::pointer::words_for_finger(), "a desktop, {kind:?}");
    }
}

#[test]
fn the_same_selection_follows_the_last_pointer() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.settle_view();
    for (kind, hint) in [
        (icara::pointer::Kind::Mouse, "Click a plane, then Sketch"),
        (icara::pointer::Kind::Touch, "Tap a plane, then Sketch"),
        (icara::pointer::Kind::Mouse, "Click a plane, then Sketch"),
    ] {
        icara::pointer::note_kind(kind);
        let suggestions = shell
            .dump()
            .into_iter()
            .find(|line| line.starts_with("debug dump suggestions:"))
            .expect("the empty Part offers its next step");
        assert!(suggestions.contains(hint), "{kind:?}: {suggestions}");
        assert!(shell.shows_text(hint), "{kind:?}: {:?}", shell.texts());
    }
}
