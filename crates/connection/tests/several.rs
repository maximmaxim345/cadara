//! A guest that asks at several places at once, as on a local network with other hosts.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::{name, network, person, Bell, Here, HERE};
use connection::{
    Found, GuestEvent, HostEvent, Hosting, Network, NotJoined, Search, ServiceAddress, Socket,
    Stored, Visiting,
};
use futures_util::SinkExt;
use joining::{Code, Host, HostState, Refusal, Via, Way, MOST_HOSTS};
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
    let host = name("Robin");
    let event = says(&bell, &mut hosts, &mut guest);
    assert_eq!(event, GuestEvent::Welcome { host });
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

#[test]
fn an_ended_session_is_told_at_once() {
    let (network, bell) = network();
    let mut right = Neighbour::new(&network, &bell, Host::new(name("Robin"), 1));
    let way = Way::Code(right.host.host().code().unwrap().clone());
    right.host.change(Host::end);
    let (mut found, _, _strangers) = strangers(1, None);
    found.push(right.found());
    let search = Some(Search::found_already(&network, found));
    let mut guest = Visiting::new(network, None, search, None, way, person("Alex"));
    // At a time that never gets later, the guest would look for others for ever.
    let event = says(&bell, &mut [right], &mut guest);
    assert_eq!(event, ended(Refusal::Ended));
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
