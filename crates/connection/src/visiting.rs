//! A guest on its way to a host.

use crate::{
    Connection, ConnectionEvent, Found, Ice, Network, Relay, Search, ServiceAddress, Socket,
    AT_ONCE,
};
use joining::proof::RequestCode;
use joining::{Guest, GuestStep, HostId, Name, Pass, Person, Receipt, Refusal, Way, MOST_HOSTS};
use signaling::FromService;
use std::collections::VecDeque;
use sync::Disconnected;

/// Seconds to look around on the local network before nobody there counts as an answer.
const LOOKING: u64 = 4;
/// Seconds a host or service may take until the host proved itself.
const PROVING: u64 = 30;
/// Hosts on the local network that may take their time to answer at once. One device can announce
/// many that never do.
const CALLED_AT_ONCE: usize = 4;

/// Why a guest is not in the session. When several hosts were asked, what tells most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotJoined {
    /// The signaling service can't be reached, and nobody was found on the local network.
    NoService,
    /// Host and guest know of each other, but no connection between them works. Without a relay on
    /// either side, one may help.
    NoWay {
        /// The guest found the host on the local network, not over the internet.
        nearby: bool,
    },
    /// The two sides ended it, before or after the guest was in.
    Refused(Refusal),
}

impl NotJoined {
    /// How much it tells of the host the guest looks for. Others on the local network answer too.
    const fn weight(self) -> u8 {
        match self {
            Self::Refused(Refusal::Absent) => 0,
            Self::NoService => 1,
            Self::Refused(Refusal::Lost) => 2,
            Self::Refused(Refusal::OtherIsOlder | Refusal::Update) => 3,
            // From here on the app may not try a code again on its own.
            Self::Refused(Refusal::Broken) => 4,
            Self::NoWay { .. } => 5,
            Self::Refused(Refusal::Busy) => 6,
            Self::Refused(Refusal::Wrong) => 7,
            // Only the host the guest looks for says these.
            Self::Refused(
                Refusal::Ended | Refusal::Declined | Refusal::Removed | Refusal::Elsewhere,
            ) => 8,
        }
    }
}

/// What the user of a guest has to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuestEvent {
    /// The request is with the host's user, who sees `code` beside it.
    Waiting { code: RequestCode, host: Name },
    /// The host let the guest in. The caller stores the pass and comes back with it from now on.
    /// `id` tells who the host is, and is missing for one of an earlier build.
    Admitted {
        pass: Pass,
        project: Name,
        id: Option<HostId>,
    },
    /// The guest is back in the session, which they were let into as `name`. A host of an earlier
    /// build does not say it.
    Welcome {
        host: Name,
        id: Option<HostId>,
        name: Option<Name>,
    },
    /// The answer to an inquiry after removal. Nothing comes after this.
    Receipts(Vec<Receipt>),
    /// It is over. Nothing comes after this.
    Ended(NotJoined),
}

/// One try to join a session, and the connection when it works. It asks everybody who may be the
/// host at once and stays with the first who proves it.
pub struct Visiting {
    network: Network,
    relay: Option<Relay>,
    way: Way,
    me: Person,
    search: Option<Search>,
    /// Hosts it found and did not call yet.
    waiting: VecDeque<Found>,
    calls: Vec<Call>,
    /// Whether the one call that is left is with the host.
    found: bool,
    /// Confirmations left for nearby hosts. Keep one for the service on the internet.
    remaining: usize,
    started: Option<u64>,
    why: NotJoined,
    other_version: Option<Refusal>,
    over: bool,
}

impl Visiting {
    /// Goes to the session `way` leads to, over the service at `address` and to the hosts that
    /// `search` finds.
    #[must_use]
    pub fn new(
        network: Network,
        address: Option<ServiceAddress>,
        search: Option<Search>,
        relay: Option<Relay>,
        way: Way,
        me: Person,
    ) -> Self {
        // Each sealed confirmation lets a false host guess the ending of a code once.
        let most = match way {
            Way::Code(_) => MOST_HOSTS - usize::from(address.is_some()),
            Way::Pass(_) | Way::Receipts(..) => usize::MAX,
        };
        let mut visiting = Self {
            network,
            relay,
            way,
            me,
            search,
            waiting: VecDeque::new(),
            calls: Vec::new(),
            found: false,
            remaining: most,
            started: None,
            why: NotJoined::Refused(Refusal::Absent),
            other_version: None,
            over: false,
        };
        if let Some(address) = address {
            let (way, me) = (visiting.way.clone(), visiting.me.clone());
            let guest = Guest::new(way, me);
            let socket = Socket::new(&visiting.network, &address);
            visiting.call(guest, socket, address, false);
        }
        visiting
    }

