//! A host and its guests over a signaling service on this device.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::table::{now, refused, Table, ALEX, NET};
use common::{name, network, person, Here};
use connection::{
    GuestEvent, HostEvent, Hosting, NotJoined, Relay, ServiceState, Store, Stored, Visiting,
};
use joining::{Code, Host, Refusal, Way};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sync::{Channel, Transport};

#[test]
fn a_guest_joins_comes_back_and_hears_of_the_end() {
    let service = Here::start();
    let mut table = Table::new(&service);
    let (mut guest, caller) = table.ask(&service, "Alex");
    let way = table.admit(&mut guest, caller, ALEX);
    table.talk(&mut guest, ALEX);

    // The guest's app ends.
    drop(guest);
    table.host_says("the guest is gone", |event| {
        matches!(event, HostEvent::Disconnected { participant: ALEX }).then_some(())
    });
    assert!(table.host.connection(ALEX).is_none());
    let mut guest = table.visit(&service, way.clone(), "Alex");
    let event = table.guest_says(&mut guest);
    let GuestEvent::Welcome { host, id, .. } = event else {
        panic!("{event:?}");
    };
    assert_eq!(host, name("Robin"));
    assert!(id.is_some());
    table.talk(&mut guest, ALEX);

    // The host's app ends, and starts again with what it stored.
    let stored = table.stored.lock().unwrap().clone().unwrap();
    drop(table);
    let mut table = Table::with(Host::with(stored, name("Robin"), now()));
    table.host.listen(NET, service.address());
    table.host_says("the service", |event| {
        matches!(
            event,
            HostEvent::Service {
                state: ServiceState::Reached,
                ..
            }
        )
        .then_some(())
    });
    let (mut guest, welcome) = table.arrives(|table| table.visit(&service, way.clone(), "Alex"));
    let host = name("Robin");
    // It is known as the same host after its restart.
    let event = GuestEvent::Welcome {
        host,
        id,
        name: Some(name("Alex")),
    };
    assert_eq!(welcome, event);
    table.host.change(Host::end);
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Ended));
    let mut guest = table.visit(&service, way, "Alex");
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Absent));
}

#[test]
fn who_is_not_let_in_hears_why() {
    let service = Here::start();
    let mut table = Table::new(&service);
    let code = table.code();
    let (mut guest, caller) = table.ask(&service, "Alex");
    table.host.decline(caller);
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Declined));

    let mut text = code.text();
    let last = text.pop().unwrap();
    text.push(if last == 'A' { 'B' } else { 'A' });
    let wrong = Way::Code(Code::parse(&text).unwrap());
    let mut guest = table.visit(&service, wrong, "Sam");
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Wrong));

    table.host.change(Host::new_code);
    let mut guest = table.visit(&service, Way::Code(code), "Sam");
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Absent));

    let (mut guest, caller) = table.ask(&service, "Kim");
    table.admit(&mut guest, caller, ALEX);
    table.host.change(|host| host.remove(ALEX));
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Removed));

    table.host.leave(NET);
    let way = Way::Code(table.code());
    let mut guest = table.visit(&service, way, "Sam");
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Absent));
}

#[test]
fn a_guest_that_cancels_takes_its_request_along() {
    let service = Here::start();
    let mut table = Table::new(&service);
    let (guest, caller) = table.ask(&service, "Alex");
    drop(guest);
    table.host_says("the request is gone", |event| {
        matches!(event, HostEvent::Withdrawn(by) if *by == caller).then_some(())
    });
    assert!(table.host.admit(caller, ALEX, name("Workshop")).is_err());
}

