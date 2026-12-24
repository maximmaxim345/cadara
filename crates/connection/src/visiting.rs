//! A guest on its way to a host.

use crate::{Connection, ConnectionEvent, Ice, Network, Relay, ServiceAddress, Socket, AT_ONCE};
use joining::proof::RequestCode;
use joining::{Guest, GuestStep, Name, Pass, Person, Refusal, Way};
use signaling::FromService;

/// Why a guest is not in the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotJoined {
    /// The signaling service can't be reached.
    NoService,
    /// Host and guest know of each other, but no connection between them works. Without a relay on
    /// either side, one may help.
    NoWay,
    /// The two sides ended it, before or after the guest was in.
    Refused(Refusal),
}

/// What the user of a guest has to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuestEvent {
    /// The request is with the host's user, who sees `code` beside it.
    Waiting { code: RequestCode, host: Name },
    /// The host let the guest in. The caller stores the pass and comes back with it from now on.
    Admitted(Pass),
    /// The guest is back in the session.
    Welcome { host: Name },
    /// It is over. Nothing comes after this.
    Ended(NotJoined),
}

/// One try to join a session, and the connection when it works.
pub struct Visiting {
    guest: Guest,
    network: Network,
    address: ServiceAddress,
    ice: Ice,
    socket: Option<Socket>,
    greeted: bool,
    connection: Option<Connection>,
    opened: bool,
    /// Whether the host let it in.
    is_in: bool,
}

impl Visiting {
    /// Goes to the session `way` leads to, over the service at `address`.
    #[must_use]
    pub fn new(
        network: Network,
        address: ServiceAddress,
        relay: Option<Relay>,
        way: Way,
        me: Person,
    ) -> Self {
        Self {
            guest: Guest::new(way, me),
            socket: Some(Socket::new(&network, &address)),
            network,
            address,
            ice: Ice { stun: None, relay },
            greeted: false,
            connection: None,
            opened: false,
            is_in: false,
        }
    }

    /// The connection to the host, from `Admitted` or `Welcome` on.
    pub fn connection(&mut self) -> Option<&mut Connection> {
        self.connection.as_mut().filter(|_| self.is_in)
    }

    /// Does what there is to do. Never waits.
    pub fn pump(&mut self) -> Vec<GuestEvent> {
        let mut events = Vec::new();
        let mut left = AT_ONCE;
        while let Some(socket) = &mut self.socket {
            if left == 0 {
                self.network.wake();
                break;
            }
            left -= 1;
            let steps = match socket.receive() {
                Ok(None) => break,
                Ok(Some(message)) => {
                    if let FromService::Hello { stun, .. } = message {
                        self.greeted = true;
                        self.ice.stun = stun.map(|port| self.address.stun(port));
                    }
                    self.guest.service(message)
                }
                Err(_) => {
                    self.socket = None;
                    let steps = self.guest.service_lost();
                    if !self.greeted {
                        events.push(GuestEvent::Ended(NotJoined::NoService));
                        return events;
                    }
                    steps
                }
            };
            self.act(steps, &mut events);
        }
        loop {
            let connection = self.connection.as_mut();
            let Some(event) = connection.and_then(|own| own.next_event(self.is_in)) else {
                break;
            };
            let steps = match event {
                ConnectionEvent::Described(own) => self.guest.offered(own),
                ConnectionEvent::Open => {
                    self.opened = true;
                    self.guest.connected()
                }
                ConnectionEvent::Control(message) => self.guest.control(&message),
                ConnectionEvent::Closed => {
                    self.connection = None;
                    let steps = self.guest.disconnected();
                    if !self.opened && !steps.is_empty() {
                        events.push(GuestEvent::Ended(NotJoined::NoWay));
                        return events;
                    }
                    steps
                }
            };
            self.act(steps, &mut events);
        }
        events
    }

    fn act(&mut self, steps: Vec<GuestStep>, events: &mut Vec<GuestEvent>) {
        for step in steps {
            let event = match step {
                GuestStep::Service(message) => {
                    if let Some(socket) = &self.socket {
                        socket.send(message);
                    }
                    continue;
                }
                GuestStep::MakeOffer => {
                    let ice = self.ice.clone();
                    self.connection = Some(Connection::offer(&self.network, ice));
                    continue;
                }
                GuestStep::Connect(answer) => {
                    self.socket = None;
                    if let Some(connection) = &mut self.connection {
                        connection.accept(answer);
                    }
                    continue;
                }
                GuestStep::Control(message) => {
                    if let Some(connection) = &self.connection {
                        connection.send_control(&message);
                    }
                    continue;
                }
                GuestStep::ShowRequest { code, host } => GuestEvent::Waiting { code, host },
                GuestStep::Admitted(pass) => {
                    self.is_in = true;
                    GuestEvent::Admitted(pass)
                }
                GuestStep::Welcome { host } => {
                    self.is_in = true;
                    GuestEvent::Welcome { host }
                }
                GuestStep::Refused(why) => {
                    self.socket = None;
                    self.connection = None;
                    GuestEvent::Ended(NotJoined::Refused(why))
                }
            };
            events.push(event);
        }
    }
}
