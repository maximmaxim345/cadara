//! A host and its guests around a signaling service, all in memory.
#![allow(dead_code)]

use joining::{
    Caller, Code, Description, Guest, GuestStep, Host, HostId, HostState, HostStep, Name, Pass,
    Person, Refusal, Via, Way,
};
use signaling::{Action, Conn, FromService, Limits, Rooms, Sealed, ToService};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr};
use uuid::Uuid;

pub const NET: Via = Via(0);

pub fn name(text: &str) -> Name {
    Name::try_from(text.to_owned()).unwrap()
}

pub fn person(text: &str) -> Person {
    Person {
        user: Uuid::from_u128(text.bytes().fold(7, |id, b| id * 256 + u128::from(b))),
        name: name(text),
    }
}

/// The description of a connection of the device number `device`, as Chrome writes it in short.
pub fn sdp(device: u8) -> String {
    let print = vec![format!("{device:02X}"); 32].join(":");
    format!(
        "v=0\r\no=- {device} 2 IN IP4 127.0.0.1\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n\
         a=ice-ufrag:abcd\r\na=fingerprint:sha-256 {print}\r\na=setup:actpass\r\n"
    )
}

pub fn description(device: u8) -> Description {
    Description(sdp(device))
}

/// Which device made `description`.
pub fn device(description: &Description) -> u8 {
    let line = description.0.lines().nth(1).unwrap();
    line.split(' ').nth(1).unwrap().parse().unwrap()
}

/// `sealed` with the bytes `change` made of it.
pub fn changed(sealed: &Sealed, change: impl FnOnce(&mut Vec<u8>)) -> Sealed {
    let base64 = data_encoding::BASE64URL_NOPAD;
    let mut bytes = base64.decode(sealed.as_str().as_bytes()).unwrap();
    change(&mut bytes);
    Sealed::try_from(base64.encode(&bytes)).unwrap()
}

/// The state of a host with another code than `state`, as somebody else would make it.
pub fn state_with(state: &HostState, room: &str, ending: &str) -> HostState {
    let mut json = serde_json::to_value(state).unwrap();
    json["code"]["room"] = room.into();
    json["code"]["ending"] = ending.into();
    serde_json::from_value(json).unwrap()
}

/// The code of `host`, with its last sign changed.
pub fn wrong_ending(host: &Host) -> Code {
    let mut text = host.code().unwrap().text();
    let last = text.pop().unwrap();
    text.push(if last == 'A' { 'B' } else { 'A' });
    Code::parse(&text).unwrap()
}

/// The device of a guest.
pub struct Visitor {
    way: Way,
    pub guest: Guest,
    pub number: u8,
    conn: Option<Conn>,
    /// The connection to the host.
    pub caller: Option<Caller>,
    /// What it did, but for the messages.
    pub steps: Vec<GuestStep>,
}

impl Visitor {
    pub fn refusal(&self) -> Option<Refusal> {
        match self.steps.last() {
            Some(GuestStep::Refused(why)) => Some(*why),
            _ => None,
        }
    }

    /// The request code on its screen.
    pub fn request(&self) -> Option<String> {
        self.steps.iter().find_map(|step| match step {
            GuestStep::ShowRequest { code, .. } => Some(code.text()),
            _ => None,
        })
    }

    /// What it got when it was admitted.
    pub fn pass(&self) -> Option<Pass> {
        self.steps.iter().find_map(|step| match step {
            GuestStep::Admitted { pass, .. } => Some(pass.clone()),
            _ => None,
        })
    }

    /// Who the host proved to be when it let the guest in last.
    pub fn host_id(&self) -> Option<HostId> {
        self.steps.iter().rev().find_map(|step| match step {
            GuestStep::Admitted { id, .. } | GuestStep::Welcome { id, .. } => id.clone(),
            _ => None,
        })
    }

    /// With what it comes back.
    pub fn way_back(&self) -> Way {
        Way::Pass(self.pass().expect("it was admitted"))
    }