#[test]
fn a_service_that_is_not_there_is_told_and_tried_again() {
    let at = {
        // A port nobody listens on, since its service just ended.
        let service = Here::start();
        service.at
    };
    let mut table = Table::with(Host::new(name("Robin"), now()));
    let address = format!("ws://{at}");
    let address = connection::ServiceAddress::parse(&address).unwrap();
    table.host.listen(NET, address.clone());
    table.host_says("no service", |event| {
        matches!(
            event,
            HostEvent::Service {
                state: ServiceState::Unreachable,
                ..
            }
        )
        .then_some(())
    });
    let way = Way::Code(table.code());
    let (network, bell) = network();
    let mut guest = Visiting::new(
        network,
        Some(address),
        None,
        None,
        way.clone(),
        person("Alex"),
    );
    let event = bell.wait("the guest", || guest.pump(now()).pop());
    assert_eq!(event, GuestEvent::Ended(NotJoined::NoService));
    assert_eq!(guest.pump(now()), []);

    // Now it runs, and the host finds it by itself.
    let service = Here::on(at);
    table.host_says("the service", |event| {
        matches!(
            event,
            HostEvent::Service {
                state: ServiceState::Reached,
                ..
            }
        )
        .then_some(())
    });
    let (_, event) = table.arrives(|table| table.visit(&service, way.clone(), "Alex"));
    assert!(matches!(event, GuestEvent::Waiting { .. }), "{event:?}");
}

/// A host whose disk is full while the second value is set.
fn with_a_disk(service: &Here) -> (Table, Arc<Mutex<bool>>) {
    let full = Arc::new(Mutex::new(false));
    let is_full = Arc::clone(&full);
    let mut table = Table::new(service);
    let store: Store = Box::new(move |_| {
        let full = *is_full.lock().unwrap();
        let error = || std::io::Error::other("The disk is full.");
        Stored::Now(if full { Err(error()) } else { Ok(()) })
    });
    let host = Host::new(name("Robin"), now());
    table.host = Hosting::new(host, table.network.clone(), None, store);
    table.host.listen(NET, service.address());
    table.host_says("the service", |event| {
        matches!(event, HostEvent::Service { .. }).then_some(())
    });
    (table, full)
}

#[test]
fn a_returning_guest_needs_a_current_host_even_on_an_open_service() {
    let service = Here::start();
    let (mut table, refused) = with_a_disk(&service);
    let (mut guest, caller) = table.ask(&service, "Alex");
    let way = table.admit(&mut guest, caller, ALEX);
    drop(guest);
    table.host_says("the guest to leave", |event| {
        matches!(event, HostEvent::Disconnected { .. }).then_some(())
    });
    // The other tab took over on a different service. The old room
    // is still reachable and Alex still holds the original pass.
    *refused.lock().unwrap() = true;
    let mut guest = table.visit(&service, way, "Alex");
    table.bell.wait("the check before Welcome", || {
        assert!(guest.pump(now()).is_empty());
        let events = table.host.pump(now());
        assert!(table.host.connection(ALEX).is_none());
        events
            .iter()
            .any(|e| matches!(e, HostEvent::NotStored(_)))
            .then_some(())
    });
    // A temporary write failure on the current host can recover.
    *refused.lock().unwrap() = false;
    assert!(matches!(
        table.guest_says(&mut guest),
        GuestEvent::Welcome { .. }
    ));
    table.talk(&mut guest, ALEX);
}

#[test]
fn nobody_gets_a_pass_the_host_can_not_store() {
    let service = Here::start();
    let (mut table, full) = with_a_disk(&service);
    let (mut guest, caller) = table.ask(&service, "Alex");
    *full.lock().unwrap() = true;
    table.host.admit(caller, ALEX, name("Workshop")).unwrap();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) {
        table.said.extend(table.host.pump(now()));
        assert_eq!(guest.pump(now()), []);
        assert!(guest.connection().is_none() && table.host.connection(ALEX).is_none());
        std::thread::sleep(Duration::from_millis(10));
    }
    *full.lock().unwrap() = false;
    let event = table.guest_says(&mut guest);
    assert!(matches!(event, GuestEvent::Admitted { .. }), "{event:?}");
    table.talk(&mut guest, ALEX);
    let told = |what: fn(&HostEvent) -> bool| table.said.iter().filter(|e| what(e)).count();
    assert_eq!(told(|event| matches!(event, HostEvent::NotStored(_))), 1);
    assert_eq!(
        told(|event| matches!(event, HostEvent::Connected { .. })),
        1
    );
}

