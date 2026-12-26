//! Saves on a thread of their own: they go on while the caller does, later ones wait their turn,
//! and a process killed at any moment or a disk without room leaves a log that opens, with every
//! step in the log or in the recovery file.
#![cfg(not(target_arch = "wasm32"))]

use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use storage::files::{deserialize_project, write_project, Autosave, SaveError};
use storage::layout::log_path;
use storage::recovery::OpenDraft;
use uuid::Uuid;

/// The step whose dialog is open in this process, zero for none.
static DRAFT: AtomicUsize = AtomicUsize::new(0);

fn open_draft(
    view: &project::ProjectView,
    branch: project::BranchId,
) -> Result<Vec<OpenDraft>, serde_json::Error> {
    let step = DRAFT.load(Ordering::Relaxed);
    let document = view.documents().next().expect("one document");
    Ok((step > 0)
        .then(|| OpenDraft {
            branch,
            document: document.id,
            data: document.primary(),
            module: project::ModuleId::from_module::<ModelingModule>(),
            draft: step.to_string(),
        })
        .into_iter()
        .collect())
}

struct Fixture {
    reg: project::ModuleRegistry,
    project: project::Project,
    path: PathBuf,
}

impl Fixture {
    /// A project with one empty part in the new project folder `path`.
    fn new(path: PathBuf) -> Self {
        let reg = modules::registry();
        let mut project = project::Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let _ = view.create_document::<ModelingModule>(&mut cb, "/Part 1".try_into().unwrap());
        project.apply_changes(cb, &reg).unwrap();
        std::fs::create_dir_all(&path).unwrap();
        write_project(&log_path(&path), &project, &reg).unwrap();
        Self { reg, project, path }
    }

    fn open(path: PathBuf) -> Self {
        let reg = modules::registry();
        let project = deserialize_project(&std::fs::read(log_path(&path)).unwrap(), &reg).unwrap();
        Self { reg, project, path }
    }

    fn autosave(&self) -> Autosave {
        Autosave::new(self.path.clone(), &self.project, open_draft).on_threads()
    }

