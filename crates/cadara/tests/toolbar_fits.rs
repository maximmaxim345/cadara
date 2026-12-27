//! The toolbar at every width: the tools that don't fit open from their group's `more` button,
//! and which ones stay is one table with every tool of every workspace. A phone has a tool strip
//! that stands still in its place.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::ShellHarness;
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

fn drawing(width: f32) -> ShellHarness {
    let mut shell = common::drawing::showing("Plate");
    shell.msg("newdrawing");
    shell.settle();
    shell.resize(width, 900.0);
    shell
}

/// The texts of the toolbar's row with their bounds, from left to right.
fn row(shell: &mut ShellHarness) -> Vec<(String, Rectangle)> {
    let search = shell.text_bounds("Search").expect("the toolbar has Search");
    let mut row = shell.texts_beside_card();
    row.retain(|(_, bounds)| (bounds.center_y() - search.center_y()).abs() < 2.0);
    row.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));
    row
}

/// The tools of the workspace that show in the toolbar's row.
fn shown(shell: &mut ShellHarness) -> Vec<String> {
    let toolbar = shell.toolbar();
    let tools: Vec<&String> = toolbar.iter().flat_map(|(_, tools)| tools).collect();
    let mut row: Vec<String> = row(shell).into_iter().map(|(text, _)| text).collect();
    row.retain(|text| tools.contains(&text));
    row
}