type Writes = Arc<Mutex<Vec<Sender<std::io::Result<()>>>>>;

/// A host whose writes end when the test says so, the first one done.
fn with_slow_writes(service: &Here) -> (Table, Writes) {
    let mut table = Table::new(service);
    let writes = Writes::default();
    let started = Arc::clone(&writes);
    let store: Store = Box::new(move |_| {
        let (done, later) = std::sync::mpsc::channel();
        started.lock().unwrap().push(done);
        Stored::Later(later)
    });
    let host = Host::new(name("Robin"), now());
    table.host = Hosting::new(host, table.network.clone(), None, store);
    table.host.listen(NET, service.address());
    assert!(table.host.pump(now()).is_empty());
    end(&writes, Some(Ok(())));
    table.host_says("the service", |event| {
        matches!(event, HostEvent::Service { .. }).then_some(())
    });
    // The service greeted the host. Finish the check for opening rooms.
    end(&writes, Some(Ok(())));
    table.said.extend(table.host.pump(now()));
    (table, writes)
}

/// Ends the only write that runs.
fn end(writes: &Writes, result: Option<std::io::Result<()>>) {
    let done = writes.lock().unwrap().pop().unwrap();
    assert!(writes.lock().unwrap().is_empty());
    if let Some(result) = result {
        done.send(result).unwrap();
    }
}

#[test]
fn nobody_gets_a_pass_before_a_slow_write_is_done() {
    let service = Here::start();
    let (mut table, writes) = with_slow_writes(&service);
    let (mut guest, caller) = table.ask(&service, "Alex");
    table.host.admit(caller, ALEX, name("Workshop")).unwrap();
    // One write fails, one ends without a word, and one works.
    for result in [Some(Err(std::io::Error::other("The disk is full."))), None] {
        let again = || {
            assert_eq!(guest.pump(now()), []);
            table.said.extend(table.host.pump(now()));
            (!writes.lock().unwrap().is_empty()).then_some(())
        };
        table.bell.wait("the next write", again);
        for _ in 0..30 {
            assert_eq!(guest.pump(now()), []);
            assert!(table.host.pump(now()).is_empty());
            assert!(table.host.connection(ALEX).is_none());
            std::thread::sleep(Duration::from_millis(10));
        }
        end(&writes, result);
    }
    let again = || {
        table.said.extend(table.host.pump(now()));
        (!writes.lock().unwrap().is_empty()).then_some(())
    };
    table.bell.wait("the admission write", again);
    end(&writes, Some(Ok(())));
    for check in [
        "ownership before gathering addresses",
        "ownership before sending the answer",
        "ownership before the welcome",
    ] {
        table.bell.wait(check, || {
            assert_eq!(guest.pump(now()), []);
            table.said.extend(table.host.pump(now()));
            (!writes.lock().unwrap().is_empty()).then_some(())
        });
        end(&writes, Some(Ok(())));
    }
    let event = table.guest_says(&mut guest);
    assert!(matches!(event, GuestEvent::Admitted { .. }), "{event:?}");
    let told = |event: &&HostEvent| matches!(event, HostEvent::NotStored(_));
    assert_eq!(table.said.iter().filter(told).count(), 1);
}

#[test]
fn a_takeover_cancels_an_admission_even_when_its_write_succeeded() {
    let service = Here::start();
    let (mut table, writes) = with_slow_writes(&service);
    let (mut guest, caller) = table.ask(&service, "Alex");
    table.host.admit(caller, ALEX, name("Workshop")).unwrap();
    table.host.pump(now());
    end(&writes, Some(Ok(())));
    // Replaced arrives before the host picks up the completed write.
    let room = table.code().room;
    table
        .host
        .change(|host| host.service(NET, signaling::FromService::Replaced { room }));
    assert!(matches!(
        table.host.pump(now()).as_slice(),
        [HostEvent::Elsewhere]
    ));
    assert!(table.host.connection(ALEX).is_none());
    assert!(!matches!(
        table.guest_says(&mut guest),
        GuestEvent::Admitted { .. }
    ));
}

