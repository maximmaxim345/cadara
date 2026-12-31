//! A guest that asks at several places at once, as on a local network with other hosts.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{name, network, person, Bell, Here, HERE};
use connection::{
    Found, GuestEvent, HostEvent, Hosting, Network, NotJoined, Search, ServiceAddress, Socket,
    Stored, Visiting,
};
use futures_util::{SinkExt, StreamExt};
use joining::{Code, Host, HostState, HostStep, Refusal, Via, Way, MOST_HOSTS};
use signaling::{Claim, FromService, ToService};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

const ALEX: Uuid = Uuid::from_u128(1);

/// A device with a session and a service of its own, as on the local network.
struct Neighbour {
    name: String,
    service: Here,
    host: Hosting,
    stored: Arc<Mutex<Option<HostState>>>,
    asked: Vec<HostEvent>,
}

impl Neighbour {
    fn new(network: &Network, bell: &Bell, host: Host) -> Self {
        let service = Here::start();
        let stored = Arc::new(Mutex::new(None));
        let keep = Arc::clone(&stored);
        let store = Box::new(move |state: &HostState| {
            *keep.lock().unwrap() = Some(state.clone());
            Stored::Now(Ok(()))
        });
        let mut host = Hosting::new(host, network.clone(), None, store);
        let name = Uuid::new_v4().simple().to_string();
        host.listen_nearby(Via(1), service.address(), &name);
        let mut neighbour = Self {
            name,
            service,
            host,
            stored,
            asked: Vec::new(),
        };
        neighbour.reached(bell);
        neighbour
    }

    fn reached(&mut self, bell: &Bell) {
        bell.wait("the service", || {
            let events = self.host.pump(1);
            let reached = |event: &HostEvent| matches!(event, HostEvent::Service { .. });
            events.iter().any(reached).then_some(())
        });
    }

    /// One whose session has the same first half of the code as `code`, but another second one.
    fn same_room(network: &Network, bell: &Bell, code: &Code) -> Self {
        let host = Host::new(name("Mallory"), 1);
        let mut state = serde_json::to_value(host.state()).unwrap();
        state["code"]["room"] = code.room.as_str().into();
        let state = serde_json::from_value(state).unwrap();
        Self::new(network, bell, Host::with(state, name("Mallory"), 1))
    }

    fn found(&self) -> Found {
        Found {
            name: self.name.clone(),
            addresses: vec![self.service.address()],
        }
    }

    fn pump(&mut self) {
        let events = self.host.pump(1).into_iter();
        self.asked
            .extend(events.filter(|event| matches!(event, HostEvent::Asks { .. })));
    }

    /// How often somebody tried its code with a wrong second half.
    fn wrong(&self) -> u64 {
        let state = serde_json::to_value(self.stored.lock().unwrap().as_ref().unwrap());
        state.unwrap()["wrong"].as_u64().unwrap()
    }
}

fn says(bell: &Bell, hosts: &mut [Neighbour], guest: &mut Visiting) -> GuestEvent {
    bell.wait("the guest", || {
        hosts.iter_mut().for_each(Neighbour::pump);
        guest.pump(1).pop()
    })
}

/// A host announced at `address` that may be anything.
fn at(address: ServiceAddress) -> Found {
    Found {
        name: "false".to_owned(),
        addresses: vec![address],
    }
}

fn ended(why: Refusal) -> GuestEvent {
    GuestEvent::Ended(NotJoined::Refused(why))
}

#[test]
fn the_right_host_is_found_among_others() {
    let (network, bell) = network();
    let internet = Here::start();
    let right = Neighbour::new(&network, &bell, Host::new(name("Robin"), 1));
    let code = right.host.host().code().unwrap().clone();
    let mut hosts = [
        Neighbour::new(&network, &bell, Host::new(name("Kim"), 1)),
        Neighbour::same_room(&network, &bell, &code),
        right,
    ];
    let gone = Here::start().address();
    // The right one tells of an address that does not lead to it from here.
    let mut found: Vec<_> = hosts.iter().map(Neighbour::found).collect();
    found[2].addresses.insert(0, gone.clone());
    found.push(at(gone));
    let visit = |way: Way| {
        let search = Search::found_already(&network, found.clone());
        let service = Some(internet.address());
        let network = network.clone();
        Visiting::new(network, service, Some(search), None, way, person("Alex"))
    };
    let mut guest = visit(Way::Code(code));
    let event = says(&bell, &mut hosts, &mut guest);
    let GuestEvent::Waiting { host, .. } = event else {
        panic!("{event:?}");
    };
    assert_eq!(host.as_str(), "Robin");
    assert!(hosts[0].asked.is_empty() && hosts[1].asked.is_empty());
    let [HostEvent::Asks { caller, .. }] = hosts[2].asked[..] else {
        panic!("{:?}", hosts[2].asked);
    };
    hosts[2].host.admit(caller, ALEX, name("Workshop")).unwrap();
    let GuestEvent::Admitted { pass, .. } = says(&bell, &mut hosts, &mut guest) else {
        panic!("not admitted");
    };
    drop(guest);
    let mut guest = visit(Way::Pass(pass));
    let robin = name("Robin");
    let event = says(&bell, &mut hosts, &mut guest);
    assert!(matches!(&event, GuestEvent::Welcome { host, .. } if *host == robin));
}