    /// The room of its pass while it is in the session.
    pub fn inside(&self) -> Option<String> {
        let is_in = |step| {
            matches!(
                step,
                &GuestStep::Admitted { .. } | &GuestStep::Welcome { .. }
            )
        };
        let is_in = self.caller.is_some() && self.steps.last().is_some_and(is_in);
        let pass = match &self.way {
            Way::Pass(pass) | Way::Receipts(pass, _) => Some(pass.clone()),
            Way::Code(_) => self.pass(),
        };
        let pass = pass.filter(|_| is_in);
        pass.map(|pass| pass.room.as_str().to_owned())
    }
}

enum Message {
    Service(Conn, ToService),
    /// Over the connection of a caller, to the host or to its guest.
    ToHost(Caller, Vec<u8>),
    ToGuest(Caller, Vec<u8>),
    /// The host closed the connection.
    Closed(Caller),
}

type Meddler = Box<dyn FnMut(usize, &Sealed) -> Vec<Sealed>>;

pub struct World {
    pub rooms: Rooms,
    pub host: Host,
    /// The number of its device, and those of the guests follow.
    pub host_number: u8,
    host_conn: Option<Conn>,
    pub now: u64,
    pub guests: Vec<Visitor>,
    /// What the host did, but for the messages.
    pub steps: Vec<HostStep>,
    pub stored: HostState,
    /// Every step of both sides as a careless log would show it.
    pub log: String,
    queue: VecDeque<Message>,
    /// What the service makes of the `n`th message it passes on.
    pub meddler: Option<Meddler>,
    /// Whether the host says nothing of who it is, like one of an earlier build.
    pub is_older: bool,
    passed: usize,
}

impl World {
    pub fn new() -> Self {
        Self::of(Host::new(name("Robin"), 1_000_000))
    }

    pub fn of(host: Host) -> Self {
        let mut world = Self {
            rooms: Rooms::new(Limits::default()),
            stored: host.state().clone(),
            host,
            host_number: 0,
            host_conn: None,
            now: 1_000_000,
            guests: Vec::new(),
            steps: Vec::new(),
            log: String::new(),
            queue: VecDeque::new(),
            meddler: None,
            is_older: false,
            passed: 0,
        };
        world.go_online();
        world
    }

    /// How many rooms the host needs.
    pub fn rooms_of_host(&self) -> usize {
        let json = serde_json::to_value(self.host.state()).unwrap();
        let several = |name: &str| json[name].as_array().unwrap().len();
        several("known") + several("old") + usize::from(!json["code"].is_null())
    }

    const fn millis(&self) -> u64 {
        self.now * 1000
    }

    /// The host connects to the service.
    pub fn go_online(&mut self) {
        let address = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let conn = self.rooms.connect(address, self.millis()).unwrap();
        self.host_conn = Some(conn);
        self.greet(conn);
        self.run();
    }

    pub fn go_offline(&mut self) {
        let conn = self.host_conn.take().unwrap();
        let steps = self.host.service_lost(NET);
        self.host_does(steps);
        let actions = self.rooms.disconnect(conn, self.millis());
        self.act(actions);
        self.run();
    }

    /// The host's app ends and starts again with what it stored.
    pub fn restart_host(&mut self) {
        self.go_offline();
        for i in 0..self.guests.len() {
            self.hang_up(i);
        }
        self.host = Host::with(self.stored.clone(), name("Robin"), self.now);
        self.go_online();
    }

    fn greet(&mut self, conn: Conn) {
        let hello = FromService::Hello {
            protocol: signaling::PROTOCOL,
            stun: None,
        };
        self.act(vec![Action::Send(conn, hello)]);
    }

    /// A guest that comes on `way`, up to where it waits for somebody. Returns its number.
    pub fn visit(&mut self, way: Way, who: &str) -> usize {
        self.visit_as(way, person(who))
    }

    pub fn visit_as(&mut self, way: Way, who: Person) -> usize {
        let i = self.start(way, who);
        self.run();
        i
    }

