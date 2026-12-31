//! The list of the files a project was given, beside its log.
#![cfg(not(target_arch = "wasm32"))]

use project::{AttachmentId, ChangeBuilder, GivenFiles, ModuleRegistry, Project};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use storage::files::{create_project_folder, deserialize_project, Autosave};
use storage::layout::{given_path, log_path, GIVEN_UNREAD};

/// One window with the project of a folder.
struct Window {
    reg: ModuleRegistry,
    folder: PathBuf,
    project: Project,
    autosave: Autosave,
}

/// The folder of a project with one file, under a root of its own.
fn folder(test: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("given-{test}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::env::set_var("CADARA_PROJECTS_DIR", &root);
    let reg = modules::registry();
    let mut project = Project::new();
    let mut cb = ChangeBuilder::from(&project);
    cb.add_attachment(b"first".to_vec());
    project.apply_changes(cb, &reg).unwrap();
    create_project_folder(&root.join("Project"), &project, &reg).unwrap()
}

impl Window {
    fn open(folder: &Path) -> Self {
        let reg = modules::registry();
        let log = std::fs::read(log_path(folder)).unwrap();
        let mut project = deserialize_project(&log, &reg).unwrap();
        storage::beside::read(folder, &mut project, &reg);
        let folder = folder.to_path_buf();
        let autosave = Autosave::opened(folder.clone(), &project, |_, _| Ok(vec![]), &log, false);
        Self {
            reg,
            folder,
            project,
            autosave,
        }
    }

    fn add(&mut self, bytes: &[u8]) -> AttachmentId {
        let mut cb = ChangeBuilder::from(&self.project);
        let id = cb.add_attachment(bytes.to_vec());
        self.project.apply_changes(cb, &self.reg).unwrap();
        id
    }

    fn save(&mut self) {
        let view = Arc::new(self.project.create_view(&self.reg).unwrap());
        self.autosave
            .flush(&self.project, &view, &self.reg)
            .unwrap();
        self.autosave.take_given(&mut self.project);
    }

    /// The files the log on disk names.
    fn stored(&self) -> BTreeSet<AttachmentId> {
        let log = std::fs::read(log_path(&self.folder)).unwrap();
        let project = deserialize_project(&log, &self.reg).unwrap();
        project.attachment_ids()
    }
}

fn list(folder: &Path) -> BTreeSet<AttachmentId> {
    let list = std::fs::read(given_path(folder)).unwrap();
    GivenFiles::from_bytes(&list).unwrap().files().clone()
}

#[test]
fn the_list_is_there_from_the_start_and_grows_with_each_file() {
    let folder = folder("grows");
    let first = AttachmentId::of(b"first");
    assert_eq!(list(&folder), [first].into());
    let mut window = Window::open(&folder);
    let second = window.add(b"second");
    window.save();
    assert_eq!(list(&folder), [first, second].into());
    assert_eq!(Window::open(&folder).project.given(), &list(&folder));
}

/// Looking at a project of an older app changes nothing, its first change makes the list.
#[test]
fn a_project_without_a_list_gets_one_with_its_first_save() {
    let folder = folder("older");
    let first = AttachmentId::of(b"first");
    std::fs::remove_file(given_path(&folder)).unwrap();
    let mut window = Window::open(&folder);
    assert!(window.project.is_given(first));
    window.save();
    assert!(!given_path(&folder).exists());
    let second = window.add(b"second");
    window.save();
    assert_eq!(list(&folder), [first, second].into());
}

/// The one that opened first never saw the list of the other, and takes nothing off it.
#[test]
fn two_windows_join_their_lists() {
    let folder = folder("windows");
    let [mut older, mut newer] = [(); 2].map(|()| Window::open(&folder));
    let second = newer.add(b"second");
    newer.save();
    let third = older.add(b"third");
    assert!(!older.project.is_given(second));
    older.save();
    let all = [AttachmentId::of(b"first"), second, third].into();
    assert_eq!(list(&folder), all);
    assert_eq!(older.project.given(), &all);
}

#[test]
fn a_list_that_does_not_read_is_kept_aside() {
    let folder = folder("unread");
    let first = AttachmentId::of(b"first");
    let mut all = BTreeSet::from([first]);
    let texts = ["{\"version\":1,\"pro", "", "{\"version\":2,\"files\":7}"];
    for (n, text) in texts.into_iter().enumerate() {
        std::fs::write(given_path(&folder), text).unwrap();
        let mut window = Window::open(&folder);
        assert_eq!(window.project.given(), &all, "{text}");
        all.insert(window.add(&n.to_le_bytes()));
        window.save();
        assert_eq!(list(&folder), all, "{text}");
        let aside = std::fs::read_to_string(folder.join(GIVEN_UNREAD)).unwrap();
        assert_eq!(aside, text);
    }
}

/// The project is stored all the same, and the list as soon as that works.
#[test]
fn a_list_that_can_not_be_written_is_tried_again() {
    let folder = folder("failed");
    let first = AttachmentId::of(b"first");
    std::fs::remove_file(given_path(&folder)).unwrap();
    // Neither can a file take the place of the one folder nor that one the place of the other.
    let in_the_way = [given_path(&folder), folder.join(GIVEN_UNREAD)];
    for path in &in_the_way {
        std::fs::create_dir_all(path.join("something")).unwrap();
    }
    let mut window = Window::open(&folder);
    let second = window.add(b"second");
    window.save();
    assert_eq!(window.stored(), [first, second].into());
    assert!(given_path(&folder).is_dir());

    for path in &in_the_way {
        std::fs::remove_dir_all(path).unwrap();
    }
    let view = Arc::new(window.project.create_view(&window.reg).unwrap());
    let later = Instant::now() + Duration::from_secs(120);
    window
        .autosave
        .poll(&window.project, &view, &window.reg, later);
    if let Some(saved) = window.autosave.wait() {
        saved.unwrap();
    }
    assert_eq!(list(&folder), [first, second].into());
}
