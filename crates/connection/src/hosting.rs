//! A host at its services, with the connections to its guests.

use crate::{Connection, ConnectionEvent, Ice, Network, Relay, ServiceAddress, Socket, AT_ONCE};
use joining::proof::RequestCode;
use joining::{Caller, Control, Host, HostState, HostStep, Name, NotAdmitted, Person, Via};
use signaling::{FromService, PROTOCOL};
use std::collections::{BTreeMap, HashMap, VecDeque};
use uuid::Uuid;

/// Seconds between two tries to reach a service, twice as long after each that failed.
const MOST_BETWEEN: u64 = 60;

/// Writes the [`HostState`] where the app keeps it.
pub type Store = Box<dyn FnMut(&HostState) -> std::io::Result<()> + Send>;

/// What the user of a host has to know.
#[derive(Debug)]
pub enum HostEvent {
    /// Somebody asks to be let in, until [`Hosting::admit`], [`Hosting::decline`] or `Withdrawn`.
    Asks {
        caller: Caller,
        code: RequestCode,
        person: Person,
    },
    Withdrawn(Caller),
    /// A guest is in, now or again, from now on with this name. [`Hosting::connection`] leads to it.
    /// For one that was just admitted it comes once that is stored.
    Connected {
        participant: Uuid,
        name: Name,
    },
    Disconnected {
        participant: Uuid,
    },
    /// How it stands with the service `via`, whenever that changes.
    Service {
        via: Via,
        state: ServiceState,
    },
    CodeChanged,
    CodeClosed,
    /// Another window has the session now. The caller drops this one.
    Elsewhere,
    /// What changed can't be stored. Nothing goes on until it can, which each pump tries again.
    NotStored(std::io::Error),
}

/// Whether guests can come over a signaling service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceState {
    Reached,
    /// It doesn't answer, or what does is no signaling service.
    Unreachable,
    /// This app is too old for it.
    Update,
    /// It is too old for this app.
    OtherIsOlder,
}

struct Line {
    address: ServiceAddress,
    socket: Option<Socket>,
    stun: Option<String>,
    /// How it was the last time, once that is known.
    state: Option<ServiceState>,
    tries: u32,
    again: u64,
}

struct Guest {
    connection: Connection,
    /// What it called itself when it asked.
    name: Option<Name>,
}

/// A running session of a host.
pub struct Hosting {
    host: Host,
    network: Network,
    relay: Option<Relay>,
    store: Store,
    lines: BTreeMap<Via, Line>,
    connections: HashMap<Caller, Guest>,
    /// Those who are in.
    guests: HashMap<Uuid, Caller>,
    steps: VecDeque<HostStep>,
    events: Vec<HostEvent>,
    /// Whether the last try to store failed.
    stuck: bool,
    now: u64,
}

impl Hosting {
    /// Runs `host`, whose state may not be stored yet.
    #[must_use]
    pub fn new(host: Host, network: Network, relay: Option<Relay>, store: Store) -> Self {
        Self {
            host,
            network,
            relay,
            store,
            lines: BTreeMap::new(),
            connections: HashMap::new(),
            guests: HashMap::new(),
            steps: VecDeque::from([HostStep::Store]),
            events: Vec::new(),
            stuck: false,
            now: 0,
        }
    }

    /// Waits for guests at the service at `address` too.
    pub fn listen(&mut self, via: Via, address: ServiceAddress) {
        self.leave(via);
        let line = Line {
            address,
            socket: None,
            stun: None,
            state: None,
            tries: 0,
            again: 0,
        };
        self.lines.insert(via, line);
    }

    /// No longer waits at `via`. Guests that are connected stay.
    pub fn leave(&mut self, via: Via) {
        if self.lines.remove(&via).is_some() {
            let steps = self.host.service_lost(via);
            self.add(steps);
        }
    }

    /// The code and whether the session runs.
    #[must_use]
    pub const fn host(&self) -> &Host {
        &self.host
    }