/// The `more` buttons of the toolbar's groups from left to right.
fn more_buttons(shell: &mut ShellHarness) -> Vec<(String, Point)> {
    row(shell)
        .into_iter()
        .filter(|(text, _)| {
            text == "More"
                || text.starts_with(|first: char| first.is_ascii_digit()) && text != "3D print"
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
            "Drawing" => vec![drawing(1440.0)],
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
            let shown = shown(&mut shell);
            let mores = more_buttons(&mut shell).into_iter().map(|(more, _)| more);
            for text in shown.iter().cloned().chain(mores) {
                let bounds = row(&mut shell)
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
fn a_part_keeps_the_common_tools_first_even_while_they_are_greyed() {
    let _serial = serial();
    let mut shell = shell(1440.0, "newdoc");
    let first = [
        "Select", "Sketch", "Extrude", "Hole", "Fillet", "Chamfer", "Measure",
    ];
    assert_eq!(shown(&mut shell)[..6], first[..6]);
    shell.resize(768.0, 1024.0);
    assert_eq!(shown(&mut shell), first);
    shell.resize(600.0, 900.0);
    assert_eq!(shown(&mut shell), first[..4]);
}

#[test]
fn a_phone_lists_every_part_tool_in_more() {
    let _serial = serial();
    let mut shell = shell(390.0, "newdoc");
    shell.msg("gallery:more");
    let tiles = shell.texts();
    for (group, tools) in shell.toolbar() {
        for tool in tools {
            assert!(tiles.contains(&tool), "{tool} missing from {group}");
        }
    }
}

#[test]
fn a_sketch_keeps_dimension_in_the_row_on_a_tablet() {
    let _serial = serial();
    let mut shell = sketch(820.0);
    assert_eq!(
        shown(&mut shell),
        ["Select", "Line", "Rect", "Circle", "Dimension"]
    );
    let mores = more_buttons(&mut shell).into_iter().map(|(more, _)| more);
    assert_eq!(
        mores.collect::<Vec<_>>(),
        ["6 more", "9 tools", "3 tools", "12 more"]
    );
}

/// Presses `key` until the ring is on `name`.
fn ring_on(shell: &mut ShellHarness, name: &str, key: &str) {
    let mut seen = Vec::new();
    for _ in 0..40 {
        let ring = shell.ui_ring();
        if ring.as_deref() == Some(name) {
            return;
        }
        seen.extend(ring);
        shell.ui_key(key);
    }
    panic!("{key} never reaches {name}, only {seen:?}");
}

#[test]
fn enter_space_and_down_open_the_more_menu_below_its_button() {
    let _serial = serial();
    for key in ["Enter", "Space", "ArrowDown"] {
        let mut shell = shell(900.0, "newdoc");
        let create = shell.toolbar().remove(0);
        let shown = shown(&mut shell);
        assert!(!shown.contains(&"Datum".to_owned()), "{shown:?}");
        let hidden = create.1.iter().filter(|tool| !shown.contains(tool));
        let label = format!("{} more", hidden.count());
        let mut mores = more_buttons(&mut shell).into_iter();
        let (_, button) = mores
            .find(|(more, _)| *more == label)
            .expect("Create is cut");
        shell.ui_key("Tab");
        ring_on(&mut shell, &format!("{label} in Create"), "ArrowRight");
        shell.ui_key(key);
        let entry = shell.text_bounds("Datum").expect("the menu is open");
        assert!(
            entry.y > button.y && (entry.x - button.x).abs() < 120.0,
            "{key} opens it at {entry:?}, its button is at {button:?}"
        );
        ring_on(&mut shell, "Datum", "ArrowDown");
        shell.ui_key("Enter");
        assert!(shell.shows_text("Accept"), "{key}: the Datum dialog opens");
    }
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
    let row = shown(&mut shell);
    let constrain = shell.toolbar().pop().expect("a sketch has Constrain").1;
    let (_, more) = more_buttons(&mut shell)
        .pop()
        .expect("Constrain doesn't fit");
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
        shown(&mut shell),
        row,
        "the row stands still and the menu closed"
    );

    // A press right after the pick would lock the tool.
    std::thread::sleep(std::time::Duration::from_millis(350));
    shell.click_at(more);
    assert_eq!(active_tool(&shell), select, "a press on the button ends it");
    assert_eq!(shown(&mut shell), row, "that press opens no menu");
}

#[test]
fn the_more_menu_shows_the_key_of_a_tool_and_the_reason_of_a_greyed_one() {
    let _serial = serial();
    let mut shell = sketch(820.0);
    let modify = more_buttons(&mut shell)[1].1;
    shell.click_at(modify);
    let texts = shell.texts();
    for text in ["Trim", "T", "Extend", "E", "Construction", "X"] {
        assert!(texts.contains(&text.to_owned()), "{text} is in {texts:?}");
    }

    let mut shell = self::shell(820.0, "newassembly");
    let (_, inspect) = more_buttons(&mut shell).pop().expect("Inspect doesn't fit");
    shell.click_at(inspect);
    let texts = shell.texts();
    assert!(texts.contains(&"Interference".to_owned()), "{texts:?}");
    let reason = "Insert two parts to check them";
    assert!(texts.iter().any(|text| text == reason), "{texts:?}");
}

#[test]
fn the_more_menu_of_create_lists_its_tools_under_headings() {
    let _serial = serial();
    let mut shell = shell(1000.0, "newdoc");
    let row = shown(&mut shell);
    let (_, more) = more_buttons(&mut shell).remove(0);
    shell.click_at(more);
    let mut listed = 0;
    for (heading, tools) in shell.tool_headings("Create") {
        let Some(heading) = heading else { continue };
        let hidden = tools.iter().filter(|tool| !row.contains(tool));
        let mut above = None;
        for tool in hidden {
            // The bar underneath the menu can offer the same tool, like Import.
            let below = shell.top_text_bounds(tool).expect("the menu lists it").y;
            let top = above.get_or_insert_with(|| {
                let heading = shell.top_text_bounds(heading);
                heading
                    .unwrap_or_else(|| panic!("no heading over {tool}"))
                    .y
            });
            assert!(*top < below, "{tool} comes below {heading}");
            *top = below;
            listed += 1;
        }
    }
    assert!(listed > 10, "{listed} tools left the row");
}

#[test]
fn a_finger_opens_the_kinds_of_a_tool_from_the_more_menu() {
    let _serial = serial();
    let mut shell = sketch(820.0);
    let (_, draw) = more_buttons(&mut shell)[0];
    shell.page_tap(draw);
    assert!(!shell.shows_text("A"), "a finger has no key for Arc");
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
    let (_, draw) = more_buttons(&mut shell)[0];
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
    let mut shell = shell(3000.0, "newdoc");
    shell.density(true);
    shell.workspace_msg("add:sketch");
    let mores = more_buttons(&mut shell);
    let [(label, more)] = mores.as_slice() else {
        panic!("only the kinds of Select are in a menu: {mores:?}");
    };
    assert_eq!(label, "More");
    shell.click_at(*more);
    let texts = shell.texts();
    shell.density(false);
    let at = texts.iter().position(|text| text == "Box select");
    let at = at.unwrap_or_else(|| panic!("the menu is not empty: {texts:?}"));
    let reason = &texts[at + 1];
    assert!(reason.starts_with("Press Accept or Cancel"), "{reason}");
}

/// The texts of a phone's tool strip with their bounds, from left to right.
fn strip(shell: &mut ShellHarness) -> Vec<(String, Rectangle)> {
    let line = shell.text_bounds("Line").expect("the strip has Line");
    let mut strip = shell.texts_beside_card();
    strip.retain(|(_, bounds)| (bounds.center_y() - line.center_y()).abs() < 2.0);
    strip.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));
    strip
}

#[test]
fn a_phone_shows_the_same_six_buttons_whatever_runs() {
    let _serial = serial();
    let mut shell = sketch(390.0);
    for (width, height) in [(390.0, 844.0), (320.0, 568.0), (844.0, 390.0)] {
        shell.resize(width, height);
        let still = strip(&mut shell);
        let labels: Vec<&str> = still.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(
            labels,
            ["Select", "Line", "Rect", "Circle", "Dimension", "More"],
            "at {width} x {height}"
        );
        let (_, more) = &still[5];
        // The strip's margin to the window's edge and its padding.
        assert!(
            more.x + more.width <= width - 12.0 - 5.0,
            "More ends inside the strip at {width}: {more:?}"
        );
        for pair in still.windows(2) {
            let [(_, left), (_, right)] = pair else {
                unreachable!("windows of two")
            };
            let apart = right.center_x() - left.center_x();
            assert!(apart >= 44.0, "a finger hits each of {pair:?}");
            assert!(left.height < 20.0, "{left:?} is one line");
        }
        for tool in ["rect-center", "slot", "trim", "select"] {
            shell.workspace_msg(&format!("tool:{tool}"));
            assert_eq!(strip(&mut shell), still, "{tool} at {width} x {height}");
        }
    }
}

#[test]
fn a_tool_beside_the_strip_runs_on_its_more_button_until_a_press_there() {
    let _serial = serial();
    let mut shell = sketch(390.0);
    shell.resize(390.0, 844.0);
    let more = |shell: &mut ShellHarness| {
        let texts = shell.texts();
        assert_eq!(texts.iter().filter(|text| *text == "More").count(), 1);
        strip(shell)
            .pop()
            .expect("the strip has buttons")
            .1
            .center()
    };
    let select = active_tool(&shell);

    let button = more(&mut shell);
    shell.click_at(button);
    for kind in ["Center rectangle", "3-point circle", "Trim", "Symmetric"] {
        assert!(shell.shows_text(kind), "the gallery lists {kind}");
    }
    shell.msg("gallery:close");
    shell.workspace_msg("tool:trim");
    let icons = |shell: &ShellHarness| {
        let icons = shell.icons();
        icons
            .iter()
            .filter(|(icon, _)| *icon == icara::Icon::Trim)
            .count()
    };
    assert_eq!(icons(&shell), 1, "the button shows the icon of Trim");
    shell.click_at(button);
    assert_eq!(active_tool(&shell), select, "a press on the button ends it");
    assert_eq!(icons(&shell), 0);
    assert!(
        !shell.shows_text("Center rectangle"),
        "the gallery stays closed"
    );
}