    /// A guest whose messages are not delivered yet.
    pub fn start(&mut self, way: Way, who: Person) -> usize {
        let number = self.host_number + 1 + u8::try_from(self.guests.len()).unwrap();
        let address = IpAddr::V4(Ipv4Addr::new(10, 0, 0, number));
        let conn = self.rooms.connect(address, self.millis()).unwrap();
        self.guests.push(Visitor {
            guest: Guest::new(way.clone(), who),
            way,
            number,
            conn: Some(conn),
            caller: None,
            steps: Vec::new(),
        });
        self.greet(conn);
        self.guests.len() - 1
    }

    pub fn code(&self) -> Way {
        Way::Code(self.host.code().unwrap().clone())
    }

    /// The caller, code and name of every request the host saw.
    pub fn requests(&self) -> Vec<(Caller, String, String)> {
        let asks = |step: &HostStep| match step {
            HostStep::Asks {
                caller,
                code,
                person,
            } => Some((*caller, code.text(), person.name.as_str().to_owned())),
            _ => None,
        };
        self.steps.iter().filter_map(asks).collect()
    }

    /// The host lets the last guest that asked in, as `participant`.
    pub fn admit_last(&mut self, participant: u128) {
        let (caller, ..) = self.requests().pop().expect("somebody asks");
        let steps = self
            .host
            .admit(caller, Uuid::from_u128(participant), name("Workshop"))
            .unwrap();
        self.host_does(steps);
        self.run();
    }

    /// Does `what` with the host, and what follows from it.
    pub fn host(&mut self, what: impl FnOnce(&mut Host) -> Vec<HostStep>) {
        let steps = what(&mut self.host);
        self.host_does(steps);
        self.run();
    }

    pub fn wait(&mut self, seconds: u64) {
        self.now += seconds;
        let now = self.now;
        self.host(|host| host.tick(now));
        let actions = self.rooms.tick(self.millis());
        self.act(actions);
        self.run();
    }

    /// The guest loses its connections.
    pub fn hang_up(&mut self, i: usize) {
        if let Some(conn) = self.guests[i].conn.take() {
            let actions = self.rooms.disconnect(conn, self.millis());
            self.act(actions);
        }
        let steps = self.guests[i].guest.disconnected();
        self.guest_does(i, steps);
        if let Some(caller) = self.guests[i].caller.take() {
            let steps = self.host.disconnected(caller);
            self.host_does(steps);
        }
        self.run();
    }

    /// The guest sends the host `message`.
    pub fn say_to_host(&mut self, i: usize, message: &[u8]) {
        let caller = self.guests[i].caller.expect("it is connected");
        self.queue
            .push_back(Message::ToHost(caller, message.to_vec()));
        self.run();
    }

    /// Delivers messages until nobody has one left.
    pub fn run(&mut self) {
        while let Some(message) = self.queue.pop_front() {
            self.deliver(message);
        }
    }

    /// Delivers one message.
    pub fn step(&mut self) -> bool {
        let message = self.queue.pop_front();
        message.map(|message| self.deliver(message)).is_some()
    }

    fn deliver(&mut self, message: Message) {
        match message {
            Message::Service(conn, message) => {
                let known = Some(conn) == self.host_conn
                    || self.guests.iter().any(|guest| guest.conn == Some(conn));
                if known {
                    let actions = self.rooms.receive(conn, &message.to_json(), self.millis());
                    self.act(actions);
                }
            }
            Message::ToHost(caller, bytes) => {
                let steps = self.host.control(caller, &bytes);
                self.host_does(steps);
            }
            Message::ToGuest(caller, bytes) => {
                let mut guests = self.guests.iter();
                if let Some(i) = guests.position(|guest| guest.caller == Some(caller)) {
                    let steps = self.guests[i].guest.control(&bytes);
                    self.guest_does(i, steps);
                }
            }
            Message::Closed(caller) => {
                let mut guests = self.guests.iter();
                if let Some(i) = guests.position(|guest| guest.caller == Some(caller)) {
                    self.guests[i].caller = None;
                    let steps = self.guests[i].guest.disconnected();
                    self.guest_does(i, steps);
                }
            }
        }
    }

