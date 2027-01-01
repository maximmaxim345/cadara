//! Two devices that know each other's description, both in one page of a real browser.
#![cfg(target_arch = "wasm32")]

#[path = "common/page.rs"]
mod page;

use connection::{Connection, ConnectionEvent, Ice};
use joining::Description;
use js_sys::Date;
use page::{described, event, network, pair, sleep, Bell};
use std::time::Duration;
use sync::{Channel, Disconnected, Transport, MAX_FRAME};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

async fn open(bell: &Bell, both: &mut [Connection; 2]) {
    for side in both {
        assert_eq!(event(bell, side).await, ConnectionEvent::Open);
    }
}

/// The next message for the sync crate.
async fn receive(bell: &Bell, from: &mut Connection) -> (Channel, Vec<u8>) {
    bell.wait("a message", || from.receive().unwrap()).await
}

#[wasm_bindgen_test]
async fn messages_go_both_ways_and_in_order() {
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &Ice::default(), |own| own).await;
    open(&bell, &mut both).await;
    for _ in 0..2 {
        both.reverse();
        let [from, to] = &mut both;
        for n in 0..100_u8 {
            let message = vec![n; usize::from(n) + 1];
            from.send(Channel::Reliable, message).unwrap();
        }
        // The largest one the sync crate sends.
        from.send(Channel::Reliable, vec![7; MAX_FRAME]).unwrap();
        for n in 0..100_u8 {
            let expected = (Channel::Reliable, vec![n; usize::from(n) + 1]);
            assert_eq!(receive(&bell, to).await, expected);
        }
        let large = (Channel::Reliable, vec![7; MAX_FRAME]);
        assert_eq!(receive(&bell, to).await, large);
        // One of these may get lost, but not on this device.
        from.send(Channel::Unsaved, vec![1, 2, 3]).unwrap();
        let unsaved = (Channel::Unsaved, vec![1, 2, 3]);
        assert_eq!(receive(&bell, to).await, unsaved);
        // Longer than any device of ours sends.
        from.send(Channel::Reliable, vec![8; MAX_FRAME + 1])
            .unwrap();
        from.send(Channel::Reliable, vec![9]).unwrap();
        assert_eq!(receive(&bell, to).await, (Channel::Reliable, vec![9]));
    }
}

#[wasm_bindgen_test]
async fn a_large_file_goes_on_whenever_there_is_room() {
    // More than may wait unread at once.
    const FRAMES: usize = 1100;
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &Ice::default(), |own| own).await;
    open(&bell, &mut both).await;
    let [guest, host] = &mut both;
    let mut sent = 0;
    let mut stops = 0;
    for n in 0..FRAMES {
        // It looks only when the bell rang.
        let look = || {
            while sent < FRAMES && guest.ready() {
                let frame = vec![u8::try_from(sent % 251).unwrap(); MAX_FRAME];
                guest.send(Channel::Reliable, frame).unwrap();
                sent += 1;
            }
            stops += usize::from(sent < FRAMES);
            host.receive().unwrap()
        };
        let frame = bell.wait("a frame", look).await;
        assert_eq!(frame.1.len(), MAX_FRAME);
        assert_eq!(usize::from(frame.1[0]), n % 251);
    }
    assert!(stops > 10, "it never had to wait");
}

#[wasm_bindgen_test]
async fn a_full_sender_is_woken_without_an_answer() {
    // Each with a bell of its own.
    let ((guests, bell), (hosts, host_bell)) = (network(), network());
    let mut guest = Connection::offer(&guests, Ice::default());
    let offer = described(&bell, &mut guest).await;
    let mut host = Connection::answer(&hosts, Ice::default(), offer);
    guest.accept(described(&host_bell, &mut host).await);
    assert_eq!(event(&bell, &mut guest).await, ConnectionEvent::Open);
    assert_eq!(event(&host_bell, &mut host).await, ConnectionEvent::Open);
    while guest.ready() {
        guest.send(Channel::Reliable, vec![1; MAX_FRAME]).unwrap();
    }
    // Unsaved ones are dropped meanwhile.
    guest.send(Channel::Unsaved, vec![2]).unwrap();
    // The host's app does not read, but its browser does.
    let again = || guest.ready().then_some(());
    bell.wait("room", again).await;
    sleep(Duration::from_millis(500)).await;
    let mut arrived = 0;
    while let Some((channel, _)) = host.receive().unwrap() {
        assert_eq!(channel, Channel::Reliable);
        arrived += 1;
    }
    assert_eq!(arrived, 16);
}