#[test]
fn a_host_found_in_two_ways_is_asked_once() {
    let (network, bell) = network();
    let internet = Here::start();
    let mut host = Neighbour::new(&network, &bell, Host::new(name("Robin"), 1));
    host.host.listen(Via(0), internet.address());
    host.reached(&bell);
    let way = Way::Code(host.host.host().code().unwrap().clone());
    let search = Search::found_already(&network, vec![host.found()]);
    let (service, search) = (Some(internet.address()), Some(search));
    let mut guest = Visiting::new(network, service, search, None, way, person("Alex"));
    let mut hosts = [host];
    let event = says(&bell, &mut hosts, &mut guest);
    assert!(matches!(event, GuestEvent::Waiting { .. }), "{event:?}");
    let [HostEvent::Asks { caller, .. }] = hosts[0].asked[..] else {
        panic!("{:?}", hosts[0].asked);
    };
    hosts[0].host.admit(caller, ALEX, name("Workshop")).unwrap();
    let event = says(&bell, &mut hosts, &mut guest);
    assert!(matches!(event, GuestEvent::Admitted { .. }), "{event:?}");
    assert!(guest.connection().is_some() && hosts[0].host.connection(ALEX).is_some());
    assert_eq!(hosts[0].asked.len(), 1);
}

#[test]
fn a_code_is_offered_to_few_hosts() {
    let (network, bell) = network();
    let code = Host::new(name("Robin"), 1).code().unwrap().clone();
    let hosts = (0..MOST_HOSTS + 2).map(|_| Neighbour::same_room(&network, &bell, &code));
    let mut hosts: Vec<_> = hosts.collect();
    let found = hosts.iter().map(Neighbour::found).collect();
    let search = Some(Search::found_already(&network, found));
    let way = Way::Code(code);
    let mut guest = Visiting::new(network, None, search, None, way, person("Alex"));
    assert_eq!(guest.pump(1), []);
    let event = bell.wait("the guest", || {
        hosts.iter_mut().for_each(Neighbour::pump);
        // Late enough to stop looking for more.
        guest.pump(5).pop()
    });
    assert_eq!(event, ended(Refusal::Wrong));
    let wrong: u64 = hosts.iter().map(Neighbour::wrong).sum();
    assert_eq!(wrong, u64::try_from(MOST_HOSTS).unwrap());
}

#[test]
fn false_hosts_nearby_leave_an_offer_to_the_service() {
    let (network, bell) = network();
    let internet = Here::start();
    let mut robin = Neighbour::new(&network, &bell, Host::new(name("Robin"), 1));
    robin.host.listen(Via(0), internet.address());
    robin.reached(&bell);
    let code = robin.host.host().code().unwrap().clone();
    let hosts = (0..MOST_HOSTS + 2).map(|_| Neighbour::same_room(&network, &bell, &code));
    let mut hosts: Vec<_> = hosts.collect();
    let found = hosts.iter().map(Neighbour::found).collect();
    let search = Some(Search::found_already(&network, found));
    let (service, way) = (Some(internet.address()), Way::Code(code));
    let mut guest = Visiting::new(network, service, search, None, way, person("Alex"));
    let most = u64::try_from(MOST_HOSTS - 1).unwrap();
    // The internet is slower, so Robin answers once the others got all they get.
    let event = bell.wait("the guest", || {
        hosts.iter_mut().for_each(Neighbour::pump);
        if hosts.iter().map(Neighbour::wrong).sum::<u64>() >= most {
            robin.pump();
        }
        guest.pump(1).pop()
    });
    let GuestEvent::Waiting { host, .. } = event else {
        panic!("{event:?}");
    };
    assert_eq!(host.as_str(), "Robin");
    let wrong: u64 = hosts.iter().map(Neighbour::wrong).sum();
    assert_eq!(wrong, most);
}

