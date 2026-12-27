//! Under touch density every control a finger taps is at least 44 px across both ways, also
//! where it draws smaller, so a near miss reaches it and not its neighbour.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::Rectangle;
use std::sync::{Mutex, MutexGuard, PoisonError};

const FINGER: f32 = 44.0;
const STEP: f32 = 2.0;

fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A Part with a sketch and the parameter `height`, at touch density in a `width` by `height`
/// window.
fn part(width: f32, height: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell.density(true);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("finish");
    shell.workspace_msg("addparam:height=10");
    shell.key("Escape");
    shell
}

/// Document `index` of `tests/data/edit-in-place`, a drilled plate and its assembly, in a `width`
/// by `height` phone window.
fn pair(width: f32, height: f32, index: usize) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(width, height);
    shell.msg("openproject:0");
    shell.msg(&format!("opendoc:{index}"));
    shell.settle();
    shell
}

/// What a tap in `area` sends that answers less than a finger, leaving out what follows the
/// finger anywhere (the view, a hover, a press outside a panel). A control cut at the edge of a
/// row that scrolls sideways counts as wide as it is once a swipe brought it in.
fn too_small(shell: &ShellHarness, area: Rectangle) -> Vec<String> {
    const ANYWHERE: [&str; 7] = [
        "Viewport",
        "CursorMoved",
        "PressOutside",
        "Touched",
        "Hover",
        "Enter(",
        "Exit(",
    ];
    let small = |region: &Rectangle| region.width < FINGER || region.height < FINGER;
    shell
        .tap_regions(area, STEP)
        .into_iter()
        .filter(|(message, _)| !ANYWHERE.iter().any(|word| message.contains(word)))
        .filter(|(_, region)| small(region))
        .map(|(message, region)| {
            let from = region.center();
            let to = iced::Point::new(from.x - 2.0 * FINGER, from.y);
            let whole = (shell
                .tap_regions_after(Some([from, to]), area, STEP)
                .into_iter())
            .find_map(|(other, region)| (other == message).then_some(region));
            (message, whole.unwrap_or(region))
        })
        .filter(|(_, region)| small(region))
        .map(|(message, region)| format!("{message} answers {}x{}", region.width, region.height))
        .collect()
}

#[test]
fn every_toolbar_control_answers_a_finger_under_touch_density() {
    let _serial = serial();
    let shell = part(820.0, 1180.0);

    let toolbar = Rectangle::new(iced::Point::ORIGIN, iced::Size::new(820.0, 120.0));

    let mut small = too_small(&shell, toolbar);
    small.retain(|control| !control.starts_with("Tab("));
    assert_eq!(small, Vec::<String>::new());
}

#[test]
fn the_parameters_answer_a_finger_under_touch_density() {
    let _serial = serial();
    let mut shell = part(390.0, 844.0);
    shell.msg("drawer");
    let down_the_values =
        Rectangle::new(iced::Point::new(150.0, 0.0), iced::Size::new(STEP, 844.0));

    let (_, value) = shell
        .tap_regions(down_the_values, STEP)
        .into_iter()
        .find(|(message, _)| message.contains("EditValue(\"height\")"))
        .expect("the drawer lists the parameter");

    assert!(value.height >= FINGER, "{value:?}");
    shell.workspace_msg("editparam:height");
    let fields = shell.text_fields();
    assert!(!fields.is_empty(), "editing a parameter shows its fields");
    for field in fields {
        assert!(
            field.height >= FINGER,
            "the field at {:?} is {} px tall",
            field.position(),
            field.height
        );
    }
}

#[test]
fn the_close_button_of_a_tab_is_a_finger_wide_beside_a_long_name() {
    let _serial = serial();
    let mut shell = part(1180.0, 820.0);
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");

    let strip = Rectangle::new(iced::Point::ORIGIN, iced::Size::new(600.0, 38.0));
    let close = shell
        .tap_regions(strip, STEP)
        .into_iter()
        .find(|(message, _)| message.contains("Close("))
        .expect("the tab strip closes tabs");

    assert!(close.1.width >= FINGER, "{close:?}");
}

#[test]
fn the_clear_button_of_a_pick_chip_is_a_finger_wide() {
    let _serial = serial();
    let mut shell = pair(390.0, 844.0, 1);
    shell.workspace_msg("editjoint:0");

    let chip = Rectangle::new(iced::Point::new(300.0, 460.0), iced::Size::new(90.0, 80.0));
    let (_, clear) = shell
        .tap_regions(chip, STEP)
        .into_iter()
        .find(|(message, _)| message.contains("Clear(First)"))
        .expect("the joint's first snap can be cleared");

    assert!(clear.width >= FINGER && clear.height >= FINGER, "{clear:?}");
}

#[test]
fn every_extent_of_an_extrude_answers_a_finger_in_the_landscape_sheet() {
    let _serial = serial();
    let mut shell = pair(844.0, 390.0, 0);
    shell.workspace_msg("add:extrude");

    let rows = Rectangle::new(iced::Point::new(0.0, 120.0), iced::Size::new(320.0, 110.0));
    let extents: Vec<_> = shell
        .tap_regions(rows, STEP)
        .into_iter()
        .filter(|(message, _)| message.contains("SetExtrudeExtent"))
        .collect();

    assert_eq!(extents.len(), 5, "{extents:?}");
    for (message, region) in extents {
        assert!(
            region.width >= FINGER && region.height >= FINGER,
            "{message} answers {region:?}"
        );
    }
}