    fn add_step(&mut self) {
        let view = self.project.create_view(&self.reg).unwrap();
        let part = view
            .open_data_by_type::<ModelingModule>()
            .next()
            .expect("one part");
        let mut cb = project::ChangeBuilder::from(&view);
        part.apply_persistent(
            ModelingTransaction::Create(Create {
                id: Uuid::new_v4(),
                before: None,
                name: "Sketch".into(),
                operation: ModelingOperation::Sketch(Sketch::default()),
                part_number: None,
                folder: None,
                joins_touching: false,
            }),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn view(&self) -> Arc<project::ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    /// Lets `autosave` see every change and starts the save of them.
    fn start(&self, autosave: &mut Autosave) {
        let (view, now) = (self.view(), Instant::now());
        assert!(autosave
            .poll(&self.project, &view, &self.reg, now)
            .is_none());
        let due = now + Autosave::QUIET;
        assert!(autosave
            .poll(&self.project, &view, &self.reg, due)
            .is_none());
        assert!(autosave.pending());
    }

    /// Polls `autosave` until the save that runs lands.
    fn land(&self, autosave: &mut Autosave) -> Result<(), SaveError> {
        let (view, until) = (self.view(), Instant::now() + Duration::from_secs(20));
        loop {
            let now = Instant::now();
            assert!(now < until, "the save lands");
            if let Some(landed) = autosave.poll(&self.project, &view, &self.reg, now) {
                return landed;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Steps of the only part of the log in the project folder `path`.
fn steps(path: &Path) -> usize {
    let stored = Fixture::open(path.to_path_buf());
    let view = stored.view();
    let part = view.open_data_by_type::<ModelingModule>().next();
    part.expect("one part").persistent.steps().len()
}

/// The step the recovery file in the project folder `path` keeps the dialog of, zero for none.
fn kept_step(path: &Path) -> usize {
    let kept = storage::recovery::read(path, &modules::registry()).expect("the drafts read");
    kept.first().map_or(0, |draft| {
        serde_json::from_value(draft.draft.clone()).expect("a step")
    })
}

/// A folder of its own for one test, removed with everything in it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("cadara-save-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn project(&self) -> PathBuf {
        self.0.join("Project")
    }

    /// Holds the lock of the project as a window saving it does.
    fn lock(&self) -> std::fs::File {
        let lock = std::fs::File::create(self.project().join("project.lock")).unwrap();
        lock.lock().unwrap();
        lock
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_save_waiting_for_another_window_leaves_the_caller_free() {
    let scratch = Scratch::new();
    let mut f = Fixture::new(scratch.project());
    let mut autosave = f.autosave();
    f.add_step();
    let lock = scratch.lock();
    f.start(&mut autosave);
    assert_eq!(steps(&f.path), 0, "it waits for the lock");
    drop(lock);
    f.land(&mut autosave).unwrap();
    assert_eq!(steps(&f.path), 1);
    assert!(!autosave.unsaved(&f.project));
}

#[test]
fn a_flush_waits_for_the_running_save_and_writes_what_came_after() {
    let scratch = Scratch::new();
    let mut f = Fixture::new(scratch.project());
    let mut autosave = f.autosave();
    f.add_step();
    let lock = scratch.lock();
    f.start(&mut autosave);
    f.add_step();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        drop(lock);
    });
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    release.join().unwrap();
    assert_eq!(steps(&f.path), 2);
    assert!(!autosave.pending() && !autosave.unsaved(&f.project));
}

/// The threads that asked [`open_noted`] for drafts.
static ASKED: Mutex<Vec<std::thread::ThreadId>> = Mutex::new(Vec::new());

/// The draft of step 7, noting who asks for it.
fn open_noted(
    view: &project::ProjectView,
    branch: project::BranchId,
) -> Result<Vec<OpenDraft>, serde_json::Error> {
    ASKED.lock().unwrap().push(std::thread::current().id());
    let document = view.documents().next().expect("one document");
    Ok(vec![OpenDraft {
        branch,
        document: document.id,
        data: document.primary(),
        module: project::ModuleId::from_module::<ModelingModule>(),
        draft: "7".into(),
    }])
}

#[test]
fn a_draft_is_saved_away_from_the_caller_and_once_per_view() {
    let scratch = Scratch::new();
    let f = Fixture::new(scratch.project());
    let mut autosave = Autosave::new(f.path.clone(), &f.project, open_noted).on_threads();
    let asked = || ASKED.lock().unwrap().len();
    let poll = |autosave: &mut Autosave, view: &Arc<project::ProjectView>| {
        let now = Instant::now();
        let _ = autosave.poll(&f.project, view, &f.reg, now);
        let _ = autosave.poll(&f.project, view, &f.reg, now + Autosave::QUIET);
        autosave.wait().map(Result::unwrap)
    };
    let recovery = storage::layout::recovery_path(&f.path);

    let view = f.view();
    assert_eq!(poll(&mut autosave, &view), Some(true));
    assert_eq!(asked(), 1);
    assert_ne!(ASKED.lock().unwrap()[0], std::thread::current().id());
    let drafts = open_noted(&view, f.project.current_branch()).unwrap();
    let written = std::fs::read(&recovery).unwrap();
    assert_eq!(written, storage::recovery::encode(&drafts, &f.reg).unwrap());

    // The file is known to hold the drafts of this view, so closing has nothing left to do.
    autosave.flush(&f.project, &view, &f.reg).unwrap();
    assert_eq!(asked(), 2);

    // Another view may hold others, and one with the same leaves the file alone.
    std::fs::remove_file(&recovery).unwrap();
    assert_eq!(poll(&mut autosave, &f.view()), Some(false));
    assert_eq!(asked(), 3);
    assert!(!recovery.exists());
}

#[test]
fn dropping_an_autosave_waits_for_the_running_save() {
    let scratch = Scratch::new();
    let mut f = Fixture::new(scratch.project());
    let mut autosave = f.autosave();
    f.add_step();
    let lock = scratch.lock();
    f.start(&mut autosave);
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        drop(lock);
    });
    drop(autosave);
    assert_eq!(steps(&f.path), 1);
    release.join().unwrap();
}

#[test]
fn a_log_another_writer_saved_is_handed_over_and_kept() {
    let scratch = Scratch::new();
    let mut f = Fixture::new(scratch.project());
    let mut autosave = f.autosave();
    let mut theirs = Fixture::open(f.path.clone());
    theirs.add_step();
    theirs.add_step();
    write_project(&log_path(&f.path), &theirs.project, &f.reg).unwrap();
    let stored = std::fs::read(log_path(&f.path)).unwrap();

    f.add_step();
    f.start(&mut autosave);
    f.land(&mut autosave).unwrap();
    assert!(autosave.held());
    assert_eq!(std::fs::read(log_path(&f.path)).unwrap(), stored);
    let replaced = autosave.take_replaced();
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].stored, stored);