#[test]
fn who_is_thrown_out_during_a_slow_write_never_gets_in() {
    let service = Here::start();
    let changes: [(fn(&mut Host) -> _, _); 2] = [
        (|host| host.forget(ALEX), Refusal::Removed),
        (Host::end, Refusal::Ended),
    ];
    for (change, why) in changes {
        let (mut table, writes) = with_slow_writes(&service);
        let (mut guest, caller) = table.ask(&service, "Alex");
        table.host.admit(caller, ALEX, name("Workshop")).unwrap();
        table.said.extend(table.host.pump(now()));
        assert_eq!(writes.lock().unwrap().len(), 1, "the write runs");
        table.host.change(change);
        // It hears so while the write still runs, and never of a pass.
        assert_eq!(table.guest_says(&mut guest), refused(why));
        // One for the pass and one for the change.
        for _ in 0..2 {
            end(&writes, Some(Ok(())));
            for _ in 0..10 {
                table.said.extend(table.host.pump(now()));
                assert!(table.host.connection(ALEX).is_none());
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(writes.lock().unwrap().is_empty());
        let is_in = |event: &HostEvent| matches!(event, HostEvent::Connected { .. });
        assert!(!table.said.iter().any(is_in));
    }
}

#[test]
fn who_is_thrown_out_is_gone_also_with_a_full_disk() {
    let service = Here::start();
    let changes: [(fn(&mut Host) -> _, _); 2] = [
        (|host| host.forget(ALEX), Refusal::Removed),
        (Host::end, Refusal::Ended),
    ];
    for (change, why) in changes {
        let (mut table, full) = with_a_disk(&service);
        let (mut guest, caller) = table.ask(&service, "Alex");
        table.admit(&mut guest, caller, ALEX);
        assert!(table.host.connection(ALEX).is_some());
        *full.lock().unwrap() = true;
        table.host.change(change);
        assert!(table.host.connection(ALEX).is_none());
        assert_eq!(table.guest_says(&mut guest), refused(why));
        let gone = HostEvent::Disconnected { participant: ALEX };
        let gone = format!("{gone:?}");
        assert!(table.said.iter().any(|event| format!("{event:?}") == gone));
    }
}

#[test]
fn what_arrived_before_the_end_is_read_first() {
    let service = Here::start();
    let mut table = Table::new(&service);
    let (mut guest, caller) = table.ask(&service, "Alex");
    let way = table.admit(&mut guest, caller, ALEX);
    // Alex draws a line and closes the laptop, and Robin's window is busy.
    let connection = guest.connection().unwrap();
    connection.send(Channel::Reliable, vec![1]).unwrap();
    connection.send(Channel::Reliable, vec![2]).unwrap();
    drop(guest);
    std::thread::sleep(Duration::from_secs(1));
    let gone = |event: &HostEvent| matches!(event, HostEvent::Disconnected { .. });
    for n in [1, 2] {
        assert!(!table.host.pump(now()).iter().any(gone));
        let connection = table.host.connection(ALEX).unwrap();
        let message = connection.receive().unwrap();
        assert_eq!(message, Some((Channel::Reliable, vec![n])));
    }
    table.host_says("the guest is gone", |event| gone(event).then_some(()));
    assert!(table.host.connection(ALEX).is_none());

    // The same when Robin ends the session.
    let mut guest = table.visit(&service, way, "Alex");
    table.guest_says(&mut guest);
    let connection = table.host.connection(ALEX).unwrap();
    connection.send(Channel::Reliable, vec![3]).unwrap();
    table.host.change(Host::end);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(guest.pump(now()), []);
    let message = guest.connection().unwrap().receive().unwrap();
    assert_eq!(message, Some((Channel::Reliable, vec![3])));
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Ended));
}

