//! Times what a user waits for on projects as they are after some weeks, some months and a year,
//! made by [`generate`], and reads the memory they take.
//!
//! `cargo bench -p cadara --features debug-driver --bench large -- [size] [case]` runs the shell
//! without a window on the sizes and cases whose names contain these, each size in a process of
//! its own. It prints the median, the 90th percentile and the slowest sample of each row and
//! the median of the time on a core, which a busy machine doesn't stretch. Rows
//! named `log:` time the project crate alone, `shell:` what the app does on the UI thread, with
//! the wait for the kernel's threads left out, and `memory:` what the process holds. The cases are
//! `log`, `part`, `assembly` and `hour`, the work of an hour in one part.
//! `LARGE_EDITS=<n>` sets how many edits the hour of work holds, 240 by default.
//! `LARGE_WRITE=<folder>` also writes each project there as a `.cadara` file the app opens.

mod generate;

use cadara_lib::harness::{headless_renderer, ShellHarness};
use generate::{Generated, Size, FIRST_PART, IMPORTED, SIZES};
use iced::mouse::{Button, Event};
use iced::Point;
use project::{BranchId, ChangeBuilder, ModuleRegistry, Project};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use storage::files::{archive_project, deserialize_project, serialize_project};

/// The time between two frames, which a row over it makes the user miss.
const FRAME: Duration = Duration::from_micros(16_667);

/// Bytes Rust code holds. What the kernel holds shows in the resident memory alone.
static HELD: AtomicUsize = AtomicUsize::new(0);

struct Counting;

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        HELD.fetch_add(layout.size(), Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Relaxed);
        System.dealloc(at, layout);
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        HELD.fetch_add(layout.size(), Relaxed);
        System.alloc_zeroed(layout)
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        HELD.fetch_add(size, Relaxed);
        HELD.fetch_sub(layout.size(), Relaxed);
        System.realloc(at, layout, size)
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn main() {
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .collect();
    if let [run, size, case] = &args[..] {
        if run == "run" {
            let size = SIZES.iter().find(|s| s.name == size).expect("a size");
            return measure(size, case);
        }
    }
    let size = args.first().map_or("", String::as_str);
    let case = args.get(1).map_or("", String::as_str);
    // A shell keeps the projects folder of the first one in its process.
    let program = std::env::current_exe().expect("the program has a path");
    println!("| Size | Case | Samples | On a core | Median | p90 | Max |");
    println!("|---|---|---|---|---|---|---|");
    for size in SIZES.iter().filter(|s| s.name.contains(size)) {
        let run = std::process::Command::new(&program)
            .args(["run", size.name, case])
            .status();
        assert!(
            run.expect("the program starts").success(),
            "{} fails",
            size.name
        );
    }
}

/// Prints the rows of one size.
struct Report {
    size: &'static str,
}

impl Report {
    fn times(&self, case: &str, samples: Vec<Took>) {
        if samples.is_empty() {
            return;
        }
        let mut wall: Vec<Duration> = samples.iter().map(|took| took.wall).collect();
        let mut cpu: Vec<Duration> = samples.iter().map(|took| took.cpu).collect();
        wall.sort_unstable();
        cpu.sort_unstable();
        let ms = |sorted: &[Duration], share: usize| {
            sorted[(sorted.len() - 1) * share / 100].as_secs_f64() * 1000.0
        };
        println!(
            "| {} | {case} | {} | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms |",
            self.size,
            wall.len(),
            ms(&cpu, 50),
            ms(&wall, 50),
            ms(&wall, 90),
            ms(&wall, 100),
        );
    }

    fn time(&self, case: &str, took: Took) {
        self.times(case, vec![took]);
    }

    fn memory(&self, case: &str) {
        let rust = HELD.load(Relaxed) / 1_000_000;
        println!(
            "| {} | memory: {case} | 1 | {rust} MB Rust | {} MB resident | | |",
            self.size,
            resident() / 1000,
        );
    }
}

/// The resident memory of this process in kB.
fn resident() -> usize {
    let ps = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps runs");
    let text = String::from_utf8_lossy(&ps.stdout);
    text.trim().parse().expect("ps prints a number")
}

