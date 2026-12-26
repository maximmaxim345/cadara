//! The thread of a network. Alone in its file, since it counts those of the whole program.
#![cfg(target_os = "linux")]

mod common;

use common::{event, network, pair};
use connection::{ConnectionEvent, Ice};
use std::time::{Duration, Instant};

/// The threads of this process that networks run on.
fn threads() -> usize {
    let threads = std::fs::read_dir("/proc/self/task").unwrap();
    let names = threads.filter_map(|thread| {
        let name = thread.ok()?.path().join("comm");
        std::fs::read_to_string(name).ok()
    });
    names.filter(|name| name.trim() == "connections").count()
}

#[test]
fn the_thread_ends_with_the_last_connection() {
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &Ice::default(), |own| own);
    for side in &mut both {
        assert_eq!(event(&bell, side), ConnectionEvent::Open);
    }
    drop(network);
    assert_eq!(threads(), 1);
    let [guest, mut host] = both;
    drop(guest);
    assert_eq!(event(&bell, &mut host), ConnectionEvent::Closed);
    assert_eq!(threads(), 1);
    drop(host);
    let start = Instant::now();
    while threads() > 0 {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
}