#[test]
fn a_clock_that_is_set_back_does_not_keep_the_host_away() {
    let at = Here::start().at;
    let mut table = Table::with(Host::new(name("Robin"), 9_000));
    let address = format!("ws://{at}");
    let address = connection::ServiceAddress::parse(&address).unwrap();
    table.host.listen(NET, address);
    let state = |events: Vec<HostEvent>| match events[..] {
        [HostEvent::Service { state, .. }] => Some(state),
        _ => None,
    };
    let lost = table
        .bell
        .wait("no service", || state(table.host.pump(9_000)));
    assert_eq!(lost, ServiceState::Unreachable);
    let _service = Here::on(at);
    let found = table
        .bell
        .wait("the service", || state(table.host.pump(100)));
    assert_eq!(found, ServiceState::Reached);
}

#[test]
fn an_address_is_checked_as_it_is_typed() {
    use connection::{BadAddress, ServiceAddress};
    for good in [
        "wss://example.org",
        " wss://example.org/cadara ",
        "ws://[::1]:8900",
    ] {
        assert!(ServiceAddress::parse(good).is_ok(), "{good}");
    }
    let address = ServiceAddress::parse("ws://[::1]:8900").unwrap();
    assert_eq!(address.stun(3478), "stun:[::1]:3478");
    for bad in [
        "",
        "example.org",
        "https://example.org",
        "wss://",
        "wss://a:b@example.org",
    ] {
        assert_eq!(
            ServiceAddress::parse(bad),
            Err(BadAddress::Service),
            "{bad}"
        );
    }
    for local in [
        "localhost:8900",
        "127.0.0.2",
        "10.1.2.3:8900/cadara",
        "172.31.0.1",
        "192.168.1.7",
        "169.254.3.4",
        "100.64.0.1",
        "[fd00::7]:8900",
        "[fe80::1]",
        "[::ffff:192.168.1.7]",
        "server",
        "server.local.",
        "Server.Local",
        "server.lan",
        "server.home.arpa",
        "server.corp.internal",
    ] {
        let parsed = ServiceAddress::parse(&format!("ws://{local}"));
        assert!(parsed.is_ok(), "{local}");
    }
    for public in [
        "example.org",
        "local.example.org",
        "localhost.example.org",
        "home.arpa.example.org",
        "93.184.216.34",
        "100.128.0.1",
        "172.32.0.1",
        "0.0.0.0",
        "[2001:db8::1]",
        "[::ffff:93.184.216.34]",
        "1572395042",
    ] {
        assert_eq!(
            ServiceAddress::parse(&format!("ws://{public}")),
            Err(BadAddress::Unencrypted),
            "{public}"
        );
        assert!(ServiceAddress::parse(&format!("wss://{public}")).is_ok());
    }
    let relay = |address| Relay::new(address, "alex", "secret");
    for good in [
        "turn:example.org",
        "turns:example.org:443?transport=tcp",
        "turn:[::1]:3478",
    ] {
        assert!(relay(good).is_ok(), "{good}");
    }
    assert_eq!(format!("{:?}", relay("turn:example.org").unwrap()), "Relay");
    for bad in [
        "",
        "turn:",
        "turn://example.org",
        "stun:example.org",
        "turn:a?transport=x",
    ] {
        assert_eq!(relay(bad), Err(BadAddress::Relay), "{bad}");
    }
}

#[test]
fn a_guest_the_host_disconnects_may_come_back() {
    let service = Here::start();
    let mut table = Table::new(&service);
    let (mut guest, caller) = table.ask(&service, "Alex");
    let way = table.admit(&mut guest, caller, ALEX);
    table.talk(&mut guest, ALEX);
    table.host.disconnect(ALEX);
    assert!(table.host.connection(ALEX).is_none());
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Lost));
    let left = |event: &&HostEvent| matches!(event, HostEvent::Disconnected { .. });
    assert_eq!(table.said.iter().filter(left).count(), 1);
    let mut guest = table.visit(&service, way, "Alex");
    let event = table.guest_says(&mut guest);
    assert!(matches!(event, GuestEvent::Welcome { .. }), "{event:?}");
    table.talk(&mut guest, ALEX);
}