    fn call(&mut self, guest: Guest, socket: Socket, address: ServiceAddress, nearby: bool) {
        self.calls.push(Call {
            guest,
            address,
            stun: None,
            socket: Some(socket),
            since: None,
            stage: Stage::Calling,
            nearby,
            connection: None,
            ended: None,
        });
    }

    /// Changes the relay for any connection not started yet, including
    /// a request already waiting for the host to approve it.
    pub fn use_relay(&mut self, relay: Option<&Relay>) {
        if self.relay.as_ref() != relay {
            self.relay = relay.cloned();
        }
    }

    /// Calls the hosts nearby, a few at a time.
    fn call_found(&mut self) {
        while let Some(found) = self.search.as_mut().and_then(Search::found) {
            self.waiting.push_back(found);
        }
        let calling = |call: &&Call| call.nearby && call.stage == Stage::Calling;
        let calling = self.calls.iter().filter(calling).count();
        for _ in calling..CALLED_AT_ONCE {
            let Some(Found { name, addresses }) = self.waiting.pop_front() else {
                return;
            };
            let guest = Guest::nearby(&name, self.way.clone(), self.me.clone());
            let socket = Socket::nearby(&self.network, &addresses);
            if let Some(address) = addresses.into_iter().next() {
                self.call(guest, socket, address, true);
            }
        }
    }

    /// What another app on the local network said that has another version than this one, once it is
    /// over: whether this one has to [`Refusal::Update`] or [`Refusal::OtherIsOlder`]. It may be
    /// the host or anybody else.
    #[must_use]
    pub const fn other_version(&self) -> Option<Refusal> {
        self.other_version
    }

    /// The connection to the host, from `Admitted` or `Welcome` on.
    pub fn connection(&mut self) -> Option<&mut Connection> {
        let call = self.calls.first_mut().filter(|_| self.found)?;
        call.connection.as_mut().filter(|_| call.stage == Stage::In)
    }

    /// Does what there is to do, `now` in seconds since 1970. Never waits.
    pub fn pump(&mut self, now: u64) -> Vec<GuestEvent> {
        let mut events = Vec::new();
        if self.over {
            return events;
        }
        let started = *self.started.get_or_insert(now);
        self.call_found();
        let mut next = 0;
        while let Some(call) = self.calls.get_mut(next) {
            call.pump(
                now,
                &self.network,
                self.relay.as_ref(),
                &mut self.remaining,
                &mut events,
            );
            if matches!(events.last(), Some(GuestEvent::Receipts(_))) {
                self.over = true;
                self.calls.clear();
                self.search = None;
                return events;
            }
            if let Some(why) = call.ended {
                let is_final = call.is_final(why);
                let other_version = call.other_version(why);
                self.calls.remove(next);
                if other_version.is_some() {
                    self.other_version = other_version;
                    continue;
                }
                if self.found || is_final || why.weight() > self.why.weight() {
                    self.why = why;
                }
                if is_final {
                    self.calls.clear();
                    self.waiting.clear();
                    self.search = None;
                }
                continue;
            }
            if call.stage >= Stage::Proven && !self.found {
                self.found = true;
                self.search = None;
                self.waiting.clear();
                self.calls.swap(0, next);
                self.calls.truncate(1);
                break;
            }
            next += 1;
        }
        let looks = self.search.is_some() && now.abs_diff(started) < LOOKING;
        if self.calls.is_empty() && self.waiting.is_empty() && !looks {
            self.over = true;
            self.search = None;
            events.push(GuestEvent::Ended(self.why));
        }
        events
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Calling,
    /// The service answered.
    Greeted,
    Confirmed,
    /// The host proved that it knows the code or the pass.
    Proven,
    Waiting,
    Offering,
    Open,
    /// The host let it in.
    In,
}

/// The way over one service, until its host turned out to be the right one and from then on.
struct Call {
    guest: Guest,
    address: ServiceAddress,
    stun: Option<String>,
    socket: Option<Socket>,
    since: Option<u64>,
    stage: Stage,
    /// Whether it was found on the local network.
    nearby: bool,
    connection: Option<Connection>,
    ended: Option<NotJoined>,
}

impl Call {
    /// Once the identity went to one host, even a loss in the same pump ends this attempt.
    /// Before then only an authenticated refusal is final.
    fn is_final(&self, why: NotJoined) -> bool {
        let said = matches!(
            why,
            NotJoined::Refused(Refusal::Ended | Refusal::Removed | Refusal::Busy)
        );
        self.stage >= Stage::Proven || (self.stage >= Stage::Confirmed && said)
    }

    /// The other version a host nearby told before it proved anything, which says nothing about the
    /// host the guest looks for.
    fn other_version(&self, why: NotJoined) -> Option<Refusal> {
        match why {
            NotJoined::Refused(why @ (Refusal::Update | Refusal::OtherIsOlder)) => {
                (self.nearby && self.stage < Stage::Confirmed).then_some(why)
            }
            _ => None,
        }
    }

