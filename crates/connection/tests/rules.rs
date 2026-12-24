//! Guests and services that do not do what this app does.
#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::table::{now, Table, ALEX, NET};
use common::{name, network, person, Bell, Here, HERE};
use connection::{
    Connection, ConnectionEvent, GuestEvent, HostEvent, Ice, NotJoined, ServiceAddress,
    ServiceState, Socket, Visiting,
};
use futures_util::{SinkExt, StreamExt};
use joining::{Guest, GuestStep, Host, Refusal, Way};
use signaling::{FromService, PROTOCOL};
use std::time::Duration;
use sync::{Channel, Transport};
use tokio_tungstenite::tungstenite::Message;

/// A guest whose program has the connection in its own hands.
struct Raw {
    guest: Guest,
    socket: Socket,
    connection: Option<Connection>,
}

impl Raw {
    fn new(table: &Table, service: &Here, way: Way) -> Self {
        Self {
            guest: Guest::new(way, person("Alex")),
            socket: Socket::new(&table.network, &service.address()),
            connection: None,
        }
    }

    /// Goes on until there is nothing more to do now, and tells the steps it did.
    fn pump(&mut self, table: &Table) -> Vec<GuestStep> {
        let mut done = Vec::new();
        loop {
            let event = self.connection.as_mut().and_then(Connection::event);
            let steps = if let Some(event) = event {
                match event {
                    ConnectionEvent::Described(own) => self.guest.offered(own),
                    ConnectionEvent::Open => self.guest.connected(),
                    ConnectionEvent::Control(message) => self.guest.control(&message),
                    ConnectionEvent::Closed => self.guest.disconnected(),
                }
            } else if let Ok(Some(message)) = self.socket.receive() {
                self.guest.service(message)
            } else {
                return done;
            };
            for step in steps {
                match &step {
                    GuestStep::Service(message) => self.socket.send(message.clone()),
                    GuestStep::MakeOffer => {
                        let offer = Connection::offer(&table.network, Ice::default());
                        self.connection = Some(offer);
                    }
                    GuestStep::Connect(answer) => {
                        self.connection.as_mut().unwrap().accept(answer.clone());
                    }
                    GuestStep::Control(message) => {
                        self.connection.as_ref().unwrap().send_control(message);
                    }
                    _ => {}
                }
                done.push(step);
            }
        }
    }
}

#[test]
fn a_guest_that_sends_before_it_is_let_in_is_cut_off() {
    let service = Here::start();
    let mut table = Table::new(&service);
    let mut guest = Raw::new(&table, &service, Way::Code(table.code()));
    let bell: &Bell = &network().1;
    let caller = bell.wait("the request", || {
        guest.pump(&table);
        table.host.pump(now()).iter().find_map(|event| match event {
            HostEvent::Asks { caller, .. } => Some(*caller),
            _ => None,
        })
    });
    let connection = guest.connection.as_mut().unwrap();
    connection.send(Channel::Reliable, vec![0; 100]).unwrap();
    table.host_says("the request is gone", |event| {
        matches!(event, HostEvent::Withdrawn(by) if *by == caller).then_some(())
    });
    let refused = bell.wait("the end", || {
        let steps = guest.pump(&table).into_iter();
        steps.rev().find_map(|step| match step {
            GuestStep::Refused(why) => Some(why),
            _ => None,
        })
    });
    assert_eq!(refused, Refusal::Broken);
}

#[test]
fn a_guest_that_leaves_as_it_comes_back_is_not_shown() {
    let service = Here::start();
    let mut table = Table::new(&service);
    let (mut guest, caller) = table.ask(&service, "Alex");
    let way = table.admit(&mut guest, caller, ALEX);
    drop(guest);
    table.host_says("the guest is gone", |event| {
        matches!(event, HostEvent::Disconnected { .. }).then_some(())
    });
    let mut guest = Raw::new(&table, &service, way);
    let bell: &Bell = &network().1;
    // From here on the window of the host is busy.
    bell.wait("the answer", || {
        table.host.pump(now());
        let steps = guest.pump(&table);
        let answered = |step: &GuestStep| matches!(step, GuestStep::Connect(_));
        steps.iter().any(answered).then_some(())
    });
    bell.wait("that it is back", || {
        let steps = guest.pump(&table);
        let back = |step: &GuestStep| matches!(step, GuestStep::Control(_));
        steps.iter().any(back).then_some(())
    });
    drop(guest);
    std::thread::sleep(Duration::from_secs(1));
    let mut events = table.host.pump(now());
    events.extend(table.host.pump(now()));
    assert!(events.is_empty(), "{events:?}");
    assert!(table.host.connection(ALEX).is_none());
}

/// A server that says `text` to everybody and then only keeps the connection.
fn server(text: Option<String>) -> (ServiceAddress, tokio::runtime::Runtime) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime.block_on(tokio::net::TcpListener::bind(HERE));
    let listener = listener.unwrap();
    let at = listener.local_addr().unwrap();
    runtime.spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let text = text.clone();
            tokio::spawn(async move {
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                if let Some(text) = text {
                    socket.send(Message::text(text)).await.unwrap();
                }
                let ping = || Message::Ping(Vec::new().into());
                while socket.send(ping()).await.is_ok() {
                    let _ = tokio::time::timeout(Duration::from_secs(1), socket.next()).await;
                }
            });
        }
    });
    let address = ServiceAddress::parse(&format!("ws://{at}")).unwrap();
    (address, runtime)
}

#[test]
fn a_server_that_is_no_service_of_this_version_is_told() {
    let hello = |protocol| {
        let hello = FromService::Hello {
            protocol,
            stun: None,
        };
        Some(hello.to_json())
    };
    let refused = |why| NotJoined::Refused(why);
    let servers = [
        (None, ServiceState::Unreachable, NotJoined::NoService),
        (
            Some("welcome".to_owned()),
            ServiceState::Unreachable,
            NotJoined::NoService,
        ),
        (
            hello(PROTOCOL + 1),
            ServiceState::Update,
            refused(Refusal::Update),
        ),
        (
            hello(PROTOCOL - 1),
            ServiceState::OtherIsOlder,
            refused(Refusal::OtherIsOlder),
        ),
    ];
    for (text, expected, why) in servers {
        let (address, _server) = server(text);
        let mut table = Table::with(Host::new(name("Robin"), now()));
        table.host.listen(NET, address.clone());
        let way = Way::Code(table.code());
        let network = table.network.clone();
        let mut guest = Visiting::new(network, address, None, way, person("Alex"));
        assert_eq!(table.guest_says(&mut guest), GuestEvent::Ended(why));
        let told = |event: &HostEvent| match event {
            HostEvent::Service { state, .. } => Some(*state),
            _ => None,
        };
        let state = table.said.iter().find_map(told);
        let state = state.unwrap_or_else(|| table.host_says("the state", told));
        assert_eq!(state, expected);
    }
}