/// Devices that take connections and say nothing, or `hello` once that is a `WebSocket`. Also counts
/// the silent connections.
fn strangers(
    number: usize,
    hello: Option<&'static str>,
) -> (Vec<Found>, Arc<AtomicUsize>, Runtime) {
    let runtime = Runtime::new().unwrap();
    let silent = Arc::new(AtomicUsize::new(0));
    let found = (0..number).map(|_| {
        let listener = runtime.block_on(TcpListener::bind(HERE)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let silent = Arc::clone(&silent);
        runtime.spawn(async move {
            let mut taken = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                let Some(hello) = hello else {
                    taken.push(stream);
                    silent.fetch_add(1, Ordering::Relaxed);
                    continue;
                };
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                let _ = socket.send(Message::text(hello)).await;
            }
        });
        at(ServiceAddress::parse(&format!("ws://127.0.0.1:{port}")).unwrap())
    });
    (found.collect(), silent, runtime)
}

#[test]
fn silent_hosts_hold_the_right_one_up_for_a_moment() {
    let (network, bell) = network();
    let mut right = Neighbour::new(&network, &bell, Host::new(name("Robin"), 1));
    let way = Way::Code(right.host.host().code().unwrap().clone());
    let (mut found, silent, _strangers) = strangers(6, None);
    found.push(right.found());
    let search = Some(Search::found_already(&network, found));
    let mut guest = Visiting::new(network, None, search, None, way, person("Alex"));
    assert_eq!(guest.pump(1), []);
    let called = || silent.load(Ordering::Relaxed);
    bell.wait("the first calls", || (called() == 4).then_some(()));
    // Until all four are given up at once.
    std::thread::sleep(Duration::from_millis(3500));
    assert_eq!(called(), 4);
    // It no longer looks for more, but calls all it found.
    let event = bell.wait("the guest", || {
        right.pump();
        guest.pump(10).pop()
    });
    assert!(matches!(event, GuestEvent::Waiting { .. }), "{event:?}");
}

/// Opens the host's rooms, leaving the test in charge of delivering the replies.
fn listen(network: &Network, bell: &Bell, host: &mut Host, via: Via, service: &Here) -> Socket {
    let mut socket = Socket::new(network, &service.address());
    let hello = bell.wait("hello", || socket.receive().unwrap());
    for step in host.service(via, hello) {
        let HostStep::Service(_, open) = step else {
            panic!("expected a room");
        };
        socket.send(open);
        let opened = bell.wait("the room", || socket.receive().unwrap());
        assert!(host.service(via, opened).is_empty());
    }
    socket
}

/// Stops just before the guest hears the answer to its confirmation.
fn answer(
    bell: &Bell,
    host: &mut Host,
    via: Via,
    socket: &mut Socket,
    guest: &mut Visiting,
) -> HostStep {
    let mut next = |socket: &mut Socket| {
        let message = bell.wait("the guest", || {
            assert_eq!(guest.pump(1), []);
            socket.receive().unwrap()
        });
        host.service(via, message)
    };
    assert!(next(socket).is_empty()); // The service introduces the guest.
    let [HostStep::Service(_, proof)] = &next(socket)[..] else {
        panic!("expected the host's proof");
    };
    socket.send(proof.clone());
    match next(socket).as_slice() {
        [answer] | [HostStep::Store, answer, HostStep::Service(_, ToService::Leave { .. })] => {
            answer.clone()
        }
        _ => panic!("expected Identify or a guarded removal"),
    }
}

