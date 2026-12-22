//! A closed harness leaves no thread in the kernel. A test process ends through `exit`, which
//! destroys the kernel's statics, and a build still running then crashes or hangs.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Whether work running when `harness` is dropped is done once it is gone.
fn waits_for_work<T>(harness: T) -> bool {
    let done = Arc::new(AtomicBool::new(false));
    let work_done = done.clone();
    workspace_kit::background::spawn_kernel_work(move || {
        std::thread::sleep(Duration::from_millis(200));
        work_done.store(true, Ordering::SeqCst);
    });
    drop(harness);
    done.load(Ordering::SeqCst)
}

#[test]
fn a_closed_shell_leaves_no_build_running() {
    assert!(waits_for_work(ShellHarness::new()));
}

#[test]
fn a_closed_workspace_leaves_no_build_running() {
    assert!(waits_for_work(WorkspaceHarness::part()));
}
