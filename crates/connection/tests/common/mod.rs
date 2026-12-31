//! Real connections within this device.
#![cfg(not(target_arch = "wasm32"))]
#![allow(dead_code)]

pub mod table;

use connection::{Connection, ConnectionEvent, Ice, Network, ServiceAddress};
use joining::{Description, Name, Person};
use signaling::{Limits, Options, Service};
use std::net::SocketAddr;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const HERE: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 0);

/// Longer than anything in a test takes, also on a busy machine.
const PATIENCE: Duration = Duration::from_secs(40);

/// Sleeps until a [`Network`] has something to pump.
pub struct Bell(Receiver<()>);

pub fn network() -> (Network, Bell) {
    let (ring, bell) = channel();
    let wake = Arc::new(move || {
        let _ = ring.send(());
    });
    (Network::within_this_device(wake).unwrap(), Bell(bell))
}

impl Bell {
    /// Sleeps until it rings, and fails when it does not.
    pub fn rings(&self) {
        self.0.recv_timeout(PATIENCE).expect("the network rings");
    }

    /// Forgets that it rang.
    pub fn hush(&self) {
        while self.0.try_recv().is_ok() {}
    }

    /// Calls `look` whenever something happened, until it finds what the test waits for.
    pub fn wait<T>(&self, what: &str, mut look: impl FnMut() -> Option<T>) -> T {
        let end = Instant::now() + PATIENCE;
        loop {
            if let Some(found) = look() {
                return found;
            }
            assert!(Instant::now() < end, "waited in vain: {what}");
            // Not everything rings, such as the clock.
            let rang = self.0.recv_timeout(Duration::from_millis(50));
            assert_ne!(rang, Err(RecvTimeoutError::Disconnected));
        }
    }
}

/// A signaling service on a free port of this device, until it is dropped.
pub struct Here {
    pub at: SocketAddr,
    _runtime: tokio::runtime::Runtime,
}

impl Here {
    pub fn start() -> Self {
        Self::on(HERE)
    }

    pub fn on(listen: SocketAddr) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread();
        let runtime = { runtime }.worker_threads(1).enable_all().build().unwrap();
        let options = Options {
            listen,
            stun: Some(HERE),
            behind_proxy: false,
            refuse_pages: false,
            limits: Limits::default(),
        };
        let service = runtime.block_on(Service::bind(options)).unwrap();
        let at = service.address().unwrap();
        runtime.spawn(service.run());
        Self {
            at,
            _runtime: runtime,
        }
    }

    pub fn address(&self) -> ServiceAddress {
        ServiceAddress::parse(&format!("ws://{}", self.at)).unwrap()
    }
}

pub fn name(text: &str) -> Name {
    Name::try_from(text.to_owned()).unwrap()
}

pub fn person(text: &str) -> Person {
    Person {
        user: Uuid::from_u128(u128::from(text.as_bytes()[0])),
        name: name(text),
    }
}

/// The next description of `connection`.
pub fn described(bell: &Bell, connection: &mut Connection) -> Description {
    bell.wait("a description", || match connection.event()? {
        ConnectionEvent::Described(own) => Some(own),
        event => panic!("{event:?}"),
    })
}

/// Two connections that know of each other, after `change` had the two descriptions.
pub fn pair(
    network: &Network,
    bell: &Bell,
    ice: &Ice,
    change: impl Fn(Description) -> Description,
) -> [Connection; 2] {
    let mut guest = Connection::offer(network, ice.clone());
    let offer = change(described(bell, &mut guest));
    let mut host = Connection::answer(network, ice.clone(), offer);
    guest.accept(change(described(bell, &mut host)));
    [guest, host]
}

/// The next event of `connection`.
pub fn event(bell: &Bell, connection: &mut Connection) -> ConnectionEvent {
    bell.wait("an event", || connection.event())
}
