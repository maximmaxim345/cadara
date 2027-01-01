//! The settings of the app in their one box, `docs/specs/settings.md`.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file apart in one process, which has one touch density.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

const BOX: &str = "App settings";
/// One line of each group of the box.
const HOLDS: [&str; 6] = [
    "Length unit",
    "Scroll input",
    "Touch-sized controls",
    "Printer",
    "Slicer",
    "Your display name",
];
const WINDOWS: [(f32, f32); 3] = [(1440.0, 900.0), (390.0, 844.0), (844.0, 390.0)];

fn shell(width: f32, height: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell
}

/// The shell with a new Part of a new project on screen.
fn part(width: f32, height: f32) -> ShellHarness {
    let mut shell = shell(width, height);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell
}

/// Makes a box in the part on screen.
fn add_box(shell: &mut ShellHarness) {
    for msg in ["add:sketch", "plane:xy", "tool:rect"] {
        shell.workspace_msg(msg);
        shell.settle_page();
    }
    for (x, y) in [(0.0, 0.0), (60.0, 40.0)] {
        let corner = shell.sketch_point(x, y);
        shell.page_click(corner);
    }
    for msg in ["finish", "add:extrude", "value:20", "accept"] {
        shell.workspace_msg(msg);
        shell.settle_page();
    }
    shell.settle_builds();
    shell.settle_page();
}

/// Whether the open box shows `setting`, as `dump` says it.
fn shown(shell: &ShellHarness, setting: &str) -> bool {
    let line = shell.settings_dump().expect("the settings are open");
    line.contains(setting)
}

#[test]
fn a_swipe_back_in_a_tab_zooms_only_while_ctrl_is_still_down() {
    use iced::keyboard::{Event::ModifiersChanged, Modifiers};
    use iced::mouse::{Event::WheelScrolled, ScrollDelta};

    let _serial = serial();
    let mut shell = part(1440.0, 900.0);
    shell.msg("scrollinput:touchpad");
    shell.msg("tab:0");
    shell.msg("newdoc");
    for release in [true, false] {
        shell.msg("tab:1");
        shell.page_event(&iced::Event::Keyboard(ModifiersChanged(Modifiers::CTRL)));
        shell.msg("tab:2");
        if release {
            shell.page_event(&iced::Event::Keyboard(ModifiersChanged(Modifiers::empty())));
        }
        shell.msg("tab:1");
        let before = shell.camera().unwrap();
        shell.view_pointer(
            WheelScrolled {
                delta: ScrollDelta::Pixels { x: 0.0, y: 40.0 },
            },
            iced::Point::new(720.0, 450.0),
        );
        let after = shell.camera().unwrap();
        assert_ne!(before, after);
        assert_eq!(
            (before.view_height() - after.view_height()).abs() < 0.001,
            release
        );
    }
}

#[test]
fn the_projects_page_opens_the_settings_with_one_press() {
    let _serial = serial();
    for (width, height) in WINDOWS {
        let mut shell = shell(width, height);
        shell.click_text("Settings");
        assert!(shell.shows_text(BOX), "at {width}");
        for held in HOLDS {
            let at = shell.text_bounds(held);
            let at = at.unwrap_or_else(|| panic!("{held} shows at {width}"));
            assert!(at.x > 0.0 && at.x + at.width < width, "{held} at {at:?}");
        }
        let close = shell.text_bounds("Close").expect("the box has Close");
        assert!(
            close.y > 0.0 && close.y + close.height < height,
            "{close:?}"
        );
        shell.click_text("Close");
        assert!(!shell.shows_text(BOX), "at {width}");
    }
}

#[test]
fn the_scroll_bar_stands_beside_the_fields_of_a_phone() {
    let _serial = serial();
    let mut shell = shell(390.0, 844.0);
    shell.msg("settings");
    // A size of its own shows its three fields.
    shell.msg("printsize:width:205");
    let fields = shell.text_fields();
    assert!(fields.len() >= 4, "{fields:?}");
    let areas = shell.scrollers();
    let area = areas
        .into_iter()
        .filter(|area| area.width < 380.0)
        .min_by(|a, b| a.width.total_cmp(&b.width))
        .expect("the box scrolls");
    for field in fields {
        assert!(
            field.x + field.width < area.x + area.width - 10.0,
            "{field:?} in {area:?}"
        );
    }
}

#[test]
fn the_menu_of_a_title_opens_the_settings_and_holds_none_itself() {
    let _serial = serial();
    let mut shell = part(1440.0, 900.0);
    shell.msg("title_menu");
    assert!(shell.shows_text("Rename"));
    assert!(!shell.shows_text("New documents use"));
    shell.click_text("App settings\u{2026}");
    assert!(shell.shows_text(BOX));
    assert!(!shell.shows_text("Rename"), "the menu closed");
    shell.key("Escape");
    assert!(!shell.shows_text(BOX));
    shell.workspace_msg("viewmenu");
    assert!(shell.shows_text("Home view"));
    assert!(!shell.shows_text("Mouse and touch"));
}

