//! Two devices with only a relay between them, which runs here.
#![cfg(not(target_arch = "wasm32"))]

mod common;
#[path = "common/turn.rs"]
mod turn;

use common::{event, network, pair};
use connection::{ConnectionEvent, Ice, Relay};
use joining::Description;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use sync::{Channel, Transport};
use turn::relay;

/// `own` with nothing but its addresses at the relay.
fn only_relayed(Description(own): Description) -> Description {
    let direct = |line: &&str| line.contains("candidate:") && !line.contains("typ relay");
    let lines = own.lines().filter(|line| !direct(line));
    Description(lines.flat_map(|line| [line, "\r\n"]).collect())
}

fn ice(at: SocketAddr, password: &str) -> Ice {
    let relay = Relay::new(&format!("turn:{at}"), "alex", password).unwrap();
    Ice {
        stun: None,
        relay: Some(relay),
    }
}

#[test]
fn two_devices_talk_through_a_relay() {
    let (at, passed) = relay("secret");
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &ice(at, "secret"), only_relayed);
    for side in &mut both {
        assert_eq!(event(&bell, side), ConnectionEvent::Open);
    }
    let [guest, host] = &mut both;
    let before = passed.load(Ordering::Relaxed);
    for n in 0..64 {
        guest.send(Channel::Reliable, vec![n; 60_000]).unwrap();
    }
    for n in 0..64 {
        let message = bell.wait("a message", || host.receive().unwrap());
        assert_eq!(message, (Channel::Reliable, vec![n; 60_000]));
    }
    assert!(passed.load(Ordering::Relaxed) > before + 1000);
}

#[test]
fn a_wrong_password_leaves_no_way() {
    let (at, _passed) = relay("secret");
    let (network, bell) = network();
    let mut both = pair(&network, &bell, &ice(at, "wrong"), only_relayed);
    for side in &mut both {
        assert_eq!(event(&bell, side), ConnectionEvent::Closed);
    }
}
