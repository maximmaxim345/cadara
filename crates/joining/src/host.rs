//! What a host does for all who come: the code, requests, those admitted before, and the end.

use crate::code::{Code, Pass};
use crate::control::{
    self, Control, Description, Inquiry, Name, Person, Receipt, Reply, Request, ToGuest, ToHost,
    MAX_CONTROL, MAX_RECEIPTS,
};
use crate::proof::{
    self, Binding, Certificates, HostKey, HostProof, RequestCode, RequestProof, VERSION,
};
use serde::{Deserialize, Serialize};
use signaling::{Claim, FromService, Limits, LinkId, Room, Sealed, ToService, PROTOCOL};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

/// Seconds to answer a replaced pass with a refusal while the session still runs.
const RETIRED_FOR: u64 = 30 * 24 * 60 * 60;

/// Tries with a wrong ending after which a code is closed.
pub const MOST_WRONG: u32 = 20;

/// Guests that connect or wait for the host's user with the code at the same time.
const MOST_ASKING: usize = 8;

/// Guests in an exchange over a service. A service introduces 8 in each room.
const MOST_PROVING: usize = 64;

/// Seconds allowed to finish an introduction, including the decision.
const HASTE: u64 = 120;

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
    /// What they called themselves then. Missing in older states ([`Host::was_called`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<Name>,
    pass: Pass,
    /// Older states kept this only in the project's admission record.
    #[serde(default)]
    removed: Option<bool>,
    /// Replaced by a new participant. Only a removal notice is available until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retired_until: Option<u64>,
    /// Older hosts kept passes for answering after the end. Never open those rooms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended: Option<u64>,
}

impl Known {
    fn is_removed(&self) -> bool {
        self.removed == Some(true)
    }
}

/// What a host keeps, beside the project and never with it: whoever reads it can come back as any
/// of its guests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostState {
    /// Whether the session runs, also without a code.
    running: bool,
    /// The claim for returning guests lasts for this session, including restarts.
    claim: Claim,
    /// Earlier builds opened the invitation with the session claim too.
    #[serde(default)]
    invite_claim: Option<Claim>,
    code: Option<Code>,
    /// Tries with a wrong ending of `code`.
    wrong: u32,
    /// Ignore retired invites on read. Older readers require an array.
    #[serde(skip_deserializing)]
    old: [(); 0],
    known: Vec<Known>,
    /// By what guests know this host again, in later sessions too. States of earlier builds have
    /// none, and [`Host::with`] makes one.
    #[serde(default)]
    key: Option<HostKey>,
}

impl HostState {
    #[must_use]
    pub const fn key(&self) -> Option<&HostKey> {
        self.key.as_ref()
    }

    /// Whether this file is for a session that still runs.
    #[must_use]
    pub const fn runs(&self) -> bool {
        self.running
    }
}

/// What the caller does next, in this order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostStep {
    /// Stores [`Host::state`] before it does the steps after this one.
    Store,
    Service(Via, ToService),
    /// Once the admission is stored, call [`Host::stored`] to release this invitation.
    Allow(Caller),
    /// Rejects a pending guest immediately, even while a write is stalled. Then leave the link.
    Reject(Via, LinkId, Sealed),
    /// Makes a connection from the guest's description, calls [`Host::answered`] with its own, and
    /// [`Host::connected`] once it is open.
    MakeAnswer(Caller, Description),
    /// Calls [`Host::dispatch_answer`] when the service can be told immediately.
    SendAnswer(Caller, Description),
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
    /// An admitted guest connected, under the name it has now.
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

/// What the current admission record permits on an authenticated return.
pub enum Return {
    /// A standalone host with no project uses its own record.
    Recorded,
    Admit,
    Removed,
    Receipts(Vec<Receipt>),
    /// No current record, for example while the project is closed.
    Retry,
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
    Linked(Link, Phase),
    Connecting(Admission),
    Open(Admission),
    In(Uuid),
}

