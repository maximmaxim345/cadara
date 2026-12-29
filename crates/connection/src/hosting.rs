//! A host at its services, with the connections to its guests.

use crate::{Connection, ConnectionEvent, Ice, Network, Relay, ServiceAddress, Socket, AT_ONCE};
use joining::proof::RequestCode;
use joining::{
    Caller, Control, Host, HostState, HostStep, Inquiry, Name, NotAdmitted, Person, Return, Via,
};
use signaling::{FromService, ToService, PROTOCOL};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::mpsc::{Receiver, TryRecvError};
use uuid::Uuid;

/// Seconds between two tries to reach a service, twice as long after each that failed.
const MOST_BETWEEN: u64 = 60;

/// Writes the [`HostState`] where the app keeps it.
pub type Store = Box<dyn FnMut(&HostState) -> Stored + Send>;

/// Whether a state is safe from a crash.
#[derive(Debug)]
pub enum Stored {
    Now(std::io::Result<()>),
    /// The result follows, as from a browser, which writes in the background. Who sends it wakes
    /// the app, and has to send one also when the write hangs, since nobody gets in before.
    Later(Receiver<std::io::Result<()>>),
}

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
    /// What changed can't be stored. Nothing goes on until it can, which is tried again once a
    /// second. Nothing tells when it worked but the [`Store`] itself.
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
    /// The guarded write in flight began after this line needed a socket.
    checking: bool,
    stun: Option<String>,
    /// How it was the last time, once that is known.
    state: Option<ServiceState>,
    tries: u32,
    again: u64,
}

impl Line {
    const fn due(&self, now: u64) -> bool {
        // The clock may have been set back.
        self.socket.is_none() && (now >= self.again || self.again > now + MOST_BETWEEN)
    }
}

