//! What a host does for all who come: the code, requests, those admitted before, and the end.

use crate::code::{Code, Pass};
use crate::control::{
    self, Control, Description, Name, Person, Reply, ToGuest, ToHost, MAX_CONTROL,
};
use crate::proof::{self, Certificates, HostProof, RequestCode, RequestProof, VERSION};
use serde::{Deserialize, Serialize};
use signaling::{Claim, FromService, Limits, LinkId, Room, Sealed, ToService, PROTOCOL};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

/// Tries with a wrong ending after which a code is closed.
pub const MOST_WRONG: u32 = 20;

/// Seconds a host tells those who come that a code was replaced or a session ended, 30 days.
pub const ENDED_FOR: u64 = 30 * 24 * 60 * 60;

/// Guests that connect or wait for the host's user with the code at the same time.
const MOST_ASKING: usize = 8;

/// Guests in an exchange over a service. A service introduces 8 in each room.
const MOST_PROVING: usize = 64;

/// Seconds from the first message of a guest to its request.
const HASTE: u64 = 120;

/// Replaced codes that are still answered.
const MOST_OLD_CODES: usize = 20;

/// Times a code is changed on one connection to a service because another host has its room.
const MOST_CHANGES: u32 = 5;

/// Seconds after which a host asks again for the rooms it did not get.
const OPEN_AGAIN: u64 = 60;

/// One of the services a host waits at: the one from the settings, and its own for the local
/// network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Via(pub u8);

/// One attempt of a guest, from its first message to the end of its connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Caller(u64);

/// A guest that was admitted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    participant: Uuid,
    user: Uuid,
    pass: Pass,
    /// Since the session ended, until when it is told so.
    #[serde(default)]
    ended: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct OldCode {
    code: Code,
    until: u64,
    /// Tries with a wrong ending, also from when it was valid.
    #[serde(default)]
    wrong: u32,
}

/// What a host keeps, beside the project and never with it: whoever reads it can come back as any
/// of its guests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostState {
    /// Whether the session runs, also without a code.
    running: bool,
    claim: Claim,
    code: Option<Code>,
    /// Tries with a wrong ending of `code`.
    wrong: u32,
    known: Vec<Known>,
    old: Vec<OldCode>,
}

/// What the caller does next, in this order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostStep {
    /// Stores [`Host::state`] before it does the steps after this one.
    Store,
    Service(Via, ToService),
    /// Makes a connection from the guest's description, calls [`Host::answered`] with its own, and
    /// [`Host::connected`] once it is open.
    MakeAnswer(Caller, Description),
    /// Sends a message on the control channel.
    Control(Caller, Control),
    /// Asks the host's user, who calls [`Host::admit`] or [`Host::decline`].
    Asks {
        caller: Caller,
        code: RequestCode,
        person: Person,
    },
    /// A guest that asked is gone.
    Withdrawn(Caller),
    /// A guest that was admitted before is back, under the name it has now. That is also one after
    /// [`Host::remove`], to learn what became of its work, so the caller checks its access.
    Returned {
        caller: Caller,
        participant: Uuid,
        name: Name,
    },
    /// Closes the connection of `caller` once all messages to it are sent.
    Close(Caller),
    /// [`Host::code`] is another one, since somebody else uses the first half of the old one.
    CodeChanged,
    /// The code was closed after [`MOST_WRONG`] tries with a wrong ending.
    CodeClosed,
    /// Another window of the same project answers the guests now. The caller drops this host and its
    /// connections, until its user wants the session here again.
    Elsewhere,
}

/// Why a guest was not admitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotAdmitted {
    #[error("The guest no longer asks.")]
    Gone,
    #[error("There is already a guest with this id.")]
    Known,
}

/// With what a guest came.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Who {
    Code(Code),
    Known(Uuid),
}

enum Stage {
    /// Introduced by a service.
    New(Via, LinkId),
    Proving(Via, LinkId, proof::FromGuest),
    /// Waits for the description of this side.
    Answering(Via, LinkId, proof::ToGuest, Description),
    /// The connection is not open yet, or a guest that comes back did not say so yet.
    Connecting(Certificates),
    /// Bound to its nonce, waits for the request.
    Committed(RequestProof, Certificates),
    Asking(Person),
    In(Uuid),
}

