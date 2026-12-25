#![cfg(not(target_arch = "wasm32"))]

use std::{sync::mpsc, thread, time::Duration};

/// Guards the exception flag `build.rs` passes to MSVC, other compilers pass without one.
#[test]
fn a_failed_step_read_lets_another_thread_read() {
    let fails = || occara::step::read(b"not a step file").is_err();
    assert!(thread::spawn(fails).join().unwrap());

    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(fails()));
    let second = receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("the failed read should have released the lock the second read waits for");
    assert!(second);
}
