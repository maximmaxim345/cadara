//! Hosts and guests in a real browser, with a signaling service and a desktop peer beside it, which
//! `examples/beside.rs` starts.
#![cfg(target_arch = "wasm32")]

#[path = "common/page.rs"]
mod page;
#[path = "common/raw.rs"]
mod raw;

use connection::{
    Connection, ConnectionEvent, GuestEvent, HostEvent, Hosting, Ice, NotJoined, Relay,
    ServiceAddress, ServiceState, Socket, Stored, Visiting,
};
use joining::{Code, Description, GuestStep, Host, Name, Person, Refusal, Via, Way};
use js_sys::{Array, Date, Function};
use page::{event, network, pair, sleep, Bell};
use raw::Raw;
use signaling::FromService;
use std::time::Duration;
use sync::{Channel, Transport, MAX_FRAME};
use uuid::Uuid;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

const ALEX: Uuid = Uuid::from_u128(1);

/// What `examples/beside.rs`, which runs these tests, told them.
fn told(value: Option<&str>) -> &str {
    value.expect("`examples/beside.rs` runs this test")
}

fn at(address: Option<&str>) -> ServiceAddress {
    ServiceAddress::parse(told(address)).unwrap()
}

fn service() -> ServiceAddress {
    at(option_env!("CADARA_TEST_SERVICE"))
}

fn name(text: &str) -> Name {
    Name::try_from(text.to_owned()).unwrap()
}