struct Call {
    who: Who,
    since: u64,
    stage: Stage,
}

impl Call {
    const fn link(&self) -> Option<(Via, LinkId)> {
        match self.stage {
            Stage::New(via, link)
            | Stage::Proving(via, link, _)
            | Stage::Answering(via, link, ..) => Some((via, link)),
            _ => None,
        }
    }

    const fn is_unproven(&self) -> bool {
        matches!(self.stage, Stage::New(..) | Stage::Proving(..))
    }

    /// Whether it proved that it knows the code and was not admitted yet.
    const fn asks(&self) -> bool {
        matches!(self.who, Who::Code(_))
            && !matches!(self.stage, Stage::In(_))
            && !self.is_unproven()
    }
}

/// A connection to a service.
#[derive(Default)]
struct Waiting {
    opened: HashSet<Room>,
    /// When the rooms were asked for the last time.
    asked: u64,
    /// How often the code changed since it is connected.
    changes: u32,
}

/// The host of a session. Its times are seconds since 1970, since it keeps some of them.
pub struct Host {
    state: HostState,
    name: Name,
    now: u64,
    next: u64,
    calls: BTreeMap<Caller, Call>,
    services: HashMap<Via, Waiting>,
    /// The names this host is announced as on the local network.
    places: HashMap<Via, String>,
}

impl Host {
    /// A session that starts now, with a new code. The caller stores [`Host::state`] first.
    #[must_use]
    pub fn new(name: Name, now: u64) -> Self {
        let state = HostState {
            running: true,
            claim: crate::random_name(),
            code: Some(Code::random()),
            wrong: 0,
            known: Vec::new(),
            old: Vec::new(),
        };
        Self::with(state, name, now)
    }

