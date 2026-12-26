//! Times the window while another person streams 100 entries a second into the project on screen.
//!
//! `cargo bench -p cadara --features debug-driver --bench session -- [filter]` runs the shell
//! without a window at 60 frames a second for some seconds per case, on the longest baseline
//! project and on a made one with 10,000 entries. The other person writes on a thread of their
//! own, and what either side writes reaches the other 100 ms later. In a case named `both edit`
//! the person at the window edits twice a second, so entries arrive that sort before entries the
//! window replayed already. For each case it prints
//!
//! - `update`: what the messages of one frame take, the arrived entries among them,
//! - `draw`: laying the window out and computing the view, without the graphics card,
//! - `frame`: both together, which has to stay below the 16.7 ms of a frame,
//! - `edit`: an edit of the person at the window until its view is there,
//! - `behind`: the time from writing an entry to the first frame that shows it.

use cadara_lib::harness::{headless_renderer, ShellHarness};
use modeling_module::expression::Parameter;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, LogEntry, LogKey, Project, ProjectView, UserId};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use storage::files::{archive_project, serialize_project};

/// The entries the other person writes a second.
const RATE: u32 = 100;
/// How long an entry is on its way.
const LATENCY: Duration = Duration::from_millis(100);
const FRAME: Duration = Duration::from_micros(16_667);
/// How long a case runs.
const RUN: Duration = Duration::from_secs(8);
/// The time between two edits of the person at the window.
const EDITS: Duration = Duration::from_millis(500);

/// An entry on its way, with the time it was written.
type Sent = (Instant, LogEntry);

fn main() {
    let args = std::env::args().skip(1);
    let filter = args.into_iter().find(|a| !a.starts_with('-'));
    let filter = filter.unwrap_or_default();
    let cases = ["baseline", "10,000 entries"]
        .map(|project| ["one edits", "both edit"].map(|who| format!("{project}, {who}")));
    let cases: Vec<String> = cases.into_iter().flatten().collect();
    if cases.contains(&filter) {
        let archive = if filter.starts_with("baseline") {
            longest_baseline()
        } else {
            made(10_000)
        };
        return stream(&filter, &archive, filter.ends_with("both edit"));
    }
    // A shell keeps the projects folder of the first one in its process.
    let program = std::env::current_exe().expect("the program has a path");
    for case in cases.iter().filter(|case| case.contains(&filter)) {
        let run = std::process::Command::new(&program).arg(case).status();
        assert!(run.expect("the program starts").success(), "{case} fails");
    }
}

/// The archive of the baseline project with the most entries.
fn longest_baseline() -> Vec<u8> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/baselines");
    let reg = modules::registry();
    let files = std::fs::read_dir(folder).expect("the baselines are there");
    let archives = files.filter_map(|file| {
        let path = file.expect("the baselines are there").path();
        (path.extension()? == "cadara").then(|| std::fs::read(path).expect("a baseline reads"))
    });
    archives
        .max_by_key(|bytes| {
            let archive = storage::files::unarchive_project(bytes).expect("a baseline unarchives");
            storage::files::deserialize_project(&archive.project_file, &reg)
                .expect("a baseline loads")
                .log_len()
        })
        .expect("there is a baseline")
}

/// The archive of a project with a part and `entries` edits of it by one person.
fn made(entries: u32) -> Vec<u8> {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).expect("an empty project replays");
    let mut cb = ChangeBuilder::from(&view);
    let path = "/Part".try_into().expect("a path");
    let _ = view.create_document::<ModelingModule>(&mut cb, path);
    project.apply_changes(cb, &reg).expect("a document is made");
    let view = project.create_view(&reg).expect("the project replays");
    let part = first_part(&view);
    for n in 0..entries {
        write(&mut project, &view, part, n);
    }
    let log = serialize_project(&project, &reg).expect("the project serializes");
    archive_project(&log, []).expect("the project archives")
}

fn first_part(view: &ProjectView) -> DataId {
    let mut data = view.documents().flat_map(|d| d.data().to_vec());
    data.find(|data| view.open_data_by_id::<ModelingModule>(*data).is_some())
        .expect("the project holds a part")
}

/// Sets one of 20 parameters.
fn edit(n: u32) -> ModelingTransaction {
    ModelingTransaction::SetParameter(Parameter::new(format!("p{}", n % 20), n.to_string()))
}

fn write(project: &mut Project, view: &ProjectView, part: DataId, n: u32) {
    let mut cb = ChangeBuilder::from(view);
    view.open_data_by_id::<ModelingModule>(part)
        .expect("the project holds the part")
        .apply_persistent(edit(n), &mut cb);
    let reg = modules::registry();
    let applied = project.apply_changes_in(cb, part, &reg);
    applied.expect("an edit applies");
}

