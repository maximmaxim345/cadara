//! The toolbar at every width: the tools that don't fit open from their group's `more` button,
//! and which ones stay is one table with every tool of every workspace.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::{use_app_fonts, ShellHarness};
use cadara_lib::tool_places::{places, TOOL_PLACES};
use iced::{Point, Rectangle};
use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell at `width` with a new document made by the debug message `document`.
fn shell(width: f32, document: &str) -> ShellHarness {
    use_app_fonts();
    let mut shell = ShellHarness::new();
    shell.resize(width, 900.0);
    shell.msg("newproject:Personal");
    shell.msg(document);
    shell
}

fn sketch(width: f32) -> ShellHarness {
    let mut shell = shell(width, "newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell
}

/// The texts of the toolbar's row with their bounds, from left to right.
fn row(shell: &ShellHarness) -> Vec<(String, Rectangle)> {
    let search = shell.text_bounds("Search").expect("the toolbar has Search");
    let mut row = shell.texts_beside_card();
    row.retain(|(_, bounds)| (bounds.center_y() - search.center_y()).abs() < 2.0);
    row.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));
    row
}

/// The tools of the workspace that show in the toolbar's row.
fn shown(shell: &ShellHarness) -> Vec<String> {
    let toolbar = shell.toolbar();
    let tools: Vec<&String> = toolbar.iter().flat_map(|(_, tools)| tools).collect();
    let mut row: Vec<String> = row(shell).into_iter().map(|(text, _)| text).collect();
    row.retain(|text| tools.contains(&text));
    row
}

/// The `more` buttons of the toolbar's groups from left to right.
fn more_buttons(shell: &ShellHarness) -> Vec<(String, Point)> {
    row(shell)
        .into_iter()
        .filter(|(text, _)| {
            text == "More" || text.starts_with(|first: char| first.is_ascii_digit())
        })
        .map(|(text, bounds)| (text, bounds.center()))
        .collect()
}

#[test]
fn every_tool_of_every_workspace_has_its_place() {
    let _serial = serial();
    let mut listed = BTreeSet::new();
    for kind in cadara_lib::workspaces::kinds().iter() {
        // A new kind of document shows its toolbars here and lists their tools in `TOOL_PLACES`.
        let shells = match kind.label() {
            "Part" => vec![shell(1440.0, "newdoc"), sketch(1440.0)],
            "Assembly" => vec![shell(1440.0, "newassembly")],
            other => panic!("show the toolbars of a {other} to this test"),
        };
        for shell in shells {
            let toolbar = shell.toolbar();
            let first = toolbar.first().expect("a toolbar has groups").0.clone();
            let tools: Vec<String> = toolbar.into_iter().flat_map(|(_, tools)| tools).collect();
            let mut placed: Vec<&str> = places(&first).to_vec();
            let mut sorted: Vec<&str> = tools.iter().map(String::as_str).collect();
            placed.sort_unstable();
            sorted.sort_unstable();
            assert_eq!(
                placed, sorted,
                "`TOOL_PLACES` lists each tool of the toolbar starting with {first} once"
            );
            listed.insert(first);
        }
    }
    let lists: BTreeSet<String> = TOOL_PLACES
        .iter()
        .map(|(first, _)| (*first).into())
        .collect();
    assert_eq!(listed, lists, "every list belongs to a toolbar");
}

#[test]
fn the_row_ends_before_the_search_button_at_every_width() {
    let _serial = serial();
    for (name, mut shell) in [
        ("part", shell(1440.0, "newdoc")),
        ("sketch", sketch(1440.0)),
        ("assembly", shell(1440.0, "newassembly")),
    ] {
        let mut before = usize::MAX;
        for width in [
            1900.0, 1440.0, 1280.0, 1279.0, 1000.0, 900.0, 899.0, 820.0, 700.0, 600.0,
        ] {
            shell.resize(width, 900.0);
            let search = shell.text_bounds("Search").expect("the toolbar has Search");
            let shown = shown(&shell);
            let mores = more_buttons(&shell).into_iter().map(|(more, _)| more);
            for text in shown.iter().cloned().chain(mores) {
                let bounds = row(&shell)
                    .into_iter()
                    .find_map(|(label, bounds)| (label == text).then_some(bounds))
                    .expect("the row shows it");
                assert!(
                    bounds.x + bounds.width < search.x && bounds.height < 20.0,
                    "{text} of the {name} at {width}: {bounds:?} beside {search:?}"
                );
            }
            assert!(shown.contains(&"Select".to_owned()), "{name} at {width}");
            assert!(shown.len() <= before, "{name} at {width} shows {shown:?}");
            before = shown.len();
        }
    }
}

