//! History opens at once and lists the changes once they are read (`docs/specs/history.md`
//! section 2, "While the changes are read").
//!
//! The shell sets the projects folder process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::{Mutex, MutexGuard, PoisonError};

fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

const READING: &str = "Reading the changes…";
const READING_NEW: &str = "Reading new changes…";

fn add_datum(shell: &mut ShellHarness) {
    shell.workspace_msg("add:datum");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("accept");
}

/// A Part with two datums, in a window that waits for the history as long as the real one does.
fn part() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Workshop");
    shell.msg("newdoc");
    add_datum(&mut shell);
    add_datum(&mut shell);
    shell.settle();
    shell.read_history_like_the_window(false);
    shell
}

fn marks(shell: &ShellHarness) -> Vec<String> {
    let mut lines = shell.history_dump();
    lines.retain(|line| line.contains("history mark"));
    lines
}

fn has(shell: &ShellHarness, text: &str) -> bool {
    shell.history_dump().iter().any(|line| line.contains(text))
}

/// Renames the document on screen, as another tab or person does.
fn rename(shell: &mut ShellHarness, name: &str) {
    let data = shell.tab_data().expect("a tab is open");
    shell.change_project(|view, cb| {
        let document = view.owner_of(data).expect("a document holds it");
        let document = view.open_document(document).expect("it is there");
        document.rename(cb, name);
    });
}

/// Draws frames until the history is read.
fn read(shell: &mut ShellHarness) {
    shell.msg("historyhold:off");
    shell.settle();
}

#[test]
fn history_shows_the_present_and_says_that_it_reads_the_changes() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("historyhold:on");
    shell.msg("history");
    assert!(shell.shows_text(READING));
    assert!(shell.shows_text("Close History"));
    assert!(shell.shows_text("Read only · Present"));
    assert!(!shell.shows_text("No earlier versions."));
    assert_eq!(marks(&shell).len(), 1, "{:?}", shell.history_dump());
    let leaves = shell.text_bounds("Close History");
    read(&mut shell);
    assert!(!shell.shows_text(READING));
    assert!(
        has(&shell, "selected present"),
        "{:?}",
        shell.history_dump()
    );
    assert_eq!(marks(&shell).len(), 3, "{:?}", marks(&shell));
    assert_eq!(shell.text_bounds("Close History"), leaves, "nothing moves");
    shell.msg("historyprev");
    assert!(has(&shell, "selected change"), "{:?}", shell.history_dump());
}

#[test]
fn the_page_reads_the_same_changes_as_a_thread() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("history");
    shell.settle();
    let away = shell.history_dump();
    shell.msg("present");
    shell.read_history_like_the_window(true);
    shell.msg("history");
    shell.settle();
    assert_eq!(shell.history_dump(), away);
}

#[test]
fn the_keys_work_while_the_changes_are_read() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("historyhold:on");
    shell.msg("history");
    for key in ["ArrowLeft", "ArrowRight", "Home", "End"] {
        shell.key(key);
        assert!(has(&shell, "selected present"), "{key}");
    }
    shell.key("Escape");
    assert!(shell.history_dump().is_empty(), "Esc leaves History");
    read(&mut shell);
    assert!(shell.history_dump().is_empty(), "and it stays left");
    assert!(!shell.shows_text(READING));
}

#[test]
fn a_change_while_the_first_list_is_read_is_on_it() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("historyhold:on");
    shell.msg("history");
    rename(&mut shell, "Foot");
    assert!(shell.shows_text(READING));
    assert_eq!(marks(&shell).len(), 1, "{:?}", shell.history_dump());
    read(&mut shell);
    assert!(has(&shell, "\"Renamed to Foot\""), "{:?}", marks(&shell));
    assert!(
        has(&shell, "selected present"),
        "{:?}",
        shell.history_dump()
    );
}

#[test]
fn a_change_later_keeps_the_list_and_the_selection_until_it_is_read() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("history");
    shell.settle();
    shell.msg("historypoint:2");
    shell.msg("historyzoom:4");
    shell.settle();
    let before = shell.history_dump();
    shell.msg("historyhold:on");
    rename(&mut shell, "Foot");
    std::thread::sleep(std::time::Duration::from_millis(120));
    shell.poll();
    let mut waiting = shell.history_dump();
    waiting.retain(|line| !line.contains(READING_NEW));
    assert_eq!(waiting, before, "the whole list from before");
    assert!(has(&shell, READING_NEW));
    // Newer than what is read by now.
    rename(&mut shell, "Shelf");
    read(&mut shell);
    assert!(!has(&shell, READING_NEW));
    let dump = shell.history_dump();
    assert!(has(&shell, "selected change 2 of"), "{dump:?}");
    for name in ["Foot", "Shelf"] {
        assert!(has(&shell, &format!("\"Renamed to {name}\"")), "{dump:?}");
    }
    let zoom = |dump: &[String]| {
        let line = dump.iter().find(|line| line.contains(" zoom "));
        let at = line.and_then(|line| line.split(" zoom ").nth(1));
        at.map(|at| at.split(' ').next().map(str::to_owned))
    };
    assert_eq!(zoom(&dump), zoom(&before));
}

