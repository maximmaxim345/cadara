//! What another person writes shows in the window once a thread replayed it, and nothing the
//! person at the window does meanwhile is lost.
#![cfg(debug_driver)]

use assembly_module::assembly::Assembly;
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use iced::mouse::{Button, Event};
use modeling_module::expression::Parameter;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use module::{DataSection, Module};
use project::{ChangeBuilder, DataId, LogEntry, Project, UserId};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Another person with a copy of the project, naming what they write in turn.
struct Other {
    project: Project,
    part: DataId,
    written: u32,
}

impl Other {
    fn joins(shell: &ShellHarness, part: DataId) -> Self {
        Self {
            project: shell.project().fork_replica(UserId::new()),
            part,
            written: 0,
        }
    }

    /// Writes a parameter of the part, which reaches the window at once.
    fn writes(&mut self, shell: &mut ShellHarness) {
        let reg = modules::registry();
        let held = self.project.log_len();
        let view = self.project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let name = format!("other_{}", self.written);
        self.written += 1;
        view.open_data_by_id::<ModelingModule>(self.part)
            .unwrap()
            .apply_persistent(
                ModelingTransaction::SetParameter(Parameter::new(name, "1")),
                &mut cb,
            );
        self.project
            .apply_changes_in(cb, self.part, &reg)
            .expect("the edit applies");
        shell.entries_arrive(&self.project.log()[held..]);
    }

    /// How many of the parameters they wrote the window shows.
    fn shown(&self, shell: &ShellHarness) -> usize {
        let shown = parameters(shell, self.part);
        shown.iter().filter(|p| p.starts_with("other_")).count()
    }
}

fn parameters(shell: &ShellHarness, part: DataId) -> Vec<String> {
    let view = shell.project_view().expect("a tab is on screen");
    let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let parameters = part.persistent.parameters().iter();
    parameters.map(|p| p.name.clone()).collect()
}

/// A window on a new part.
fn part() -> (ShellHarness, DataId) {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.settle_builds();
    let part = shell.tab_data().expect("the part is on screen");
    (shell, part)
}

/// A window on a part whose sketch, a rectangle of 40 x 25 mm, is open.
fn sketching() -> (ShellHarness, DataId) {
    let (mut shell, part) = part();
    for message in ["add:sketch", "plane:xy", "tool:rect"] {
        shell.driver_msg(message);
        shell.settle_builds();
    }
    // The camera turns to the sketch once the window laid out its panels.
    shell.comes_to_rest();
    shell.settle();
    for (x, y) in [(0.0, 0.0), (40.0, 25.0)] {
        let at = shell.sketch_on_screen(x, y);
        shell.click_view(at);
    }
    shell.driver_msg("tool:select");
    shell.settle_builds();
    (shell, part)
}

/// Polls like the running app until the window shows all `other` wrote.
fn catch_up(shell: &mut ShellHarness, other: &Other) {
    let start = Instant::now();
    while other.shown(shell) < other.written as usize {
        assert!(start.elapsed() < Duration::from_secs(30), "it shows");
        std::thread::sleep(Duration::from_millis(5));
        shell.poll();
    }
}

fn dumped(shell: &ShellHarness, line: &str) -> String {
    let mut lines = shell.dump().into_iter();
    lines
        .find(|l| l.starts_with(line))
        .unwrap_or_else(|| panic!("the dump holds `{line}`"))
}

#[test]
fn a_stream_shows_in_a_few_updates_and_the_view_keeps_what_it_shows_until_then() {
    let (mut shell, part) = part();
    let mut other = Other::joins(&shell, part);
    let before = shell.project_view().unwrap();
    let start = Instant::now();
    other.writes(&mut shell);
    let kept = shell.project_view().unwrap();
    assert!(Arc::ptr_eq(&before, &kept), "it is replayed first");

    let mut shown = kept;
    let mut updates = 0;
    while other.written < 60 || other.shown(&shell) < 60 {
        if other.written < 60 {
            other.writes(&mut shell);
        }
        std::thread::sleep(Duration::from_millis(2));
        shell.poll();
        let now = shell.project_view().unwrap();
        if !Arc::ptr_eq(&shown, &now) {
            updates += 1;
            shown = now;
        }
    }
    let most = start.elapsed().as_millis() / 100 + 1;
    assert!(updates <= most, "{updates} updates, {most} at most");
}

#[test]
fn an_edit_made_while_a_replay_runs_stays() {
    let (mut shell, part) = part();
    let mut other = Other::joins(&shell, part);
    for n in 0..5 {
        other.writes(&mut shell);
        shell.driver_msg(&format!("addparam:mine_{n}=1"));
    }
    catch_up(&mut shell, &other);
    let shown = parameters(&shell, part);
    let mine = shown.iter().filter(|p| p.starts_with("mine_"));
    assert_eq!(mine.count(), 5, "{shown:?}");
    shell.driver_msg("undo");
    let shown = parameters(&shell, part);
    assert!(!shown.contains(&"mine_4".into()), "undo takes back my edit");
    assert_eq!(other.shown(&shell), 5, "and none of theirs");
}

