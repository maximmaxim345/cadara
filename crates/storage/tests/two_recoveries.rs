//! Two windows with one project open keep both their open drafts in its recovery file.
#![cfg(not(target_arch = "wasm32"))]

use modeling_module::ModelingModule;
use project::{
    BranchId, ChangeBuilder, DataId, DocumentId, ModuleId, ModuleRegistry, Project, ProjectView,
};
use std::path::PathBuf;
use std::sync::Arc;
use storage::files::{create_project_folder, Autosave, SaveError};
use storage::layout::{log_path, recovery_path};
use storage::recovery::{self, last_of_each_data, KeptDraft, OpenDraft};
use uuid::Uuid;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg
}

thread_local! {
    static OPEN: std::cell::RefCell<Vec<KeptDraft>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The drafts open in the window that writes, standing in for the workspaces.
fn open_drafts(_: &ProjectView, _: BranchId) -> Result<Vec<OpenDraft>, serde_json::Error> {
    Ok(OPEN.with_borrow(|open| open.iter().map(Into::into).collect()))
}

/// A project folder with two parts.
struct Folder {
    root: PathBuf,
    path: PathBuf,
    parts: [(DocumentId, DataId); 2],
}

impl Folder {
    fn new() -> Self {
        let reg = registry();
        let mut project = Project::new();
        let parts = ["/Left", "/Right"].map(|name| {
            let view = project.create_view(&reg).unwrap();
            let mut cb = ChangeBuilder::from(&view);
            let planned = view.create_document::<ModelingModule>(&mut cb, name.try_into().unwrap());
            let data = planned.primary;
            let document = DocumentId::from(planned);
            project.apply_changes(cb, &reg).unwrap();
            (document, data)
        });
        let root = std::env::temp_dir().join(format!("cadara-recoveries-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("Project");
        create_project_folder(&path, &project, &reg).unwrap();
        Self { root, path, parts }
    }

    /// A draft open in the part `part`.
    fn draft(&self, part: usize, value: &str) -> KeptDraft {
        let (document, data) = self.parts[part];
        KeptDraft {
            branch: BranchId::main(),
            document,
            data,
            module: ModuleId::from_module::<ModelingModule>(),
            draft: serde_json::json!({ "value": value, "width": 0.1 + 0.2 }),
        }
    }

    /// The values of the drafts in the file.
    fn kept(&self) -> Vec<String> {
        let mut values: Vec<String> = recovery::read(&self.path, &registry())
            .unwrap()
            .iter()
            .map(|kept| kept.draft["value"].as_str().unwrap().to_string())
            .collect();
        values.sort();
        values
    }

    fn files(&self) -> Vec<String> {
        let mut files: Vec<String> = std::fs::read_dir(&self.path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        files
    }

    /// A window that opens the project as the app does.
    fn window(&self) -> Window {
        let reg = registry();
        let stored = std::fs::read(log_path(&self.path)).unwrap();
        let project = Project::load(&stored, &reg).unwrap().project;
        let view = Arc::new(project.create_view(&reg).unwrap());
        let mut autosave =
            Autosave::opened(self.path.clone(), &project, open_drafts, &stored, false);
        let open = recovery::read(&self.path, &reg).map_or_else(|_| Vec::new(), last_of_each_data);
        autosave.note_kept(&open, &[]);
        Window {
            project,
            view,
            autosave,
            open,
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Window {
    project: Project,
    view: Arc<ProjectView>,
    autosave: Autosave,
    open: Vec<KeptDraft>,
}

impl Window {
    fn save(&mut self) -> Result<(), SaveError> {
        OPEN.with_borrow_mut(|open| open.clone_from(&self.open));
        self.autosave.check_drafts();
        self.autosave.flush(&self.project, &self.view, &registry())
    }

    /// Edits the draft open in the data of `draft`, or opens it, and lets autosave write.
    fn edit(&mut self, draft: KeptDraft) {
        self.open.retain(|open| open.data != draft.data);
        self.open.push(draft);
        self.save().unwrap();
    }

    /// Accepts or cancels every draft.
    fn end(&mut self) {
        self.open.clear();
        self.save().unwrap();
    }

    fn values(&self) -> Vec<&str> {
        self.open
            .iter()
            .filter_map(|open| open.draft["value"].as_str())
            .collect()
    }
}

#[test]
fn both_windows_drafts_stay_whichever_writes_or_quits_last() {
    let folder = Folder::new();
    let mut first = folder.window();
    let mut second = folder.window();
    first.edit(folder.draft(0, "first"));
    second.edit(folder.draft(1, "second"));
    assert_eq!(folder.kept(), ["first", "second"]);

    first.edit(folder.draft(0, "first, edited"));
    assert_eq!(folder.kept(), ["first, edited", "second"]);
    second.save().unwrap();
    first.save().unwrap();
    assert_eq!(folder.kept(), ["first, edited", "second"]);
}

#[test]
fn ending_a_draft_keeps_the_other_windows_and_the_file_goes_with_the_last() {
    let folder = Folder::new();
    let mut first = folder.window();
    let mut second = folder.window();
    first.edit(folder.draft(0, "first"));
    second.edit(folder.draft(1, "second"));

    first.end();
    assert_eq!(folder.kept(), ["second"]);
    first.save().unwrap();
    second.end();
    assert!(!recovery_path(&folder.path).exists());
}

#[test]
fn a_draft_whose_copy_another_window_cancelled_is_put_back_on_quit() {
    let folder = Folder::new();
    let mut first = folder.window();
    first.edit(folder.draft(0, "first"));
    let mut second = folder.window();
    assert_eq!(second.values(), ["first"]);
    second.end();
    assert!(folder.kept().is_empty());

    first.save().unwrap();
    assert_eq!(folder.kept(), ["first"]);
}

#[test]
fn a_draft_the_last_build_wrote_over_is_put_back_beside_its_draft() {
    let folder = Folder::new();
    let mut window = folder.window();
    window.edit(folder.draft(0, "this build"));
    recovery::write(
        &folder.path,
        &[(&folder.draft(1, "last build")).into()],
        &registry(),
    )
    .unwrap();

    window.save().unwrap();
    assert_eq!(folder.kept(), ["last build", "this build"]);
}

#[test]
fn an_accepted_draft_does_not_come_back_from_an_untouched_copy() {
    let folder = Folder::new();
    let mut first = folder.window();
    first.edit(folder.draft(0, "first"));
    let mut second = folder.window();

    first.end();
    second.save().unwrap();
    assert!(folder.kept().is_empty(), "the copy was never changed");
    second.edit(folder.draft(1, "second"));
    assert_eq!(folder.kept(), ["second"]);

    second.edit(folder.draft(0, "first, edited"));
    second.edit(folder.draft(0, "first"));
    assert_eq!(
        folder.kept(),
        ["first", "second"],
        "edited back to what it was, it is this window's own"
    );
}

#[test]
fn two_drafts_of_one_part_open_one_after_the_other() {
    let folder = Folder::new();
    let mut first = folder.window();
    let mut second = folder.window();
    first.edit(folder.draft(0, "first"));
    second.edit(folder.draft(0, "second"));
    drop((first, second));

    let mut again = folder.window();
    assert_eq!(again.values(), ["second"], "the one written last opens");
    again.edit(folder.draft(0, "second, edited"));
    assert_eq!(folder.kept(), ["first", "second, edited"]);
    again.end();
    let mut last = folder.window();
    assert_eq!(last.values(), ["first"]);
    last.end();
    assert!(!recovery_path(&folder.path).exists());
}

#[test]
fn windows_writing_at_the_same_moment_keep_every_draft() {
    const WINDOWS: usize = 6;
    let folder = Folder::new();
    let start = std::sync::Barrier::new(WINDOWS);
    std::thread::scope(|scope| {
        for number in 0..WINDOWS {
            let (folder, start) = (&folder, &start);
            scope.spawn(move || {
                let mut window = folder.window();
                start.wait();
                for step in 0..10 {
                    window.open = vec![folder.draft(number % 2, &format!("{number} step {step}"))];
                    // A write that waited too long for the lock is tried again, as autosave does.
                    while let Err(e) = window.save() {
                        assert!(
                            matches!(&e, SaveError::Io(e) if e.kind() == std::io::ErrorKind::WouldBlock),
                            "{e}"
                        );
                    }
                }
            });
        }
    });
    let expected: Vec<String> = (0..WINDOWS)
        .map(|number| format!("{number} step 9"))
        .collect();
    assert_eq!(folder.kept(), expected);
}

#[test]
fn a_file_that_does_not_read_stays_until_a_draft_is_open() {
    let folder = Folder::new();
    let mut newer = registry();
    newer.pretend_newer_version(ModuleId::from_module::<ModelingModule>());
    let saved_by_newer = recovery::encode(&[(&folder.draft(0, "newer")).into()], &newer).unwrap();
    for bytes in [&saved_by_newer[..], b"damaged"] {
        std::fs::write(recovery_path(&folder.path), bytes).unwrap();
        let mut window = folder.window();
        window.save().unwrap();
        assert_eq!(std::fs::read(recovery_path(&folder.path)).unwrap(), bytes);
        window.edit(folder.draft(1, "mine"));
        assert_eq!(folder.kept(), ["mine"]);
        window.end();
    }
}

#[test]
fn a_window_that_only_looks_leaves_the_folder_as_it_was() {
    let folder = Folder::new();
    recovery::write(
        &folder.path,
        &[(&folder.draft(0, "kept")).into()],
        &registry(),
    )
    .unwrap();
    let (files, stored) = (
        folder.files(),
        std::fs::read(recovery_path(&folder.path)).unwrap(),
    );
    folder.window().save().unwrap();
    assert_eq!(folder.files(), files);
    assert_eq!(std::fs::read(recovery_path(&folder.path)).unwrap(), stored);
}