/// The name is fixed by the authenticated request. Only a new guest needs a pass and title.
#[derive(Clone)]
struct Admission {
    name: Name,
    project: Option<Name>,
    /// Of the exchange it asked in.
    binding: Binding,
}

enum Phase {
    Committed(RequestProof),
    Returning,
    Asking(Person),
    AwaitingApproval(Admission),
    CheckingReceipts(Inquiry),
    Approved(Admission),
    Answering(Admission, Description),
}

struct Link {
    via: Via,
    id: LinkId,
    channel: proof::Channel,
}

impl Link {
    fn seal(&mut self, reply: &Reply) -> Option<Sealed> {
        control::wrap(&self.channel.seal(&control::to_json(reply)))
    }

    fn send(&mut self, reply: &Reply) -> HostStep {
        let data = self.seal(reply).expect("a bounded name and nonce fit");
        HostStep::Service(
            self.via,
            ToService::Pass {
                link: self.id,
                data,
            },
        )
    }

    fn reject(mut self, reply: &Reply) -> HostStep {
        let data = self.seal(reply).expect("a refusal fits");
        HostStep::Reject(self.via, self.id, data)
    }

    const fn leave(&self) -> HostStep {
        HostStep::Service(self.via, ToService::Leave { link: self.id })
    }
}

struct Call {
    who: Who,
    since: u64,
    stage: Stage,
}

impl Call {
    const fn link(&self) -> Option<(Via, LinkId)> {
        match self.stage {
            Stage::New(via, link) | Stage::Proving(via, link, _) => Some((via, link)),
            Stage::Linked(ref link, _) => Some((link.via, link.id)),
            _ => None,
        }
    }

    const fn is_unproven(&self) -> bool {
        matches!(self.stage, Stage::New(..) | Stage::Proving(..))
    }

    /// Whether it proved that it knows the code and was not admitted yet.
    const fn asks(&self) -> bool {
        matches!(self.who, Who::Code(_)) && !self.is_unproven()
    }
}