#[test]
fn edits_closer_together_than_a_replay_do_not_hold_back_what_others_wrote() {
    let (mut shell, part) = part();
    let mut other = Other::joins(&shell, part);
    other.writes(&mut shell);
    let start = Instant::now();
    let mut mine = 0;
    while other.shown(&shell) == 0 {
        assert!(start.elapsed() < Duration::from_secs(20), "it shows");
        // Each message starts a replay or takes one in after the edit it brings.
        shell.driver_msg(&format!("addparam:mine_{mine}=1"));
        mine += 1;
    }
    assert!(mine > 3, "{mine} edits");
    let shown = parameters(&shell, part);
    let kept = shown.iter().filter(|p| p.starts_with("mine_")).count();
    assert_eq!(kept, mine);
}

/// Replaying a change that takes long holds up the window for as long, so it waits for a pause.
#[test]
fn a_long_replay_stays_off_the_window_however_many_edits_come() {
    let (mut shell, _) = part();
    shell.register::<FragileModule>();
    let mut reg = modules::registry();
    reg.register::<FragileModule>();
    let mut other = shell.project().fork_replica(UserId::new());
    let before = other.log_len();
    let view = other.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view.create_data::<FragileModule>(&mut cb);
    other.apply_changes(cb, &reg).unwrap();
    let view = other.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let open = view.open_data_by_id::<FragileModule>(data).unwrap();
    open.apply_persistent(SLOW, &mut cb);
    other.apply_changes(cb, &reg).unwrap();
    SLOW_HERE.set(0);

    shell.entries_arrive(&other.log()[before..]);
    let start = Instant::now();
    let mut mine = 0;
    while start.elapsed() < Duration::from_secs(5) {
        shell.driver_msg(&format!("addparam:mine_{mine}=1"));
        mine += 1;
    }
    assert_eq!(SLOW_HERE.get(), 0, "after {mine} edits");
    let number = |shell: &ShellHarness| {
        let view = shell.project_view().unwrap();
        let open = view.open_data_by_id::<FragileModule>(data);
        open.map(|open| open.persistent.0)
    };
    while number(&shell) != Some(SLOW) {
        assert!(start.elapsed() < Duration::from_secs(30), "it shows");
        std::thread::sleep(Duration::from_millis(5));
        shell.poll();
    }
}

/// The number whose replay takes longer than a second.
const SLOW: u32 = 500;

