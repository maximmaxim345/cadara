//! Two devices that know each other's description.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{described, event, network, pair, Bell};
use connection::{Connection, ConnectionEvent, Ice};
use joining::Description;
use std::time::{Duration, Instant};
use sync::{Channel, Disconnected, Transport, MAX_FRAME};

fn open(bell: &Bell, both: &mut [Connection; 2]) {
    for side in both {
        assert_eq!(event(bell, side), ConnectionEvent::Open);
    }
}

/// The next message for the sync crate.
fn receive(bell: &Bell, from: &mut Connection) -> (Channel, Vec<u8>) {
    bell.wait("a message", || from.receive().unwrap())
}

#[test]
fn messages_go_both_ways_and_in_order() {
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &Ice::default(), |own| own);
    open(&bell, &mut both);
    for _ in 0..2 {
        both.reverse();
        let [from, to] = &mut both;
        for n in 0..100_u8 {
            from.send(Channel::Reliable, vec![n; usize::from(n) + 1])
                .unwrap();
        }
        // The largest one the sync crate sends.
        from.send(Channel::Reliable, vec![7; MAX_FRAME]).unwrap();
        for n in 0..100_u8 {
            let expected = (Channel::Reliable, vec![n; usize::from(n) + 1]);
            assert_eq!(receive(&bell, to), expected);
        }
        assert_eq!(receive(&bell, to), (Channel::Reliable, vec![7; MAX_FRAME]));
        // One of these may get lost, but not on this device.
        from.send(Channel::Unsaved, vec![1, 2, 3]).unwrap();
        assert_eq!(receive(&bell, to), (Channel::Unsaved, vec![1, 2, 3]));
    }
}

#[test]
fn it_is_open_before_its_messages_are_read() {
    let (network, bell) = network();
    let [mut guest, mut host] = pair(&network, &bell, &Ice::default(), |own| own);
    assert_eq!(event(&bell, &mut guest), ConnectionEvent::Open);
    guest.send(Channel::Reliable, vec![1]).unwrap();
    drop(guest);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(host.event(), Some(ConnectionEvent::Open));
    // The end waits for the message.
    assert_eq!(host.event(), None);
    assert_eq!(receive(&bell, &mut host), (Channel::Reliable, vec![1]));
    assert_eq!(event(&bell, &mut host), ConnectionEvent::Closed);
}

#[test]
fn a_large_file_waits_for_the_other_side() {
    const FRAMES: usize = 1024;
    let ((network, bell), (far, far_bell)) = (network(), network());
    let mut guest = Connection::offer(&network, Ice::default());
    let offer = described(&bell, &mut guest);
    let mut host = Connection::answer(&far, Ice::default(), offer);
    guest.accept(described(&far_bell, &mut host));
    assert_eq!(event(&bell, &mut guest), ConnectionEvent::Open);
    assert_eq!(event(&far_bell, &mut host), ConnectionEvent::Open);
    let mut sent = 0;
    let mut send = |sent: &mut usize| {
        while *sent < FRAMES && guest.ready() {
            let frame = vec![u8::try_from(*sent % 251).unwrap(); MAX_FRAME];
            guest.send(Channel::Reliable, frame).unwrap();
            *sent += 1;
        }
    };
    // The host does not read yet, so the guest has to stop long before all is sent.
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        send(&mut sent);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        (8..FRAMES).contains(&sent),
        "{sent} frames without a reader"
    );
    let reader = std::thread::spawn(move || {
        for n in 0..FRAMES {
            let (_, frame) = receive(&far_bell, &mut host);
            assert_eq!(frame.len(), MAX_FRAME);
            assert_eq!(usize::from(frame[0]), n % 251);
        }
        host
    });
    // Nobody but the connection tells the guest that there is room again.
    while sent < FRAMES {
        bell.rings();
        send(&mut sent);
    }
    reader.join().unwrap();
}

