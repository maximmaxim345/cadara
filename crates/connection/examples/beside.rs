//! `beside COMMAND...` runs the browser tests of `tests/web_sessions.rs`: it starts a signaling
//! service, a relay and a desktop peer on free ports of this device, runs the command, which finds them in
//! its environment while it compiles, and ends with its result.

#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/common/mod.rs"]
mod common;
#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/common/front.rs"]
mod front;
#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/common/turn.rs"]
mod turn;

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::main();
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::common::{name, network, person, Here, HERE};
    use super::{front, turn};
    use connection::{
        Connection, GuestEvent, HostEvent, Hosting, NotJoined, ServiceAddress, Stored, Visiting,
    };
    use joining::{Code, Host, Refusal, Via, Way};
    use std::process::{exit, Command};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use sync::Transport;
    use uuid::Uuid;

    pub fn main() {
        let mut args = std::env::args().skip(1);
        let program = args.next().expect("a command to run");
        let service = Here::start();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        // Accepts and never says a word.
        let silent = runtime.block_on(tokio::net::TcpListener::bind(HERE));
        let silent = silent.unwrap();
        let silent_at = silent.local_addr().unwrap();
        let wss = |behind, quiet| {
            let (port, _) = front::start(&runtime, behind, quiet);
            format!("wss://127.0.0.1:{port}")
        };
        let host = Host::new(name("Desktop"), now());
        let code = host.code().unwrap().text();
        let address = service.address();
        std::thread::spawn(move || peer(host, &address));
        let (relay, _passed) = turn::relay("relay-password");
        let status = Command::new(program)
            .args(args)
            .env("CADARA_TEST_SERVICE", wss(service.at, None))
            .env("CADARA_TEST_SILENT", wss(silent_at, None))
            .env(
                "CADARA_TEST_QUIET",
                wss(service.at, Some(Duration::from_secs(1))),
            )
            .env("CADARA_TEST_CODE", code)
            // Some tests wait for a time limit of a connection.
            .env("WASM_BINDGEN_TEST_TIMEOUT", "120")
            .env("CADARA_TEST_RELAY", format!("turn:{relay}"))
            .status();
        exit(status.expect("the command runs").code().unwrap_or(1));
    }

    fn now() -> u64 {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        since.unwrap().as_secs()
    }

    /// Lets everybody in and sends back what it gets. Who sends `visit CODE` gets a visit.
    fn peer(host: Host, address: &ServiceAddress) {
        let (network, _bell) = network();
        let store = Box::new(|_: &joining::HostState| Stored::Now(Ok(())));
        let mut host = Hosting::new(host, network.clone(), None, store);
        host.listen(Via(0), address.clone());
        let mut guests = Vec::new();
        let mut visits: Vec<(Code, Visiting)> = Vec::new();
        let visit = |code: Code| {
            let (network, me) = (network.clone(), person("Desktop"));
            let way = Way::Code(code.clone());
            let visit = Visiting::new(network, Some(address.clone()), None, None, way, me);
            (code, visit)
        };
        loop {
            for event in host.pump(now()) {
                match event {
                    HostEvent::Asks { caller, .. } => {
                        // It may have left again.
                        let _ = host.admit(caller, Uuid::new_v4(), name("Workshop"));
                    }
                    HostEvent::Connected { participant, .. } => guests.push(participant),
                    HostEvent::Disconnected { participant } => {
                        guests.retain(|guest| *guest != participant);
                    }
                    _ => {}
                }
            }
            for guest in &guests {
                let codes = host.connection(*guest).map(answer);
                visits.extend(codes.unwrap_or_default().into_iter().map(visit));
            }
            for (code, guest) in &mut visits {
                let absent = GuestEvent::Ended(NotJoined::Refused(Refusal::Absent));
                if guest.pump(now()).contains(&absent) {
                    // The page may not have its room yet.
                    *guest = visit(code.clone()).1;
                }
                guest.connection().map(answer);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Sends back what arrived, and returns the codes to visit.
    fn answer(connection: &mut Connection) -> Vec<Code> {
        let mut codes = Vec::new();
        while connection.ready() {
            let Ok(Some((channel, message))) = connection.receive() else {
                break;
            };
            match message.strip_prefix(b"visit ") {
                Some(code) => codes.push(Code::parse(std::str::from_utf8(code).unwrap()).unwrap()),
                None => drop(connection.send(channel, message)),
            }
        }
        codes
    }
}