#[test]
fn a_host_that_quits_still_says_that_the_session_ended() {
    let service = Here::start();
    let mut table = Table::new(&service);
    let (theirs, their_bell) = common::network();
    let hosts = std::mem::replace(&mut table.network, theirs);
    let (mut guest, caller) = table.ask(&service, "Alex");
    table.admit(&mut guest, caller, ALEX);
    table.host.change(Host::end);
    drop((table.host, table.stored));
    let start = Instant::now();
    hosts.finish();
    assert!(start.elapsed() < Duration::from_secs(6));
    // The app of the host is gone, so this arrived before.
    let last = their_bell.wait("the end", || guest.pump(now()).pop());
    assert_eq!(last, refused(Refusal::Ended));
}

#[test]
fn replacing_a_code_closes_the_old_room_even_when_the_new_one_cannot_be_saved() {
    let service = Here::start();
    let (mut table, full) = with_a_disk(&service);
    let code = table.code();
    let (mut guest, caller) = table.ask(&service, "Alex");
    let pass = table.admit(&mut guest, caller, ALEX);
    *full.lock().unwrap() = true;
    table.host.change(Host::new_code);
    let mut stale = table.visit(&service, Way::Code(code), "Sam");
    assert_eq!(table.guest_says(&mut stale), refused(Refusal::Absent));
    table.talk(&mut guest, ALEX);
    *full.lock().unwrap() = false;
    drop(guest);
    let mut back = table.visit(&service, pass, "Alex");
    assert!(matches!(
        table.guest_says(&mut back),
        GuestEvent::Welcome { .. }
    ));
}

fn probe() -> (std::net::UdpSocket, Relay) {
    let socket = std::net::UdpSocket::bind(common::HERE).unwrap();
    socket.set_nonblocking(true).unwrap();
    let address = format!("turn:{}", socket.local_addr().unwrap());
    (socket, Relay::new(&address, "alex", "unused").unwrap())
}