    f.project.merge_remote(&theirs.project, &f.reg).unwrap();
    autosave.rebase(&stored, false);
    f.start(&mut autosave);
    f.land(&mut autosave).unwrap();
    assert!(!autosave.held());
    assert_eq!(steps(&f.path), 3, "the steps of both");
}

#[test]
fn looking_for_what_another_writer_saved_takes_a_save_of_its_own() {
    let scratch = Scratch::new();
    let mut f = Fixture::new(scratch.project());
    let mut autosave = f.autosave();
    f.add_step();
    f.start(&mut autosave);
    let until = Instant::now() + Duration::from_secs(20);
    while steps(&f.path) == 0 {
        assert!(Instant::now() < until, "the save writes");
        std::thread::sleep(Duration::from_millis(1));
    }
    // It wrote, and nobody asked what came of it yet.
    let mut theirs = Fixture::open(f.path.clone());
    theirs.add_step();
    write_project(&log_path(&f.path), &theirs.project, &f.reg).unwrap();

    autosave.check_stored();
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert!(autosave.held());
    assert!(!autosave.has_checked());
    assert_eq!(steps(&f.path), 2);
}

#[test]
fn an_accepted_dialog_stays_kept_until_the_log_another_writer_saved_is_joined() {
    let scratch = Scratch::new();
    let mut f = Fixture::new(scratch.project());
    let mut autosave = f.autosave();
    let mut theirs = Fixture::open(f.path.clone());
    DRAFT.store(1, Ordering::Relaxed);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    theirs.add_step();
    write_project(&log_path(&f.path), &theirs.project, &f.reg).unwrap();
    let stored = std::fs::read(log_path(&f.path)).unwrap();

    DRAFT.store(0, Ordering::Relaxed);
    f.add_step();
    f.start(&mut autosave);
    f.land(&mut autosave).unwrap();
    assert!(autosave.held());
    assert_eq!(kept_step(&f.path), 1, "neither log holds the step");
    // A new view without a new entry has only the drafts to save.
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert!(autosave.held());
    assert_eq!(kept_step(&f.path), 1);

    f.project.merge_remote(&theirs.project, &f.reg).unwrap();
    autosave.rebase(&stored, false);
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert_eq!((steps(&f.path), kept_step(&f.path)), (2, 0));
}

#[test]
fn changes_held_back_stay_unsaved_and_are_tried_again() {
    let scratch = Scratch::new();
    let mut f = Fixture::new(scratch.project());
    let mut autosave = f.autosave();
    let ours = std::fs::read(log_path(&f.path)).unwrap();
    let mut theirs = Fixture::open(f.path.clone());
    theirs.add_step();
    write_project(&log_path(&f.path), &theirs.project, &f.reg).unwrap();

    f.add_step();
    f.start(&mut autosave);
    f.land(&mut autosave).unwrap();
    assert!(autosave.held() && autosave.unsaved(&f.project) && autosave.pending());
    autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
    assert!(autosave.held() && autosave.unsaved(&f.project) && autosave.pending());

    std::fs::write(log_path(&f.path), ours).unwrap();
    while autosave.held() {
        f.land(&mut autosave).unwrap();
    }
    assert!(!autosave.unsaved(&f.project));
    assert_eq!(steps(&f.path), 1);
}

#[test]
fn a_failed_save_is_tried_again_with_everything_in_it() {
    let scratch = Scratch::new();
    let mut f = Fixture::new(scratch.project());
    let mut autosave = f.autosave();
    let moved = scratch.0.join("Moved");
    std::fs::rename(&f.path, &moved).unwrap();
    f.add_step();
    f.start(&mut autosave);
    assert!(f.land(&mut autosave).is_err());
    assert!(autosave.unsaved(&f.project) && autosave.pending());
    f.add_step();
    std::fs::rename(&moved, &f.path).unwrap();
    f.land(&mut autosave).unwrap();
    assert_eq!(steps(&f.path), 2);
}

/// This test program running only the test `name` on the project folder `path`, behind the
/// shell command `before`.
#[cfg(unix)]
fn child(name: &str, path: &Path, before: &str) -> std::process::Command {
    let mut command = std::process::Command::new("sh");
    command
        .args(["-c", &format!("{before} exec \"$0\" \"$@\"")])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", name, "--ignored", "--nocapture"])
        .env("CADARA_SAVE_CHILD", path);
    command
}

#[cfg(unix)]
fn child_folder() -> Option<PathBuf> {
    std::env::var_os("CADARA_SAVE_CHILD").map(Into::into)
}