#[test]
fn an_authenticated_end_wins_over_a_delayed_identify_on_another_route() {
    let service = Here::start();
    let mut table = common::table::Table::new(&service);
    let (mut guest, caller) = table.ask(&service, "Alex");
    let way = table.admit(&mut guest, caller, ALEX);
    drop(guest);
    let (network, bell) = network();
    for (slow_via, removed, damaged, expected) in [
        (Via(0), false, false, Refusal::Ended),
        (Via(0), true, true, Refusal::Broken),
        (Via(0), true, false, Refusal::Removed),
        (Via(1), true, false, Refusal::Removed),
    ] {
        let mut host = Host::with(table.host.host().state().clone(), name("Robin"), 1);
        let (internet, nearby) = (Here::start(), Here::start());
        let found = at(nearby.address());
        host.set_place(Via(1), Some(found.name.clone()));
        let remote = listen(&network, &bell, &mut host, Via(0), &internet);
        let local = listen(&network, &bell, &mut host, Via(1), &nearby);
        let (mut slow, mut fast, fast_via) = if slow_via == Via(0) {
            (remote, local, Via(1))
        } else {
            (local, remote, Via(0))
        };
        let search = Search::found_already(&network, vec![found]);
        let mut guest = Visiting::new(
            network.clone(),
            Some(internet.address()),
            Some(search),
            None,
            way.clone(),
            person("Alex"),
        );
        let HostStep::Service(_, identify @ ToService::Pass { link: old, .. }) =
            answer(&bell, &mut host, slow_via, &mut slow, &mut guest)
        else {
            panic!("expected Identify");
        };
        let (link, mut data) = if removed {
            // A replacement may happen between proofs. The second route
            // hears the authenticated removal before it sends its identity.
            host.retire(ALEX);
            let HostStep::Service(_, ToService::Pass { link, data }) =
                answer(&bell, &mut host, fast_via, &mut fast, &mut guest)
            else {
                panic!("expected a removal");
            };
            (link, data)
        } else {
            // End can also happen right after the host sent Identify.
            let HostStep::Service(_, identify_fast) =
                answer(&bell, &mut host, fast_via, &mut fast, &mut guest)
            else {
                panic!("expected Identify");
            };
            fast.send(identify_fast);
            host.end()
                .into_iter()
                .find_map(|step| match step {
                    HostStep::Reject(via, link, data) if via == fast_via => Some((link, data)),
                    _ => None,
                })
                .expect("a refusal")
        };
        if damaged {
            data = signaling::Sealed::try_from(String::new()).unwrap();
        }
        fast.send(ToService::Pass { link, data });
        // The guest drops this socket once it reads the answer. Only a damaged
        // reply should leave it waiting for Identify, followed here by a loss.
        let mut delayed = Some(identify);
        let event = bell.wait("the answer", || {
            if let Some(event) = guest.pump(1).pop() {
                return Some(event);
            }
            if let Some(FromService::Gone { .. }) = fast.receive().unwrap() {
                slow.send(delayed.take().unwrap());
                slow.send(ToService::Leave { link: old });
            }
            None
        });
        assert_eq!(event, ended(expected));
        assert_eq!(delayed.is_none(), damaged);
        assert_eq!(guest.pump(1), []);
    }
}

#[test]
fn an_ended_session_is_absent_nearby_too() {
    let (network, bell) = network();
    let mut right = Neighbour::new(&network, &bell, Host::new(name("Robin"), 1));
    let way = Way::Code(right.host.host().code().unwrap().clone());
    right.host.change(Host::end);
    let (mut found, _, _strangers) = strangers(1, None);
    found.push(right.found());
    let search = Some(Search::found_already(&network, found));
    let mut guest = Visiting::new(network, None, search, None, way, person("Alex"));
    assert!(guest.pump(1).is_empty());
    let event = bell.wait("no host", || {
        right.pump();
        guest.pump(5).pop()
    });
    assert_eq!(event, ended(Refusal::Absent));
}