#[test]
fn what_a_pump_leaves_rings_again() {
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &Ice::default(), |own| own);
    open(&bell, &mut both);
    let [guest, host] = &mut both;
    for n in 0..10 {
        guest.send(Channel::Reliable, vec![n]).unwrap();
    }
    // They all rang before the first is read.
    std::thread::sleep(Duration::from_secs(1));
    bell.hush();
    for n in 0..10 {
        assert_eq!(host.receive(), Ok(Some((Channel::Reliable, vec![n]))));
        if n < 9 {
            bell.rings();
            bell.hush();
        }
    }
}

/// The threads of this process that networks run on.
#[cfg(target_os = "linux")]
fn threads() -> usize {
    let threads = std::fs::read_dir("/proc/self/task").unwrap();
    let names = threads.filter_map(|thread| {
        let name = thread.ok()?.path().join("comm");
        std::fs::read_to_string(name).ok()
    });
    names.filter(|name| name.trim() == "connections").count()
}

#[cfg(target_os = "linux")]
#[test]
fn the_thread_ends_with_the_last_connection() {
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &Ice::default(), |own| own);
    open(&bell, &mut both);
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

#[test]
fn the_last_words_arrive_before_the_end() {
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &Ice::default(), |own| own);
    open(&bell, &mut both);
    let [mut guest, mut host] = both;
    for n in 0..50 {
        host.send(Channel::Reliable, vec![n; 20_000]).unwrap();
    }
    drop(host);
    let start = Instant::now();
    for n in 0..50 {
        assert_eq!(receive(&bell, &mut guest).1, vec![n; 20_000]);
    }
    let lost = || guest.receive().err();
    assert_eq!(bell.wait("the end", lost), Disconnected);
    assert_eq!(event(&bell, &mut guest), ConnectionEvent::Closed);
    // Not only once it was silent for long.
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(guest.event(), None);
}

#[test]
fn another_certificate_is_refused() {
    // Somebody on the way puts the own fingerprint in place of the one of a device.
    let (network, bell) = network();
    let change = |Description(text): Description| {
        let at = text.find("sha-256 ").unwrap() + 8;
        let other = if &text[at..=at] == "A" { "B" } else { "A" };
        Description(format!("{}{other}{}", &text[..at], &text[at + 1..]))
    };
    let one = || {
        let mut guest = Connection::offer(&network, Ice::default());
        let offer = described(&bell, &mut guest);
        (guest, offer)
    };
    let ((mut fooled, offer), (mut other, changed)) = (one(), one());
    let mut host = Connection::answer(&network, Ice::default(), offer);
    fooled.accept(change(described(&bell, &mut host)));
    let mut fooled_host = Connection::answer(&network, Ice::default(), change(changed));
    other.accept(described(&bell, &mut fooled_host));
    // Both at once, since each gives up only after a while.
    for side in [&mut fooled, &mut fooled_host] {
        assert_eq!(event(&bell, side), ConnectionEvent::Closed);
    }
}

#[test]
fn what_is_no_description_ends_quietly() {
    let (network, bell) = network();
    for text in ["", "v=0"] {
        let offer = Description(text.to_owned());
        let mut host = Connection::answer(&network, Ice::default(), offer);
        assert_eq!(event(&bell, &mut host), ConnectionEvent::Closed, "{text}");
        let mut guest = Connection::offer(&network, Ice::default());
        described(&bell, &mut guest);
        guest.accept(Description(text.to_owned()));
        assert_eq!(event(&bell, &mut guest), ConnectionEvent::Closed, "{text}");
    }
}

#[test]
fn a_description_names_one_fingerprint_and_only_this_device() {
    let (network, bell) = network();
    let mut guest = Connection::offer(&network, Ice::default());
    let Description(offer) = described(&bell, &mut guest);
    let mut host = Connection::answer(&network, Ice::default(), Description(offer.clone()));
    let Description(answer) = described(&bell, &mut host);
    assert!(joining::proof::Certificates::of(&offer, &answer).is_ok());
    let candidates: Vec<_> = offer.lines().filter(|l| l.contains("candidate:")).collect();
    assert!(!candidates.is_empty());
    assert!(
        candidates.iter().all(|l| l.contains(" 127.0.0.1 ")),
        "{offer}"
    );
}