/// How long something took, by the clock and of this thread's time on a core, which other work on
/// the machine doesn't stretch.
#[derive(Clone, Copy)]
struct Took {
    wall: Duration,
    cpu: Duration,
}

impl std::ops::Add for Took {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            wall: self.wall + other.wall,
            cpu: self.cpu + other.cpu,
        }
    }
}

#[cfg(unix)]
fn on_core() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is valid for the call to write.
    let read = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    assert_eq!(read, 0, "the clock of a thread reads");
    Duration::from_secs(time.tv_sec.unsigned_abs())
        + Duration::from_nanos(time.tv_nsec.unsigned_abs())
}

#[cfg(not(unix))]
fn on_core() -> Duration {
    Duration::ZERO
}

fn time<T>(work: impl FnOnce() -> T) -> (T, Took) {
    let (start, core) = (Instant::now(), on_core());
    let out = work();
    let took = Took {
        wall: start.elapsed(),
        cpu: on_core() - core,
    };
    (out, took)
}

fn measure(size: &Size, case: &str) {
    let report = Report { size: size.name };
    let reg = modules::registry();
    let (generated, took) = time(|| generate::generate(size));
    let Generated { project, part } = generated;
    let bytes = serialize_project(&project, &reg).expect("the project serializes");
    eprintln!(
        "{}: {} entries in {:.1} MB, made in {:.1} s",
        size.name,
        project.log_len(),
        bytes.len() as f64 / 1e6,
        took.wall.as_secs_f64(),
    );
    drop(project);
    let archive = archive_project(&bytes, []).expect("the project archives");
    if let Some(folder) = std::env::var_os("LARGE_WRITE") {
        let path = std::path::Path::new(&folder).join(format!("{}.cadara", size.name));
        std::fs::write(path, &archive).expect("the folder is writable");
    }
    if "log".contains(case) {
        log(&report, &bytes, part, &reg);
    }
    if "part".contains(case) {
        in_part(&report, &archive, part, size);
    }
    if "assembly".contains(case) {
        in_assembly(&report, &archive);
    }
    if "hour".contains(case) {
        hour(&report, &archive, part, size);
    }
}

/// The project crate alone.
fn log(report: &Report, bytes: &[u8], part: project::DataId, reg: &ModuleRegistry) {
    let before = HELD.load(Relaxed);
    let held = |what: &str| {
        let bytes = HELD.load(Relaxed).saturating_sub(before);
        let size = report.size;
        println!(
            "| {size} | log: memory {what} | 1 | {} MB Rust | | | |",
            bytes / 1_000_000
        );
    };
    let load = || deserialize_project(bytes, reg).expect("the project loads");
    let view = |project: &Project| project.create_view(reg).expect("the project replays");
    let (mut project, took) = time(load);
    report.time("log: read the file", took);
    held("of the log");
    let (mut shown, took) = time(|| view(&project));
    report.time("log: first view", took);
    held("with the first view");
    let (_, took) = time(|| project.to_bytes(reg).expect("it serializes"));
    report.time("log: write the whole file", took);

    let edit = |project: &mut Project, shown: &project::ProjectView, n: u32| {
        let mut cb = ChangeBuilder::from(shown);
        shown
            .open_data_by_id::<modeling_module::ModelingModule>(part)
            .expect("the part is there")
            .apply_persistent(generate::depth(1, f64::from(15 + n % 9)), &mut cb);
        project
            .apply_changes_in(cb, part, reg)
            .expect("an edit applies");
    };
    let (mut writes, mut views) = (Vec::new(), Vec::new());
    for n in 0..60 {
        writes.push(time(|| edit(&mut project, &shown, n)).1);
        let (next, took) = time(|| view(&project));
        views.push(took);
        shown = next;
    }
    report.times("log: write an entry", writes);
    report.times("log: view after an entry", views);
    held("after 60 entries");
    let (mut undos, mut redos) = (Vec::new(), Vec::new());
    for _ in 0..20 {
        undos.push(time(|| (project.undo_in(part), view(&project)).1).1);
    }
    for _ in 0..20 {
        redos.push(time(|| (project.redo_in(part), view(&project)).1).1);
    }
    report.times("log: undo", undos);
    report.times("log: redo", redos);

    let branches = project.branches(reg).expect("the project replays");
    let other = branches.iter().find(|b| b.name == IMPORTED);
    let other = other.expect("the project has the branch").id;
    let (mut first, mut again) = (Vec::new(), Vec::new());
    for round in 0..3 {
        for branch in [other, BranchId::main()] {
            project.switch_branch(branch);
            let took = time(|| view(&project)).1;
            if round == 0 {
                first.push(took);
            } else {
                again.push(took);
            }
        }
    }
    report.times("log: view of a branch, first", first);
    report.times("log: view of a branch, again", again);
    let taken = project.heads();
    let merge = project.merge_branch_at(other, BranchId::main(), taken);
    merge.expect("Main is open");
    report.time("log: import a branch", time(|| view(&project)).1);
    let (history, took) = time(|| project.history(reg).expect("it replays"));
    report.time("log: history", took);
    drop(history);
    held("after branches");
    let copy = || {
        let copy = project.read_only_at(reg, None, project::UserStateAt::Present);
        copy.expect("it replays")
    };
    let (copy, took) = time(copy);
    report.time("log: copy to read only", took);
    held("with a copy to read only");
    drop(copy);
    let open = project.current_branch();
    let (items, took) = time(|| project.review_items(reg, open).expect("it replays"));
    report.time("log: review items", took);
    drop(items);
}

