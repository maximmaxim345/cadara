//! Work leaves a shared project only once the store has its copy, over a store that writes late.
#![cfg(debug_driver)]

mod session_shells;

use cadara_lib::harness::ShellHarness;
use project::{Access, Project};
use session::HostSession;
use session_shells::common::App;
use session_shells::{documents, Joining};
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use storage::fs::{
    Blob, Changed, DiskStore, Entry, GuardedWriteError, Hold, Revision, Rewrite, Store,
};

/// The folder whose files stay on their way once they were written, as in a browser.
static LATE: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The folder whose project can't be saved.
static FULL: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The folder another tab removed, which this one still believes to have, as in a browser.
static GONE: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The folder another window gives the name of the next one made.
static SWAPPED: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Whether nobody hears yet what is stored.
static SILENT: AtomicBool = AtomicBool::new(false);
static SYNCED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn set(folder: &Mutex<Option<PathBuf>>, to: Option<&Path>) {
    *folder.lock().unwrap() = to.map(Path::to_path_buf);
}

/// The disk, which is slow or full in the folders told so. The host is on it too.
struct Slow;

impl Store for Slow {
    fn busy(&self) -> bool {
        LATE.lock()
            .unwrap()
            .as_ref()
            .is_some_and(|late| late.exists())
    }

    fn sync_dir(&self, path: &Path) {
        SYNCED.lock().unwrap().push(path.to_path_buf());
        DiskStore.sync_dir(path);
    }

    fn read_stored(
        &self,
        path: PathBuf,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<u8>>> + '_>> {
        let gone = GONE.lock().unwrap().clone();
        let is_gone = gone.is_some_and(|gone| path.starts_with(gone));
        Box::pin(async move {
            // The answer comes later.
            let mut waited = false;
            std::future::poll_fn(|_| {
                if std::mem::replace(&mut waited, true) && !SILENT.load(Ordering::Relaxed) {
                    std::task::Poll::Ready(())
                } else {
                    std::task::Poll::Pending
                }
            })
            .await;
            if is_gone {
                return Err(io::ErrorKind::NotFound.into());
            }
            DiskStore.read(&path)
        })
    }

    fn write_guarded(
        &self,
        path: &Path,
        bytes: &[u8],
        base: Option<Revision>,
        backup: Option<&Path>,
    ) -> Result<bool, GuardedWriteError> {
        let full = FULL.lock().unwrap().clone();
        if full.is_some_and(|full| path.starts_with(full)) {
            return Err(io::Error::from(io::ErrorKind::StorageFull).into());
        }
        DiskStore.write_guarded(path, bytes, base, backup)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        DiskStore.read(path)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        DiskStore.write_atomic(path, bytes)
    }

    fn create_file(
        &self,
        path: &Path,
        bytes: &[u8],
        unusable: Option<(&[u8], &Path)>,
    ) -> io::Result<Option<Vec<u8>>> {
        DiskStore.create_file(path, bytes, unusable)
    }

    fn rewrite(&self, path: &Path, rewrite: Rewrite) -> io::Result<()> {
        DiskStore.rewrite(path, rewrite)
    }

    fn report_replaced(&self, path: &Path, base: Revision) -> bool {
        DiskStore.report_replaced(path, base)
    }

    fn take_changed(&self) -> Vec<Changed> {
        DiskStore.take_changed()
    }

    fn hold(&self, path: &Path) -> Option<Hold> {
        DiskStore.hold(path)
    }