/// Opens the dialog of one step after the other and adds the step, saying each step whose dialog
/// or change is saved, until it is killed.
#[cfg(unix)]
#[test]
#[ignore = "a_killed_process_leaves_every_saved_step runs it"]
fn child_saving_until_killed() {
    use std::io::Write;
    let Some(path) = child_folder() else {
        return;
    };
    let mut f = Fixture::open(path);
    let mut autosave = f.autosave();
    for step in 1..=usize::MAX {
        DRAFT.store(step, Ordering::Relaxed);
        autosave.flush(&f.project, &f.view(), &f.reg).unwrap();
        println!("\nstep {step}");
        std::io::stdout().flush().unwrap();
        DRAFT.store(0, Ordering::Relaxed);
        f.add_step();
        f.start(&mut autosave);
        f.land(&mut autosave).unwrap();
    }
}

/// The running [`child_saving_until_killed`] on a new project in `scratch`, with the steps it
/// says.
#[cfg(unix)]
fn saving_child(scratch: &Scratch) -> (std::process::Child, impl Iterator<Item = usize>) {
    use std::io::{BufRead, BufReader};
    let path = Fixture::new(scratch.project()).path;
    let mut process = child("child_saving_until_killed", &path, "")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let said = BufReader::new(process.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| line.strip_prefix("step ")?.parse().ok());
    (process, said)
}

/// How long a child takes for one step on this disk.
#[cfg(unix)]
fn step_time() -> Duration {
    const STEPS: u32 = 8;
    let scratch = Scratch::new();
    let (mut process, mut lines) = saving_child(&scratch);
    lines.next().expect("the child saves");
    let started = Instant::now();
    assert_eq!(lines.by_ref().take(STEPS as usize).count(), STEPS as usize);
    let time = started.elapsed() / STEPS;
    process.kill().unwrap();
    process.wait().unwrap();
    time
}

#[cfg(unix)]
#[test]
fn a_killed_process_leaves_every_saved_step() {
    const ROUNDS: u32 = 60;
    let mut reached = 0;
    let step_time = step_time();
    for round in 0..ROUNDS {
        let scratch = Scratch::new();
        let path = scratch.project();
        let (mut process, mut lines) = saving_child(&scratch);
        let first = lines.next().expect("the child saves");
        // The moments spread over three steps.
        std::thread::sleep(step_time * 3 * round / ROUNDS);
        process.kill().unwrap();
        process.wait().unwrap();
        let said = lines.last().unwrap_or(first);
        reached = reached.max(said);

        let (steps, kept) = (steps(&path), kept_step(&path));
        assert!(
            steps >= said || kept == said,
            "step {said} was saved, the log has {steps} and the dialog of {kept} is kept"
        );
        assert!(
            kept <= steps + 1,
            "the dialog of {kept} after {steps} steps"
        );
    }
    assert!(reached > 1, "some child came past its first step");
}

/// Saves with no room for the log, which fails and leaves the old files.
#[cfg(unix)]
#[test]
#[ignore = "a_full_disk_leaves_the_old_log runs it"]
fn child_saving_without_room() {
    let Some(path) = child_folder() else {
        return;
    };
    let old = std::fs::read(log_path(&path)).unwrap();
    let mut f = Fixture::open(path);
    let mut autosave = f.autosave();
    f.add_step();
    f.start(&mut autosave);
    assert!(f.land(&mut autosave).is_err());
    assert!(autosave.unsaved(&f.project) && autosave.pending());
    assert!(autosave.flush(&f.project, &f.view(), &f.reg).is_err());
    assert_eq!(std::fs::read(log_path(&f.path)).unwrap(), old);
    let left: Vec<_> = std::fs::read_dir(&f.path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(left.is_empty(), "no half file stays: {left:?}");
}

#[cfg(unix)]
#[test]
fn a_full_disk_leaves_the_old_log() {
    let scratch = Scratch::new();
    let mut f = Fixture::new(scratch.project());
    for _ in 0..60 {
        f.add_step();
    }
    write_project(&log_path(&f.path), &f.project, &f.reg).unwrap();
    assert!(std::fs::metadata(log_path(&f.path)).unwrap().len() > 2048);
    // A file size limit fails a write part way, as a full disk does.
    let limited = "trap '' XFSZ; ulimit -f 1;";
    let output = child("child_saving_without_room", &f.path, limited)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{said}"
    );
    assert_eq!(steps(&f.path), 60);
}
