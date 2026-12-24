//! Two devices with only a relay between them, which runs here.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{event, network, pair, HERE};
use connection::{ConnectionEvent, Ice, Relay};
use joining::Description;
use rtc_shared::{TransportContext, TransportProtocol};
use rtc_turn::crypto::default_provider;
use rtc_turn::server::{AllocationId, Authenticator, Event, Server, ServerConfig};
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use sync::{Channel, Transport};

const REALM: &str = "cadara";

struct Users(Vec<u8>);

impl Authenticator for Users {
    fn credential_key(&self, user: &str, _: &str) -> Option<Vec<u8>> {
        (user == "alex").then(|| self.0.clone())
    }

    fn allow_peer(&self, _: &str, _: SocketAddr) -> bool {
        true
    }
}

struct Turn {
    server: Server,
    listener: UdpSocket,
    relays: HashMap<AllocationId, UdpSocket>,
    /// Packets the devices got from it.
    passed: Arc<AtomicUsize>,
}

/// Starts a relay for the user `alex`, until the returned count is dropped.
fn relay(password: &str) -> (SocketAddr, Arc<AtomicUsize>) {
    let provider = default_provider().unwrap();
    let key = rtc_stun::integrity::MessageIntegrity::long_term_integrity_key(
        "alex".to_owned(),
        REALM.to_owned(),
        password.to_owned(),
        provider.crypto(),
    );
    let config = ServerConfig {
        realm: REALM.to_owned(),
        ..Default::default()
    };
    let users = Arc::new(Users(key.unwrap()));
    let server = Server::new(config, users, provider, Instant::now()).unwrap();
    let listener = socket();
    let at = listener.local_addr().unwrap();
    let passed = Arc::new(AtomicUsize::new(0));
    let turn = Turn {
        server,
        listener,
        relays: HashMap::new(),
        passed: Arc::clone(&passed),
    };
    let alive = Arc::downgrade(&passed);
    std::thread::spawn(move || turn.run(&alive));
    (at, passed)
}

fn socket() -> UdpSocket {
    let socket = UdpSocket::bind(HERE).unwrap();
    socket.set_nonblocking(true).unwrap();
    socket
}

impl Turn {
    fn run(mut self, alive: &Weak<AtomicUsize>) {
        let own = self.listener.local_addr().unwrap();
        let mut packet = [0; 2000];
        // One count is the relay's own.
        while alive.strong_count() > 1 {
            let now = Instant::now();
            self.server.handle_timeout(now).unwrap();
            let mut idle = true;
            while let Ok((length, peer_addr)) = self.listener.recv_from(&mut packet) {
                idle = false;
                let from = TransportContext {
                    local_addr: own,
                    peer_addr,
                    transport_protocol: TransportProtocol::UDP,
                    ecn: None,
                };
                let _ = self.server.handle_datagram(now, from, &packet[..length]);
                self.answer(now);
            }
            let ids: Vec<_> = self.relays.keys().copied().collect();
            let relays = self
                .relays
                .values()
                .map(|relay| relay.local_addr().unwrap());
            let relays: Vec<_> = relays.collect();
            for id in ids {
                while let Some(Ok((length, peer))) = self
                    .relays
                    .get(&id)
                    .map(|relay| relay.recv_from(&mut packet))
                {
                    idle = false;
                    // A device that reached the other's place here would show its own address, and
                    // on one machine that is a direct way.
                    if !relays.contains(&peer) {
                        continue;
                    }
                    let data = &packet[..length];
                    let _ = self.server.handle_peer_data(now, id, peer, data);
                    self.answer(now);
                }
            }
            self.answer(now);
            if idle {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }

    fn answer(&mut self, now: Instant) {
        while let Some(event) = self.server.poll_event() {
            match event {
                Event::AllocateRelay { allocation_id, .. } => {
                    let relay = socket();
                    let at = Ok(relay.local_addr().unwrap());
                    let done = self.server.complete_allocate(now, allocation_id, at);
                    if done.is_ok() {
                        self.relays.insert(allocation_id, relay);
                    }
                }
                Event::ReleaseRelay { allocation_id } => {
                    self.relays.remove(&allocation_id);
                }
                Event::SendToClient { transport, data } => {
                    self.passed.fetch_add(1, Ordering::Relaxed);
                    let _ = self.listener.send_to(&data, transport.peer_addr);
                }
                Event::SendToPeer {
                    allocation_id,
                    peer,
                    data,
                } => {
                    if let Some(relay) = self.relays.get(&allocation_id) {
                        let _ = relay.send_to(&data, peer);
                    }
                }
                _ => {}
            }
        }
    }
}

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