    fn pump(
        &mut self,
        now: u64,
        network: &Network,
        relay: Option<&Relay>,
        remaining: &mut usize,
        events: &mut Vec<GuestEvent>,
    ) {
        let since = *self.since.get_or_insert(now);
        // Keep the 30 second proof deadline. A person comparing codes can use the rest
        // of the service's two minute link lifetime.
        let limit = if self.stage >= Stage::Waiting {
            crate::limits::ANSWERING.as_secs()
        } else {
            PROVING
        };
        let late = now.abs_diff(since) >= limit;
        let mut left = AT_ONCE;
        while let Some(socket) = &mut self.socket {
            if left == 0 {
                network.wake();
                break;
            }
            left -= 1;
            let message = if late {
                Err(Disconnected)
            } else {
                socket.receive()
            };
            let steps = match message {
                Ok(None) => break,
                Ok(Some(message)) => {
                    if let FromService::Hello { stun, .. } = message {
                        self.stage = self.stage.max(Stage::Greeted);
                        self.stun = stun.map(|port| self.address.stun(port));
                    }
                    self.guest.service(message)
                }
                Err(Disconnected) => {
                    self.socket = None;
                    if self.stage == Stage::Calling {
                        // One nearby that is gone again tells nothing of the service on the internet.
                        self.ended = Some(if self.nearby {
                            NotJoined::Refused(Refusal::Absent)
                        } else {
                            NotJoined::NoService
                        });
                        return;
                    }
                    self.guest.service_lost()
                }
            };
            for step in steps {
                self.act(step, network, relay, remaining, events);
            }
        }
        loop {
            let is_in = self.stage == Stage::In;
            let connection = self.connection.as_mut();
            let Some(event) = connection.and_then(|own| own.next_event(is_in)) else {
                break;
            };
            let steps = match event {
                ConnectionEvent::Described(own) => self.guest.offered(own),
                ConnectionEvent::Open => {
                    self.stage = Stage::Open;
                    self.guest.connected()
                }
                ConnectionEvent::Control(message) => self.guest.control(&message),
                ConnectionEvent::Closed => {
                    self.connection = None;
                    let steps = self.guest.disconnected();
                    if self.stage < Stage::Open && !steps.is_empty() {
                        self.ended = Some(NotJoined::NoWay {
                            nearby: self.nearby,
                        });
                        return;
                    }
                    steps
                }
            };
            for step in steps {
                self.act(step, network, relay, remaining, events);
            }
        }
    }

    fn act(
        &mut self,
        step: GuestStep,
        network: &Network,
        relay: Option<&Relay>,
        remaining: &mut usize,
        events: &mut Vec<GuestEvent>,
    ) {
        let event = match step {
            GuestStep::Confirm(message) => {
                if self.nearby {
                    if *remaining == 0 {
                        self.socket = None;
                        self.ended = Some(NotJoined::Refused(Refusal::Broken));
                        return;
                    }
                    *remaining -= 1;
                }
                self.stage = Stage::Confirmed;
                if let Some(socket) = &self.socket {
                    socket.send(message);
                }
                return;
            }
            GuestStep::Identify(message) => {
                self.stage = Stage::Proven;
                if let Some(socket) = &self.socket {
                    socket.send(message);
                }
                return;
            }
            GuestStep::Service(message) => {
                if let Some(socket) = &self.socket {
                    socket.send(message);
                }
                return;
            }
            GuestStep::MakeOffer => {
                self.stage = Stage::Offering;
                let ice = Ice {
                    stun: self.stun.take(),
                    relay: relay.cloned(),
                };
                self.connection = Some(Connection::offer(network, ice));
                return;
            }
            GuestStep::Connect(answer) => {
                self.socket = None;
                if let Some(connection) = &mut self.connection {
                    connection.accept(answer);
                }
                return;
            }
            GuestStep::Control(message) => {
                if let Some(connection) = &self.connection {
                    connection.send_control(&message);
                }
                return;
            }
            GuestStep::ShowRequest { code, host } => {
                self.stage = Stage::Waiting;
                GuestEvent::Waiting { code, host }
            }
            GuestStep::Admitted { pass, project, id } => {
                self.stage = Stage::In;
                GuestEvent::Admitted { pass, project, id }
            }
            GuestStep::Welcome { host, id, name } => {
                self.stage = Stage::In;
                GuestEvent::Welcome { host, id, name }
            }
            GuestStep::Receipts(receipts) => {
                self.socket = None;
                GuestEvent::Receipts(receipts)
            }
            GuestStep::Refused(why) => {
                self.socket = None;
                self.connection = None;
                self.ended = Some(NotJoined::Refused(why));
                return;
            }
        };
        events.push(event);
    }
}