thread_local! {
    /// How often [`SLOW`] was replayed on this thread.
    static SLOW_HERE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The last number applied. 666 panics, [`SLOW`] takes a while.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Fragile(u32);

impl DataSection for Fragile {
    type Args = u32;

    fn apply(&mut self, args: u32) {
        assert_ne!(args, 666, "no replay gets past this");
        if args == SLOW {
            SLOW_HERE.set(SLOW_HERE.get() + 1);
            std::thread::sleep(Duration::from_millis(1200));
        }
        self.0 = args;
    }

    fn undo_history_name(_: &u32) -> String {
        "Number".into()
    }
}

#[derive(Debug, Clone, Default)]
struct FragileModule;

impl Module for FragileModule {
    type PersistentData = Fragile;
    type PersistentUserData = Fragile;
    type SessionData = Fragile;
    type SharedData = Fragile;

    fn name() -> String {
        "Fragile".into()
    }

    fn uuid() -> uuid::Uuid {
        uuid::uuid!("6a0f6a9b-52b5-4c53-8c6b-0f3a5c5f9d11")
    }

    fn version() -> u32 {
        1
    }
}

const UNREADABLE: &str = "A change by another person in New project could not be read. It and what builds on it are left out.";

#[test]
fn a_change_no_replay_gets_past_is_left_out_also_when_the_project_opens_again() {
    let (mut shell, part) = part();
    shell.msg("save");
    shell.register::<FragileModule>();
    let mut other = Other::joins(&shell, part);
    let mut faulty = shell.project().fork_replica(UserId::new());
    let mut reg = modules::registry();
    reg.register::<FragileModule>();
    let before = faulty.log_len();
    let view = faulty.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view.create_data::<FragileModule>(&mut cb);
    faulty.apply_changes(cb, &reg).unwrap();
    let view = faulty.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let open = view.open_data_by_id::<FragileModule>(data).unwrap();
    open.apply_persistent(666, &mut cb);
    faulty.apply_changes(cb, &reg).unwrap();
    let crashes = faulty.log().last().unwrap().key();

    shell.entries_arrive(&faulty.log()[before..]);
    other.writes(&mut shell);
    shell.settle_builds();
    assert_eq!(other.shown(&shell), 1);
    assert_eq!(shell.notice().as_deref(), Some(UNREADABLE));
    let waits = |shell: &ShellHarness| {
        let waiting = shell.project().waiting().map(LogEntry::key);
        waiting.collect::<Vec<_>>()
    };
    assert_eq!(waits(&shell), [crashes]);

    for _ in 0..2 {
        shell.quit();
        shell.restart();
        shell.register::<FragileModule>();
        shell.resize(1440.0, 900.0);
        shell.msg("openproject:0");
        shell.msg("opendoc:0");
        shell.settle_builds();
        assert_eq!(shell.notice().as_deref(), Some(UNREADABLE), "it says so");
        assert_eq!(other.shown(&shell), 1);
        assert_eq!(waits(&shell), [crashes], "and does not drop it");
    }
}

#[test]
fn an_open_dialog_keeps_what_was_typed() {
    let (mut shell, part) = sketching();
    shell.driver_msg("finish");
    shell.settle_builds();
    let mut other = Other::joins(&shell, part);
    shell.driver_msg("add:extrude");
    other.writes(&mut shell);
    shell.driver_msg("value:12.");
    let typed = dumped(&shell, "debug dump numbers:");
    assert!(typed.contains("12."), "{typed}");
    catch_up(&mut shell, &other);
    assert_eq!(dumped(&shell, "debug dump numbers:"), typed);
    other.writes(&mut shell);
    shell.driver_msg("value:12.5");
    shell.driver_msg("accept");
    catch_up(&mut shell, &other);
    shell.settle_builds();
    let height = shell.drawn_height().expect("the part is built");
    assert!((height - 12.5).abs() < 1e-3, "{height}");
}

/// Drags the view from `from` to `to` in steps, `between` running after each. A press held for
/// less than 120 ms would be a click.
fn drag(
    shell: &mut ShellHarness,
    from: iced::Point,
    to: iced::Point,
    mut between: impl FnMut(&mut ShellHarness),
) {
    shell.view_pointer(Event::CursorMoved { position: from }, from);
    shell.settle_builds();
    shell.view_pointer(Event::ButtonPressed(Button::Left), from);
    std::thread::sleep(Duration::from_millis(150));
    for step in 1..=8u8 {
        let at = from + (to - from) * (f32::from(step) / 8.0);
        shell.view_pointer(Event::CursorMoved { position: at }, at);
        shell.settle_builds();
        between(shell);
    }
    shell.view_pointer(Event::ButtonReleased(Button::Left), to);
    shell.settle_builds();
}

#[test]
fn a_sketch_corner_dragged_while_entries_arrive_lands_where_it_does_alone() {
    let landed = |arrive: bool| {
        let (mut shell, part) = sketching();
        let mut other = Other::joins(&shell, part);
        let from = shell.sketch_on_screen(40.0, 25.0);
        let to = shell.sketch_on_screen(55.0, 32.0);
        drag(&mut shell, from, to, |shell| {
            if arrive {
                other.writes(shell);
                catch_up(shell, &other);
            }
        });
        assert_eq!(other.shown(&shell), if arrive { 8 } else { 0 });
        dumped(&shell, "debug dump points:")
    };
    let alone = landed(false);
    assert!(alone.contains("55"), "{alone}");
    assert_eq!(landed(true), alone);
}

/// A window on the Assembly of `tests/data/edit-in-place`, where a joint lets the second part
/// turn, and the part it places.
fn assembly() -> (ShellHarness, DataId) {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    let part = placed(&shell, |assembly| assembly.instances()[0].source);
    (shell, part)
}

fn placed<R>(shell: &ShellHarness, read: impl Fn(&Assembly) -> R) -> R {
    let view = shell.project_view().unwrap();
    let assembly = shell.tab_data().unwrap();
    let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    read(data.persistent)
}

/// Turns the second part of [`assembly`] by the middle of its face.
fn turn(shell: &mut ShellHarness, between: impl FnMut(&mut ShellHarness)) {
    let window = iced::Rectangle::with_size(iced::Size::new(1440.0, 900.0));
    let camera = shell.camera().unwrap();
    let on_screen = |at| camera.world_to_screen(at, window).unwrap();
    let (from, to) = (on_screen([50.0, 20.0, 10.0]), on_screen([20.0, 40.0, 10.0]));
    drag(shell, from, to, between);
}

#[test]
fn a_part_dragged_while_entries_arrive_lands_where_it_does_alone() {
    let landed = |arrive: bool| {
        let (mut shell, part) = assembly();
        let before = placed(&shell, Assembly::clone);
        let mut other = Other::joins(&shell, part);
        turn(&mut shell, |shell| {
            if arrive {
                other.writes(shell);
                catch_up(shell, &other);
            }
        });
        let after = placed(&shell, Assembly::clone);
        assert_ne!(after, before, "the drag turns the part about its joint");
        after
    };
    assert_eq!(landed(true), landed(false));
}

#[test]
fn a_drag_let_go_as_a_replay_lands_is_written_on_what_the_window_showed() {
    let (mut shell, part) = assembly();
    let before = placed(&shell, Assembly::clone);
    let assembly = shell.tab_data().unwrap();
    shell.change_part(
        part,
        ModelingTransaction::SetParameter(Parameter::new("local".to_owned(), "1")),
    );
    shell.settle_builds();
    let mut other = Other::joins(&shell, part);
    let mine = shell.project().current_session().unwrap();
    let mut prior = None;
    let mut steps = 0;
    turn(&mut shell, |shell| {
        steps += 1;
        if steps == 8 {
            prior = Some(shell.project().log().last().unwrap().key());
            let ready = shell.next_replay_ready();
            other.writes(shell);
            ready
                .recv_timeout(Duration::from_secs(30))
                .expect("the replay sent its result");
            assert_eq!(other.shown(shell), 0, "the release sees the old view");
        }
    });
    let prior = prior.unwrap();
    assert_eq!(prior.session, mine);
    assert_ne!(placed(&shell, Assembly::clone), before);
    assert_eq!(other.shown(&shell), 1);
    let turned = shell
        .project()
        .log()
        .iter()
        .rfind(|entry| {
            entry.key().session == mine
                && entry.scope() == Some(assembly)
                && entry.changes_the_design()
        })
        .expect("the drag is written");
    assert!(turned.key().lamport > prior.lamport);
    let seen = turned.seen().unwrap();
    assert!(seen.contains(&prior), "{seen:?}");
    let theirs = other.project.current_session().unwrap();
    assert!(seen.iter().all(|key| key.session != theirs), "{seen:?}");
}

#[test]
fn what_waits_when_the_window_closes_shows_when_the_project_opens_again() {
    let (mut shell, part) = part();
    shell.msg("save");
    let mut other = Other::joins(&shell, part);
    other.writes(&mut shell);
    assert_eq!(other.shown(&shell), 0);
    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle_builds();
    assert_eq!(other.shown(&shell), 1);
}

#[test]
fn what_arrived_shows_after_a_look_at_another_project() {
    let (mut shell, part) = part();
    let mut other = Other::joins(&shell, part);
    other.writes(&mut shell);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    assert_ne!(shell.tab_data(), Some(part));
    shell.settle_builds();
    shell.msg("tab:1");
    assert_eq!(shell.tab_data(), Some(part));
    assert_eq!(other.shown(&shell), 1, "it was replayed meanwhile");
}

/// A window on a new assembly alone, with its inline part edited in place.
fn inline_part() -> (ShellHarness, DataId) {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newassembly");
    shell.workspace_msg("newpart");
    shell.settle();
    assert!(shell.in_place().is_some());
    let part = shell.tab_data().expect("the part is edited in place");
    (shell, part)
}

#[test]
fn a_deleted_document_closes_with_a_word_and_its_dialog_comes_back_with_it() {
    for (dialog, in_place) in [(false, false), (true, false), (true, true)] {
        let (mut shell, part) = if in_place { inline_part() } else { part() };
        if dialog {
            shell.driver_msg("add:extrude");
            shell.driver_msg("value:77");
        }
        let mut other = Other::joins(&shell, part);
        let reg = modules::registry();
        let held = other.project.log_len();
        let view = other.project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let document = view.owner_of(part).expect("the document of the part");
        view.open_document(document).unwrap().delete(&mut cb);
        other.project.apply_changes(cb, &reg).unwrap();
        shell.entries_arrive(&other.project.log()[held..]);
        let start = Instant::now();
        while shell.tab_data().is_some() {
            assert!(start.elapsed() < Duration::from_secs(30), "the tab closes");
            std::thread::sleep(Duration::from_millis(5));
            shell.poll();
        }
        let kept = if dialog {
            " Your open dialog comes back if they undo that before you close Hinagata."
        } else {
            ""
        };
        let told = format!("Untitled 1 was deleted by another person.{kept}");
        assert_eq!(shell.file_banner(), Some(told.as_str()));

        let held = other.project.log_len();
        other.project.undo();
        shell.entries_arrive(&other.project.log()[held..]);
        while !shell.shows_text("Untitled 1") {
            assert!(start.elapsed() < Duration::from_secs(60), "it is back");
            std::thread::sleep(Duration::from_millis(5));
            shell.poll();
        }
        shell.msg("opendoc:0");
        shell.settle_builds();
        if in_place {
            shell.workspace_msg("partinplace:0");
            shell.settle_builds();
        }
        assert_eq!(shell.shows_text("Accept"), dialog, "{:?}", shell.texts());
    }
}
