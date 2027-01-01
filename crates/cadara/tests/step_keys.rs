//! The letter keys that open a step outside a sketch (`docs/specs/ux-core.md`, section 5.3.2),
//! beside the keys a sketch and an open dialog already take.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The keys, each with whether Shift is held, the name of its tool and the kind `add:KIND` opens.
const KEYS: [(&str, bool, &str, &str); 5] = [
    ("e", false, "Extrude", "extrude"),
    ("r", false, "Revolve", "revolve"),
    ("m", false, "Move", "move"),
    ("F", true, "Fillet", "fillet"),
    ("S", true, "Sketch", "sketch"),
];

/// Presses the letter `key`, with Shift held if `shift`.
fn press(part: &mut WorkspaceHarness, key: &str, shift: bool) {
    if shift {
        part.shift_key(key);
    } else {
        part.key(key);
    }
}

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The value of the dumped line starting with `debug dump NAME:`.
fn dumped(dump: &[String], name: &str) -> String {
    let start = format!("debug dump {name}:");
    dump.iter()
        .find_map(|line| line.strip_prefix(&start))
        .unwrap_or_else(|| panic!("no {name} in {dump:#?}"))
        .to_owned()
}

/// Whether a step dialog is open.
fn open(dump: &[String]) -> bool {
    !dumped(dump, "draft").starts_with(" None")
}

/// A new Part holding a finished sketch of a rectangle of 40 x 25 mm.
fn sketched() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    assert!(!open(&part.dump()));
    part
}

/// A new Part holding a box of 40 x 25 x 12 mm.
fn boxed() -> WorkspaceHarness {
    let mut part = sketched();
    part.msg("add:extrude");
    part.msg("value:12");
    part.msg("accept");
    assert!(!open(&part.dump()));
    part
}

#[test]
fn e_opens_extrude_with_the_selected_face_as_its_profile() {
    let mut part = boxed();
    part.click_world([20.0, 12.0, 12.0]);
    part.key("e");
    assert!(open(&part.dump()), "{:#?}", part.dump());
    assert!(part.ui_text("Extrude 2").is_some());
    assert!(part.ui_text("1 face").is_some(), "the face fills Profiles");
}

#[test]
fn a_step_key_does_what_a_press_on_its_button_does() {
    const FACE: [f64; 3] = [20.0, 12.0, 12.0];
    const EDGE: [f64; 3] = [20.0, 0.0, 12.0];
    for (key, shift, label, kind) in KEYS {
        for selected in [None, Some(FACE), Some(EDGE)] {
            let mut pressed = boxed();
            let mut typed = boxed();
            for part in [&mut pressed, &mut typed] {
                part.msg("view:top");
                part.msg("fit");
                if let Some(at) = selected {
                    part.click_world(at);
                }
            }
            pressed.msg(&format!("add:{kind}"));
            press(&mut typed, key, shift);
            assert_eq!(
                pressed.ui_field_texts(),
                typed.ui_field_texts(),
                "{label} with {selected:?}"
            );
            assert_eq!(pressed.history_names(), typed.history_names(), "{label}");
            let draft = dumped(&typed.dump(), "draft");
            assert!(draft.contains(label), "{label} with {selected:?}: {draft}");
        }
    }
}

#[test]
fn shift_f_takes_the_selected_edge() {
    let mut part = boxed();
    part.msg("view:top");
    part.msg("fit");
    part.click_world([20.0, 0.0, 12.0]);
    part.shift_key("F");
    assert!(part.ui_text("1 edge").is_some(), "{:#?}", part.dump());
}

#[test]
fn a_letter_opens_its_step_only_with_the_shift_it_names() {
    for (key, shift, label, _) in KEYS {
        let mut part = boxed();
        press(&mut part, key, !shift);
        assert!(!open(&part.dump()), "{label}");
    }
}

#[test]
fn a_sketch_keeps_its_own_keys() {
    let sketch = || {
        let mut part = sketched();
        part.msg("add:sketch");
        part.msg("plane:xy");
        part
    };
    for (key, tool) in [("e", "tool=Extend"), ("r", "tool=Rectangle")] {
        let mut part = sketch();
        part.key(key);
        let draft = dumped(&part.dump(), "draft");
        assert!(draft.contains(tool), "{draft}");
    }
    for (key, shift) in [("m", false), ("F", true), ("S", true)] {
        let mut part = sketch();
        let before = part.dump();
        press(&mut part, key, shift);
        assert_eq!(part.dump(), before, "{key}");
    }
}