fn person() -> Person {
    Person {
        user: ALEX,
        name: name("Alex"),
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn now() -> u64 {
    (Date::now() / 1000.0) as u64
}

/// A host in this page that waits at the service.
async fn host(network: &connection::Network, bell: &Bell) -> Hosting {
    let ring = bell.ring();
    // As with `IndexedDB`, the write is done later.
    let store = Box::new(move |_: &joining::HostState| {
        let (done, later) = std::sync::mpsc::channel();
        let ring = ring.clone();
        wasm_bindgen_futures::spawn_local(async move {
            sleep(Duration::from_millis(50)).await;
            // The test may have ended.
            let _ = done.send(Ok(()));
            ring();
        });
        Stored::Later(later)
    });
    let host = Host::new(name("Robin"), now());
    let mut host = Hosting::new(host, network.clone(), None, store);
    host.listen(Via(0), service());
    let reached = || {
        let events = host.pump(now());
        let mut events = events.iter();
        events.find(|event| {
            matches!(
                event,
                HostEvent::Service {
                    state: ServiceState::Reached,
                    ..
                }
            )
        })?;
        Some(())
    };
    bell.wait("the service", reached).await;
    bell.wait("the host check after Hello", || {
        host.pump(now());
        (!host.storing()).then_some(())
    })
    .await;
    host
}

/// Pumps both until the guest says something. The host lets everybody in as Alex, but only with
/// the next pump, so the guest never says two things at once.
async fn guest_says(bell: &Bell, host: &mut Hosting, guest: &mut Visiting) -> GuestEvent {
    let look = || {
        for event in host.pump(now()) {
            if let HostEvent::Asks { caller, .. } = event {
                host.admit(caller, ALEX, name("Workshop")).unwrap();
            }
        }
        let mut events = guest.pump(now());
        assert!(events.len() < 2, "{events:?}");
        events.pop()
    };
    bell.wait("the guest", look).await
}

async fn receive(bell: &Bell, from: &mut Connection) -> (Channel, Vec<u8>) {
    bell.wait("a message", || from.receive().unwrap()).await
}

/// Sends `to` something small, something large and something unsaved, which it sends back.
async fn talk(bell: &Bell, to: &mut Connection) {
    let messages = [
        (Channel::Reliable, b"hello".to_vec()),
        (Channel::Reliable, vec![7; MAX_FRAME]),
        (Channel::Unsaved, vec![1, 2, 3]),
    ];
    for (channel, message) in messages {
        to.send(channel, message.clone()).unwrap();
        assert_eq!(receive(bell, to).await, (channel, message));
    }
    // 8 MiB each way.
    let (mut sent, mut arrived) = (0, 0);
    let look = || {
        while sent < 128 && to.ready() {
            to.send(Channel::Reliable, vec![sent; MAX_FRAME]).unwrap();
            sent += 1;
        }
        while let Some((_, message)) = to.receive().unwrap() {
            assert_eq!((message.len(), message[0]), (MAX_FRAME, arrived));
            arrived += 1;
        }
        (arrived == 128).then_some(())
    };
    bell.wait("all of a large file", look).await;
}

/// Keeps a copy of what reaches the console. Returns it when called.
fn listen_to_console() -> Function {
    let listen = "
        const said = [];
        for (const how of ['log', 'info', 'warn', 'error', 'debug', 'trace']) {
            const old = console[how];
            console[how] = (...all) => { said.push(all.map(String).join(' ')); old.apply(console, all); };
        }
        for (const how of ['error', 'unhandledrejection'])
            window.addEventListener(how, (it) => said.push(String(it.message ?? it.reason)));
        return () => said;";
    let listen = Function::new_no_args(listen);
    listen.call0(&listen).unwrap().into()
}

fn watch_connections() -> Function {
    // Count constructors, including a connection the adapter has not exposed to sync yet.
    let watch = Function::new_no_args(
        "
        const original = window.RTCPeerConnection;
        let count = 0;
        window.RTCPeerConnection = new Proxy(original, {
            construct(target, args) {
                count++;
                return Reflect.construct(target, args);
            }
        });
        return finish => { if (finish) window.RTCPeerConnection = original; return count; };",
    );
    watch.call0(&watch).unwrap().into()
}

#[wasm_bindgen_test]
async fn a_removed_guest_starts_no_connection_on_either_page() {
    let (network, bell) = network();
    let mut host = host(&network, &bell).await;
    let visit =
        |way: Way| Visiting::new(network.clone(), Some(service()), None, None, way, person());
    let mut guest = loop {
        let mut guest = visit(Way::Code(host.host().code().unwrap().clone()));
        match guest_says(&bell, &mut host, &mut guest).await {
            GuestEvent::Ended(NotJoined::Refused(Refusal::Absent)) => {}
            GuestEvent::Waiting { .. } => break guest,
            other => panic!("{other:?}"),
        }
    };
    let GuestEvent::Admitted { pass, .. } = guest_says(&bell, &mut host, &mut guest).await else {
        panic!("no pass");
    };
    host.change(|host| host.remove(ALEX));
    let removed = GuestEvent::Ended(NotJoined::Refused(Refusal::Removed));
    assert_eq!(guest_says(&bell, &mut host, &mut guest).await, removed);
    let created = watch_connections();
    let mut guest = visit(Way::Pass(pass.clone()));
    let event = guest_says(&bell, &mut host, &mut guest).await;
    let keys = joining::Inquiry(vec![(1, ALEX)]);
    let mut guest = visit(Way::Receipts(pass, keys.clone()));
    let receipt = bell
        .wait("the receipt", || {
            host.pump_with(now(), |id, user, inquiry| {
                assert_eq!((id, user, inquiry), (ALEX, ALEX, Some(&keys)));
                joining::Return::Receipts(vec![joining::Receipt::Held])
            });
            guest.pump(now()).pop()
        })
        .await;
    assert_eq!(receipt, GuestEvent::Receipts(vec![joining::Receipt::Held]));
    assert_eq!(
        created.call1(&created, &true.into()).unwrap().as_f64(),
        Some(0.0)
    );
    assert_eq!(event, removed);
}

#[wasm_bindgen_test]
async fn a_page_visits_a_page_comes_back_and_hears_of_the_end() {
    let console = listen_to_console();
    let (network, bell) = network();
    let mut host = host(&network, &bell).await;
    let code = host.host().code().unwrap().clone();
    let visit =
        |way: Way| Visiting::new(network.clone(), Some(service()), None, None, way, person());

    let created = watch_connections();

    // The host may not have its room yet.
    let absent = GuestEvent::Ended(NotJoined::Refused(Refusal::Absent));
    let (mut guest, event) = loop {
        let mut guest = visit(Way::Code(code.clone()));
        let event = guest_says(&bell, &mut host, &mut guest).await;
        if event != absent {
            break (guest, event);
        }
    };
    assert!(matches!(event, GuestEvent::Waiting { .. }), "{event:?}");
    assert_eq!(created.call0(&created).unwrap().as_f64(), Some(0.0));
    let event = guest_says(&bell, &mut host, &mut guest).await;
    let GuestEvent::Admitted { pass, .. } = event else {
        panic!("{event:?}");
    };
    assert_eq!(
        created.call1(&created, &true.into()).unwrap().as_f64(),
        Some(2.0)
    );
    let own = guest.connection().unwrap();
    own.send(Channel::Reliable, b"hello".to_vec()).unwrap();
    let arrived = receive(&bell, host.connection(ALEX).unwrap()).await;
    assert_eq!(arrived, (Channel::Reliable, b"hello".to_vec()));

    drop(guest);
    let gone = || {
        let events = host.pump(now());
        let mut events = events.iter();
        events.find(|event| matches!(event, HostEvent::Disconnected { .. }))?;
        Some(())
    };
    bell.wait("the guest is gone", gone).await;
    let mut guest = visit(Way::Pass(pass.clone()));
    let event = guest_says(&bell, &mut host, &mut guest).await;
    let robin = name("Robin");
    assert!(matches!(&event, GuestEvent::Welcome { host, .. } if *host == robin));
    host.change(Host::end);
    let event = guest_says(&bell, &mut host, &mut guest).await;
    let ended = GuestEvent::Ended(NotJoined::Refused(Refusal::Ended));
    assert_eq!(event, ended);

    log(&format!("{event:?} {pass:?} {code:?}"));
    let said = said(&console);
    assert!(said.contains("Ended"), "{said}");
    let text = code.text();
    let (room, ending) = text.split_once('-').unwrap();
    let secret = String::from(pass.secret.clone());
    for hidden in [room, ending, pass.room.as_str(), &secret, "ice-pwd"] {
        assert!(!said.contains(hidden), "{hidden} in {said}");
    }
}

/// The direct connection of a guest `host` still has to let in. The page of the host is busy from
/// now on, so it reads nothing.
async fn stranger(network: &connection::Network, bell: &Bell, host: &mut Hosting) -> Connection {
    let way = Way::Code(host.host().code().unwrap().clone());
    let visit = || Raw::new(network, &service(), way.clone(), person());
    let mut guest = visit();
    let asked = || {
        // The socket can be ready before the service has registered the room.
        for step in guest.pump() {
            if let GuestStep::Refused(why) = step {
                assert_eq!(why, Refusal::Absent);
                guest = visit();
            }
        }
        assert!(!guest.is_cut_off, "the service let the guest go");
        let mut events = host.pump(now()).into_iter();
        events.find_map(|event| match event {
            HostEvent::Asks { caller, .. } => Some(caller),
            _ => None,
        })
    };
    let caller = bell.wait("the request", asked).await;
    assert!(guest.connection.is_none());
    guest.hold_confirmation = true;
    host.admit(caller, ALEX, name("Workshop")).unwrap();
    bell.wait("the direct channel", || {
        host.pump(now());
        guest
            .pump()
            .iter()
            .any(|step| matches!(step, GuestStep::Control(_)))
            .then_some(())
    })
    .await;
    guest.connection.take().unwrap()
}

#[wasm_bindgen_test]
async fn a_guest_that_floods_a_page_before_it_is_let_in_is_cut_off() {
    let (network, bell) = network();
    let mut host = host(&network, &bell).await;
    let mut connection = stranger(&network, &bell, &mut host).await;
    let mut sent = 0;
    let end = || {
        while connection.ready() && sent < 64 {
            let frame = vec![0; MAX_FRAME];
            if connection.send(Channel::Reliable, frame).is_err() {
                break;
            }
            sent += 1;
        }
        let event = connection.event()?;
        (event == ConnectionEvent::Closed).then_some(())
    };
    bell.wait("the end", end).await;
    assert!(host.pump(now()).is_empty());
    assert!(host.connection(ALEX).is_none());
}

/// Each message counts 64 bytes more.
#[wasm_bindgen_test]
async fn a_page_keeps_1_mib_of_a_guest_before_it_is_let_in_and_not_a_byte_more() {
    const FULL: usize = 15;
    let left = 1024 * 1024 - FULL * (MAX_FRAME + 64) - 64;
    for (last, stays) in [(left, true), (left + 1, false)] {
        assert!(last <= MAX_FRAME);
        let (network, bell) = network();
        let mut host = host(&network, &bell).await;
        let mut connection = stranger(&network, &bell, &mut host).await;
        for length in std::iter::repeat_n(MAX_FRAME, FULL).chain([last]) {
            let frame = vec![0; length];
            connection.send(Channel::Reliable, frame).unwrap();
        }
        if stays {
            // Long enough for all of it to arrive.
            sleep(Duration::from_secs(2)).await;
            assert_eq!(connection.event(), None);
        } else {
            let end = event(&bell, &mut connection).await;
            assert_eq!(end, ConnectionEvent::Closed);
        }
        drop(host);
    }
}

fn said(console: &Function) -> String {
    let said = Array::from(&console.call0(console).unwrap());
    said.join("\n").as_string().unwrap()
}

fn log(text: &str) {
    let log = Function::new_with_args("text", "console.log(text)");
    log.call1(&log, &text.into()).unwrap();
}

/// `own` with nothing but its addresses at the relay.
fn only_relayed(Description(own): Description) -> Description {
    let direct = |line: &&str| line.contains("candidate:") && !line.contains("typ relay");
    let lines = own.lines().filter(|line| !direct(line));
    Description(lines.flat_map(|line| [line, "\r\n"]).collect())
}

#[wasm_bindgen_test]
async fn a_relay_connects_who_knows_its_password() {
    let console = listen_to_console();
    let (network, bell) = network();
    let relay = told(option_env!("CADARA_TEST_RELAY"));
    let ice = |password| Ice {
        stun: None,
        relay: Some(Relay::new(relay, "alex", password).unwrap()),
    };
    let mut both = pair(&network, &bell, &ice("relay-password"), only_relayed).await;
    for side in &mut both {
        assert_eq!(event(&bell, side).await, ConnectionEvent::Open);
    }
    let [guest, host] = &mut both;
    guest.send(Channel::Reliable, vec![1; 60_000]).unwrap();
    let expected = (Channel::Reliable, vec![1; 60_000]);
    assert_eq!(receive(&bell, host).await, expected);
    let mut both = pair(&network, &bell, &ice("wrong-password"), only_relayed).await;
    for side in &mut both {
        assert_eq!(event(&bell, side).await, ConnectionEvent::Closed);
    }
    assert!(!said(&console).contains("-password"));
}

/// A page that was let in by the desktop app beside this browser.
async fn at_the_desktop(network: &connection::Network, bell: &Bell) -> Visiting {
    let code = Code::parse(told(option_env!("CADARA_TEST_CODE"))).unwrap();
    let mut guest = Visiting::new(
        network.clone(),
        Some(service()),
        None,
        None,
        Way::Code(code),
        person(),
    );
    let mut events = Vec::new();
    let both = || {
        events.extend(guest.pump(now()));
        (events.len() == 2).then_some(())
    };
    bell.wait("the pass", both).await;
    assert!(matches!(
        events[..],
        [GuestEvent::Waiting { .. }, GuestEvent::Admitted { .. }]
    ));
    guest
}

#[wasm_bindgen_test]
async fn a_page_visits_the_desktop_app() {
    let (network, bell) = network();
    let mut guest = at_the_desktop(&network, &bell).await;
    talk(&bell, guest.connection().unwrap()).await;
}

#[wasm_bindgen_test]
async fn the_desktop_app_visits_a_page() {
    let (network, bell) = network();
    let mut guest = at_the_desktop(&network, &bell).await;
    let mut host = host(&network, &bell).await;
    let invite = format!("visit {}", host.host().code().unwrap().text());
    let to = guest.connection().unwrap();
    to.send(Channel::Reliable, invite.into_bytes()).unwrap();
    let asked = || {
        host.pump(now()).into_iter().find_map(|event| match event {
            HostEvent::Asks { caller, person, .. } => Some((caller, person)),
            _ => None,
        })
    };
    let (caller, desktop) = bell.wait("the desktop app", asked).await;
    assert_eq!(desktop.name.as_str(), "Desktop");
    host.admit(caller, ALEX, name("Workshop")).unwrap();
    let is_in = || {
        host.pump(now());
        host.connection(ALEX).map(drop)
    };
    bell.wait("the pass", is_in).await;
    talk(&bell, host.connection(ALEX).unwrap()).await;
}

#[wasm_bindgen_test]
async fn a_service_that_does_not_answer_is_told() {
    let (network, bell) = network();
    let nobody = ServiceAddress::parse("wss://127.0.0.1:1").unwrap();
    for address in [nobody, at(option_env!("CADARA_TEST_SILENT"))] {
        let code = Host::new(name("Robin"), now()).code().unwrap().clone();
        let way = Way::Code(code);
        let mut guest = Visiting::new(network.clone(), Some(address), None, None, way, person());
        let event = bell.wait("the guest", || guest.pump(now()).pop()).await;
        assert_eq!(event, GuestEvent::Ended(NotJoined::NoService));
    }
}

/// Makes the clock and the timers of the page 100 times faster. Returns what undoes it.
fn hurry() -> Function {
    let hurry = "
        const [now, every] = [Date.now, window.setInterval];
        const start = now();
        Date.now = () => start + (now() - start) * 100;
        window.setInterval = (call, time) => every(call, time / 100);
        return () => { Date.now = now; window.setInterval = every; };";
    let hurry = Function::new_no_args(hurry);
    hurry.call0(&hurry).unwrap().into()
}

#[wasm_bindgen_test]
async fn a_service_that_went_quiet_is_noticed() {
    let (network, _bell) = network();
    let slow = hurry();
    let mut answers = Socket::new(&network, &service());
    let mut quiet = Socket::new(&network, &at(option_env!("CADARA_TEST_QUIET")));
    let mut said = [0, 0];
    let mut lost = false;
    // 400 s of the page's clock, or 4 s.
    for _ in 0..400 {
        for (socket, said) in [&mut answers, &mut quiet].into_iter().zip(&mut said) {
            match socket.receive() {
                Ok(Some(message)) => {
                    assert!(matches!(message, FromService::Hello { .. }), "{message:?}");
                    *said += 1;
                }
                Ok(None) => {}
                Err(_) => lost = true,
            }
        }
        sleep(Duration::from_millis(10)).await;
    }
    slow.call0(&slow).unwrap();
    assert_eq!(said, [1, 1]);
    assert!(lost && quiet.receive().is_err());
    assert_eq!(answers.receive(), Ok(None));
}