#[test]
fn branches_take_their_room_before_they_are_read() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("branch:new:Tall");
    add_datum(&mut shell);
    shell.msg("historyhold:on");
    shell.msg("history");
    assert!(shell.shows_text(READING));
    let leaves = shell.text_bounds("Close History");
    read(&mut shell);
    assert_eq!(shell.text_bounds("Close History"), leaves, "nothing moves");
    shell.msg("branchpick:Main");
    assert!(shell.shows_text("Switch to Main"));
}

/// Draws a frame, no sooner after the last one than the window does.
fn frame(shell: &mut ShellHarness) {
    std::thread::sleep(std::time::Duration::from_millis(17));
    shell.poll();
}

/// How many frames the first list of the changes takes.
fn frames_to_open(shell: &mut ShellHarness) -> usize {
    shell.msg("history");
    let mut frames = 1;
    while shell.shows_text(READING) {
        frame(shell);
        frames += 1;
        assert!(frames < 500, "the list comes");
    }
    frames
}

fn renames(shell: &ShellHarness) -> usize {
    let named = |line: &String| line.contains("\"Renamed to ");
    marks(shell).iter().filter(|line| named(line)).count()
}

#[test]
fn changes_that_keep_coming_leave_time_for_the_list() {
    let _serial = serial();
    let mut shell = part();
    shell.read_history_in_parts();
    let quiet = frames_to_open(&mut shell);
    assert!(quiet > 6, "a change comes in while it reads: {quiet}");
    shell.msg("present");

    shell.msg("history");
    let mut listed = Vec::new();
    let mut made = 0;
    for n in 0..5 * quiet {
        if n % (quiet / 2) == 0 {
            rename(&mut shell, &format!("Name {n}"));
            made += 1;
        }
        frame(&mut shell);
        if !shell.shows_text(READING) {
            assert!(has(&shell, "selected present"), "nobody picked another");
            listed.push(renames(&shell));
        }
    }
    let late = 5 * quiet - listed.len();
    assert!(late <= 2 * quiet, "{late} frames for {quiet}");
    assert!(listed.is_sorted(), "{listed:?}");
    assert!(listed.last() > listed.first(), "it goes on: {listed:?}");
    shell.settle();
    assert_eq!(renames(&shell), made, "{:?}", marks(&shell));
    assert!(has(&shell, "selected present"));
}

#[test]
fn many_messages_before_a_frame_read_a_single_slice() {
    let _serial = serial();
    let mut shell = part();
    shell.read_history_in_parts();
    let slices = frames_to_open(&mut shell);
    shell.msg("present");
    let start = std::time::Instant::now();
    shell.msg("history");
    // Without looking at the page, which takes longer than a frame here.
    while shell.reads_history() {
        shell.poll();
    }
    let least = std::time::Duration::from_millis(15) * u32::try_from(slices - 1).expect("few");
    assert!(
        start.elapsed() >= least,
        "{slices} slices in {:?}",
        start.elapsed()
    );
}

#[test]
fn a_branch_from_the_present_takes_changes_the_list_lacks() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("history");
    shell.settle();
    shell.msg("historyhold:on");
    rename(&mut shell, "Foot");
    assert!(!has(&shell, "Renamed to Foot"), "{:?}", marks(&shell));
    shell.msg("branchfromhere");
    assert!(
        shell
            .texts()
            .iter()
            .any(|text| text.contains("as it is now on Main")),
        "{:?}",
        shell.texts()
    );
    shell.msg("branchname:Tall");
    shell.msg("branchaccept");
    read(&mut shell);
    let view = shell.project_view().expect("a project is open");
    let names: Vec<_> = view.documents().map(|d| d.name().into_owned()).collect();
    assert_eq!(names, ["Foot"]);
}

#[test]
fn a_later_list_that_can_not_be_read_closes_history_and_says_so() {
    let _serial = serial();
    for starts in [true, false] {
        let mut shell = part();
        shell.msg("history");
        shell.settle();
        shell.break_history_readings(starts);
        rename(&mut shell, "Foot");
        shell.settle();
        assert!(shell.history_dump().is_empty(), "starts {starts}");
        let told = "History could not read the changes of this project.";
        assert!(shell.shows_text(told), "{starts}: {:?}", shell.texts());
        // The first list says the same.
        shell.msg("history");
        shell.settle();
        assert!(shell.history_dump().is_empty(), "starts {starts}");
        assert!(shell.shows_text(told), "{starts}: {:?}", shell.texts());
    }
}
