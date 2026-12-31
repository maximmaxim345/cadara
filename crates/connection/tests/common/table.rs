//! A host and its guests, pumped by a test on one thread.

use super::{name, network, person, Bell, Here};
use connection::{
    GuestEvent, HostEvent, Hosting, Network, NotJoined, ServiceState, Store, Visiting,
};
use joining::{Caller, Code, Host, HostState, Refusal, Via, Way};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sync::{Channel, Transport};
use uuid::Uuid;

pub const NET: Via = Via(0);
pub const ALEX: Uuid = Uuid::from_u128(1);

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// Everybody of one test, on one thread.
pub struct Table {
    pub network: Network,
    pub bell: Bell,
    pub host: Hosting,
    pub said: Vec<HostEvent>,
    pub stored: Arc<Mutex<Option<HostState>>>,
}

impl Table {
    pub fn new(service: &Here) -> Self {
        let mut table = Self::with(Host::new(name("Robin"), now()));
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
        table
    }

    pub fn with(host: Host) -> Self {
        let (network, bell) = network();
        let stored = Arc::new(Mutex::new(None));
        let keep = Arc::clone(&stored);
        let store: Store = Box::new(move |state| {
            *keep.lock().unwrap() = Some(state.clone());
            connection::Stored::Now(Ok(()))
        });
        Self {
            host: Hosting::new(host, network.clone(), None, store),
            network,
            bell,
            said: Vec::new(),
            stored,
        }
    }

    pub fn code(&self) -> Code {
        self.host.host().code().unwrap().clone()
    }

    pub fn visit(&self, service: &Here, way: Way, who: &str) -> Visiting {
        Visiting::new(
            self.network.clone(),
            Some(service.address()),
            None,
            None,
            way,
            person(who),
        )
    }

    /// Pumps the host until it says what `look` finds.
    pub fn host_says<T>(&mut self, what: &str, look: impl Fn(&HostEvent) -> Option<T>) -> T {
        self.bell.wait(what, || {
            let events = self.host.pump(now());
            let found = events.iter().find_map(&look);
            self.said.extend(events);
            found
        })
    }

    /// Pumps both until the guest says something. Returns also what the host said.
    pub fn guest_says(&mut self, guest: &mut Visiting) -> GuestEvent {
        self.bell.wait("the guest", || {
            self.said.extend(self.host.pump(now()));
            let mut events = guest.pump(now());
            assert!(events.len() < 2, "{events:?}");
            events.pop()
        })
    }

    /// The guest `visit` makes and the first it says. The service greets the host before it hears of
    /// its rooms, so a guest who asks in between is told that there is none and asks again.
    pub fn arrives(&mut self, visit: impl Fn(&Self) -> Visiting) -> (Visiting, GuestEvent) {
        for _ in 0..20 {
            let mut guest = visit(self);
            let event = self.guest_says(&mut guest);
            if event != GuestEvent::Ended(NotJoined::Refused(Refusal::Absent)) {
                return (guest, event);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the service never heard of the room");
    }

    /// Brings a guest up to its request.
    pub fn ask(&mut self, service: &Here, who: &str) -> (Visiting, Caller) {
        let way = Way::Code(self.code());
        let (guest, event) = self.arrives(|table| table.visit(service, way.clone(), who));
        let GuestEvent::Waiting { code, host } = event else {
            panic!("no request, but {event:?}");
        };
        assert_eq!(host.as_str(), "Robin");
        let asks = |event: &HostEvent| match event {
            HostEvent::Asks {
                caller,
                code: shown,
                person,
            } if *shown == code => {
                assert_eq!(person.name.as_str(), who);
                Some(*caller)
            }
            _ => None,
        };
        let asked = self.said.iter().find_map(asks);
        (guest, asked.expect("both show the same code"))
    }

    /// Lets a guest in and gives its way back.
    pub fn admit(&mut self, guest: &mut Visiting, caller: Caller, participant: Uuid) -> Way {
        self.host
            .admit(caller, participant, name("Workshop"))
            .unwrap();
        match self.guest_says(guest) {
            GuestEvent::Admitted { pass, .. } => Way::Pass(pass),
            event => panic!("{event:?}"),
        }
    }

    /// Sends something each way as the sync crate does.
    pub fn talk(&mut self, guest: &mut Visiting, participant: Uuid) {
        let host = self.host.connection(participant).unwrap();
        host.send(Channel::Reliable, b"grant".to_vec()).unwrap();
        let guest = guest.connection().unwrap();
        guest.send(Channel::Reliable, b"hello".to_vec()).unwrap();
        let at_host = self
            .bell
            .wait("the guest's hello", || host.receive().unwrap());
        assert_eq!(at_host, (Channel::Reliable, b"hello".to_vec()));
        let at_guest = self.bell.wait("the grant", || guest.receive().unwrap());
        assert_eq!(at_guest, (Channel::Reliable, b"grant".to_vec()));
    }
}

pub fn refused(why: Refusal) -> GuestEvent {
    GuestEvent::Ended(NotJoined::Refused(why))
}