    /// The connection to a guest that is in, between `Connected` and `Disconnected`.
    pub fn connection(&mut self, participant: Uuid) -> Option<&mut Connection> {
        let guest = self.connections.get_mut(self.guests.get(&participant)?);
        guest.map(|guest| &mut guest.connection)
    }

    /// Lets the guest in as `participant`. It is in with [`HostEvent::Connected`].
    ///
    /// # Errors
    /// Returns [`NotAdmitted`] when the guest is gone or `participant` is another guest.
    pub fn admit(&mut self, caller: Caller, participant: Uuid) -> Result<(), NotAdmitted> {
        let mut steps = self.host.admit(caller, participant)?;
        let guest = self.connections.get_mut(&caller);
        if let Some(name) = guest.and_then(|guest| guest.name.take()) {
            // As with one that comes back, but behind what has to be stored.
            steps.push(HostStep::Returned {
                caller,
                participant,
                name,
            });
        }
        self.add(steps);
        Ok(())
    }

    pub fn decline(&mut self, caller: Caller) {
        self.change(|host| host.decline(caller));
    }

    /// Changes the session, such as with [`Host::new_code`], [`Host::end`] or [`Host::remove`].
    pub fn change(&mut self, change: impl FnOnce(&mut Host) -> Vec<HostStep>) {
        let steps = change(&mut self.host);
        self.add(steps);
    }

    /// Queues `steps`. Only who is thrown out hears so and is gone at once, also while something
    /// can't be stored.
    fn add(&mut self, steps: Vec<HostStep>) {
        let closed = |step: &HostStep| match step {
            HostStep::Close(caller) => Some(*caller),
            _ => None,
        };
        let closed: Vec<_> = steps.iter().filter_map(closed).collect();
        for step in steps {
            match step {
                HostStep::Control(caller, message) if closed.contains(&caller) => {
                    self.tell(caller, &message);
                }
                HostStep::Close(caller) => self.close(caller),
                step => self.steps.push_back(step),
            }
        }
    }

    fn tell(&self, caller: Caller, message: &Control) {
        if let Some(guest) = self.connections.get(&caller) {
            guest.connection.send_control(message);
        }
    }

    /// Does what there is to do, `now` in seconds since 1970. Never waits.
    pub fn pump(&mut self, now: u64) -> Vec<HostEvent> {
        if self.now != now {
            self.now = now;
            self.change(|host| host.tick(now));
        }
        let lines: Vec<_> = self.lines.keys().copied().collect();
        for via in lines {
            self.pump_line(via);
        }
        let callers: Vec<_> = self.connections.keys().copied().collect();
        for caller in callers {
            self.pump_connection(caller);
        }
        while let Some(step) = self.steps.pop_front() {
            if let Err(error) = self.act(step) {
                self.steps.push_front(HostStep::Store);
                if !std::mem::replace(&mut self.stuck, true) {
                    self.events.push(HostEvent::NotStored(error));
                }
                break;
            }
        }
        std::mem::take(&mut self.events)
    }

    fn pump_line(&mut self, via: Via) {
        let now = self.now;
        for _ in 0..AT_ONCE {
            let Some(line) = self.lines.get_mut(&via) else {
                return;
            };
            let Some(socket) = &mut line.socket else {
                // The clock may have been set back.
                if now < line.again && line.again <= now + MOST_BETWEEN {
                    return;
                }
                line.socket = Some(Socket::new(&self.network, &line.address));
                continue;
            };
            let (state, steps) = match socket.receive() {
                Ok(None) => return,
                Ok(Some(FromService::Hello { protocol, .. })) if protocol > PROTOCOL => {
                    (ServiceState::Update, Vec::new())
                }
                Ok(Some(FromService::Hello { protocol, .. })) if protocol < PROTOCOL => {
                    (ServiceState::OtherIsOlder, Vec::new())
                }
                Ok(Some(message)) => {
                    if let FromService::Hello { stun, .. } = message {
                        line.stun = stun.map(|port| line.address.stun(port));
                        line.tries = 0;
                    }
                    (ServiceState::Reached, self.host.service(via, message))
                }
                Err(_) => (ServiceState::Unreachable, self.host.service_lost(via)),
            };
            if state != ServiceState::Reached {
                line.socket = None;
                line.again = now + MOST_BETWEEN.min(1 << line.tries.min(6));
                line.tries += 1;
            }
            if line.state.replace(state) != Some(state) {
                self.events.push(HostEvent::Service { via, state });
            }
            self.add(steps);
        }
        self.network.wake();
    }