/// Lets what the shell asked the kernel for finish, however long it takes.
fn settle(shell: &mut ShellHarness) {
    for _ in 0..3 {
        shell.poll();
        shell.view_pointer(Event::CursorLeft, Point::ORIGIN);
        workspace_kit::background::finish();
    }
    shell.settle_builds();
}

/// The app without its window, with the project page of the large project open.
fn open_project(report: &Report, archive: &[u8]) -> (ShellHarness, iced::Renderer) {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    let _ = std::fs::remove_dir_all(shell.projects_dir().join("Examples"));
    let ((), took) = time(|| shell.add_project("Large", archive));
    report.time("shell: start, no card kept", took);
    let ((), took) = time(|| shell.restart());
    report.time("shell: start, card kept", took);
    shell.resize(1440.0, 900.0);
    report.memory("on the Projects page");
    let ((), took) = time(|| shell.msg("openproject:0"));
    report.time("shell: open the project", took);
    let mut renderer = headless_renderer();
    let ((), took) = time(|| shell.draw_window(&mut renderer));
    report.time("shell: draw the project page", took);
    (shell, renderer)
}

/// The work in a part.
fn in_part(report: &Report, archive: &[u8], part: project::DataId, size: &Size) {
    let (mut shell, mut renderer) = open_project(report, archive);
    // The documents by name: `A part`, `An assembly`.
    let ((), took) = time(|| shell.msg("opendoc:0"));
    report.time("shell: open a part", took);
    assert_eq!(shell.shown_document().as_deref(), Some(FIRST_PART));
    let ((), took) = time(|| settle(&mut shell));
    report.time("shell: until the part shows", took);
    report.memory("with a part open");

    quiet(report, &mut shell, &mut renderer, "a part");
    edits(report, &mut shell, part, size);
    branches(report, &mut shell);
    open_history(report, &mut shell);
    let ((), took) = time(|| shell.draw_window(&mut renderer));
    report.time("shell: draw History", took);
    let ((), took) = time(|| shell.msg("present"));
    report.time("shell: leave History", took);
    settle(&mut shell);
    sketch_drag(report, &mut shell, &mut renderer);
    let ((), took) = time(|| shell.msg("home"));
    report.time("shell: show the Projects page", took);
}