#[test]
fn the_tool_search_finds_the_settings_by_what_somebody_looks_for() {
    let _serial = serial();
    let mut shell = part(1440.0, 900.0);
    let finds = |shell: &ShellHarness, place: &str| {
        for typed in [
            "settings",
            "preferences",
            "touchpad",
            "slicer",
            "default units",
        ] {
            let found = shell.found_tools(typed);
            assert!(
                found.contains(&(BOX.to_owned(), true)),
                "{typed} finds {found:?} in {place}"
            );
        }
        let icons = shell.icons();
        assert!(
            icons.iter().all(|(icon, _)| *icon != icara::Icon::Settings),
            "the toolbar has no button for them in {place}"
        );
    };
    finds(&shell, "a part");
    shell.msg("history");
    finds(&shell, "History");
    shell.msg("present");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    finds(&shell, "a sketch");
    shell.workspace_msg("finish");
    add_box(&mut shell);
    shell.msg("newdrawing");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Drawing"));
    finds(&shell, "a drawing");
}

#[test]
fn esc_closes_an_open_list_before_the_box() {
    let _serial = serial();
    let mut shell = shell(1440.0, 900.0);
    shell.msg("settings");
    shell.msg("printsizes");
    assert!(shell.shows_text("Creality K1 Max"));
    shell.window_key("Escape", None);
    assert!(!shell.shows_text("Creality K1 Max"));
    assert!(shell.shows_text(BOX));
    shell.window_key("Escape", None);
    assert!(!shell.shows_text(BOX));
}

#[test]
fn what_a_field_holds_is_kept_when_the_app_quits() {
    let _serial = serial();
    let mut shell = part(1440.0, 900.0);
    shell.msg("settings");
    shell.msg("settingsname:Alex");
    shell.msg("printsize:width:205");
    assert!(shell.close_window());

    let mut next = shell.another_window();
    next.msg("settings");
    assert!(shown(&next, "printer=205 x "));
    assert!(shown(&next, "name=\"Alex\""));
}

#[test]
fn the_search_field_of_a_tablet_keeps_its_room_beside_the_settings() {
    let _serial = serial();
    for width in [600.0, 744.0, 899.0, 900.0] {
        let mut shell = shell(width, 1133.0);
        shell.density(true);
        let search = shell.field_bounds("home-search");
        let search = search.expect("the header has a search field");
        shell.density(false);
        // Its text, beside the magnifier.
        assert!(search.width >= 90.0, "{search:?} at {width}");
    }
}

#[test]
fn keys_do_not_reach_the_document_behind_the_settings() {
    let _serial = serial();
    let mut shell = part(1440.0, 900.0);
    shell.msg("tab:0");
    shell.msg("newdoc");
    shell.msg("closetab:2");
    shell.msg("settings");
    shell.tab_bar_key("t");
    shell.key("s");
    shell.command_key("w");
    assert!(shell.shows_text(BOX));
    assert_eq!(shell.tab_names().len(), 1);
    shell.window_key("Escape", None);
    shell.tab_bar_key("t");
    assert_eq!(shell.tab_names().len(), 2);
}

#[test]
fn the_unit_and_the_scroll_input_are_chosen_in_the_box_and_stay_for_the_next_window() {
    let _serial = serial();
    let mut shell = part(1440.0, 900.0);
    shell.msg("settings");
    shell.click_text("Inches");
    shell.click_text("Touchpad");
    shell.click_text("Touch-sized controls");
    assert!(shown(&shell, "new documents=in scroll=Touchpad touch=true"));
    assert!(shell.touch_density());
    shell.click_text("Close");
    shell.msg("save");

    let mut next = shell.another_window();
    next.resize(1440.0, 900.0);
    next.msg("settings");
    assert!(shown(&next, "new documents=in scroll=Touchpad touch=true"));
    next.density(false);
}

#[test]
fn a_small_window_greys_the_touch_size_it_always_has() {
    let _serial = serial();
    let why = "Always on at this window size.";
    let mut shell = shell(1440.0, 900.0);
    shell.msg("settings");
    assert!(!shell.shows_text(why));
    for (width, height) in [(390.0, 844.0), (844.0, 390.0)] {
        shell.resize(width, height);
        assert!(shell.shows_text(why), "at {width}");
        shell.click_text("Touch-sized controls");
        assert!(shown(&shell, "touch=false"), "nothing changed at {width}");
    }
    shell.resize(1440.0, 900.0);
    shell.click_text("Touch-sized controls");
    assert!(shown(&shell, "touch=true"));
    shell.density(false);
}