/// A connection to a service.
#[derive(Default)]
struct Waiting {
    /// Includes opens the service may have received but has yet to confirm.
    requested: HashSet<Room>,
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
        Self::known_by(HostKey::random(), name, now)
    }

    /// Like [`Host::new`], for a host whom guests know by `key` from an earlier session.
    #[must_use]
    pub fn known_by(key: HostKey, name: Name, now: u64) -> Self {
        let state = HostState {
            running: true,
            claim: crate::random_name(),
            invite_claim: Some(crate::random_name()),
            code: Some(Code::random()),
            wrong: 0,
            old: [],
            known: Vec::new(),
            key: Some(key),
        };
        Self::with(state, name, now)
    }

    /// The session of an earlier start of the app.
    #[must_use]
    pub fn with(mut state: HostState, name: Name, now: u64) -> Self {
        state.known.retain(|known| {
            known.ended.is_none() && known.retired_until.is_none_or(|until| until > now)
        });
        state.key.get_or_insert_with(HostKey::random);
        if !state.running {
            state.code = None;
            state.invite_claim = None;
            state.known.clear();
        }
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

    /// Whether the session runs.
    #[must_use]
    pub const fn runs(&self) -> bool {
        self.state.running
    }

    /// Whether the pass still allows a return, subject to the project's current admission.
    #[must_use]
    pub fn lets_back(&self, participant: Uuid) -> bool {
        let known = self.known(participant);
        known.is_some_and(|known| known.retired_until.is_none() && !known.is_removed())
    }

    /// Calls the host `name` to who comes from now on.
    pub fn rename(&mut self, name: Name) {
        self.name = name;
    }

    /// Whether anybody may still come, so that it has to stay connected to its services.
    #[must_use]
    pub const fn is_needed(&self) -> bool {
        self.runs()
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
        let code = self.state.code.iter().map(|code| code.room.clone());
        // Rooms for receipts and final refusals must not crowd out current guests.
        let known = |removed: bool| {
            self.state
                .known
                .iter()
                .filter(move |known| known.is_removed() == removed)
                .map(|known| self.room_of(via, &known.pass))
        };
        code.chain(known(false))
            .chain(known(true))
            .take(Limits::default().rooms_per_host)
            .collect()
    }

    /// Whether the service at `via` confirmed every room this host waits in, so guests find it.
    #[must_use]
    pub fn is_found_at(&self, via: Via) -> bool {
        let waiting = self.services.get(&via);
        waiting.is_some_and(|waiting| {
            let rooms = self.rooms(via);
            rooms.iter().all(|room| waiting.opened.contains(room))
        })
    }

    /// Opens the rooms every connected service does not have, and closes those no longer needed.
    fn sync_rooms(&mut self) -> Vec<HostStep> {
        let mut rooms: HashMap<_, _> = self.services.keys().map(|v| (*v, self.rooms(*v))).collect();
        let state = &self.state;
        let mut out = Vec::new();
        for (via, waiting) in &mut self.services {
            let rooms = rooms.remove(via).unwrap_or_default();
            waiting.asked = self.now;
            waiting.opened.retain(|room| rooms.contains(room));
            waiting.requested.retain(|room| {
                let needed = rooms.contains(room);
                if !needed {
                    let room = room.clone();
                    out.push(HostStep::Service(*via, ToService::Close { room }));
                }
                needed
            });
            waiting.requested.extend(rooms.iter().cloned());
            let missing = rooms.iter().filter(|room| !waiting.opened.contains(*room));
            out.extend(missing.map(|room| {
                let invite = state.code.as_ref().is_some_and(|code| code.room == *room);
                let claim = if invite {
                    state.invite_claim.as_ref().unwrap_or(&state.claim)
                } else {
                    &state.claim
                };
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

    /// Replaces the invitation. Requests already shown and admitted guests stay.
    pub fn new_code(&mut self) -> Vec<HostStep> {
        if !self.runs() {
            self.state.claim = crate::random_name();
            self.state.running = true;
        }
        let old = self.state.code.take();
        self.state.code = std::iter::repeat_with(Code::random)
            .find(|new| old.as_ref().is_none_or(|old| new.room != old.room));
        self.state.invite_claim = Some(crate::random_name());
        self.state.wrong = 0;
        let mut out = self.changed();
        out.extend(self.cancel_pending_invites());
        out
    }

    fn cancel_pending_invites(&mut self) -> Vec<HostStep> {
        let pending = |call: &Call| {
            matches!(call.who, Who::Code(_))
                && !matches!(
                    call.stage,
                    Stage::Linked(_, Phase::Asking(_)) | Stage::In(_)
                )
        };
        let mut out = self.cut_all(|call| pending(call) && call.is_unproven());
        out.extend(self.dismiss(pending, &ToGuest::Ended));
        out
    }

    /// Ends the session for everyone. Only callers already here can hear the notice.
    pub fn end(&mut self) -> Vec<HostStep> {
        self.state.running = false;
        self.state.claim = crate::random_name();
        self.state.code = None;
        self.state.invite_claim = None;
        self.state.wrong = 0;
        // Only a live link can carry the final refusal, and the pass still tells
        // us whether to report a removal. Drop both before retiring the rooms.
        let mut out = self.cut_all(Call::is_unproven);
        out.extend(self.dismiss(|_| true, &ToGuest::Ended));
        self.state.known.clear();
        out.extend(self.changed());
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
            // End can overtake a return after Identify, before the removal reply.
            let removed =
                matches!(call.who, Who::Known(id) if self.known(id).is_some_and(Known::is_removed));
            let why = if removed { &ToGuest::Removed } else { why };
            if let Stage::Linked(mut link, phase) = call.stage {
                if matches!(phase, Phase::Asking(_)) {
                    out.push(HostStep::Withdrawn(caller));
                }
                if matches!(phase, Phase::Answering(..)) {
                    out.push(HostStep::Close(caller));
                }
                let reply = if matches!(why, ToGuest::Removed) {
                    Reply::Removed
                } else {
                    Reply::Ended
                };
                if removed && self.runs() {
                    // A revocation queues its own guarded write first. A
                    // stale window may neither approve nor revoke access.
                    out.push(link.send(&reply));
                    out.push(link.leave());
                } else {
                    out.push(link.reject(&reply));
                }
                continue;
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

    /// Says that `participant` was let in as `name`, for the state of an older build.
    pub fn was_called(&mut self, participant: Uuid, name: Name) {
        let mut known = self.state.known.iter_mut();
        if let Some(known) = known.find(|known| known.participant == participant) {
            known.name.get_or_insert(name);
        }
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
        let Stage::Linked(link, phase) = &mut call.stage else {
            return Err(NotAdmitted::Gone);
        };
        let Phase::Asking(person) = phase else {
            return Err(NotAdmitted::Gone);
        };
        if is_known {
            return Err(NotAdmitted::Known);
        }
        self.state.known.push(Known {
            participant,
            user: person.user,
            name: Some(person.name.clone()),
            pass: Pass::random(),
            removed: Some(false),
            retired_until: None,
            ended: None,
        });
        call.who = Who::Known(participant);
        let name = person.name.clone();
        *phase = Phase::AwaitingApproval(Admission {
            name,
            project: Some(project),
            binding: link.channel.binding(),
        });
        let mut out = self.changed();
        out.push(HostStep::Allow(caller));
        Ok(out)
    }

    /// The admission was stored. For a standalone host only a recorded admission counts.
    pub fn stored(&mut self, caller: Caller) -> Vec<HostStep> {
        self.stored_with(caller, |_, _, _| Return::Recorded)
    }

    /// Checks the current project admission at dispatch, after outstanding writes.
    /// The pass fixes both participant and user. A receipt inquiry never grants access.
    pub fn stored_with(
        &mut self,
        caller: Caller,
        check: impl FnOnce(Uuid, Uuid, Option<&Inquiry>) -> Return,
    ) -> Vec<HostStep> {
        let Some(Call {
            who: Who::Known(id),
            stage: Stage::Linked(link, phase),
            ..
        }) = self.calls.get_mut(&caller)
        else {
            return Vec::new();
        };
        let keys = match &*phase {
            Phase::AwaitingApproval(_) => None,
            Phase::CheckingReceipts(keys) => Some(keys),
            _ => return Vec::new(),
        };
        let known = self
            .state
            .known
            .iter()
            .find(|guest| guest.participant == *id);
        let Some(known) = known.filter(|known| known.retired_until.is_none()) else {
            return self.cut(caller);
        };
        let decision = match check(*id, known.user, keys) {
            Return::Recorded => match known.removed {
                Some(false) => Return::Admit,
                Some(true) => Return::Removed,
                None => Return::Retry,
            },
            other => other,
        };
        let reply = match (decision, &*phase) {
            (Return::Admit, Phase::AwaitingApproval(admission)) if !known.is_removed() => {
                *phase = Phase::Approved(admission.clone());
                return vec![link.send(&Reply::Approved)];
            }
            (Return::Receipts(values), Phase::CheckingReceipts(keys))
                if keys.0.len() == values.len() =>
            {
                Reply::Receipts(values)
            }
            (Return::Removed, _) => Reply::Removed,
            _ => Reply::Busy,
        };
        let Some(data) = link.seal(&reply) else {
            return self.cut(caller);
        };
        let step = HostStep::Reject(link.via, link.id, data);
        self.calls.remove(&caller);
        vec![step]
    }

    /// Doesn't let the guest in.
    pub fn decline(&mut self, caller: Caller) -> Vec<HostStep> {
        let Some(call) = self.calls.remove(&caller) else {
            return Vec::new();
        };
        if let Stage::Linked(link, Phase::Asking(_)) = call.stage {
            return vec![link.reject(&Reply::Declined)];
        }
        self.calls.insert(caller, call);
        Vec::new()
    }

    /// Ends access but still answers inquiries about this guest's own work.
    pub fn remove(&mut self, participant: Uuid) -> Vec<HostStep> {
        self.revoke(participant, None)
    }

    /// Keeps the old pass of a replaced participant only to tell it that access
    /// ended. It cannot inquire about its successor, who has the same user id.
    pub fn retire(&mut self, participant: Uuid) -> Vec<HostStep> {
        self.revoke(participant, Some(self.now.saturating_add(RETIRED_FOR)))
    }

    fn revoke(&mut self, participant: Uuid, until: Option<u64>) -> Vec<HostStep> {
        if let Some(known) = self
            .state
            .known
            .iter_mut()
            .find(|guest| guest.participant == participant)
        {
            known.removed = Some(true);
            known.retired_until = known.retired_until.or(until);
        }
        let mut out = self.changed();
        out.extend(self.dismiss(
            |call| call.who == Who::Known(participant),
            &ToGuest::Removed,
        ));
        out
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

    /// Gives up on silent callers and retries rooms the service did not give us yet.
    pub fn tick(&mut self, now: u64) -> Vec<HostStep> {
        self.now = now;
        let slow = |call: &Call| {
            !matches!(call.stage, Stage::In(_)) && now.saturating_sub(call.since) >= HASTE
        };
        let mut out = self.cut_all(slow);

        let before = self.state.known.len();
        self.state
            .known
            .retain(|known| known.retired_until.is_none_or(|until| until > now));
        if self.state.known.len() != before {
            out.extend(self.changed());
        }
        let again = |waiting: &Waiting| now.saturating_sub(waiting.asked) >= OPEN_AGAIN;
        if self.services.values().any(again) {
            out.extend(self.sync_rooms());
        }
        out
    }

    /// Takes a message of the service `via`.
    pub fn service(&mut self, via: Via, message: FromService) -> Vec<HostStep> {
        if !self.runs() {
            return Vec::new();
        }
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
                // The other window owns the whole session, including calls on other services.
                self.services.clear();
                self.calls.clear();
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
        let mut out = self.new_code();
        out.push(HostStep::CodeChanged);
        out
    }

    fn find(&self, via: Via, link: LinkId) -> Option<Caller> {
        let on = |call: &Call| call.link() == Some((via, link));
        let mut calls = self.calls.iter();
        calls.find(|(_, call)| on(call)).map(|(caller, _)| *caller)
    }

    fn guest(&mut self, via: Via, room: &Room, link: LinkId) -> Vec<HostStep> {
        let code = self.code().filter(|code| code.room == *room);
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
                Ok((empty, channel)) if empty.is_empty() => {
                    let link = Link {
                        via,
                        id: link,
                        channel,
                    };
                    self.proven(caller, link, who, since)
                }
                Ok(_) => vec![HostStep::Service(via, ToService::Leave { link })],
                Err(_) => self.wrong(via, link, &who),
            },
            Stage::Linked(link, phase) => self.request(caller, who, since, link, phase, &bytes),
            stage => {
                self.calls.insert(caller, Call { who, since, stage });
                Vec::new()
            }
        }
    }

    /// The guest knows the password. Only now may the host send a sealed message.
    fn proven(&mut self, caller: Caller, mut link: Link, who: Who, since: u64) -> Vec<HostStep> {
        let (phase, reply) = match &who {
            Who::Code(code) if self.code() == Some(code) => {
                if self.calls.values().filter(|call| call.asks()).count() >= MOST_ASKING {
                    return vec![link.reject(&Reply::Busy)];
                }
                let (proof, hash) = RequestProof::start();
                let reply = Reply::Commit {
                    hash: hash.into(),
                    host: self.name.clone(),
                };
                (Phase::Committed(proof), reply)
            }
            Who::Known(id) => match self.known(*id) {
                Some(known) if known.retired_until.is_none() => (Phase::Returning, Reply::Identify),
                Some(known) if known.is_removed() => {
                    // Even a final reply must come from the current host.
                    return vec![HostStep::Store, link.send(&Reply::Removed), link.leave()];
                }
                _ => return vec![link.reject(&Reply::Ended)],
            },
            Who::Code(_) => return vec![link.reject(&Reply::Ended)],
        };
        let step = link.send(&reply);
        let stage = Stage::Linked(link, phase);
        self.calls.insert(caller, Call { who, since, stage });
        vec![step]
    }

    fn request(
        &mut self,
        caller: Caller,
        who: Who,
        since: u64,
        mut link: Link,
        phase: Phase,
        bytes: &[u8],
    ) -> Vec<HostStep> {
        let clear = link.channel.open(bytes).ok();
        let request = || control::parse(clear.as_deref()?, MAX_CONTROL);
        let mut out = Vec::new();
        let phase = match phase {
            Phase::Committed(proof) => {
                let Some(Request::Ask { nonce, person }) = request() else {
                    return vec![link.leave()];
                };
                let (code, nonce) = proof.reveal(nonce.as_bytes(), &link.channel);
                out.push(HostStep::Asks {
                    caller,
                    code,
                    person: person.clone(),
                });
                out.push(link.send(&Reply::Reveal {
                    nonce: nonce.into(),
                }));
                Phase::Asking(person)
            }
            Phase::Returning => {
                let Who::Known(id) = &who else {
                    return vec![link.leave()];
                };
                let (person, keys) = match control::parse(
                    clear.as_deref().unwrap_or_default(),
                    signaling::MAX_SEALED,
                ) {
                    Some(Request::Back { person })
                        if clear
                            .as_ref()
                            .is_some_and(|bytes| bytes.len() <= MAX_CONTROL) =>
                    {
                        (person, None)
                    }
                    Some(Request::Receipts { person, keys })
                        if (1..=MAX_RECEIPTS).contains(&keys.0.len()) =>
                    {
                        (person, Some(keys))
                    }
                    _ => return vec![link.leave()],
                };
                if !self
                    .known(*id)
                    .is_some_and(|known| known.user == person.user && known.retired_until.is_none())
                {
                    return vec![link.reject(&Reply::Declined)];
                }
                // A write ahead of this return may take time. Recheck that the call
                // still exists before releasing approval, just as on first admission.
                out.push(HostStep::Allow(caller));
                match keys {
                    Some(keys) => Phase::CheckingReceipts(keys),
                    None => Phase::AwaitingApproval(Admission {
                        name: person.name,
                        project: None,
                        binding: link.channel.binding(),
                    }),
                }
            }
            Phase::Approved(admission) => {
                let Some(offer) = clear.and_then(|bytes| String::from_utf8(bytes).ok()) else {
                    return vec![link.leave()];
                };
                if !Certificates::valid_offer(&offer) {
                    return vec![link.leave()];
                }
                let offer = Description(offer);
                out.push(HostStep::MakeAnswer(caller, offer.clone()));
                Phase::Answering(admission, offer)
            }
            phase => {
                let stage = Stage::Linked(link, phase);
                self.calls.insert(caller, Call { who, since, stage });
                return self.cut(caller);
            }
        };
        let stage = Stage::Linked(link, phase);
        self.calls.insert(caller, Call { who, since, stage });
        out
    }

    /// Counts a wrong ending only against the invitation it was tried with.
    fn wrong(&mut self, via: Via, link: LinkId, who: &Who) -> Vec<HostStep> {
        // Nothing opens an empty text, which is how the guest sees it.
        let told = Self::pass_last(via, link, &[]);
        let Who::Code(code) = who else { return told };
        if self.code() != Some(code) {
            return told;
        }
        self.state.wrong += 1;
        if self.state.wrong < MOST_WRONG {
            return [vec![HostStep::Store], told].concat();
        }
        self.state.code = None;
        self.state.invite_claim = None;
        let mut out = [self.changed(), told].concat();
        out.extend(self.cancel_pending_invites());
        out.push(HostStep::CodeClosed);
        out
    }

    /// Takes the description of this side of the connection, after [`HostStep::MakeAnswer`].
    #[must_use]
    pub fn answered(&self, caller: Caller, answer: Description) -> Vec<HostStep> {
        if matches!(
            self.calls.get(&caller).map(|call| &call.stage),
            Some(Stage::Linked(_, Phase::Answering(..)))
        ) {
            vec![HostStep::SendAnswer(caller, answer)]
        } else {
            Vec::new()
        }
    }

    /// Releases an answer at dispatch. Until then the attempt still belongs to the signaling
    /// link so losing the link, expiry and removal all cancel it.
    pub fn dispatch_answer(&mut self, caller: Caller, answer: Description) -> Vec<HostStep> {
        let Some(Call { who, since, stage }) = self.calls.remove(&caller) else {
            return Vec::new();
        };
        let Stage::Linked(mut link, Phase::Answering(admission, offer)) = stage else {
            self.calls.insert(caller, Call { who, since, stage });
            return Vec::new();
        };
        if Certificates::of(&offer.0, &answer.0).is_ok() {
            if let Some(data) = link.seal(&Reply::Answer(answer)) {
                let stage = Stage::Connecting(admission);
                self.calls.insert(caller, Call { who, since, stage });
                let pass = ToService::Pass {
                    link: link.id,
                    data,
                };
                return vec![HostStep::Service(link.via, pass), link.leave()];
            }
        }
        vec![HostStep::Close(caller), link.leave()]
    }

    /// The connection of `caller` is open. Wait for the guest to confirm it too.
    pub fn connected(&mut self, caller: Caller) -> Vec<HostStep> {
        if let Some(call) = self.calls.get_mut(&caller) {
            if let Stage::Connecting(admission) = &call.stage {
                call.stage = Stage::Open(admission.clone());
            }
        }
        Vec::new()
    }

    /// The host let go of the project. Cancel connections in progress as well as open ones.
    pub fn disconnect_all(&mut self) -> Vec<HostStep> {
        self.cut_all(|call| matches!(call.who, Who::Known(_)) && !call.is_unproven())
    }

    /// Drop even a pending admission without notifying the guest. The
    /// session may have moved to another window that still admits them.
    pub fn disconnect_participant(&mut self, participant: Uuid) -> Vec<HostStep> {
        self.cut_all(|call| call.who == Who::Known(participant))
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
        if matches!(call.stage, Stage::Linked(_, Phase::Asking(_))) {
            out.push(HostStep::Withdrawn(caller));
        }
        if matches!(
            call.stage,
            Stage::Linked(_, Phase::Answering(..))
                | Stage::Connecting(_)
                | Stage::Open(_)
                | Stage::In(_)
        ) {
            out.push(HostStep::Close(caller));
        }
        out
    }

    /// Takes a message of the control channel. One that does not belong there ends the connection.
    pub fn control(&mut self, caller: Caller, message: &[u8]) -> Vec<HostStep> {
        let Some(call) = self.calls.get(&caller) else {
            return Vec::new();
        };
        let (Stage::Open(admission), Who::Known(participant), Some(ToHost::Connected)) =
            (&call.stage, &call.who, control::parse(message, MAX_CONTROL))
        else {
            return self.cut(caller);
        };
        let participant = *participant;
        let name = admission.name.clone();
        let key = self.state.key.as_ref();
        let identity = key.map(|key| key.prove(&admission.binding));
        let welcome = if let Some(project) = &admission.project {
            let Some(known) = self.known(participant) else {
                return self.cut(caller);
            };
            ToGuest::Admitted {
                pass: known.pass.clone(),
                project: project.clone(),
                identity,
            }
        } else {
            ToGuest::Welcome {
                host: self.name.clone(),
                identity,
                name: self.known(participant).and_then(|known| known.name.clone()),
            }
        };
        let mut out = self.leave(participant, &ToGuest::Elsewhere);
        let (who, since) = (Who::Known(participant), self.now);
        let stage = Stage::In(participant);
        self.calls.insert(caller, Call { who, since, stage });
        out.push(HostStep::Control(caller, control::say(&welcome)));
        out.push(HostStep::Returned {
            caller,
            participant,
            name,
        });
        out
    }
}