#[wasm_bindgen_test]
async fn what_a_pump_leaves_rings_again() {
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &Ice::default(), |own| own).await;
    open(&bell, &mut both).await;
    let [guest, host] = &mut both;
    for n in 0..1500_u16 {
        let message = n.to_be_bytes().to_vec();
        guest.send(Channel::Reliable, message).unwrap();
    }
    // They all rang before the first is read.
    sleep(Duration::from_secs(1)).await;
    let mut arrived = 0;
    let mut pumps = 0;
    let pump = || {
        pumps += 1;
        // As many as one pump of the sync crate.
        for _ in 0..1024 {
            let Some((_, message)) = host.receive().unwrap() else {
                break;
            };
            assert_eq!(message, u16::to_be_bytes(arrived));
            arrived += 1;
        }
        (arrived == 1500).then_some(())
    };
    bell.wait("the rest", pump).await;
    assert_eq!(pumps, 2);
}

#[wasm_bindgen_test]
async fn who_never_reads_loses_the_connection() {
    let ((guests, bell), (hosts, host_bell)) = (network(), network());
    let mut guest = Connection::offer(&guests, Ice::default());
    let offer = described(&bell, &mut guest).await;
    let mut host = Connection::answer(&hosts, Ice::default(), offer);
    guest.accept(described(&host_bell, &mut host).await);
    assert_eq!(event(&bell, &mut guest).await, ConnectionEvent::Open);
    assert_eq!(event(&host_bell, &mut host).await, ConnectionEvent::Open);
    let mut sent = 0;
    let end = || {
        while guest.ready() {
            let frame = vec![u8::try_from(sent % 251).unwrap(); MAX_FRAME];
            if guest.send(Channel::Reliable, frame).is_err() {
                break;
            }
            sent += 1;
        }
        guest.event()
    };
    assert_eq!(bell.wait("the end", end).await, ConnectionEvent::Closed);
    // What arrived until then is not lost.
    for n in 0..1024 {
        assert_eq!(host.event(), None);
        let (_, frame) = host.receive().unwrap().unwrap();
        assert_eq!((frame.len(), usize::from(frame[0])), (MAX_FRAME, n % 251));
    }
    assert_eq!(host.receive(), Err(Disconnected));
    assert_eq!(host.event(), Some(ConnectionEvent::Closed));
    assert_eq!(host.event(), None);
}

/// A page that reads nothing keeps 64 MiB, where each message counts 64 bytes more.
#[wasm_bindgen_test]
async fn a_page_keeps_64_mib_unread_and_not_a_byte_more() {
    const FULL: usize = 1022;
    let left = 64 * 1024 * 1024 - FULL * (MAX_FRAME + 64) - (1 + 64) - 64;
    for (last, stays) in [(left, true), (left + 1, false)] {
        assert!(last <= MAX_FRAME);
        let (network, bell) = network();
        let mut both = pair(&network, &bell, &Ice::default(), |own| own).await;
        open(&bell, &mut both).await;
        let [mut guest, mut host] = both;
        let lengths = std::iter::repeat_n(MAX_FRAME, FULL).chain([1, last]);
        for length in lengths {
            bell.wait("room", || guest.ready().then_some(())).await;
            guest.send(Channel::Reliable, vec![7; length]).unwrap();
        }
        if stays {
            // Long enough for all of it to arrive.
            sleep(Duration::from_secs(2)).await;
            assert_eq!((guest.event(), host.event()), (None, None));
            let mut arrived = 0;
            let read = || {
                while host.receive().unwrap().is_some() {
                    arrived += 1;
                }
                (arrived == FULL + 2).then_some(())
            };
            bell.wait("all of it", read).await;
            assert_eq!((guest.event(), host.event()), (None, None));
        } else {
            assert_eq!(event(&bell, &mut guest).await, ConnectionEvent::Closed);
        }
    }
}