#[test]
fn neither_device_gathers_relay_candidates_until_the_host_approves() {
    // Listen for the first TURN packet from each side. The pair can still connect directly.
    let (at_host, host_relay) = probe();
    let (at_guest, guest_relay) = probe();
    let service = Here::start();
    let mut table = Table::new(&service);
    table.host.use_relay(Some(host_relay));
    let (mut guest, event) = table.arrives(|table| {
        Visiting::new(
            table.network.clone(),
            Some(service.address()),
            None,
            Some(guest_relay.clone()),
            Way::Code(table.code()),
            person("Alex"),
        )
    });
    let GuestEvent::Waiting { code, .. } = event else {
        panic!("no request, but {event:?}")
    };
    let caller = table
        .said
        .iter()
        .find_map(|event| match event {
            HostEvent::Asks {
                caller,
                code: shown,
                ..
            } if shown == &code => Some(*caller),
            _ => None,
        })
        .unwrap();
    for socket in [&at_guest, &at_host] {
        assert_eq!(
            socket.recv_from(&mut [0; 2048]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    table.admit(&mut guest, caller, ALEX);
    for socket in [&at_guest, &at_host] {
        assert!(socket.recv_from(&mut [0; 2048]).is_ok());
    }
}

#[test]
fn the_host_checks_ownership_before_gathering_and_again_before_answering() {
    let service = Here::start();
    let (mut table, writes) = with_slow_writes(&service);
    let (socket, relay) = probe();
    table.host.use_relay(Some(relay));
    let (mut guest, caller) = table.ask(&service, "Alex");
    table.host.admit(caller, ALEX, name("Workshop")).unwrap();
    table.host.pump(now());
    end(&writes, Some(Ok(())));
    table.bell.wait("the offer", || {
        assert!(guest.pump(now()).is_empty());
        table.host.pump(now());
        (!writes.lock().unwrap().is_empty()).then_some(())
    });
    let packet = || socket.recv_from(&mut [0; 2048]).is_ok();
    assert!(!packet());
    end(&writes, Some(Ok(())));
    table.bell.wait("the answer", || {
        assert!(guest.pump(now()).is_empty());
        table.host.pump(now());
        (!writes.lock().unwrap().is_empty()).then_some(())
    });
    assert!(packet());
    // An answer has been gathered but not yet released. A takeover
    // discards it even if the storage response is already on its way.
    let room = table.code().room;
    end(&writes, Some(Ok(())));
    table
        .host
        .change(|host| host.service(NET, signaling::FromService::Replaced { room }));
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Broken));
    assert!(table.host.connection(ALEX).is_none());
}

#[test]
fn removal_discards_an_answer_queued_behind_the_next_write() {
    let service = Here::start();
    let (mut table, writes) = with_slow_writes(&service);
    let (mut guest, caller) = table.ask(&service, "Alex");
    table.host.admit(caller, ALEX, name("Workshop")).unwrap();
    table.host.pump(now());
    end(&writes, Some(Ok(())));
    // Pause just after the host accepted the offer. Inject a description before the network
    // thread's own answer, so the test doesn't depend on how long gathering takes.
    let fingerprint = vec!["AB"; 32].join(":");
    let answer = joining::Description(format!("v=0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\na=fingerprint:sha-256 {fingerprint}\r\n"));
    let pending = table.bell.wait("the offer", || {
        assert!(guest.pump(now()).is_empty());
        table.host.pump(now());
        let steps = table.host.host().answered(caller, answer.clone());
        (!steps.is_empty()).then_some(steps)
    });
    // The offer awaits its ownership check, as does each new answer.
    assert_eq!(writes.lock().unwrap().len(), 1);
    table.host.change(|_| pending);
    table.host.pump(now());
    assert_eq!(writes.lock().unwrap().len(), 1);
    table.host.change(|host| host.remove(ALEX));
    // The offer, answer and removal each started a guarded write. No
    // description may escape and neither delayed step can reopen the call.
    for _ in 0..3 {
        end(&writes, Some(Ok(())));
        table.host.pump(now());
        assert!(table.host.connection(ALEX).is_none());
    }
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Removed));
    assert!(table.host.host().answered(caller, answer).is_empty());
}

#[test]
fn a_takeover_does_not_wait_for_an_admission_on_another_service() {
    let internet = Here::start();
    let nearby = Here::start();
    let (mut table, writes) = with_slow_writes(&internet);
    let (_sam, _) = table.ask(&internet, "Sam");
    let local = joining::Via(1);
    table.host.listen_nearby(local, nearby.address(), "here");
    table.host.pump(now());
    end(&writes, Some(Ok(())));
    table.host_says("the local service", |event| {
        matches!(event, HostEvent::Service { via, .. } if *via == local).then_some(())
    });
    end(&writes, Some(Ok(())));
    table.host.pump(now());
    let (mut guest, caller) = table.ask(&nearby, "Alex");
    table.host.admit(caller, ALEX, name("Workshop")).unwrap();
    table.host.pump(now());
    assert_eq!(writes.lock().unwrap().len(), 1);

    // Both rooms are open. Deliver the replacement while the write is still pending.
    let room = table.code().room;
    table
        .host
        .change(|host| host.service(NET, signaling::FromService::Replaced { room }));
    let events = table.host.pump(now());
    assert!(matches!(events[..], [HostEvent::Elsewhere]), "{events:?}");
    end(&writes, Some(Ok(())));
    let events = table
        .host
        .pump_with(now(), |_, _, _| panic!("stale approval"));
    assert!(events.is_empty());
    assert_eq!(table.guest_says(&mut guest), refused(Refusal::Broken));
}