    fn act(&mut self, actions: Vec<Action>) {
        for action in actions {
            let Action::Send(conn, message) = action else {
                panic!("the service threw somebody out");
            };
            // As it arrives after a network.
            let message = FromService::parse(&message.to_json()).unwrap();
            let messages = match message {
                FromService::Pass { link, data } if self.meddler.is_some() => {
                    let meddler = self.meddler.as_mut().unwrap();
                    let copies = meddler(self.passed, &data);
                    self.passed += 1;
                    let pass = |data| FromService::Pass { link, data };
                    copies.into_iter().map(pass).collect()
                }
                message => vec![message],
            };
            for message in messages {
                if Some(conn) == self.host_conn {
                    let steps = self.host.service(NET, message);
                    self.host_does(steps);
                } else if let Some(i) = self.guests.iter().position(|g| g.conn == Some(conn)) {
                    let steps = self.guests[i].guest.service(message);
                    self.guest_does(i, steps);
                }
            }
        }
    }

    pub fn host_does(&mut self, steps: Vec<HostStep>) {
        for step in steps {
            self.log += &format!("{step:?}\n");
            match step {
                HostStep::Store => {
                    let text = serde_json::to_string(self.host.state()).unwrap();
                    self.stored = serde_json::from_str(&text).unwrap();
                    assert_eq!(&self.stored, self.host.state());
                }
                HostStep::Service(_, message) => {
                    if let Some(conn) = self.host_conn {
                        self.queue.push_back(Message::Service(conn, message));
                    }
                }
                HostStep::Allow(caller) => {
                    let steps = self.host.stored(caller);
                    self.host_does(steps);
                }
                HostStep::Reject(via, link, data) => {
                    self.host_does(vec![
                        HostStep::Service(via, ToService::Pass { link, data }),
                        HostStep::Service(via, ToService::Leave { link }),
                    ]);
                }
                HostStep::SendAnswer(caller, answer) => {
                    let steps = self.host.dispatch_answer(caller, answer);
                    self.host_does(steps);
                }
                HostStep::MakeAnswer(caller, offer) => {
                    let number = device(&offer);
                    let guest = self.guests.iter_mut().find(|guest| guest.number == number);
                    guest.unwrap().caller = Some(caller);
                    let steps = self.host.answered(caller, description(self.host_number));
                    self.host_does(steps);
                }
                HostStep::Control(caller, message) => {
                    let mut message = message.as_bytes().to_vec();
                    if self.is_older {
                        let mut json: serde_json::Value = serde_json::from_slice(&message).unwrap();
                        let told = json.as_object_mut().unwrap().values_mut().next().unwrap();
                        assert!(told.as_object_mut().unwrap().remove("identity").is_some());
                        message = serde_json::to_vec(&json).unwrap();
                    }
                    self.queue.push_back(Message::ToGuest(caller, message));
                }
                HostStep::Close(caller) => self.queue.push_back(Message::Closed(caller)),
                step => self.steps.push(step),
            }
        }
    }

    fn guest_does(&mut self, i: usize, steps: Vec<GuestStep>) {
        for step in steps {
            self.log += &format!("{step:?}\n");
            match step {
                GuestStep::Service(message)
                | GuestStep::Confirm(message)
                | GuestStep::Identify(message) => {
                    if let Some(conn) = self.guests[i].conn {
                        self.queue.push_back(Message::Service(conn, message));
                    }
                }
                GuestStep::MakeOffer => {
                    let offer = description(self.guests[i].number);
                    let steps = self.guests[i].guest.offered(offer);
                    self.guest_does(i, steps);
                }
                GuestStep::Connect(answer) => {
                    assert_eq!(answer, description(self.host_number));
                    let caller = self.guests[i].caller.expect("the host answered it");
                    let steps = self.host.connected(caller);
                    self.host_does(steps);
                    let steps = self.guests[i].guest.connected();
                    self.guest_does(i, steps);
                }
                GuestStep::Control(message) => {
                    let caller = self.guests[i].caller.expect("it is connected");
                    let message = message.as_bytes().to_vec();
                    self.queue.push_back(Message::ToHost(caller, message));
                }
                step => self.guests[i].steps.push(step),
            }
        }
    }
}
