//! What the main pages and panels draw reads where it lies, by the contrast of WCAG 2.2
//! (`docs/specs/ux-core.md` 6.7).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

const DESKTOP: (f32, f32) = (1440.0, 900.0);
const PHONE: (f32, f32) = (390.0, 844.0);

/// Least contrast of text (WCAG 1.4.3) and of icons (WCAG 1.4.11).
const TEXT: f32 = 4.5;
const ICON: f32 = 3.0;

/// The texts and icons too weak for what they lie on, with the mouse away from them all and, on
/// a desktop, on each of them. A control that takes no press may be weak, not what says why.
fn weak(shell: &mut ShellHarness, page: &str, width: f32) -> BTreeSet<String> {
    let page = &format!("{page} at {width}");
    let mut weak = BTreeSet::new();
    let mut measure = |shell: &mut ShellHarness| {
        let drawn = shell.ui_drawn();
        for one in &drawn {
            let least = if one.icon { ICON } else { TEXT };
            if !one.greyed && one.contrast() < least {
                let (what, ratio) = (&one.what, one.contrast());
                weak.insert(format!(
                    "{page}: {what:?} has {ratio:.2}:1 in {:?}",
                    one.ink
                ));
            }
        }
        drawn
    };
    shell.ui_move(iced::Point::new(-10.0, -10.0));
    let resting = measure(shell);
    assert!(resting.len() > 5, "{page} draws {resting:?}");
    if width < DESKTOP.0 {
        // A finger rests on nothing.
        return weak;
    }
    let mut rows = BTreeSet::new();
    for one in resting {
        let at = one.bounds.center();
        #[allow(clippy::cast_possible_truncation, reason = "a place in a window")]
        let place = ((at.x / 40.0) as i32, (at.y / 12.0) as i32);
        if rows.insert(place) {
            shell.ui_move(at);
            measure(shell);
        }
    }
    shell.ui_move(iced::Point::new(-10.0, -10.0));
    weak
}

/// The weak texts and icons of a page at both sizes, `open` bringing it up in a new window.
fn at_both_sizes(page: &str, open: impl Fn(&mut ShellHarness)) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for (width, height) in [DESKTOP, PHONE] {
        let mut shell = ShellHarness::first_launch();
        shell.resize(width, height);
        open(&mut shell);
        shell.settle_page();
        found.append(&mut weak(&mut shell, page, width));
    }
    found
}

/// A new Part with a sketched plate and a datum.
fn part(shell: &mut ShellHarness) {
    let send = |shell: &mut ShellHarness, lines: &[&str]| {
        for line in lines {
            shell.workspace_msg(line);
            shell.settle_page();
        }
    };
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    send(shell, &["add:sketch", "plane:xy", "tool:rect"]);
    for (x, y) in [(0.0, 0.0), (40.0, 25.0)] {
        let at = shell.sketch_on_screen(x, y);
        shell.click_view(at);
        shell.settle_page();
    }
    send(shell, &["accept", "add:extrude", "accept"]);
    send(shell, &["add:datum", "plane:xy", "accept"]);
    let steps = shell.dump().join("\n");
    assert!(steps.contains("Extrude 1"), "{steps}");
}

fn none() -> BTreeSet<String> {
    BTreeSet::new()
}

#[test]
fn the_projects_page_reads() {
    let _serial = serial();
    let mut found = at_both_sizes("Projects", |_| ());
    found.append(&mut at_both_sizes("A project", |shell| {
        shell.msg("newproject:Personal");
        shell.msg("newfolder:Holders");
        shell.msg("newdoc");
        shell.msg("tab:0");
    }));
    assert_eq!(found, none());
}

#[test]
fn the_settings_read() {
    let _serial = serial();
    assert_eq!(
        at_both_sizes("Settings", |shell| shell.msg("settings")),
        none()
    );
}

#[test]
fn a_part_with_its_dialogs_reads() {
    let _serial = serial();
    let mut found = at_both_sizes("A Part", part);
    found.append(&mut at_both_sizes("Extrude", |shell| {
        part(shell);
        shell.workspace_msg("edit:1");
    }));
    found.append(&mut at_both_sizes("A sketch", |shell| {
        part(shell);
        shell.workspace_msg("edit:0");
    }));
    found.append(&mut at_both_sizes("The tool search", |shell| {
        part(shell);
        shell.msg("toolsearch");
    }));
    found.append(&mut at_both_sizes("History", |shell| {
        part(shell);
        shell.msg("history");
    }));
    assert_eq!(found, none());
}

#[test]
fn an_assembly_reads() {
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut found = none();
    for (width, height) in [DESKTOP, PHONE] {
        let mut shell = ShellHarness::with_projects(&projects);
        shell.resize(width, height);
        shell.msg("openproject:0");
        shell.msg("opendoc:1");
        shell.settle_page();
        found.append(&mut weak(&mut shell, "An Assembly", width));
        shell.workspace_msg("add:joint");
        shell.settle_page();
        found.append(&mut weak(&mut shell, "Joint", width));
    }
    assert_eq!(found, none());
}

#[test]
fn a_drawing_reads() {
    let _serial = serial();
    let found = at_both_sizes("A Drawing", |shell| {
        part(shell);
        shell.msg("newdrawing");
    });
    assert_eq!(found, none());
}