#[test]
fn a_sketch_keeps_dimension_in_the_row_on_a_tablet() {
    let _serial = serial();
    let shell = sketch(820.0);
    assert_eq!(
        shown(&shell),
        ["Select", "Line", "Rect", "Circle", "Dimension"]
    );
    let mores = more_buttons(&shell).into_iter().map(|(more, _)| more);
    assert_eq!(
        mores.collect::<Vec<_>>(),
        ["4 more", "7 tools", "3 tools", "12 more"]
    );
}

/// The tool the open sketch runs, as the dump names it.
fn active_tool(shell: &ShellHarness) -> String {
    let dump = shell.dump().join("\n");
    let (_, tool) = dump.split_once("tool=").expect("the dump names the tool");
    tool.split_once(" sketch=")
        .expect("the sketch follows")
        .0
        .to_owned()
}

#[test]
fn a_tool_picked_from_the_more_menu_runs_on_its_button_until_a_press_there() {
    let _serial = serial();
    let mut shell = sketch(1000.0);
    let row = shown(&shell);
    let constrain = shell.toolbar().pop().expect("a sketch has Constrain").1;
    let (_, more) = more_buttons(&shell).pop().expect("Constrain doesn't fit");
    let select = active_tool(&shell);

    shell.click_at(more);
    let texts = shell.texts();
    for tool in constrain.iter().filter(|tool| !row.contains(tool)) {
        assert!(texts.contains(tool), "the menu lists {tool}: {texts:?}");
    }
    shell.click_text("Tangent");
    let tangent = active_tool(&shell);
    assert!(tangent.contains("Tangent"), "{tangent} runs");
    assert_eq!(
        shown(&shell),
        row,
        "the row stands still and the menu closed"
    );

    // A press right after the pick would lock the tool.
    std::thread::sleep(std::time::Duration::from_millis(350));
    shell.click_at(more);
    assert_eq!(active_tool(&shell), select, "a press on the button ends it");
    assert_eq!(shown(&shell), row, "that press opens no menu");
}

#[test]
fn the_more_menu_shows_the_key_of_a_tool_and_the_reason_of_a_greyed_one() {
    let _serial = serial();
    let mut shell = sketch(820.0);
    let modify = more_buttons(&shell)[1].1;
    shell.click_at(modify);
    let texts = shell.texts();
    for text in ["Trim", "T", "Extend", "E", "Construction", "X"] {
        assert!(texts.contains(&text.to_owned()), "{text} is in {texts:?}");
    }

    let mut shell = self::shell(820.0, "newassembly");
    let (_, inspect) = more_buttons(&shell).pop().expect("Inspect doesn't fit");
    shell.click_at(inspect);
    let texts = shell.texts();
    assert!(texts.contains(&"Interference".to_owned()), "{texts:?}");
    let reason = "Insert two parts to check them";
    assert!(texts.iter().any(|text| text == reason), "{texts:?}");
}

#[test]
fn a_finger_opens_the_kinds_of_a_tool_from_the_more_menu() {
    let _serial = serial();
    let mut shell = sketch(820.0);
    let (_, draw) = more_buttons(&shell)[0];
    shell.page_tap(draw);
    assert!(shell.shows_text("A"), "Arc shows its key beside its arrow");
    let kinds = shell.text_bounds("Kinds of Rect").expect("the menu has it");
    shell.page_tap(kinds.center());
    let center = shell
        .text_bounds("Center rectangle")
        .expect("the submenu opens");
    shell.page_tap(center.center());
    assert!(active_tool(&shell).contains("CenterRectangle"));
    assert!(
        !shell.shows_text("Kinds of Rect"),
        "the pick closes the menu"
    );
}

#[test]
fn esc_and_another_width_close_the_more_menu() {
    let _serial = serial();
    let mut shell = sketch(820.0);
    let (_, draw) = more_buttons(&shell)[0];
    shell.click_at(draw);
    assert!(shell.shows_text("Kinds of Rect"));
    shell.key("Escape");
    assert!(!shell.shows_text("Kinds of Rect"), "Esc closes it");
    shell.click_at(draw);
    assert!(shell.shows_text("Kinds of Rect"));
    shell.resize(900.0, 820.0);
    shell.resize(820.0, 900.0);
    assert!(!shell.shows_text("Kinds of Rect"), "a rotation closes it");
}

#[test]
fn the_more_menu_lists_the_kinds_of_a_greyed_tool_with_its_reason() {
    let _serial = serial();
    let mut shell = shell(1900.0, "newdoc");
    shell.density(true);
    shell.workspace_msg("add:sketch");
    let mores = more_buttons(&shell);
    let [(label, more)] = mores.as_slice() else {
        panic!("only the kinds of Select are in a menu: {mores:?}");
    };
    assert_eq!(label, "More");
    shell.click_at(*more);
    let texts = shell.texts();
    shell.density(false);
    let at = texts.iter().position(|text| text == "Box select");
    let at = at.unwrap_or_else(|| panic!("the menu is not empty: {texts:?}"));
    assert!(texts[at + 1].contains("open dialog"), "{:?}", texts[at + 1]);
}