/// The work in the assembly.
fn in_assembly(report: &Report, archive: &[u8]) {
    let (mut shell, mut renderer) = open_project(report, archive);
    let ((), took) = time(|| shell.msg("opendoc:1"));
    report.time("shell: open the assembly", took);
    let ((), took) = time(|| settle(&mut shell));
    report.time("shell: until the assembly shows", took);
    report.memory("with the assembly open");
    quiet(report, &mut shell, &mut renderer, "the assembly");
    part_drag(report, &mut shell, &mut renderer);
}

/// What a message and a frame cost while nothing changes.
fn quiet(report: &Report, shell: &mut ShellHarness, renderer: &mut iced::Renderer, of: &str) {
    let (mut polls, mut moves, mut draws) = (Vec::new(), Vec::new(), Vec::new());
    for n in 0..60u8 {
        polls.push(time(|| shell.poll()).1);
        let at = Point::new(500.0 + f32::from(n) * 3.0, 400.0);
        moves.push(time(|| shell.view_pointer(Event::CursorMoved { position: at }, at)).1);
        draws.push(time(|| shell.draw_window(renderer)).1);
    }
    report.times(&format!("shell: a message with nothing to do, {of}"), polls);
    report.times(&format!("shell: a pointer move over the view, {of}"), moves);
    report.times(&format!("shell: drawing the window, {of}"), draws);
}

/// Polls until a save on a thread landed, and is the longest poll: the one that takes it over.
fn written(shell: &mut ShellHarness) -> Took {
    let polls = (0..40).map(|_| {
        std::thread::sleep(Duration::from_millis(15));
        time(|| shell.poll()).1
    });
    polls.max_by_key(|took| took.cpu).expect("it polls")
}

/// Opens History as the window does, whose frames go on while the changes are read.
fn open_history(report: &Report, shell: &mut ShellHarness) {
    shell.read_history_like_the_window(false);
    let mut polls = Vec::new();
    let ((), all) = time(|| {
        let ((), took) = time(|| shell.msg("history"));
        report.time("shell: open History", took);
        while shell.reads_history() {
            std::thread::sleep(Duration::from_millis(15));
            polls.push(time(|| shell.poll()).1);
        }
    });
    report.time("shell: until History names the changes", all);
    // The longest is its last column.
    report.times("shell: a poll while History reads and names them", polls);
    settle(shell);
}

/// Edits, saves, Undo and Redo in the open part.
fn edits(report: &Report, shell: &mut ShellHarness, part: project::DataId, size: &Size) {
    // The last extrude of the part, so the kernel builds one step per edit.
    let boss = size.steps / 2 - 1;
    let (_, took) = time(|| shell.change_part(part, generate::depth(boss, 31.0)));
    report.time("shell: first edit", took);
    std::thread::sleep(storage::files::Autosave::QUIET * 2);
    let ((), took) = time(|| shell.poll());
    report.time("shell: first save", took);
    report.time("shell: once the first save is written", written(shell));
    settle(shell);
    let mut commits = Vec::new();
    let mut saves = Vec::new();
    let mut landed = Vec::new();
    for n in 0..10u8 {
        let edit = generate::depth(boss, 15.0 + f64::from(n) / 4.0);
        commits.push(time(|| shell.change_part(part, edit)).1);
        settle(shell);
        std::thread::sleep(storage::files::Autosave::QUIET);
        saves.push(time(|| shell.poll()).1);
        landed.push(written(shell));
        settle(shell);
    }
    report.times("shell: an edit", commits);
    report.times("shell: a later save", saves);
    report.times("shell: once a later save is written", landed);
    let (mut undos, mut redos) = (Vec::new(), Vec::new());
    for (name, samples) in [("undo", &mut undos), ("redo", &mut redos)] {
        for _ in 0..10 {
            samples.push(time(|| shell.msg(name)).1);
            settle(shell);
        }
    }
    report.times("shell: undo", undos);
    report.times("shell: redo", redos);
}