    fn pump_connection(&mut self, caller: Caller) {
        loop {
            let is_in = self.is_in(caller);
            let Some(guest) = self.connections.get_mut(&caller) else {
                return;
            };
            let Some(event) = guest.connection.next_event(is_in) else {
                break;
            };
            let steps = match event {
                ConnectionEvent::Described(own) => self.host.answered(caller, own),
                ConnectionEvent::Open => self.host.connected(caller),
                ConnectionEvent::Control(message) => self.host.control(caller, &message),
                ConnectionEvent::Closed => {
                    self.close(caller);
                    self.host.disconnected(caller)
                }
            };
            self.add(steps);
        }
        // Nobody sends more than its request before it is let in.
        let early = self.connections.get(&caller);
        let early = early.is_some_and(|guest| guest.connection.has_message());
        if early && !self.is_in(caller) {
            self.close(caller);
            let steps = self.host.disconnected(caller);
            self.add(steps);
        }
    }

    fn is_in(&self, caller: Caller) -> bool {
        self.guests.values().any(|by| *by == caller)
    }

    fn close(&mut self, caller: Caller) {
        // Dropped, it still sends what it was given.
        self.connections.remove(&caller);
        let mut guests = self.guests.iter();
        let guest = guests.find(|(_, by)| **by == caller).map(|(id, _)| *id);
        if let Some(participant) = guest {
            self.guests.remove(&participant);
            self.events.push(HostEvent::Disconnected { participant });
        }
    }

    fn act(&mut self, step: HostStep) -> std::io::Result<()> {
        let event = match step {
            HostStep::Store => {
                (self.store)(self.host.state())?;
                self.stuck = false;
                return Ok(());
            }
            HostStep::Service(via, message) => {
                let line = self.lines.get(&via);
                if let Some(socket) = line.and_then(|line| line.socket.as_ref()) {
                    socket.send(message);
                }
                return Ok(());
            }
            HostStep::MakeAnswer(caller, offer) => {
                let ice = Ice {
                    stun: self.lines.values().find_map(|line| line.stun.clone()),
                    relay: self.relay.clone(),
                };
                let connection = Connection::answer(&self.network, ice, offer);
                let name = None;
                self.connections.insert(caller, Guest { connection, name });
                return Ok(());
            }
            HostStep::Control(caller, message) => {
                self.tell(caller, &message);
                return Ok(());
            }
            HostStep::Close(caller) => {
                self.close(caller);
                return Ok(());
            }
            HostStep::Asks {
                caller,
                code,
                person,
            } => {
                if let Some(guest) = self.connections.get_mut(&caller) {
                    guest.name = Some(person.name.clone());
                }
                HostEvent::Asks {
                    caller,
                    code,
                    person,
                }
            }
            HostStep::Withdrawn(caller) => HostEvent::Withdrawn(caller),
            HostStep::Returned {
                caller,
                participant,
                name,
            } => {
                // It may have left again in the same moment.
                if !self.connections.contains_key(&caller) {
                    return Ok(());
                }
                self.guests.insert(participant, caller);
                HostEvent::Connected { participant, name }
            }
            HostStep::CodeChanged => HostEvent::CodeChanged,
            HostStep::CodeClosed => HostEvent::CodeClosed,
            HostStep::Elsewhere => HostEvent::Elsewhere,
        };
        self.events.push(event);
        Ok(())
    }
}