#[wasm_bindgen_test]
async fn the_last_words_arrive_before_the_end() {
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &Ice::default(), |own| own).await;
    open(&bell, &mut both).await;
    let [mut guest, mut host] = both;
    // More than the browser takes at once.
    for n in 0..100 {
        host.send(Channel::Reliable, vec![n; 20_000]).unwrap();
    }
    let start = Date::now();
    drop(host);
    let mut n = 0;
    let end = |guest: &mut Connection| {
        // It tells the end only after all that came before.
        let event = guest.event();
        while let Ok(Some((_, message))) = guest.receive() {
            assert_eq!(event, None);
            assert_eq!(message, vec![n; 20_000]);
            n += 1;
        }
        event
    };
    let mut end = end;
    let event = bell.wait("the end", || end(&mut guest)).await;
    assert_eq!(event, ConnectionEvent::Closed);
    assert_eq!(n, 100);
    assert_eq!(guest.receive(), Err(Disconnected));
    assert_eq!(guest.event(), None);
    assert_eq!(guest.send(Channel::Reliable, vec![1]), Err(Disconnected));
    // Not only once it was silent for long.
    let took = Date::now() - start;
    assert!(took < 5000.0, "{took} ms");
}

#[wasm_bindgen_test]
async fn another_certificate_is_refused() {
    // Somebody on the way puts the own fingerprint in place of the one of a device.
    let (network, bell) = network();
    let change = |Description(text): Description| {
        let at = text.find("sha-256 ").unwrap() + 8;
        let other = if &text[at..=at] == "A" { "B" } else { "A" };
        Description(format!("{}{other}{}", &text[..at], &text[at + 1..]))
    };
    let mut both = pair(&network, &bell, &Ice::default(), change).await;
    for side in &mut both {
        assert_eq!(event(&bell, side).await, ConnectionEvent::Closed);
    }
}

#[wasm_bindgen_test]
async fn what_is_no_description_ends_quietly() {
    let (network, bell) = network();
    for text in ["", "v=0"] {
        let offer = Description(text.to_owned());
        let mut host = Connection::answer(&network, Ice::default(), offer);
        let end = event(&bell, &mut host).await;
        assert_eq!(end, ConnectionEvent::Closed, "{text}");
        let mut guest = Connection::offer(&network, Ice::default());
        described(&bell, &mut guest).await;
        guest.accept(Description(text.to_owned()));
        let end = event(&bell, &mut guest).await;
        assert_eq!(end, ConnectionEvent::Closed, "{text}");
    }
}

#[wasm_bindgen_test]
async fn a_description_names_one_fingerprint() {
    let (network, bell) = network();
    let mut guest = Connection::offer(&network, Ice::default());
    let Description(offer) = described(&bell, &mut guest).await;
    let mut host = Connection::answer(&network, Ice::default(), Description(offer.clone()));
    let Description(answer) = described(&bell, &mut host).await;
    assert!(joining::proof::Certificates::of(&offer, &answer).is_ok());
    assert!(offer.contains("a=candidate:"), "{offer}");
}

#[wasm_bindgen_test]
async fn a_dropped_connection_stops_at_any_time() {
    let (network, bell) = network();
    for wait in [0, 1, 5, 20] {
        let early = Connection::offer(&network, Ice::default());
        sleep(Duration::from_millis(wait)).await;
        drop(early);
    }
    let mut both = pair(&network, &bell, &Ice::default(), |own| own).await;
    // What was given to it before it opened still arrives.
    both[0].send(Channel::Reliable, vec![5]).unwrap();
    let [guest, mut host] = both;
    drop(guest);
    assert_eq!(event(&bell, &mut host).await, ConnectionEvent::Open);
    let expected = (Channel::Reliable, vec![5]);
    assert_eq!(receive(&bell, &mut host).await, expected);
    assert_eq!(event(&bell, &mut host).await, ConnectionEvent::Closed);
}