#[test]
fn a_step_key_leaves_an_open_dialog_alone() {
    for (key, shift, label, _) in KEYS {
        for kind in ["datum", "sketch"] {
            let mut part = boxed();
            part.msg(&format!("add:{kind}"));
            let before = dumped(&part.dump(), "draft");
            press(&mut part, key, shift);
            assert_eq!(dumped(&part.dump(), "draft"), before, "{label} over {kind}");
        }
    }
}

#[test]
fn a_step_key_waits_behind_a_question_and_a_menu() {
    for (key, shift, label, _) in KEYS {
        for over in [&["row:0", "treekey:delete"][..], &["menu:0"]] {
            let mut part = boxed();
            for message in over {
                part.msg(message);
            }
            let before = part.dump();
            press(&mut part, key, shift);
            assert_eq!(part.dump(), before, "{label} over {over:?}");
        }
    }
}

#[test]
fn a_step_key_says_what_its_tool_needs_in_an_empty_part() {
    for (key, shift, label, _) in KEYS {
        let needs = match label {
            "Extrude" | "Revolve" => Some("Draw a sketch first"),
            "Sketch" => None,
            _ => Some("Make a body first"),
        };
        let mut part = WorkspaceHarness::part();
        press(&mut part, key, shift);
        assert_eq!(part.notice().as_deref(), needs, "{label}");
        assert_eq!(open(&part.dump()), needs.is_none(), "{label}");
    }
}

#[test]
fn e_opens_extrude_of_a_part_edited_in_place() {
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    shell.key("e");
    assert!(shell.in_place().is_none());
    assert!(!shell.shows_text("Profiles"), "an Assembly has no Extrude");
    shell.workspace_msg("partinplace:1");
    shell.settle();
    shell.key("e");
    assert!(shell.shows_text("Profiles"), "{:?}", shell.texts());
}

#[test]
fn an_extrude_is_typed_without_the_mouse() {
    let mut part = sketched();
    part.key("e");
    part.ui_type("12");
    part.ui_key("Enter");
    assert!(open(&part.dump()), "the first Enter keeps the number");
    part.ui_key("Enter");
    assert!(!open(&part.dump()), "the second one accepts");
}

#[test]
fn letters_type_into_the_open_tool_search() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("finish");
    let fields = shell.field_count();
    shell.key("Space");
    assert_eq!(shell.field_count(), fields + 1, "Space opens the search");
    for key in ["e", "r", "m"] {
        shell.key(key);
        assert!(!open(&shell.dump()), "the search takes {key}");
    }
    for key in ["F", "S"] {
        shell.shift_key(key);
        assert!(!open(&shell.dump()), "the search takes {key}");
    }
}

#[test]
fn the_search_shows_the_key_of_a_tool_that_can_run() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    let greyed = shell.found_tool_keys("extr");
    assert_eq!(greyed, [("Extrude".to_owned(), None)]);
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    let sketching = shell.found_tool_keys("ext");
    // "text size" finds the settings, below the tools.
    let expected = [
        ("Extend", Some("E")),
        ("Text", None),
        ("App settings", None),
    ]
    .map(|(name, key)| (name.to_owned(), key));
    assert_eq!(sketching, expected);
    shell.workspace_msg("finish");
    let found = shell.found_tool_keys("extr");
    assert_eq!(found, [("Extrude".to_owned(), Some("E"))]);
}

#[test]
fn the_search_names_every_step_key() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for message in ["add:sketch", "plane:xy", "tool:rect"] {
        shell.workspace_msg(message);
    }
    shell.workspace_msg("finish");
    for (key, shift, label, _) in KEYS {
        let named = if shift {
            format!("Shift+{key}")
        } else {
            key.to_uppercase()
        };
        let found = shell.found_tool_keys(label);
        let row = found.iter().find(|(name, _)| name == label);
        let (_, shown) = row.unwrap_or_else(|| panic!("no {label} in {found:?}"));
        // Fillet and Move need a body, which a sketch alone doesn't make.
        let runs = !matches!(label, "Fillet" | "Move");
        assert_eq!(shown.is_some(), runs, "{label}");
        assert!(
            shown.is_none_or(|shown| shown == named),
            "{label}: {shown:?}"
        );
    }
}

#[test]
fn shift_leaves_fit_and_the_tool_search_to_the_plain_letters() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    let fields = shell.field_count();
    shell.shift_key("S");
    assert!(open(&shell.dump()), "Shift+S opens a sketch");
    shell.workspace_msg("cancel");
    shell.key("s");
    assert_eq!(shell.field_count(), fields + 1, "S opens the search");
    assert!(!open(&shell.dump()));
}
