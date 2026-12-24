//! The notes of running builds: a window that ends without closing leaves them, a running or a
//! closed one does not.
#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;
use storage::building::{BuildNote, Locks};
use storage::layout::building_dir;

/// A projects root of its own for one test, removed with everything in it.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Self {
        let process = std::process::id();
        let dir = std::env::temp_dir().join(format!("cadara-building-{name}-{process}"));
        std::fs::create_dir_all(&dir).expect("the temporary folder is writable");
        Self(dir)
    }

    fn left(&self) -> Vec<u32> {
        let mut left = BuildNote::new(&self.0).left_over();
        left.sort_unstable();
        left
    }

    fn files(&self) -> usize {
        std::fs::read_dir(building_dir(&self.0)).map_or(0, Iterator::count)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_a_window_that_is_gone_leaves_what_it_built() {
    let root = Root::new("gone");
    let running = BuildNote::new(&root.0);
    let gone = BuildNote::new(&root.0);
    running.write(&[1]);
    gone.write(&[2, 3]);
    assert_eq!(root.left(), [0; 0], "both windows still run");

    drop(gone);
    assert_eq!(root.left(), [2, 3]);
    assert_eq!(root.left(), [2, 3], "reading keeps the note");

    running.write(&[4]);
    drop(running);
    assert_eq!(root.left(), [2, 3, 4]);
}

#[test]
fn a_window_that_built_nothing_when_it_ended_leaves_no_file() {
    let root = Root::new("idle");
    let note = BuildNote::new(&root.0);
    assert_eq!(root.files(), 0, "a window without a build makes no file");
    note.write(&[10_000, 20_000]);
    note.write::<u32>(&[]);
    drop(note);
    assert_eq!(root.left(), [0; 0], "the shorter note counts");
    assert_eq!(root.files(), 0);
}

#[test]
fn a_closed_window_leaves_only_what_it_was_told_to() {
    let root = Root::new("closed");
    let quick = BuildNote::new(&root.0);
    quick.write(&[1]);
    quick.close::<u32>(&[]);
    quick.write(&[2]);
    assert_eq!(root.files(), 0, "builds go on until the process ends");

    let long = BuildNote::new(&root.0);
    long.write(&[3, 4]);
    long.close(&[4]);
    assert_eq!(root.left(), [4]);
}

#[test]
fn a_forgotten_step_leaves_every_note() {
    let root = Root::new("forget");
    for steps in [vec![1, 2], vec![2]] {
        BuildNote::new(&root.0).write(&steps);
    }
    BuildNote::new(&root.0).forget(|step: &u32| *step == 2);
    assert_eq!(root.left(), [1]);
    assert_eq!(root.files(), 1);
}

#[test]
fn a_note_that_cannot_be_written_or_read_changes_nothing() {
    let root = Root::new("unwritable");
    let dir = building_dir(&root.0);
    std::fs::create_dir_all(dir.parent().expect("a folder in the root")).unwrap();
    std::fs::write(&dir, "a file where the folder goes").unwrap();
    let note = BuildNote::new(&root.0);
    note.write(&[1]);
    note.write(&[2]);
    note.close(&[2]);
    assert_eq!(root.left(), [0; 0]);
    note.forget(|_: &u32| true);

    std::fs::remove_file(&dir).unwrap();
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("damaged.json"), "[1,").unwrap();
    assert_eq!(root.left(), [0; 0]);
    assert_eq!(root.files(), 0, "a damaged note is dropped");
}

#[test]
fn without_locks_nothing_is_noted_and_no_file_counts_as_left() {
    let root = Root::new("no-locks");
    let gone = BuildNote::new(&root.0);
    gone.write(&[1]);
    drop(gone);
    let idle = BuildNote::new(&root.0);
    idle.write::<u32>(&[]);
    drop(idle);

    let window = BuildNote::with_locks(
        &root.0,
        Locks {
            hold: |_| Err(std::io::Error::from(std::io::ErrorKind::Unsupported)),
            take: |_| {
                Err(std::fs::TryLockError::Error(
                    std::io::ErrorKind::Unsupported.into(),
                ))
            },
        },
    );
    window.write(&[2]);
    window.write(&[3]);
    assert!(window.left_over::<u32>().is_empty());
    window.forget(|_: &u32| true);
    assert_eq!(root.files(), 2, "the files of others stay, it makes none");
    assert_eq!(root.left(), [1]);
}

#[test]
fn a_window_that_could_lock_its_own_file_again_does_not_read_it_as_left() {
    let root = Root::new("own");
    let gone = BuildNote::new(&root.0);
    gone.write(&[1]);
    drop(gone);
    let by_process = Locks {
        hold: |_| Ok(()),
        take: |_| Ok(()),
    };
    let window = BuildNote::with_locks(&root.0, by_process);
    window.write(&[2]);
    assert_eq!(window.left_over::<u32>(), [1]);
    window.write::<u32>(&[]);
    assert_eq!(window.left_over::<u32>(), [1]);
    assert_eq!(root.files(), 2, "its idle file stays");
}