#[test]
fn the_unit_of_a_document_is_where_the_settings_say_at_each_window_size() {
    let _serial = serial();
    for (width, height) in WINDOWS {
        let mut shell = part(width, height);
        shell.msg("settings");
        let says = "To change it, open the document's title menu at the top of the side panels and choose Length.";
        assert!(
            shell.texts().iter().any(|text| text.ends_with(says)),
            "at {width}"
        );
        shell.click_text("Close");
        if width < 900.0 {
            shell.msg("drawer");
            shell.settle_page();
        }
        // The title in the side panels, not the tab or the switcher of the same name.
        let title = (shell.texts_beside_card().into_iter())
            .filter(|(text, _)| text == "Untitled 1")
            .map(|(_, bounds)| bounds)
            .min_by(|a, b| a.x.total_cmp(&b.x));
        shell.page_click(title.expect("the title shows").center());
        assert!(shell.shows_text("Length: Millimeters"), "at {width}");
    }
}

#[test]
fn the_print_dialog_and_the_settings_show_the_same_printer() {
    let _serial = serial();
    let mut shell = part(1440.0, 900.0);
    shell.settle();
    shell.msg("settings");
    shell.msg("printsize:height:180");
    shell.msg("printtyped");
    assert!(shown(&shell, "printer=220 x 220 x 180 "));
    // One still being typed counts once the box closes.
    shell.msg("printsize:width:200");
    shell.key("Escape");
    let kept = || {
        let root = storage::layout::projects_root();
        workspace_kit::ui::library::load_state(&root).print
    };
    assert!((kept().height - 180.0).abs() < 1e-9);
    assert!((kept().width - 200.0).abs() < 1e-9);

    let on_plate = |shell: &ShellHarness, size: &str| {
        let start = format!("debug dump print: printer={size} ");
        shell.dump().iter().any(|line| line.starts_with(&start))
    };
    add_box(&mut shell);
    shell.workspace_msg("print");
    assert!(on_plate(&shell, "200 x 220 x 180"), "{:?}", shell.dump());
    shell.workspace_msg("printsize:height:240");
    shell.workspace_msg("printtyped");
    shell.msg("settings");
    assert!(shown(&shell, "printer=200 x 220 x 240 "));
    assert!(shell.shows_text("Custom size"));
    shell.msg("printsizes");
    shell.click_top_text("Prusa MK4");
    assert!(!shell.shows_text("Creality K1 Max"), "the list closed");
    shell.click_text("Close");
    assert!(on_plate(&shell, "250 x 210 x 220"), "{:?}", shell.dump());
}

#[test]
fn the_name_typed_is_the_one_a_session_shows_and_an_empty_one_changes_nothing() {
    let _serial = serial();
    let mut shell = part(1440.0, 900.0);
    shell.msg("settings");
    shell.msg("settingsname:Alex");
    shell.click_text("Close");
    shell.msg("settings");
    assert!(shown(&shell, "name=\"Alex\""));
    shell.msg("settingsname:");
    shell.click_text("Close");
    shell.msg("settings");
    assert!(shown(&shell, "name=\"Alex\""));
    shell.click_text("Close");

    let mut next = shell.another_window();
    next.msg("settings");
    assert!(shown(&next, "name=\"Alex\""), "after a restart");

    // A session started under another name changes the one here.
    shell.driver_msg("invite:Robin");
    shell.msg("settings");
    assert!(shown(&shell, "name=\"Robin\""));
}

#[test]
fn a_name_no_session_takes_says_so_under_its_field() {
    let _serial = serial();
    let mut shell = shell(390.0, 844.0);
    let says = |shell: &ShellHarness, part: &str| {
        let texts = shell.texts();
        texts.iter().any(|text| text.contains(part))
    };
    let limit = "Use 1 to 60 characters on one line.";
    shell.msg("settings");
    assert!(!says(&shell, "Your name stays"));
    let long = "Alexandra".repeat(8);
    shell.msg(&format!("settingsname:{long}"));
    assert!(says(&shell, limit));
    shell.msg("settingsname:Alex");
    assert!(!says(&shell, limit));
    shell.msg("settings:close");

    shell.msg("settings");
    shell.msg(&format!("settingsname:{long}"));
    assert!(says(&shell, &format!("{limit} Your name stays Alex.")));
    shell.msg("settingsname:");
    assert!(says(&shell, "Your name stays Alex."));
    shell.msg("settings:close");
    shell.msg("settings");
    assert!(shown(&shell, "name=\"Alex\""));
}

#[test]
fn the_connection_settings_open_over_the_settings_and_close_back_to_them() {
    let _serial = serial();
    let mut shell = shell(1440.0, 900.0);
    shell.msg("settings");
    shell.click_text("Connection settings\u{2026}");
    assert!(!shell.shows_text(BOX));
    assert!(shell.shows_text("Connection settings"));
    shell.key("Escape");
    assert!(shell.shows_text(BOX));
    shell.key("Escape");
    assert!(!shell.shows_text(BOX));
}