/// The other person: writes [`RATE`] entries a second into `project` and takes in what arrives,
/// and returns how many entries it wrote once the window is gone.
fn write_along(
    mut project: Project,
    part: DataId,
    arrives: &Receiver<Sent>,
    sends: &Sender<Sent>,
) -> usize {
    let reg = modules::registry();
    let view = project.create_view(&reg).expect("the project replays");
    let start = Instant::now();
    let mut waiting: Vec<Sent> = Vec::new();
    let mut sent = 0;
    for n in 0.. {
        let next = start + Duration::from_secs(1) / RATE * n;
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        waiting.extend(arrives.try_iter());
        let there: Vec<LogEntry> = due(&mut waiting);
        if !there.is_empty() {
            project.receive(&there, &reg);
        }
        let held = project.log_len();
        write(&mut project, &view, part, n);
        for entry in &project.log()[held..] {
            if sends.send((Instant::now(), entry.clone())).is_err() {
                return sent;
            }
            sent += 1;
        }
    }
    sent
}

/// Takes out the entries of `waiting` that were on their way for [`LATENCY`].
fn due(waiting: &mut Vec<Sent>) -> Vec<LogEntry> {
    let there = waiting.partition_point(|(at, _)| at.elapsed() >= LATENCY);
    waiting.drain(..there).map(|(_, entry)| entry).collect()
}

fn stream(name: &str, archive: &[u8], both: bool) {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.add_project("Shared", archive);
    shell.resize(1440.0, 900.0);
    shell.click_text("Shared");
    shell.msg("opendoc:0");
    shell.settle_drawn();
    let part = first_part(&shell.project_view().expect("a tab is open"));
    let entries = shell.project().log_len();
    assert_eq!(name.starts_with("10,000"), entries > 10_000, "it is open");
    let peer = shell.project().fork_replica(UserId::new());
    let mut mine = shell.project().log_len();
    let (to_peer, from_window) = channel();
    let (to_window, from_peer) = channel();
    let writer = std::thread::spawn(move || write_along(peer, part, &from_window, &to_window));
    let mut renderer = headless_renderer();
    let mut waiting: Vec<Sent> = Vec::new();
    let mut written: Vec<(LogKey, Instant)> = Vec::new();
    let [mut updates, mut draws, mut frames, mut edits, mut behind]: [Vec<Duration>; 5] =
        std::array::from_fn(|_| Vec::new());
    let start = Instant::now();
    let mut next_edit = start + EDITS;
    let mut own = 0;
    while start.elapsed() < RUN {
        let frame = Instant::now();
        waiting.extend(from_peer.try_iter());
        let there = waiting.partition_point(|(at, _)| at.elapsed() >= LATENCY);
        // Each entry is a packet of its own.
        for (at, entry) in waiting.drain(..there) {
            written.push((entry.key(), at));
            shell.entries_arrive(&[entry]);
        }
        shell.poll();
        let mut update = frame.elapsed();
        if both && Instant::now() >= next_edit {
            next_edit += EDITS;
            let at = Instant::now();
            own += 1;
            shell.change_part(part, edit(own));
            edits.push(at.elapsed());
            update += at.elapsed();
        }
        let user = shell.project().current_session();
        let log = shell.project().log();
        for entry in &log[mine.min(log.len())..] {
            if Some(entry.key().session) == user {
                let _ = to_peer.send((Instant::now(), entry.clone()));
            }
        }
        mine = log.len();
        let draw = Instant::now();
        shell.draw_window(&mut renderer);
        draws.push(draw.elapsed());
        updates.push(update);
        frames.push(update + draw.elapsed());
        let held: std::collections::HashSet<LogKey> =
            shell.project().log().iter().map(LogEntry::key).collect();
        written.retain(|(key, at)| {
            let shown = held.contains(key);
            if shown {
                behind.push(at.elapsed());
            }
            !shown
        });
        std::thread::sleep(FRAME.saturating_sub(frame.elapsed()));
    }
    let ran = start.elapsed();
    let shown = behind.len();
    drop(from_peer);
    let sent = writer.join().expect("the other person writes");
    let late = frames.iter().filter(|f| **f > FRAME).count();
    println!(
        "{name}: a log of {entries} entries, {shown} of {sent} written show after {:.0} s, {} frames, {late} late",
        ran.as_secs_f64(),
        frames.len(),
    );
    for (what, samples) in [
        ("update", updates),
        ("draw", draws),
        ("frame", frames),
        ("edit", edits),
        ("behind", behind),
    ] {
        print(what, samples);
    }
}

fn print(what: &str, mut samples: Vec<Duration>) {
    if samples.is_empty() {
        return;
    }
    samples.sort_unstable();
    let ms = |share: usize| {
        let at = (samples.len() - 1) * share / 100;
        samples[at].as_secs_f64() * 1000.0
    };
    println!(
        "  {what:<8} median {:>7.2} ms   p90 {:>7.2} ms   p99 {:>7.2} ms   max {:>7.2} ms",
        ms(50),
        ms(90),
        ms(99),
        ms(100)
    );
}