fn branches(report: &Report, shell: &mut ShellHarness) {
    let switch = |shell: &mut ShellHarness, name: &str| {
        let took = time(|| shell.msg(&format!("branch:switch:{name}"))).1;
        settle(shell);
        assert_eq!(shell.open_branch(), name);
        took
    };
    report.time("shell: switch to a branch, first", switch(shell, IMPORTED));
    let again = ["Main", IMPORTED, "Main"].map(|name| switch(shell, name));
    report.times("shell: switch to a branch, again", again.into());
    let merge = format!("branch:merge:{IMPORTED}");
    let ((), took) = time(|| shell.msg(&merge));
    report.time("shell: import a branch", took);
    settle(shell);
}

/// Drags from `from` in steps of a pixel, each with the frame that shows it.
fn drag(
    report: &Report,
    shell: &mut ShellHarness,
    renderer: &mut iced::Renderer,
    what: &str,
    from: Point,
) {
    shell.view_pointer(Event::CursorMoved { position: from }, from);
    settle(shell);
    shell.view_pointer(Event::ButtonPressed(Button::Left), from);
    // A press held for less than 120 ms would be a click.
    std::thread::sleep(Duration::from_millis(150));
    let (mut updates, mut draws, mut frames) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = from;
    for _ in 0..60 {
        at.x += 2.0;
        at.y += 1.0;
        let ((), update) = time(|| {
            shell.view_pointer(Event::CursorMoved { position: at }, at);
            shell.poll();
        });
        let ((), draw) = time(|| shell.draw_window(renderer));
        updates.push(update);
        draws.push(draw);
        frames.push(update + draw);
        std::thread::sleep(FRAME.saturating_sub((update + draw).wall));
    }
    let ((), took) = time(|| shell.view_pointer(Event::ButtonReleased(Button::Left), at));
    settle(shell);
    let late = frames.iter().filter(|frame| frame.wall > FRAME).count();
    report.times(&format!("shell: {what}, the pointer moves"), updates);
    report.times(&format!("shell: {what}, drawing"), draws);
    report.times(&format!("shell: {what}, frame ({late} late)"), frames);
    report.time(&format!("shell: {what}, letting go"), took);
}

fn sketch_drag(report: &Report, shell: &mut ShellHarness, renderer: &mut iced::Renderer) {
    let ((), took) = time(|| shell.workspace_msg("edit:0"));
    report.time("shell: open a sketch", took);
    settle(shell);
    shell.comes_to_rest();
    settle(shell);
    let from = shell.sketch_on_screen(0.0, 240.0);
    drag(report, shell, renderer, "dragging a sketch point", from);
    let ((), took) = time(|| shell.workspace_msg("finish"));
    report.time("shell: finish the sketch", took);
    settle(shell);
}

fn part_drag(report: &Report, shell: &mut ShellHarness, renderer: &mut iced::Renderer) {
    shell.workspace_msg("view:top");
    shell.workspace_msg("fit");
    settle(shell);
    shell.comes_to_rest();
    // The second part of the first row, on its plate beside the bosses.
    let from = shell.on_screen([generate::SPACING + 235.0, 235.0, 10.0]);
    drag(report, shell, renderer, "dragging a placed part", from);
}

/// An hour of edits in the part, one each 15 seconds, some undone.
fn hour(report: &Report, archive: &[u8], part: project::DataId, size: &Size) {
    let edits = std::env::var("LARGE_EDITS").ok();
    let edits: u32 = edits.map_or(240, |edits| edits.parse().expect("LARGE_EDITS is a number"));
    let shell = &mut ShellHarness::new();
    shell.resize(1440.0, 900.0);
    let _ = std::fs::remove_dir_all(shell.projects_dir().join("Examples"));
    shell.add_project("Large", archive);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    settle(shell);
    report.memory("before an hour of edits");
    let bosses = size.steps / 2;
    let mut commits = Vec::new();
    for n in 0..edits {
        // One of the last extrudes, so the kernel builds few steps per edit.
        let boss = bosses - 1 - n % 5;
        let edit = generate::depth(boss, f64::from(15 + n % 11));
        commits.push(time(|| shell.change_part(part, edit)).1);
        if n % 8 == 7 {
            shell.msg("undo");
        }
        settle(shell);
    }
    report.times("shell: an edit within an hour of them", commits);
    shell.autosave();
    settle(shell);
    report.memory("after an hour of edits");
}