    fn exists(&self, path: &Path) -> bool {
        DiskStore.exists(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        DiskStore.list(dir)
    }

    fn create_folder(&self, path: &Path, files: &[(&str, &[u8])]) -> io::Result<PathBuf> {
        let made = DiskStore.create_folder(path, files)?;
        if let Some(other) = SWAPPED.lock().unwrap().take() {
            std::fs::rename(&made, made.with_file_name("Shelf"))?;
            std::fs::rename(other, &made)?;
        }
        Ok(made)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        DiskStore.create_dir(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        DiskStore.create_dir_all(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        DiskStore.rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        DiskStore.remove_file(path)
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        DiskStore.remove_dir_all(path)
    }

    fn discard_dir(&self, path: &Path) -> io::Result<()> {
        DiskStore.discard_dir(path)
    }

    fn write_blob(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        DiskStore.write_blob(path, bytes)
    }

    fn touch(&self, path: &Path) -> io::Result<()> {
        DiskStore.touch(path)
    }

    fn write_cached(&self, path: &Path, bytes: &[u8]) {
        DiskStore.write_cached(path, bytes);
    }

    fn request_blob(&self, path: &Path, beside: &Path) {
        DiskStore.request_blob(path, beside);
    }

    fn take_blobs(&self) -> Vec<Blob> {
        DiskStore.take_blobs()
    }

    fn read_blob<'a>(
        &'a self,
        path: &'a Path,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<u8>>> + 'a>> {
        DiskStore.read_blob(path)
    }
}

#[test]
fn ending_while_the_first_host_write_is_pending_respects_its_result() {
    let _ = storage::fs::install(Box::new(Slow));
    for rejected in [true, false] {
        let mut app = App::new("pending-start", "Robin", None);
        app.keep(Project::new());
        let start = |app: &mut App| {
            HostSession::start(
                &mut app.device,
                &app.folder,
                app.me.clone(),
                app.project.as_ref().unwrap(),
            )
            .unwrap()
        };
        let path = storage::layout::host_state_path(&app.folder);
        // Keep the competing tab's first save outside this tab's mirror.
        let mut other = start(&mut app);
        other.pump(None).unwrap();
        let code = other.code().unwrap().clone();
        let winner = std::fs::read(&path).unwrap();
        drop(other);
        std::fs::remove_file(&path).unwrap();

        let mut host = start(&mut app);
        set(&LATE, Some(&app.folder));
        host.pump(None).unwrap();
        host.shutdown();
        assert!(!host.runs() && host.is_needed());
        let root = app.folder.parent().unwrap().parent().unwrap();
        let marker = storage::layout::hosting_path(root, host.project())
            .with_extension(storage::layout::END_MARKER);
        assert!(!marker.exists());
        if rejected {
            std::fs::write(&path, winner).unwrap();
            host.note_replaced();
        }
        set(&LATE, None);
        host.pump(None).unwrap();
        assert!(!host.is_needed() && !host.waits());
        drop(host);
        let resumed =
            HostSession::resume(&mut app.device, &app.folder, app.me.clone(), None).unwrap();
        if rejected {
            assert!(!marker.exists());
            assert_eq!(resumed.unwrap().code(), Some(&code));
        } else {
            assert!(marker.exists() && resumed.is_none());
        }
    }
}

#[test]
fn a_completed_host_write_cannot_authorize_pending_work_after_takeover() {
    let _ = storage::fs::install(Box::new(Slow));
    let mut app = App::new("late-success", "Robin", None);
    app.keep(Project::new());
    let mut old = HostSession::start(
        &mut app.device,
        &app.folder,
        app.me.clone(),
        app.project.as_ref().unwrap(),
    )
    .unwrap();
    set(&LATE, Some(&app.folder));
    old.pump(None).unwrap();
    // The guarded write landed, but the tab has not yet picked up the
    // result. A new tab can already see that file and resume it.
    set(&LATE, None);
    let mut current = HostSession::resume(
        &mut app.device,
        &app.folder,
        app.me.clone(),
        Some(Hold::default()),
    )
    .unwrap()
    .unwrap();
    current.pump(None).unwrap();
    assert!(!current.is_elsewhere());
    old.pump(None).unwrap();
    assert!(old.is_elsewhere() && !old.waits());
    assert!(old.services().next().is_none());
}

#[test]
fn a_failed_copy_removes_no_folder_that_took_the_name_of_its_project() {
    let _ = storage::fs::install(Box::new(Slow));
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Tools");
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("docname:Lamp");
    shell.msg("doccommit");
    shell.msg("save");
    shell.msg("tab:0");
    let root = shell.projects_dir().to_path_buf();
    set(&SWAPPED, Some(&root.join("Tools")));
    shell.msg("copyto:0");
    shell.msg("copydialog:new");
    shell.msg("copydialog:accept");
    assert!(root.join("Shelf").is_dir());
    assert!(storage::layout::log_path(&root.join("Lamp/New project")).is_file());
    assert_eq!(
        shell.shown_notice().as_deref(),
        Some("Couldn't open the project. The file could not be read.")
    );
}

/// The shell away from Robin's Shop with one part more, over the slow disk.
fn drew_offline(test: &str) -> Joining {
    // Each test runs in a process of its own, which cargo test alone does not give it.
    let _ = storage::fs::install(Box::new(Slow));
    let mut joining = Joining::joined(test, "Shop", Access::Edit);
    // Its tab stays as the one of the new part goes.
    joining.shell.msg("opendoc:0");
    joining.shell.msg("home");
    joining.shell.msg("disconnect");
    joining.until("the guest to leave", |_, _, host| {
        !host.participants()[0].is_connected
    });
    joining.shell.msg("newdoc");
    joining.shell.msg("home");
    joining
}

/// The host refuses the part once the shell is back.
fn refuse(joining: &mut Joining) {
    let who = joining.host.participants()[0].id;
    joining.host.set_access(who, Access::View);
    joining.shell.msg("reconnect");
}

fn said(joining: &Joining, text: &str) -> bool {
    let notice = joining.shell.shown_notice();
    notice.is_some_and(|notice| notice.contains(text))
}

/// How often the shell looked for refused work, 0 without a connection.
fn looks(shell: &ShellHarness) -> usize {
    let lines = shell.session_dump();
    let count = lines.iter().find_map(|line| line.split_once(" looks="));
    count.map_or(0, |(_, count)| count.parse().unwrap())
}

fn parts_on_disk(folder: &Path, joining: &Joining) -> usize {
    let log = std::fs::read(storage::layout::log_path(folder)).unwrap();
    let project = Project::from_bytes(&log, &joining.robin.reg).unwrap();
    let view = project.create_view(&joining.robin.reg).unwrap();
    let parts = view.documents().count();
    parts
}

#[test]
fn work_stays_until_the_store_has_its_copy() {
    let mut joining = drew_offline("offline-late");
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    set(&LATE, Some(&copy));
    refuse(&mut joining);
    let shop = joining.shell.personal_project_folder("Shop");
    joining.until("the copy", |_, _, _| copy.exists());
    for _ in 0..20 {
        joining.shell.poll();
    }
    joining.shell.msg("save");
    assert_eq!(documents(&joining.shell), 2);
    assert_eq!(parts_on_disk(&shop, &joining), 2);
    assert!(!said(&joining, "was saved"));
    // Their names are safe before anything goes.
    let folder = shop.parent().unwrap().to_path_buf();
    assert_eq!(*SYNCED.lock().unwrap(), [copy.clone(), folder]);

    set(&LATE, None);
    joining.until("the notice", |shell, _, _| {
        let notice = shell.shown_notice().unwrap_or_default();
        notice.contains("was saved in the separate project Shop (offline copy)")
    });
    assert_eq!(documents(&joining.shell), 1);
    assert_eq!(parts_on_disk(&copy, &joining), 2);
}

#[test]
fn a_copy_removed_before_the_work_left_is_written_again() {
    let mut joining = drew_offline("offline-removed");
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    set(&LATE, Some(&copy));
    refuse(&mut joining);
    joining.until("the copy", |_, _, _| copy.exists());
    std::fs::remove_dir_all(&copy).unwrap();
    set(&LATE, None);
    joining.until("the notice", |shell, _, _| documents(shell) == 1);
    assert_eq!(parts_on_disk(&copy, &joining), 2);
}

#[test]
fn a_copy_another_tab_removed_is_written_again_beside_it() {
    let mut joining = drew_offline("offline-gone");
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    set(&GONE, Some(&copy));
    refuse(&mut joining);
    joining.until("the notice", |shell, _, _| documents(shell) == 1);
    assert!(said(&joining, "separate project Shop (offline copy 2)"));
    let next = joining
        .shell
        .personal_project_folder("Shop (offline copy 2)");
    assert_eq!(parts_on_disk(&next, &joining), 2);
}

#[test]
fn a_copy_is_looked_at_anew_after_the_connection_broke() {
    let mut joining = drew_offline("offline-broke");
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    set(&LATE, Some(&copy));
    refuse(&mut joining);
    joining.until("the copy", |_, _, _| copy.exists());
    let before = looks(&joining.shell);
    let away = |_: &ShellHarness, _: &App, host: &HostSession| !host.participants()[0].is_connected;
    joining.shell.msg("disconnect");
    joining.until("the guest to leave", away);
    // Somebody draws in the copy, which stays.
    let mut log = std::fs::read(storage::layout::log_path(&copy)).unwrap();
    let mut project = Project::from_bytes(&log, &joining.robin.reg).unwrap();
    let view = project.create_view(&joining.robin.reg).unwrap();
    let mut changes = project::ChangeBuilder::from(&view);
    let path = "/Drawn elsewhere".try_into().unwrap();
    let _ = view.create_document::<modeling_module::ModelingModule>(&mut changes, path);
    project.apply_changes(changes, &joining.robin.reg).unwrap();
    log = project.to_bytes(&joining.robin.reg).unwrap();
    std::fs::write(storage::layout::log_path(&copy), &log).unwrap();
    set(&LATE, None);
    for _ in 0..20 {
        joining.shell.poll();
    }
    assert_eq!(documents(&joining.shell), 2, "the host may take it by now");
    SILENT.store(true, Ordering::Relaxed);
    joining.shell.msg("reconnect");
    joining.until("another look", |shell, _, _| looks(shell) > before);
    for _ in 0..20 {
        joining.shell.poll();
    }
    assert_eq!(looks(&joining.shell), before + 1);
    SILENT.store(false, Ordering::Relaxed);
    joining.until("the notice", |shell, _, _| documents(shell) == 1);
    assert_eq!(
        std::fs::read(storage::layout::log_path(&copy)).unwrap(),
        log
    );
}

#[test]
fn what_is_drawn_while_the_copy_is_written_goes_into_a_further_one() {
    let _ = storage::fs::install(Box::new(Slow));
    let mut joining = Joining::joined("offline-more", "Shop", Access::Edit);
    joining.shell.msg("opendoc:0");
    joining.shell.msg("home");
    // Draw after Robin's last read, staying connected to hear End.
    joining.shell.msg("newdoc");
    joining.shell.msg("home");
    assert_eq!(documents(&joining.shell), 2);
    assert_eq!(joining.robin.parts().len(), 1);
    assert!(joining.host.participants()[0].is_connected);
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    set(&LATE, Some(&copy));
    let host = &mut joining.host;
    joining.robin.lend(|_, local| host.end(local.unwrap()));
    joining.until("the copy", |_, _, _| copy.exists());
    joining.shell.msg("newdoc");
    joining.shell.msg("home");
    assert_eq!(documents(&joining.shell), 3);
    set(&LATE, None);
    joining.until("the notice", |shell, _, _| documents(shell) == 1);
    let next = joining
        .shell
        .personal_project_folder("Shop (offline copy 2)");
    assert_eq!(parts_on_disk(&next, &joining), 3);
    // Another window may have drawn in the first one.
    assert_eq!(parts_on_disk(&copy, &joining), 2);
}

#[test]
fn work_stays_while_the_project_can_not_be_saved() {
    let mut joining = drew_offline("offline-full");
    joining.shell.msg("save");
    let shop = joining.shell.personal_project_folder("Shop");
    set(&FULL, Some(&shop));
    joining.shell.msg("newdoc");
    joining.shell.msg("home");
    refuse(&mut joining);
    joining.until("the banner", |shell, _, _| {
        let notice = shell.shown_notice().unwrap_or_default();
        notice.contains("Your offline work stays in the shared project for now")
    });
    assert_eq!(documents(&joining.shell), 3);
    set(&FULL, None);
    joining.until("the notice", |shell, _, _| documents(shell) == 1);
    let copy = joining.shell.personal_project_folder("Shop (offline copy)");
    assert_eq!(parts_on_disk(&copy, &joining), 3);
}
