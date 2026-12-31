//! What a greyed Move and the Interference panel of an assembly say while its model builds, and
//! what the notice of the build says Stop does.

use cadara_lib::harness::ShellHarness;
use std::path::Path;

const BUILDING: &str = "The model is building";
const TOO_FEW: &str = "Show two parts to check them.";

/// The saved project of an assembly joining a part placed twice, with the part open.
fn project() -> ShellHarness {
    let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    shell
}

fn insert(shell: &mut ShellHarness) {
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
}

/// An assembly placing a grounded and a free part, opened again while its builds are held back.
fn free_part_while_it_builds() -> ShellHarness {
    let mut shell = project();
    shell.msg("newassembly");
    for _ in 0..2 {
        insert(&mut shell);
        shell.settle();
    }
    shell.msg("closetab:2");
    shell.hold_first_builds();
    shell.msg("opendoc:2");
    shell
}

/// What the menu of the part `n` says beside Move, its key while it can move.
fn move_entry(shell: &mut ShellHarness, n: usize) -> String {
    shell.workspace_msg(&format!("partmenu:{n}"));
    let texts = shell.texts();
    let entry = texts.iter().rposition(|text| text == "Move");
    texts[entry.expect("the menu lists Move") + 1].clone()
}

fn shows_lock(shell: &ShellHarness) -> bool {
    let dump = shell.dump();
    let handles = dump.iter().find(|line| line.contains("dump handles"));
    !handles
        .expect("the dump has the handles")
        .contains("lock=None")
}

#[test]
fn move_says_the_first_model_builds() {
    let mut shell = free_part_while_it_builds();
    assert_eq!(move_entry(&mut shell, 0), "Grounded, unground it first");
    assert_eq!(move_entry(&mut shell, 1), BUILDING);
    shell.workspace_msg("part:1");
    shell.workspace_msg("move");
    assert_eq!(shell.notice().as_deref(), Some(BUILDING));
    assert!(!shows_lock(&shell), "nothing holds the part");

    shell.land_builds();
    assert_eq!(move_entry(&mut shell, 1), "M");
}

#[test]
fn move_names_a_joint_only_once_the_model_is_built() {
    let mut shell = project();
    shell.hold_first_builds();
    shell.msg("opendoc:1");
    assert_eq!(move_entry(&mut shell, 1), BUILDING);
    shell.land_builds();
    assert_eq!(move_entry(&mut shell, 1), "Placed by Revolute 1");
}

#[test]
fn move_says_the_model_builds_after_an_insert_and_an_unground() {
    let mut shell = free_part_while_it_builds();
    shell.land_builds();
    insert(&mut shell);
    assert_eq!(move_entry(&mut shell, 2), BUILDING);
    assert_eq!(move_entry(&mut shell, 1), "M", "the built parts move");
    shell.land_builds();
    assert_eq!(move_entry(&mut shell, 2), "M");

    shell.workspace_msg("ground:0");
    assert_eq!(move_entry(&mut shell, 0), BUILDING);
    shell.land_builds();
    assert_eq!(move_entry(&mut shell, 0), "M");
}

#[test]
fn interference_says_the_first_model_builds() {
    let mut shell = free_part_while_it_builds();
    shell.workspace_msg("interference");
    assert!(shell.shows_text(BUILDING), "{:#?}", shell.texts());
    assert!(!shell.shows_text(TOO_FEW));

    shell.land_undrawn();
    assert!(!shell.shows_text(TOO_FEW), "{:#?}", shell.texts());
    shell.land_builds();
    assert!(!shell.shows_text(BUILDING));
    assert!(shell.shows_text("Checks the 2 shown parts."));

    shell.workspace_msg("parthide:1");
    shell.land_builds();
    assert!(shell.shows_text(TOO_FEW), "{:#?}", shell.texts());
}

/// How many placed parts the view shows.
fn placed(shell: &ShellHarness) -> usize {
    let shown = |line: &&String| line.contains("dump instance:") && line.contains("bounds=Some");
    shell.dump().iter().filter(shown).count()
}

#[test]
fn stop_in_the_first_build_leaves_the_view_empty_until_the_next_change() {
    const EMPTY: &str = "Stop leaves the view empty until the next change.";
    const BEFORE: &str = "Stop shows the model from before this change.";
    // The notice tells what Stop does once a build ran 2 s.
    let long = std::time::Duration::from_millis(2100);
    let mut shell = project();
    shell.hold_first_builds();
    shell.msg("opendoc:1");
    std::thread::sleep(long);
    shell.poll();
    assert!(shell.shows_text(EMPTY), "{:#?}", shell.texts());
    shell.msg("build:stop");
    shell.land_builds();
    assert_eq!(placed(&shell), 0, "nothing shows");

    insert(&mut shell);
    shell.land_builds();
    assert_eq!(placed(&shell), 3, "the next change shows all of it");

    insert(&mut shell);
    std::thread::sleep(long);
    shell.poll();
    assert!(shell.shows_text(BEFORE), "{:#?}", shell.texts());
    assert!(!shell.shows_text(EMPTY));
    shell.msg("build:stop");
    shell.land_builds();
    assert_eq!(placed(&shell), 3, "the model from before stays");
}
