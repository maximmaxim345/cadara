//! The list of the files a project was given, beside its log.
#![cfg(not(target_arch = "wasm32"))]

use project::{AttachmentId, ChangeBuilder, GivenFiles, ModuleRegistry, Project, UserId};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use storage::files::{create_project_folder, deserialize_project, Autosave};
use storage::layout::{
    backups_dir, given_path, log_path, projects_root, unused_dir, GIVEN, GIVEN_LOCK, GIVEN_UNREAD,
    HOST_STATE, JOIN_STATE, VIEWER, WAITING,
};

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
    storage::layout::store_attachment(&root, AttachmentId::of(b"first"), b"first").unwrap();
    create_project_folder(&root.join("Project"), &project, &reg).unwrap()
}

impl Window {
    fn open(folder: &Path) -> Self {
        Self::open_as(UserId::local(), folder)
    }

    fn open_as(user: UserId, folder: &Path) -> Self {
        let reg = modules::registry();
        let log = std::fs::read(log_path(folder)).unwrap();
        let mut project = deserialize_project(&log, &reg).unwrap();
        project.set_user(user, None);
        storage::beside::read(folder.parent().unwrap(), folder, &mut project, &reg);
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

#[test]
fn a_project_without_a_list_gets_one_as_it_opens() {
    let folder = folder("older");
    let first = AttachmentId::of(b"first");
    std::fs::remove_file(given_path(&folder)).unwrap();
    let log = std::fs::read(log_path(&folder)).unwrap();
    let mut window = Window::open(&folder);
    assert_eq!(list(&folder), [first].into());
    window.save();
    assert_eq!(std::fs::read(log_path(&folder)).unwrap(), log);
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

/// The first one is kept, and counts again once it reads, as after the app was updated.
#[test]
fn a_list_that_does_not_read_is_kept_aside() {
    let folder = folder("unread");
    let list_path = given_path(&folder);
    let aside = folder.join(GIVEN_UNREAD);
    let mut all = BTreeSet::from([AttachmentId::of(b"first")]);
    let newer = "{\"version\":2,\"files\":7}";
    for (n, text) in [newer, "", "{\"version\":1,\"pro"].into_iter().enumerate() {
        std::fs::write(&list_path, text).unwrap();
        let mut window = Window::open(&folder);
        assert_eq!(window.project.given(), &all, "{text}");
        all.insert(window.add(&n.to_le_bytes()));
        window.save();
        assert_eq!(list(&folder), all, "{text}");
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), newer);
    }

    let gone = AttachmentId::of(b"gone");
    let mut window = Window::open(&folder);
    window.project.note_given([gone]);
    let kept = window.project.given_files().unwrap().to_bytes().unwrap();
    std::fs::write(&aside, &kept).unwrap();
    assert!(Window::open(&folder).project.is_given(gone));
    std::fs::write(&list_path, "").unwrap();
    assert!(Window::open(&folder).project.is_given(gone));
    assert!(list(&folder).contains(&gone));
    // What was kept is in the list now, so the next one takes its place.
    assert_eq!(std::fs::read_to_string(&aside).unwrap(), "");
}

/// Stands for a disk that fails for a moment.
#[cfg(unix)]
#[test]
fn a_list_that_can_not_be_read_for_a_moment_stays() {
    use std::os::unix::fs::PermissionsExt;
    let folder = folder("moment");
    let list_path = given_path(&folder);
    let before = std::fs::read(&list_path).unwrap();
    let mode = |mode| std::fs::Permissions::from_mode(mode);
    std::fs::set_permissions(&list_path, mode(0)).unwrap();
    if std::fs::read(&list_path).is_ok() {
        // Nothing is closed to an administrator.
        return;
    }
    let mut window = Window::open(&folder);
    window.add(b"second");
    window.save();
    assert!(!folder.join(GIVEN_UNREAD).exists());
    std::fs::set_permissions(&list_path, mode(0o600)).unwrap();
    assert_eq!(std::fs::read(&list_path).unwrap(), before);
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

/// Takes every trace of the list from `folder`, as an app that kept none leaves it.
fn without_list(folder: &Path) {
    for name in [GIVEN, GIVEN_LOCK, GIVEN_UNREAD] {
        let _ = std::fs::remove_file(folder.join(name));
    }
}

/// Another project beside that of `folder`, to which `user` added `file`.
fn other_project(folder: &Path, user: UserId, file: &[u8]) -> PathBuf {
    let reg = modules::registry();
    let mut project = Project::new();
    project.set_user(user, None);
    let mut cb = ChangeBuilder::from(&project);
    cb.add_attachment(file.to_vec());
    project.apply_changes(cb, &reg).unwrap();
    storage::layout::store_attachment(&projects_root(), AttachmentId::of(file), file).unwrap();
    create_project_folder(&folder.with_file_name("Other"), &project, &reg).unwrap()
}

/// A project of an app that kept no list, with files its user added on this device and on another
/// one, where they are somebody else, and one more somebody named in it, which `Other` holds.
struct Older {
    folder: PathBuf,
    user: UserId,
    /// Those that are here: one of them is set aside as unused.
    here: BTreeSet<AttachmentId>,
    /// Never came to this device.
    gone: AttachmentId,
    other: PathBuf,
    /// Of `Other`.
    named: AttachmentId,
}

impl Older {
    fn new(test: &str) -> Self {
        Self::named_by(test, UserId::new(), UserId::new())
    }

    /// The project of `user`, in which the entry naming the file of `Other` says it is of `writer`.
    fn named_by(test: &str, user: UserId, writer: UserId) -> Self {
        let folder = folder(test);
        let root = projects_root();
        let mut there = Window::open_as(UserId::new(), &folder);
        let shown = there.add(b"shown");
        let aside = there.add(b"aside");
        let gone = there.add(b"gone");
        there.save();
        let mut window = Window::open_as(user, &folder);
        let own = window.add(b"own");
        window.save();
        let mut forged = Window::open_as(writer, &folder);
        let named = forged.add(b"named");
        forged.save();
        std::fs::remove_file(storage::layout::attachment_path(&root, gone)).unwrap();
        std::fs::create_dir_all(unused_dir(&root)).unwrap();
        std::fs::rename(
            storage::layout::attachment_path(&root, aside),
            unused_dir(&root).join(aside.to_string()),
        )
        .unwrap();
        let other = other_project(&folder, user, b"named");
        without_list(&folder);
        Self {
            folder,
            user,
            here: [AttachmentId::of(b"first"), shown, aside, own].into(),
            gone,
            other,
            named,
        }
    }

    /// The files the project counts as its own when it opens without a list. Leaves none.
    fn found(&self) -> BTreeSet<AttachmentId> {
        let project = Window::open_as(self.user, &self.folder).project;
        assert_eq!(&list(&self.folder), project.given());
        without_list(&self.folder);
        project.given().clone()
    }
}

/// Exports of it held every file before there were lists. That it holds one of another project
/// shows nothing in its folder, as in a copy an older app made of a shared project.
#[test]
fn an_older_project_was_given_its_files_that_are_here() {
    let older = Older::new("older-files");
    assert_eq!(older.found(), older.here);

    // Whose entry it is makes no difference where others were in, who can claim to be anybody.
    let user = UserId::new();
    let older = Older::named_by("older-forged", user, user);
    let mut traces = vec![HOST_STATE, JOIN_STATE, VIEWER, WAITING];
    traces.extend([GIVEN, GIVEN_UNREAD, GIVEN_LOCK]);
    for trace in traces {
        let trace = older.folder.join(trace);
        std::fs::write(&trace, "nonsense").unwrap();
        assert_eq!(older.found(), older.here, "{trace:?}");
        let _ = std::fs::remove_file(&trace);
    }
}

/// The same STEP file in two projects from before the list.
#[test]
fn two_older_projects_of_a_user_both_keep_a_file() {
    let user = UserId::new();
    let older = Older::named_by("older-twice", user, user);
    without_list(&older.other);
    let all = &older.here | &[older.named].into();
    assert_eq!(older.found(), all);
    let other = Window::open_as(user, &older.other).project;
    assert!(other.is_given(older.named));
}

/// An older app on another device adds a file and leaves the list as it is.
#[test]
fn a_file_the_list_lacks_is_looked_at_as_the_project_opens() {
    let older = Older::new("list-lacks");
    let mut window = Window::open_as(older.user, &older.folder);
    let before = std::fs::read(given_path(&older.folder)).unwrap();
    let new = window.add(b"new");
    window.save();
    std::fs::write(given_path(&older.folder), before).unwrap();
    let all = &older.here | &[new].into();
    let open = || Window::open_as(older.user, &older.folder).project;
    assert_eq!(open().given(), &all);
    assert_eq!(list(&older.folder), all);

    // One that comes for another project is not of this one.
    let third = other_project(&older.folder, older.user, b"gone");
    assert_eq!(open().given(), &all);
    // It would be, had it come for none.
    std::fs::remove_dir_all(third).unwrap();
    assert!(open().is_given(older.gone));
}

/// A copy names the files by the same entries. One added to the copy alone is not of the project.
#[test]
fn a_copy_of_a_project_takes_no_file_from_it() {
    let older = Older::new("copies");
    let reg = modules::registry();
    let project = Window::open_as(older.user, &older.folder).project;
    let copy = create_project_folder(&older.folder, &project.as_new_project(), &reg).unwrap();
    without_list(&older.folder);
    assert_eq!(older.found(), older.here);

    let mut window = Window::open_as(older.user, &copy);
    window.add(b"shown");
    window.save();
    let shown = [AttachmentId::of(b"shown")].into();
    assert_eq!(older.found(), &older.here - &shown);

    // Nor is one that an open draft or a backup of the copy names.
    std::fs::remove_dir_all(&copy).unwrap();
    let copy = create_project_folder(&copy, &project.as_new_project(), &reg).unwrap();
    assert_eq!(older.found(), older.here);
    let empty = create_project_folder(&copy, &Project::new(), &reg).unwrap();
    std::fs::create_dir_all(backups_dir(&empty)).unwrap();
    let backup = backups_dir(&empty).join("1.log");
    std::fs::copy(log_path(&copy), backup).unwrap();
    // What the entries of its user say still counts.
    let own = [AttachmentId::of(b"first"), AttachmentId::of(b"own")].into();
    assert_eq!(older.found(), own);
}

/// It may name any file.
#[test]
fn a_log_that_does_not_read_names_every_file() {
    let user = UserId::new();
    let older = Older::named_by("unread-log", user, UserId::new());
    std::fs::write(log_path(&older.other), "nonsense").unwrap();
    let own = [AttachmentId::of(b"first"), AttachmentId::of(b"own")].into();
    assert_eq!(older.found(), own);
    std::fs::remove_dir_all(&older.other).unwrap();
    let all = &older.here | &[older.named].into();
    assert_eq!(older.found(), all);
}

/// Before that nothing tells what they added to several projects.
#[test]
fn the_list_is_made_once_the_user_is_known() {
    let user = UserId::new();
    let older = Older::named_by("held-user", user, user);
    let reg = modules::registry();
    let log = std::fs::read(log_path(&older.folder)).unwrap();
    let mut project = deserialize_project(&log, &reg).unwrap();
    project.hold_user_state(true);
    storage::beside::read(&projects_root(), &older.folder, &mut project, &reg);
    assert_eq!(project.given(), &older.here);
    assert!(project.given_files().is_none());
    assert!(!given_path(&older.folder).exists());
    let all = &older.here | &[older.named].into();
    assert_eq!(older.found(), all);
}