#[test]
fn a_limit_keeps_its_label_in_place_and_its_box_a_finger_wide_when_checked() {
    /// The box of a checkbox and the gap after it, which its text's bounds count in.
    const BOX: f32 = 22.0;
    let _serial = serial();
    // A wide window shows the whole dialog at once, a phone only a short sheet of it.
    for (width, height) in [(390.0, 844.0), (1400.0, 1100.0)] {
        let mut shell = pair(width, height, 1);
        shell.density(true);
        shell.workspace_msg("editjoint:0");
        if shell.text_bounds("Minimum angle").is_none() {
            shell.workspace_msg("limits");
        }
        let label = |shell: &ShellHarness| shell.text_bounds("Minimum angle").expect("the limit");
        let unchecked = label(&shell);

        shell.workspace_msg("jlimit:minimum_angle");
        let checked = label(&shell);

        assert!(
            (checked.x - unchecked.x - BOX).abs() < 0.5,
            "the label moved from {unchecked:?} to {checked:?} at {width} px"
        );
        if width < 600.0 {
            continue;
        }
        let around = Rectangle::new(
            iced::Point::new(checked.x - 60.0, checked.center_y() - 40.0),
            iced::Size::new(100.0, 80.0),
        );
        let (_, toggle) = shell
            .tap_regions(around, STEP)
            .into_iter()
            .find(|(message, _)| message.contains("ToggleLimit(MinAngle)"))
            .expect("a tap on the box unchecks the limit");
        assert!(
            toggle.width >= FINGER && toggle.height >= FINGER,
            "{toggle:?}"
        );
    }
}

#[test]
fn the_logo_of_the_header_stays_level_under_touch_density() {
    let _serial = serial();
    for touch in [false, true] {
        let mut shell = ShellHarness::new();
        shell.resize(1400.0, 900.0);
        shell.density(touch);
        shell.msg("newproject:Personal");
        let mark = shell.logo_mark().expect("the mark shows");
        let name = shell.text_bounds("Hinagata").expect("the name shows");
        let apart = (mark.center_y() - name.center_y()).abs();
        assert!(
            apart < 0.5,
            "the mark lies at {mark:?}, the name at {name:?}"
        );
        assert!(mark.x + mark.width < name.x, "{mark:?} beside {name:?}");
    }
}

/// The loading page moves its own mark onto this one (`docs/specs/web.md`).
#[test]
fn the_mark_of_the_logo_is_found_on_every_window_size() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    let mark = shell.logo_mark().expect("the Projects page shows the mark");
    assert_eq!(mark.size(), iced::Size::new(32.0, 32.0));
    assert!(mark.x > 0.0 && mark.y > 0.0 && mark.y < 110.0, "{mark:?}");
    for (width, height) in [(390.0, 844.0), (320.0, 568.0), (844.0, 390.0)] {
        shell.resize(width, height);
        let mark = shell.logo_mark().expect("a phone shows the mark too");
        assert_eq!(mark.size(), iced::Size::new(32.0, 32.0));
        assert!(mark.x > 0.0 && mark.y > 0.0 && mark.y < 110.0, "{mark:?}");
    }
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    assert_eq!(shell.logo_mark(), None, "a document has none");
}

#[test]
fn the_smallest_tablet_keeps_the_mark_of_the_logo_whole() {
    let _serial = serial();
    for touch in [false, true] {
        let mut shell = ShellHarness::new();
        shell.density(touch);
        for page in ["the first page", "a project"] {
            for width in [600.0, 640.0, 768.0] {
                shell.resize(width, 1024.0);
                let mark = shell.logo_mark().expect("the header shows the mark");
                let whole = iced::Size::new(32.0, 32.0);
                assert_eq!(mark.size(), whole, "{mark:?} on {page} {width} px wide");
                if page == "the first page" {
                    for button in ["Join with a code", "Import"] {
                        let shown = shell.text_bounds(button);
                        assert!(shown.is_some(), "{button} on a page {width} px wide");
                    }
                }
            }
            shell.msg("newproject:Personal");
        }
    }
}

#[test]
fn a_project_on_an_upright_tablet_leaves_only_the_mark_of_the_logo() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1024.0, 1366.0);
    shell.density(true);
    assert!(
        shell.text_bounds("Hinagata").is_some(),
        "the first page names the app"
    );
    shell.resize(768.0, 1024.0);
    shell.msg("newproject:Personal");
    assert!(shell.logo_mark().is_some());
    assert_eq!(shell.text_bounds("Hinagata"), None);
    shell.resize(1400.0, 900.0);
    assert!(
        shell.text_bounds("Hinagata").is_some(),
        "a wide window has room"
    );
}

#[test]
fn a_tablet_held_upright_shows_the_name_of_a_project() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(820.0, 1180.0);
    shell.density(true);
    shell.msg("newproject:Personal");
    shell.msg("renameproject:0");
    shell.msg("draft:Bench_vise_2");
    shell.msg("submitdraft");

    let name = shell
        .text_bounds("Bench vise 2")
        .expect("the name is whole");
    assert!(name.y < 70.0, "the first name is the header's: {name:?}");
    let whole = shell
        .texts()
        .iter()
        .filter(|t| *t == "Bench vise 2")
        .count();
    assert_eq!(whole, 2, "the header and the heading");
    // The search keeps 200 px at the right edge.
    let search = 820.0 - 16.0 - 200.0;
    assert!(name.x + name.width < search, "{name:?} under the search");
}