    /// The session of an earlier start of the app.
    #[must_use]
    pub fn with(state: HostState, name: Name, now: u64) -> Self {
        Self {
            state,
            name,
            now,
            next: 0,
            calls: BTreeMap::new(),
            services: HashMap::new(),
            places: HashMap::new(),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &HostState {
        &self.state
    }

    /// The code to pass on, if there is one.
    #[must_use]
    pub const fn code(&self) -> Option<&Code> {
        self.state.code.as_ref()
    }

    /// Whether the session runs. After its end the host still tells those who come.
    #[must_use]
    pub const fn runs(&self) -> bool {
        self.state.running
    }

    /// Whether `participant` can come back with its pass. After the end of the session nobody can.
    #[must_use]
    pub fn lets_back(&self, participant: Uuid) -> bool {
        let known = self.known(participant);
        known.is_some_and(|known| known.ended.is_none())
    }

    /// Calls the host `name` to who comes from now on.
    pub fn rename(&mut self, name: Name) {
        self.name = name;
    }

    /// Whether anybody may still come, so that it has to stay connected to its services.
    #[must_use]
    pub const fn is_needed(&self) -> bool {
        self.runs() || !self.state.known.is_empty() || !self.state.old.is_empty()
    }

    /// Says that `via` is the service of this device, which is announced as `place` on the local
    /// network, or with `None` that it is another one. The caller says so before it connects.
    pub fn set_place(&mut self, via: Via, place: Option<String>) {
        match place {
            Some(place) => self.places.insert(via, place),
            None => self.places.remove(&via),
        };
    }

    /// Where a guest with `pass` comes at `via`.
    fn room_of(&self, via: Via, pass: &Pass) -> Room {
        pass.room_at(self.places.get(&via).map(String::as_str))
    }

    /// The rooms this host waits in at `via`, as many as a service gives one host, the most important first.
    fn rooms(&self, via: Via) -> Vec<Room> {
        let HostState {
            code, known, old, ..
        } = &self.state;
        let known = |ended: bool| {
            let known = known
                .iter()
                .filter(move |known| known.ended.is_some() == ended);
            known.map(|known| self.room_of(via, &known.pass))
        };
        let code = code.iter().map(|code| code.room.clone());
        let old = old.iter().rev().map(|old| old.code.room.clone());
        code.chain(known(false))
            .chain(old)
            .chain(known(true))
            .take(Limits::default().rooms_per_host)
            .collect()
    }

    /// Opens the rooms every connected service does not have, and closes those no longer needed.
    fn sync_rooms(&mut self) -> Vec<HostStep> {
        let mut rooms: HashMap<_, _> = self.services.keys().map(|v| (*v, self.rooms(*v))).collect();
        let claim = &self.state.claim;
        let mut out = Vec::new();
        for (via, waiting) in &mut self.services {
            let rooms = rooms.remove(via).unwrap_or_default();
            waiting.asked = self.now;
            waiting.opened.retain(|room| {
                let needed = rooms.contains(room);
                if !needed {
                    let room = room.clone();
                    out.push(HostStep::Service(*via, ToService::Close { room }));
                }
                needed
            });
            let missing = rooms.iter().filter(|room| !waiting.opened.contains(*room));
            out.extend(missing.map(|room| {
                let (room, claim) = (room.clone(), claim.clone());
                HostStep::Service(*via, ToService::Open { room, claim })
            }));
        }
        out
    }

    /// Stores the state and brings the services up to it.
    fn changed(&mut self) -> Vec<HostStep> {
        let mut out = vec![HostStep::Store];
        out.extend(self.sync_rooms());
        out
    }

    /// Makes a new code, and lets the session run again if it ended. Those who come with the old
    /// one, or are on their way with it, are told that it is no longer valid. Requests the host's
    /// user already sees stay.
    pub fn new_code(&mut self) -> Vec<HostStep> {
        let old = self.state.code.clone().map(Who::Code);
        self.retire_code();
        self.state.running = true;
        self.take_new_code();
        let mut out = self.changed();
        let on_its_way = |call: &Call| {
            Some(&call.who) == old.as_ref()
                && !matches!(call.stage, Stage::Asking(_) | Stage::In(_))
        };
        out.extend(self.dismiss(on_its_way, &ToGuest::Ended));
        out
    }

    fn take_new_code(&mut self) {
        let old = &self.state.old;
        let free = |code: &Code| old.iter().all(|old| old.code.room != code.room);
        self.state.code = std::iter::repeat_with(Code::random).find(free);
        self.state.wrong = 0;
    }

    fn retire_code(&mut self) {
        if let Some(code) = self.state.code.take() {
            let until = self.now.saturating_add(ENDED_FOR);
            let wrong = self.state.wrong;
            self.state.old.push(OldCode { code, until, wrong });
            let more = self.state.old.len().saturating_sub(MOST_OLD_CODES);
            self.state.old.drain(..more);
        }
    }

    /// Ends the session for everyone.
    pub fn end(&mut self) -> Vec<HostStep> {
        self.retire_code();
        self.state.running = false;
        let until = self.now.saturating_add(ENDED_FOR);
        for known in &mut self.state.known {
            known.ended.get_or_insert(until);
        }
        let mut out = self.changed();
        out.extend(self.dismiss(|_| true, &ToGuest::Ended));
        out
    }

    /// Tells `those` why it is over and closes their connections.
    fn dismiss(&mut self, those: impl Fn(&Call) -> bool, why: &ToGuest) -> Vec<HostStep> {
        let mut out = Vec::new();
        for (caller, call) in std::mem::take(&mut self.calls) {
            // Who did not prove itself is told nothing yet, but once it did.
            if !those(&call) || call.is_unproven() {
                self.calls.insert(caller, call);
                continue;
            }
            match call.stage {
                Stage::Answering(via, link, seal, _) => {
                    out.push(HostStep::Close(caller));
                    out.extend(Self::pass_reply(via, link, seal, &Reply::Ended));
                    continue;
                }
                Stage::Asking(_) => out.push(HostStep::Withdrawn(caller)),
                _ => {}
            }
            out.extend(Self::farewell(caller, why));
        }
        out
    }

    fn farewell(caller: Caller, why: &ToGuest) -> [HostStep; 2] {
        let why = HostStep::Control(caller, control::say(why));
        [why, HostStep::Close(caller)]
    }

    fn known(&self, participant: Uuid) -> Option<&Known> {
        let mut known = self.state.known.iter();
        known.find(|known| known.participant == participant)
    }

    /// Lets the guest in as `participant`, who can come back as such from now on, and tells it the
    /// name of the `project`.
    ///
    /// # Errors
    /// Returns [`NotAdmitted`] when the guest is gone or `participant` is another guest.
    pub fn admit(
        &mut self,
        caller: Caller,
        participant: Uuid,
        project: Name,
    ) -> Result<Vec<HostStep>, NotAdmitted> {
        let is_known = self.known(participant).is_some();
        let call = self.calls.get_mut(&caller).ok_or(NotAdmitted::Gone)?;
        let Stage::Asking(person) = &call.stage else {
            return Err(NotAdmitted::Gone);
        };
        if is_known {
            return Err(NotAdmitted::Known);
        }
        let pass = Pass::random();
        self.state.known.push(Known {
            participant,
            user: person.user,
            pass: pass.clone(),
            ended: None,
        });
        call.stage = Stage::In(participant);
        let mut out = self.changed();
        let message = ToGuest::Admitted { pass, project };
        out.push(HostStep::Control(caller, control::say(&message)));
        Ok(out)
    }

    /// Doesn't let the guest in.
    pub fn decline(&mut self, caller: Caller) -> Vec<HostStep> {
        let asks = |call: &Call| matches!(call.stage, Stage::Asking(_));
        if !self.calls.get(&caller).is_some_and(asks) {
            return Vec::new();
        }
        self.calls.remove(&caller);
        Self::farewell(caller, &ToGuest::Declined).into()
    }

    /// Tells a guest whose access ended so, and closes its connection. It can still come back, to
    /// learn what became of its work, until [`Host::forget`].
    pub fn remove(&mut self, participant: Uuid) -> Vec<HostStep> {
        self.leave(participant, &ToGuest::Removed)
    }

    /// Doesn't know `participant` any longer.
    pub fn forget(&mut self, participant: Uuid) -> Vec<HostStep> {
        self.state
            .known
            .retain(|known| known.participant != participant);
        let mut out = self.changed();
        // Those on their way with its pass too, or they would be let in as the next one of this id.
        let its = Who::Known(participant);
        out.extend(self.cut_all(|call| call.who == its && call.is_unproven()));
        out.extend(self.leave(participant, &ToGuest::Removed));
        out.extend(self.dismiss(|call| call.who == its, &ToGuest::Removed));
        out
    }

    /// Ends the connection `participant` has.
    fn leave(&mut self, participant: Uuid, why: &ToGuest) -> Vec<HostStep> {
        let is_in = |call: &Call| matches!(call.stage, Stage::In(id) if id == participant);
        self.dismiss(is_in, why)
    }

    /// Tells the time, about once a second. Gives up on guests that went silent on their way, and
    /// forgets what is over for long.
    pub fn tick(&mut self, now: u64) -> Vec<HostStep> {
        self.now = now;
        let slow = |call: &Call| {
            !matches!(call.stage, Stage::Asking(_) | Stage::In(_))
                && now.saturating_sub(call.since) > HASTE
        };
        let mut out = self.cut_all(slow);

        let before = self.state.known.len() + self.state.old.len();
        self.state
            .known
            .retain(|known| known.ended.is_none_or(|until| until > now));
        self.state.old.retain(|old| old.until > now);
        if self.state.known.len() + self.state.old.len() < before {
            out.extend(self.changed());
        } else {
            let again = |waiting: &Waiting| now.saturating_sub(waiting.asked) >= OPEN_AGAIN;
            if self.services.values().any(again) {
                out.extend(self.sync_rooms());
            }
        }
        out
    }

    /// Takes a message of the service `via`.
    pub fn service(&mut self, via: Via, message: FromService) -> Vec<HostStep> {
        match message {
            // It says so once on a connection.
            FromService::Hello { protocol, .. }
                if protocol == PROTOCOL && !self.services.contains_key(&via) =>
            {
                self.services.insert(via, Waiting::default());
                self.sync_rooms()
            }
            FromService::Opened { room } => {
                let needed = self.rooms(via).contains(&room);
                if needed {
                    let waiting = self.services.get_mut(&via);
                    waiting.map(|waiting| waiting.opened.insert(room));
                    return Vec::new();
                }
                // It was given up while the service opened it.
                vec![HostStep::Service(via, ToService::Close { room })]
            }
            FromService::Taken { room } => self.taken(via, &room),
            FromService::Replaced { room } => {
                let waiting = self.services.get_mut(&via);
                if !waiting.is_some_and(|waiting| waiting.opened.contains(&room)) {
                    return Vec::new();
                }
                // Asking for the rooms again would only take them from the other window.
                self.services.remove(&via);
                vec![HostStep::Elsewhere]
            }
            FromService::Guest { room, link } => self.guest(via, &room, link),
            FromService::Pass { link, data } => {
                let caller = self.find(via, link);
                caller.map_or_else(Vec::new, |caller| self.passed(caller, &data))
            }
            FromService::Gone { link } => {
                let mut out = self.cut_all(|call| call.link() == Some((via, link)));
                out.retain(|step| !matches!(step, HostStep::Service(..)));
                out
            }
            _ => Vec::new(),
        }
    }

    /// The connection to `via` ended. Guests that are connected stay.
    pub fn service_lost(&mut self, via: Via) -> Vec<HostStep> {
        self.services.remove(&via);
        let mut out = self.cut_all(|call| call.link().is_some_and(|(by, _)| by == via));
        out.retain(|step| !matches!(step, HostStep::Service(..)));
        out
    }

    fn taken(&mut self, via: Via, room: &Room) -> Vec<HostStep> {
        let ours = self.code().is_some_and(|code| code.room == *room);
        let waiting = self.services.get_mut(&via).filter(|_| ours);
        let Some(waiting) = waiting.filter(|waiting| waiting.changes < MOST_CHANGES) else {
            return Vec::new();
        };
        waiting.changes += 1;
        self.state.code = None;
        self.take_new_code();
        let mut out = self.changed();
        out.push(HostStep::CodeChanged);
        out
    }

    fn find(&self, via: Via, link: LinkId) -> Option<Caller> {
        let on = |call: &Call| call.link() == Some((via, link));
        let mut calls = self.calls.iter();
        calls.find(|(_, call)| on(call)).map(|(caller, _)| *caller)
    }

    fn guest(&mut self, via: Via, room: &Room, link: LinkId) -> Vec<HostStep> {
        let codes = self.state.code.iter();
        let mut codes = codes.chain(self.state.old.iter().map(|old| &old.code));
        let code = codes.find(|code| code.room == *room);
        let mut known = self.state.known.iter();
        let known = known.find(|known| self.room_of(via, &known.pass) == *room);
        let known = known.map(|known| Who::Known(known.participant));
        let proving = self.calls.values().filter(|call| call.link().is_some());
        let full = proving.count() >= MOST_PROVING || self.find(via, link).is_some();
        let who = code.cloned().map(Who::Code).or(known);
        let Some(who) = who.filter(|_| !full) else {
            return vec![HostStep::Service(via, ToService::Leave { link })];
        };
        let (since, stage) = (self.now, Stage::New(via, link));
        let caller = Caller(self.next);
        self.next += 1;
        self.calls.insert(caller, Call { who, since, stage });
        Vec::new()
    }

    /// Hands `bytes` to the guest at the other end of `link`.
    fn pass(via: Via, link: LinkId, bytes: &[u8]) -> Option<HostStep> {
        let data = control::wrap(bytes)?;
        Some(HostStep::Service(via, ToService::Pass { link, data }))
    }

    /// The last message to a guest over a service.
    fn pass_last(via: Via, link: LinkId, bytes: &[u8]) -> Vec<HostStep> {
        let leave = HostStep::Service(via, ToService::Leave { link });
        Self::pass(via, link, bytes)
            .into_iter()
            .chain([leave])
            .collect()
    }

    /// The last message to a guest that proved itself.
    fn pass_reply(via: Via, link: LinkId, seal: proof::ToGuest, reply: &Reply) -> Vec<HostStep> {
        Self::pass_last(via, link, &seal.seal(&control::to_json(reply)))
    }

    /// The room and password `who` proves to know, as long as this host still has them.
    fn password(&self, via: Via, who: &Who) -> Option<(Room, Vec<u8>)> {
        match who {
            Who::Code(code) => Some((code.room.clone(), code.ending.as_bytes().to_vec())),
            Who::Known(participant) => {
                let pass = &self.known(*participant)?.pass;
                Some((self.room_of(via, pass), pass.secret.as_bytes().to_vec()))
            }
        }
    }

    fn passed(&mut self, caller: Caller, data: &Sealed) -> Vec<HostStep> {
        let Some(Call { who, since, stage }) = self.calls.remove(&caller) else {
            return Vec::new();
        };
        let bytes = control::unwrap(data).unwrap_or_default();
        match stage {
            Stage::New(via, link) => {
                let password = self.password(via, &who);
                let Some((room, password)) = password else {
                    return vec![HostStep::Service(via, ToService::Leave { link })];
                };
                match HostProof::answer(&room, &password, &bytes) {
                    Ok((proof, answer)) => {
                        let stage = Stage::Proving(via, link, proof);
                        self.calls.insert(caller, Call { who, since, stage });
                        Self::pass(via, link, &answer).into_iter().collect()
                    }
                    // The version alone, so that a guest with another one can tell.
                    Err(_) => Self::pass_last(via, link, &[VERSION]),
                }
            }
            Stage::Proving(via, link, proof) => match proof.open(&bytes) {
                Ok((offer, seal)) => self.proven(caller, (via, link), who, since, (&offer, seal)),
                Err(_) => self.wrong(via, link, &who),
            },
            // A guest says two things over the service, and not a third.
            stage => {
                self.calls.insert(caller, Call { who, since, stage });
                self.cut(caller)
            }
        }
    }

    /// Goes on with a guest that proved itself.
    fn proven(
        &mut self,
        caller: Caller,
        (via, link): (Via, LinkId),
        who: Who,
        since: u64,
        (offer, seal): (&[u8], proof::ToGuest),
    ) -> Vec<HostStep> {
        let valid = match &who {
            Who::Code(code) => self.code() == Some(code),
            Who::Known(id) => self.known(*id).is_some_and(|known| known.ended.is_none()),
        };
        let asking = self.calls.values().filter(|call| call.asks()).count();
        let refusal = if !valid {
            Reply::Ended
        } else if matches!(who, Who::Code(_)) && asking >= MOST_ASKING {
            Reply::Busy
        } else {
            let Ok(offer) = std::str::from_utf8(offer) else {
                return vec![HostStep::Service(via, ToService::Leave { link })];
            };
            let offer = Description(offer.to_owned());
            let stage = Stage::Answering(via, link, seal, offer.clone());
            self.calls.insert(caller, Call { who, since, stage });
            return vec![HostStep::MakeAnswer(caller, offer)];
        };
        Self::pass_reply(via, link, seal, &refusal)
    }

    /// Tells a guest that it used a wrong ending, and counts it, also for a code that is no longer
    /// valid: whoever knows one could wait in place of the host for those who still come with it.
    fn wrong(&mut self, via: Via, link: LinkId, who: &Who) -> Vec<HostStep> {
        // Nothing opens an empty text, which is how the guest sees it.
        let told = Self::pass_last(via, link, &[]);
        let Who::Code(code) = who else { return told };
        let is_valid = self.code() == Some(code);
        let mut old = self.state.old.iter_mut();
        let count = if is_valid {
            Some(&mut self.state.wrong)
        } else {
            let old = old.find(|old| old.code == *code);
            old.map(|old| &mut old.wrong)
        };
        let Some(count) = count else { return told };
        *count += 1;
        if *count < MOST_WRONG {
            return [vec![HostStep::Store], told].concat();
        }
        if is_valid {
            self.state.code = None;
        } else {
            self.state.old.retain(|old| old.code != *code);
        }
        let mut out = [self.changed(), told].concat();
        out.extend(self.cut_all(|call| call.who == *who && call.is_unproven()));
        out.extend(is_valid.then_some(HostStep::CodeClosed));
        out
    }

    /// Takes the description of this side of the connection, after [`HostStep::MakeAnswer`].
    pub fn answered(&mut self, caller: Caller, answer: Description) -> Vec<HostStep> {
        let Some(Call { who, since, stage }) = self.calls.remove(&caller) else {
            return Vec::new();
        };
        let Stage::Answering(via, link, seal, offer) = stage else {
            self.calls.insert(caller, Call { who, since, stage });
            return Vec::new();
        };
        let certificates = Certificates::of(&offer.0, &answer.0);
        let sealed = seal.seal(&control::to_json(&Reply::Answer(answer)));
        match (certificates, control::wrap(&sealed)) {
            (Ok(certificates), Some(_)) => {
                let stage = Stage::Connecting(certificates);
                self.calls.insert(caller, Call { who, since, stage });
                Self::pass_last(via, link, &sealed)
            }
            _ => vec![
                HostStep::Close(caller),
                HostStep::Service(via, ToService::Leave { link }),
            ],
        }
    }

    /// The connection of `caller` is open.
    pub fn connected(&mut self, caller: Caller) -> Vec<HostStep> {
        let Some(call) = self.calls.get_mut(&caller) else {
            return Vec::new();
        };
        let (Stage::Connecting(certificates), Who::Code(_)) = (&call.stage, &call.who) else {
            return Vec::new();
        };
        let (proof, hash) = RequestProof::start();
        call.stage = Stage::Committed(proof, *certificates);
        let (hash, host) = (hash.into(), self.name.clone());
        let commit = control::say(&ToGuest::Commit { hash, host });
        vec![HostStep::Control(caller, commit)]
    }

    /// The connection of `caller` ended, or could not be made.
    pub fn disconnected(&mut self, caller: Caller) -> Vec<HostStep> {
        let mut out = self.cut(caller);
        out.retain(|step| *step != HostStep::Close(caller));
        out
    }

    fn cut_all(&mut self, those: impl Fn(&Call) -> bool) -> Vec<HostStep> {
        let calls = self.calls.iter().filter(|(_, call)| those(call));
        let callers: Vec<_> = calls.map(|(caller, _)| *caller).collect();
        let mut out = Vec::new();
        for caller in callers {
            out.extend(self.cut(caller));
        }
        out
    }

    /// Ends whatever there is with `caller`.
    fn cut(&mut self, caller: Caller) -> Vec<HostStep> {
        let Some(call) = self.calls.remove(&caller) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some((via, link)) = call.link() {
            out.push(HostStep::Service(via, ToService::Leave { link }));
        }
        if matches!(call.stage, Stage::Asking(_)) {
            out.push(HostStep::Withdrawn(caller));
        }
        if !matches!(call.stage, Stage::New(..) | Stage::Proving(..)) {
            out.push(HostStep::Close(caller));
        }
        out
    }

    /// Takes a message of the control channel. One that does not belong there ends the connection.
    pub fn control(&mut self, caller: Caller, message: &[u8]) -> Vec<HostStep> {
        let Some(call) = self.calls.get_mut(&caller) else {
            return Vec::new();
        };
        let Some(message) = control::parse(message, MAX_CONTROL) else {
            return self.cut(caller);
        };
        // A guest that is thrown out below leaves no stage behind.
        let stage = std::mem::replace(&mut call.stage, Stage::In(Uuid::nil()));
        match (stage, message, &call.who) {
            (Stage::Committed(proof, certificates), ToHost::Ask { nonce, person }, _) => {
                let (code, nonce) = proof.reveal(nonce.as_bytes(), &certificates);
                call.stage = Stage::Asking(person.clone());
                let nonce = nonce.into();
                let reveal = control::say(&ToGuest::Reveal { nonce });
                vec![
                    HostStep::Asks {
                        caller,
                        code,
                        person,
                    },
                    HostStep::Control(caller, reveal),
                ]
            }
            (Stage::Connecting(_), ToHost::Back { person }, Who::Known(participant)) => {
                let participant = *participant;
                self.returned(caller, participant, person)
            }
            (stage, ..) => {
                call.stage = stage;
                self.cut(caller)
            }
        }
    }

    fn returned(&mut self, caller: Caller, participant: Uuid, person: Person) -> Vec<HostStep> {
        let known = self.known(participant);
        let same = known.is_some_and(|known| known.user == person.user);
        // The user id labels its changes, so it stays the one the host admitted.
        self.calls.remove(&caller);
        if !same {
            return Self::farewell(caller, &ToGuest::Declined).into();
        }
        let mut out = self.leave(participant, &ToGuest::Elsewhere);
        let (who, since) = (Who::Known(participant), self.now);
        let stage = Stage::In(participant);
        self.calls.insert(caller, Call { who, since, stage });
        let host = self.name.clone();
        let welcome = control::say(&ToGuest::Welcome { host });
        out.push(HostStep::Control(caller, welcome));
        let name = person.name;
        out.push(HostStep::Returned {
            caller,
            participant,
            name,
        });
        out
    }
}
