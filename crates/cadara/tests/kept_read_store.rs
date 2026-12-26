//! A store that can't write what was read from an imported file, or never ends writing it, still
//! saves every edit.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use modeling_module::operation::import::KEPT_FROM;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use storage::fs::{Blob, Changed, DiskStore, Entry, GuardedWriteError, Revision, Rewrite, Store};

const PLATE: &[u8] = include_bytes!("../../occara/tests/data/plate.step");

/// How many writes of kept reads failed or hang.
static LOST: AtomicUsize = AtomicUsize::new(0);

/// The test is over, so the hanging write may end, which a dropped shell waits for.
static OVER: AtomicBool = AtomicBool::new(false);

struct Over;

impl Drop for Over {
    fn drop(&mut self) {
        OVER.store(true, Ordering::SeqCst);
    }
}

/// The disk, where the first write of a kept read fails and every later one hangs.
struct Stuck;

impl Store for Stuck {
    fn write_cached(&self, path: &Path, bytes: &[u8]) {
        if LOST.fetch_add(1, Ordering::SeqCst) == 0 {
            let below_a_file = path.join("file");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
            DiskStore.write_cached(&below_a_file, bytes);
            return;
        }
        while !OVER.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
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

    fn write_guarded(
        &self,
        path: &Path,
        bytes: &[u8],
        base: Option<Revision>,
        backup: Option<&Path>,
    ) -> Result<bool, GuardedWriteError> {
        DiskStore.write_guarded(path, bytes, base, backup)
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

    fn exists(&self, path: &Path) -> bool {
        DiskStore.exists(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        DiskStore.list(dir)
    }

    fn create_folder(&self, path: &Path, file: Option<(&str, &[u8])>) -> io::Result<PathBuf> {
        DiskStore.create_folder(path, file)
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

    fn touch(&self, path: &Path) -> io::Result<()> {
        DiskStore.touch(path)
    }

    fn write_blob(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        DiskStore.write_blob(path, bytes)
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

fn documents(shell: &ShellHarness) -> usize {
    shell.project_view().unwrap().documents().count()
}

#[test]
fn an_edit_is_saved_while_a_kept_read_fails_or_hangs() {
    assert!(storage::fs::install(Box::new(Stuck)).is_ok());
    let mut shell = ShellHarness::new();
    let _over = Over;
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    let folder = shell.projects_dir().with_extension("files");
    std::fs::create_dir_all(&folder).unwrap();
    for (lost, end) in [(1, b'\n'), (2, b' ')] {
        let file = folder.join(format!("plate {lost}.step"));
        let mut large = PLATE.to_vec();
        large.resize(KEPT_FROM, end);
        std::fs::write(&file, &large).unwrap();
        shell.import_step(&file);
        shell.settle();
        while LOST.load(Ordering::SeqCst) < lost {
            shell.settle();
            std::thread::sleep(Duration::from_millis(5));
        }
        shell.msg("newdoc");
        shell.settle();
        assert_eq!(documents(&shell), 2 * lost);
        assert_eq!(shell.file_banner(), None);

        shell.quit();
        shell.restart();
        shell.resize(1440.0, 900.0);
        shell.msg("openproject:0");
        assert_eq!(documents(&shell), 2 * lost, "the edit was saved");
    }
}