struct Guest {
    connection: Connection,
    open: bool,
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
    /// A write that is not done yet.
    writing: Option<Receiver<std::io::Result<()>>>,
    /// When the last try to store failed, unless one worked since.
    failed: Option<u64>,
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
            writing: None,
            failed: None,
            now: 0,
        }
    }

    /// Takes `relay` for the connections made from now on.
    pub fn use_relay(&mut self, relay: Option<Relay>) {
        self.relay = relay;
    }

    /// Waits for guests at the service at `address` too.
    pub fn listen(&mut self, via: Via, address: ServiceAddress) {
        self.listen_at(via, address, None);
    }

    /// Waits for guests at the service of this device at `address`, which is announced as `place`
    /// on the local network ([`Nearby`](crate::Nearby)).
    pub fn listen_nearby(&mut self, via: Via, address: ServiceAddress, place: &str) {
        self.listen_at(via, address, Some(place.to_owned()));
    }

    fn listen_at(&mut self, via: Via, address: ServiceAddress, place: Option<String>) {
        self.leave(via);
        if !self.host.runs() {
            return;
        }
        self.host.set_place(via, place);
        let line = Line {
            address,
            socket: None,
            checking: false,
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
            self.discard_messages(via);
            let steps = self.host.service_lost(via);
            self.add(steps);
        }
    }

    /// Closes every connection and leaves every service at once, since another window has the
    /// session. It stores nothing any more.
    pub fn stop(&mut self) {
        self.lines.clear();
        self.guests.clear();
        self.connections.clear();
        self.steps.clear();
        self.events.clear();
    }

    /// The code and whether the session runs.
    #[must_use]
    pub const fn host(&self) -> &Host {
        &self.host
    }

    /// The connection to a guest that is in, between `Connected` and `Disconnected`.
    pub fn connection(&mut self, participant: Uuid) -> Option<&mut Connection> {
        self.connections
            .get_mut(self.guests.get(&participant)?)
            .map(|guest| &mut guest.connection)
    }

    /// Lets the guest in as `participant`, who gets the name of the `project`. It is in with
    /// [`HostEvent::Connected`].
    ///
    /// # Errors
    /// Returns [`NotAdmitted`] when the guest is gone or `participant` is another guest.
    pub fn admit(
        &mut self,
        caller: Caller,
        participant: Uuid,
        project: Name,
    ) -> Result<(), NotAdmitted> {
        let steps = self.host.admit(caller, participant, project)?;
        self.add(steps);
        Ok(())
    }

    /// Ends the connection to a guest that is in, who may come back.
    pub fn disconnect(&mut self, participant: Uuid) {
        if let Some(caller) = self.guests.get(&participant).copied() {
            self.close(caller);
            self.change(|host| host.disconnected(caller));
        }
    }

    pub fn decline(&mut self, caller: Caller) {
        self.change(|host| host.decline(caller));
    }

    /// Changes the session, such as with [`Host::new_code`], [`Host::end`] or [`Host::remove`].
    pub fn change(&mut self, change: impl FnOnce(&mut Host) -> Vec<HostStep>) {
        let running = self.host.runs();
        let steps = change(&mut self.host);
        if running && !self.host.runs() {
            // A pending admission, answer or room open must never run after the end. An
            // in-flight write still needs its own completion before the final Store.
            self.steps.clear();
            if self.writing.is_some() {
                self.steps.push_back(HostStep::Store);
            }
            self.failed = None;
            self.events
                .retain(|event| matches!(event, HostEvent::Disconnected { .. }));
            for step in steps {
                match step {
                    HostStep::Store => self.steps.push_back(step),
                    _ => self.act(step),
                }
            }
            for via in std::mem::take(&mut self.lines).into_keys() {
                self.host.service_lost(via);
            }
            self.connections.clear();
            self.guests.clear();
        } else {
            self.add(steps);
        }
    }

    /// A closed room or connection must go at once, even while a write is stalled.
    fn add(&mut self, steps: Vec<HostStep>) {
        // A takeover cancels even a room open or welcome waiting for storage
        // on a different service. Do not queue it behind that write.
        if steps.contains(&HostStep::Elsewhere) {
            self.stop();
            self.events.push(HostEvent::Elsewhere);
            return;
        }
        // A dial can outlive ownership, as can an already open room.
        // A takeover can also happen between admission, the offer arriving
        // and gathering the answer. Check before both using an offer and
        // releasing the answer. New admissions begin with their own Store.
        let needs_owner = |step: &HostStep| {
            matches!(
                step,
                HostStep::Service(_, ToService::Open { .. })
                    | HostStep::Allow(_)
                    | HostStep::MakeAnswer(..)
                    | HostStep::SendAnswer(..)
                    | HostStep::Returned { .. }
            )
        };
        if steps.iter().any(needs_owner) && !steps.contains(&HostStep::Store) {
            self.steps.push_back(HostStep::Store);
        }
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
                HostStep::Close(caller) => {
                    self.steps.retain(|step| {
                        !matches!(step,
                        HostStep::MakeAnswer(by, _) | HostStep::Control(by, _)
                        | HostStep::Asks {caller: by, ..} | HostStep::Returned {caller: by, ..}
                        if *by == caller)
                    });
                    self.close(caller);
                }
                HostStep::Service(via, ToService::Close { room }) => {
                    self.steps.retain(|step| {
                        !matches!(step,
                        HostStep::Service(at, ToService::Open {room: name, ..})
                        if *at == via && *name == room)
                    });
                    self.act(HostStep::Service(via, ToService::Close { room }));
                }
                step @ HostStep::Reject(..) => self.act(step),
                step => self.steps.push_back(step),
            }
        }
    }

    fn tell(&self, caller: Caller, message: &Control) {
        // Queuing a farewell on an unopened connection would keep negotiating just
        // to deliver it. Only an open channel can receive the final notice.
        if let Some(guest) = self.connections.get(&caller).filter(|guest| guest.open) {
            guest.connection.send_control(message);
        }
    }

    /// Does what there is to do, `now` in seconds since 1970. Never waits.
    pub fn pump(&mut self, now: u64) -> Vec<HostEvent> {
        self.pump_with(now, |_, _, _| Return::Recorded)
    }

    /// Like [`Self::pump`], consulting the project's current admission on each approval.
    pub fn pump_with(
        &mut self,
        now: u64,
        mut check: impl FnMut(Uuid, Uuid, Option<&Inquiry>) -> Return,
    ) -> Vec<HostEvent> {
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
        // A disconnected tab can miss Replaced. Before each dial, even a retry,
        // confirm ownership with a write that began after the line came due.
        while let Some(step) = self.steps.pop_front().or_else(|| {
            self.lines
                .values()
                .any(|line| line.due(now))
                .then_some(HostStep::Store)
        }) {
            if matches!(step, HostStep::Store) && !self.store_and_connect() {
                self.steps.push_front(HostStep::Store);
                break;
            }
            if let HostStep::Allow(caller) = step {
                for step in self.host.stored_with(caller, &mut check) {
                    self.act(step);
                }
            } else {
                self.act(step);
            }
        }
        std::mem::take(&mut self.events)
    }

    /// Whether a state still needs to be stored, including an end behind another write.
    #[must_use]
    pub fn storing(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step, HostStep::Store))
    }

    /// Queued messages belong to one socket. A new one may lead to another service.
    fn discard_messages(&mut self, via: Via) {
        self.steps
            .retain(|step| !matches!(step, HostStep::Service(at, _) if *at == via));
    }

    fn pump_line(&mut self, via: Via) {
        let now = self.now;
        for _ in 0..AT_ONCE {
            let Some(line) = self.lines.get_mut(&via) else {
                return;
            };
            let Some(socket) = &mut line.socket else {
                return;
            };
            let (state, steps) = match socket.receive() {
                Ok(None) => return,
                Ok(Some(FromService::Hello { protocol, .. })) if protocol > PROTOCOL => {
                    (ServiceState::Update, self.host.service_lost(via))
                }
                Ok(Some(FromService::Hello { protocol, .. })) if protocol < PROTOCOL => {
                    (ServiceState::OtherIsOlder, self.host.service_lost(via))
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
            if state != ServiceState::Reached {
                self.discard_messages(via);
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
                ConnectionEvent::Open => {
                    guest.open = true;
                    self.host.connected(caller)
                }
                ConnectionEvent::Control(message) => self.host.control(caller, &message),
                ConnectionEvent::Closed => {
                    self.close(caller);
                    self.host.disconnected(caller)
                }
            };
            self.add(steps);
        }
        // Sync waits for the confirmation on the direct connection.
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
        // An offer or answer may have been queued behind a write when the link disappeared.
        self.steps
            .retain(|step| !matches!(step, HostStep::MakeAnswer(by, _) | HostStep::SendAnswer(by, _) if *by == caller));
        self.connections.remove(&caller);
        let mut guests = self.guests.iter();
        let guest = guests.find(|(_, by)| **by == caller).map(|(id, _)| *id);
        if let Some(participant) = guest {
            self.guests.remove(&participant);
            self.events.push(HostEvent::Disconnected { participant });
        }
    }

    /// Once the state is stored, dial the services that were due at the start of
    /// this write. A failed write is retried once a second.
    fn store_and_connect(&mut self) -> bool {
        let result = if let Some(writing) = &self.writing {
            match writing.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    Err(std::io::Error::other("The write ended without a result."))
                }
            }
        } else if self.failed == Some(self.now) {
            return false;
        } else {
            for line in self.lines.values_mut() {
                line.checking = line.due(self.now);
            }
            match (self.store)(self.host.state()) {
                Stored::Now(result) => result,
                Stored::Later(writing) => {
                    self.writing = Some(writing);
                    return false;
                }
            }
        };
        self.writing = None;
        match result {
            Ok(()) => {
                self.failed = None;
                for line in self.lines.values_mut() {
                    if std::mem::take(&mut line.checking) {
                        line.socket = Some(Socket::new(&self.network, &line.address));
                    }
                }
                true
            }
            Err(error) => {
                if self.failed.replace(self.now).is_none() {
                    self.events.push(HostEvent::NotStored(error));
                }
                false
            }
        }
    }

    fn act(&mut self, step: HostStep) {
        let event = match step {
            // `pump` did it.
            HostStep::Store => return,
            HostStep::Service(via, message) => {
                let line = self.lines.get(&via);
                if let Some(socket) = line.and_then(|line| line.socket.as_ref()) {
                    socket.send(message);
                }
                return;
            }
            HostStep::Allow(_) => unreachable!("pump checks the admission"),
            HostStep::Reject(via, link, data) => {
                self.act(HostStep::Service(via, ToService::Pass { link, data }));
                self.act(HostStep::Service(via, ToService::Leave { link }));
                return;
            }
            HostStep::SendAnswer(caller, answer) => {
                for step in self.host.dispatch_answer(caller, answer) {
                    self.act(step);
                }
                return;
            }
            HostStep::MakeAnswer(caller, offer) => {
                let ice = Ice {
                    stun: self.lines.values().find_map(|line| line.stun.clone()),
                    relay: self.relay.clone(),
                };
                let connection = Connection::answer(&self.network, ice, offer);
                // Natively the other side has to wait anyway.
                #[cfg(target_arch = "wasm32")]
                connection.set_stranger(true);
                self.connections.insert(
                    caller,
                    Guest {
                        connection,
                        open: false,
                    },
                );
                return;
            }
            HostStep::Control(caller, message) => {
                self.tell(caller, &message);
                return;
            }
            HostStep::Close(caller) => {
                self.close(caller);
                return;
            }
            HostStep::Asks {
                caller,
                code,
                person,
            } => HostEvent::Asks {
                caller,
                code,
                person,
            },
            HostStep::Withdrawn(caller) => HostEvent::Withdrawn(caller),
            HostStep::Returned {
                caller,
                participant,
                name,
            } => {
                // It may have left again in the same moment.
                if !self.connections.contains_key(&caller) {
                    return;
                }
                #[cfg(target_arch = "wasm32")]
                self.connections[&caller].connection.set_stranger(false);
                self.guests.insert(participant, caller);
                HostEvent::Connected { participant, name }
            }
            HostStep::CodeChanged => HostEvent::CodeChanged,
            HostStep::CodeClosed => HostEvent::CodeClosed,
            HostStep::Elsewhere => unreachable!("a takeover stops the host at once"),
        };
        self.events.push(event);
    }
}