#[test]
fn the_version_of_a_host_nearby_is_told_apart() {
    let (network, bell) = network();
    let internet = Here::start();
    for (hello, version) in [
        (r#"{"hello":{"protocol":0}}"#, Refusal::OtherIsOlder),
        (r#"{"hello":{"protocol":99}}"#, Refusal::Update),
    ] {
        let (found, _, _strangers) = strangers(1, Some(hello));
        let search = Some(Search::found_already(&network, found));
        let way = Way::Code(Host::new(name("Robin"), 1).code().unwrap().clone());
        let service = Some(internet.address());
        let me = person("Alex");
        let mut guest = Visiting::new(network.clone(), service, search, None, way, me);
        let event = bell.wait("the end", || {
            let known = guest.other_version().is_some();
            guest.pump(if known { 5 } else { 1 }).pop()
        });
        assert_eq!(event, ended(Refusal::Absent));
        assert_eq!(guest.other_version(), Some(version));
    }
}

#[test]
fn a_host_that_never_answers_is_given_up() {
    let (network, bell) = network();
    let service = Here::start();
    let code = Host::new(name("Robin"), 1).code().unwrap().clone();
    let mut host = Socket::new(&network, &service.address());
    let claim = Claim::try_from("0".repeat(32)).unwrap();
    let room = code.room.clone();
    host.send(ToService::Open { room, claim });
    let mut hears = |guest: &mut Option<Visiting>| {
        bell.wait("a message", || {
            if let Some(guest) = guest {
                assert_eq!(guest.pump(100), []);
            }
            host.receive().unwrap()
        })
    };
    while !matches!(hears(&mut None), FromService::Opened { .. }) {}
    let address = Some(service.address());
    let way = Way::Code(code);
    let me = person("Alex");
    let mut guest = Some(Visiting::new(network, address, None, None, way, me));
    while !matches!(hears(&mut guest), FromService::Pass { .. }) {}
    let mut guest = guest.unwrap();
    assert_eq!(guest.pump(129), []);
    assert_eq!(guest.pump(130), [ended(Refusal::Lost)]);
    assert_eq!(guest.pump(131), []);
}

#[test]
fn nobody_around_takes_a_moment_to_tell() {
    let (network, bell) = network();
    let visit = |search| {
        let code = Host::new(name("Robin"), 1).code().unwrap().clone();
        let (network, me) = (network.clone(), person("Alex"));
        Visiting::new(network, None, search, None, Way::Code(code), me)
    };
    let mut guest = visit(Some(Search::found_already(&network, Vec::new())));
    assert_eq!(guest.pump(100), []);
    assert_eq!(guest.pump(103), []);
    assert_eq!(guest.pump(104), [ended(Refusal::Absent)]);
    assert_eq!(visit(None).pump(100), [ended(Refusal::Absent)]);
    // One that was there a moment ago is no missing service.
    let gone = vec![at(Here::start().address())];
    let mut guest = visit(Some(Search::found_already(&network, gone)));
    assert_eq!(guest.pump(100), []);
    let event = bell.wait("the end", || guest.pump(104).pop());
    assert_eq!(event, ended(Refusal::Absent));
}

#[test]
fn a_stale_host_rejected_by_storage_never_dials() {
    let runtime = Runtime::new().unwrap();
    let listener = runtime.block_on(TcpListener::bind(HERE)).unwrap();
    let address =
        ServiceAddress::parse(&format!("ws://{}", listener.local_addr().unwrap())).unwrap();
    let (network, _bell) = network();
    let mut host = Hosting::new(
        Host::new(name("Robin"), 1),
        network,
        None,
        Box::new(|_| Stored::Now(Err(std::io::Error::other("A newer file exists.")))),
    );
    host.listen(Via(1), address);
    assert!(matches!(host.pump(1).as_slice(), [HostEvent::NotStored(_)]));
    for now in [2, 65, 3600] {
        host.pump(now);
    }
    runtime.block_on(async {
        assert!(
            tokio::time::timeout(Duration::from_millis(200), listener.accept())
                .await
                .is_err()
        );
    });
}

#[test]
fn a_disconnected_host_checks_again_before_redialing() {
    let runtime = Runtime::new().unwrap();
    let listener = runtime.block_on(TcpListener::bind(HERE)).unwrap();
    let address =
        ServiceAddress::parse(&format!("ws://{}", listener.local_addr().unwrap())).unwrap();
    let (network, bell) = network();
    let (done, later) = std::sync::mpsc::channel();
    let mut later = Some(later);
    let mut first = true;
    let mut host = Hosting::new(
        Host::new(name("Robin"), 1),
        network,
        None,
        Box::new(move |_| {
            if std::mem::take(&mut first) {
                Stored::Now(Ok(()))
            } else {
                Stored::Later(later.take().unwrap())
            }
        }),
    );
    host.listen(Via(1), address);
    host.pump(1);
    // Drop the first connection before the service can tell us another tab took over.
    runtime.block_on(async {
        drop(
            tokio::time::timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap(),
        );
    });
    bell.wait("the lost service", || {
        host.pump(1)
            .into_iter()
            .find(|event| matches!(event, HostEvent::Service { .. }))
    });
    assert!(host.pump(2).is_empty());
    assert!(host.storing());
    done.send(Err(std::io::Error::other("Another tab ended the session.")))
        .unwrap();
    assert!(matches!(host.pump(2).as_slice(), [HostEvent::NotStored(_)]));
    runtime.block_on(async {
        assert!(
            tokio::time::timeout(Duration::from_millis(200), listener.accept())
                .await
                .is_err()
        );
    });
}

#[test]
fn a_late_hello_cannot_reopen_rooms_after_takeover() {
    let runtime = Runtime::new().unwrap();
    let listener = runtime.block_on(TcpListener::bind(HERE)).unwrap();
    let address =
        ServiceAddress::parse(&format!("ws://{}", listener.local_addr().unwrap())).unwrap();
    let (network, bell) = network();
    let (done, later) = std::sync::mpsc::channel();
    let mut later = Some(later);
    let mut first = true;
    let mut host = Hosting::new(
        Host::new(name("Robin"), 1),
        network,
        None,
        Box::new(move |_| {
            if std::mem::take(&mut first) {
                Stored::Now(Ok(()))
            } else if let Some(later) = later.take() {
                Stored::Later(later)
            } else {
                Stored::Now(Err(std::io::Error::other("Another tab ended the session.")))
            }
        }),
    );
    host.listen(Via(1), address);
    host.pump(1);
    let mut socket = runtime.block_on(async {
        let (stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
            .await
            .unwrap()
            .unwrap();
        tokio_tungstenite::accept_async(stream).await.unwrap()
    });
    // A write already in progress when Hello arrives cannot authorize the
    // rooms. It succeeded before takeover, but its result was delayed.
    host.change(Host::new_code);
    host.pump(1);
    assert!(host.storing());
    let hello = FromService::Hello {
        protocol: signaling::PROTOCOL,
        stun: None,
    };
    runtime
        .block_on(socket.send(Message::text(hello.to_json())))
        .unwrap();
    bell.wait("the delayed Hello", || {
        host.pump(1)
            .into_iter()
            .find(|e| matches!(e, HostEvent::Service { .. }))
    });
    done.send(Ok(())).unwrap();
    assert!(matches!(host.pump(1).as_slice(), [HostEvent::NotStored(_)]));
    runtime.block_on(async {
        assert!(
            tokio::time::timeout(Duration::from_millis(200), socket.next())
                .await
                .is_err()
        );
    });
}

#[test]
fn the_host_closes_even_unconfirmed_rooms_and_never_redials() {
    let runtime = Runtime::new().unwrap();
    let listener = runtime.block_on(TcpListener::bind(HERE)).unwrap();
    let address =
        ServiceAddress::parse(&format!("ws://{}", listener.local_addr().unwrap())).unwrap();
    let (sent, received) = std::sync::mpsc::channel();
    let watch = runtime.spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let hello = FromService::Hello {
            protocol: signaling::PROTOCOL,
            stun: None,
        };
        socket.send(Message::text(hello.to_json())).await.unwrap();
        while let Some(Ok(message)) = socket.next().await {
            if let Message::Text(text) = message {
                sent.send(ToService::parse(&text).unwrap()).unwrap();
            }
        }
        listener
    });
    let (network, bell) = network();
    let mut host = Hosting::new(
        Host::new(name("Robin"), 1),
        network.clone(),
        None,
        Box::new(|_| Stored::Now(Ok(()))),
    );
    host.listen(Via(1), address.clone());
    let open = bell.wait("the invitation", || {
        host.pump(1);
        received.try_recv().ok()
    });
    let ToService::Open { room, .. } = open else {
        panic!("no invitation")
    };
    // Never acknowledge the open. End must close it without waiting for another pump.
    host.change(Host::end);
    assert_eq!(
        received.recv_timeout(Duration::from_secs(5)).unwrap(),
        ToService::Close { room }
    );
    let listener = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), watch)
            .await
            .unwrap()
            .unwrap()
    });
    assert!(received.try_recv().is_err());
    let ended = host.host().state().clone();
    for mut host in [
        host,
        Hosting::new(
            Host::with(ended, name("Robin"), 1),
            network.clone(),
            None,
            Box::new(|_| Stored::Now(Ok(()))),
        ),
    ] {
        host.listen(Via(1), address.clone());
        for now in [2, 65, 3600, 31 * 86400] {
            assert!(host.pump(now).is_empty());
        }
    }
    network.finish();
    runtime.block_on(async {
        assert!(
            tokio::time::timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err()
        );
    });
}
