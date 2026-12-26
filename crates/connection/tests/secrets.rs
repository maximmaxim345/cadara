//! What a whole session leaves in the log. Alone in its file, since a program has one logger.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{name, network, person, Bell, Here};
use connection::{GuestEvent, HostEvent, Hosting, Relay, Stored, Visiting};
use joining::{Code, Host, Via, Way};
use std::sync::Mutex;
use uuid::Uuid;

static LOG: Mutex<String> = Mutex::new(String::new());

struct Everything;

impl log::Log for Everything {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let line = format!("{} {}\n", record.target(), record.args());
        LOG.lock().unwrap().push_str(&line);
    }

    fn flush(&self) {}
}

/// Pumps both until the guest says something, which goes to the log as well.
fn guest_says(bell: &Bell, host: &mut Hosting, guest: &mut Visiting) -> GuestEvent {
    bell.wait("the guest", || {
        for event in host.pump(1) {
            log::error!("{event:?}");
            if let HostEvent::Asks { caller, .. } = event {
                host.admit(caller, Uuid::from_u128(1), name("Workshop"))
                    .unwrap();
            }
        }
        let event = guest.pump(1).into_iter().next()?;
        log::error!("{event:?}");
        Some(event)
    })
}

#[test]
fn no_secret_reaches_the_log() {
    log::set_logger(&Everything).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let service = Here::start();
    let (network, bell) = network();
    let store = Box::new(|state: &joining::HostState| {
        log::error!("{state:?}");
        Stored::Now(Ok(()))
    });
    let relay = Relay::new("turn:127.0.0.1:9", "alex", "relay-password").unwrap();
    let host = Host::new(name("Robin"), 1);
    let code = host.code().unwrap().clone();
    let mut host = Hosting::new(host, network.clone(), Some(relay.clone()), store);
    host.listen(Via(0), service.address());
    let mut visit = |way: Way| {
        let relay = Some(relay.clone());
        let (network, at) = (network.clone(), service.address());
        let mut guest = Visiting::new(network, Some(at), None, relay, way, person("Alex"));
        // The host may not have its room yet.
        let mut last = guest_says(&bell, &mut host, &mut guest);
        if matches!(last, GuestEvent::Waiting { .. }) {
            last = guest_says(&bell, &mut host, &mut guest);
        }
        last
    };
    let pass = loop {
        match visit(Way::Code(code.clone())) {
            GuestEvent::Admitted { pass, .. } => break pass,
            event => assert!(matches!(event, GuestEvent::Ended(_)), "{event:?}"),
        }
    };
    assert!(matches!(
        visit(Way::Pass(pass.clone())),
        GuestEvent::Welcome { .. }
    ));
    let wrong = Code::parse(&format!("{} AAAA", code.room.as_str())).unwrap();
    assert!(matches!(visit(Way::Code(wrong)), GuestEvent::Ended(_)));

    let log = LOG.lock().unwrap().clone();
    // The libraries log here too.
    assert!(log.contains("rtc") && log.contains("tungstenite"), "{log}");
    let text = code.text();
    let (room, ending) = text.split_once(' ').unwrap();
    let secret = String::from(pass.secret.clone());
    let numbers = format!("{:?}", &pass.secret.as_bytes()[..8]);
    let numbers = numbers.trim_matches(['[', ']']);
    let room_back = pass.room.as_str();
    for hidden in [
        room,
        ending,
        &secret,
        numbers,
        room_back,
        "relay-password",
        "ice-pwd",
    ] {
        let mut lines = log.lines();
        let line = lines.find(|line| line.contains(hidden));
        assert_eq!(line, None, "{hidden}");
    }
}
