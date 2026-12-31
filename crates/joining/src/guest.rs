//! What a guest does, from a code or a pass to an open connection the host lets in.

use crate::code::{Code, Pass};
use crate::control::{
    self, Control, Description, Inquiry, Name, Person, Receipt, Reply, Request, ToGuest, ToHost,
    MAX_CONTROL, MAX_RECEIPTS,
};
use crate::proof::{
    Binding, Certificates, Channel, GuestProof, HostId, HostIdentity, RequestCheck, RequestCode,
    Unproven,
};
use signaling::{FromService, LinkId, Room, Sealed, ToService, MAX_SEALED, PROTOCOL};

/// Hosts one typed code may be offered to at most, such as those on the local network. Each can
/// test one ending with a guest's confirmation, so a device that plays many gets no more guesses.
pub const MOST_HOSTS: usize = 5;

/// With what a guest comes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// Asks the host's user to be let in. A user types it for one [`Guest`], or for up to
    /// [`MOST_HOSTS`] at once.
    Code(Code),
    /// Was let in before.
    Pass(Pass),
    /// Asks about offline work after removal. Never makes an offer.
    Receipts(Pass, Inquiry),
}

impl Way {
    fn room(&self, place: Option<&str>) -> Room {
        match self {
            Self::Code(code) => code.room.clone(),
            Self::Pass(pass) | Self::Receipts(pass, _) => pass.room_at(place),
        }
    }

    const fn password(&self) -> &[u8] {
        match self {
            Self::Code(code) => code.ending.as_bytes(),
            Self::Pass(pass) | Self::Receipts(pass, _) => pass.secret.as_bytes(),
        }
    }
}

/// Why a guest is not in the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No host waits there now. It may be away.
    Absent,
    /// The other side does not know the ending of the code, or the secret of the pass.
    Wrong,
    /// The code was replaced or the session ended.
    Ended,
    /// Too many people ask at once.
    Busy,
    Declined,
    Removed,
    /// The same guest connected again from another window.
    Elsewhere,
    /// The way to the host broke before this guest gave anything away, or once it was in. The app
    /// may try again on its own.
    Lost,
    /// The way to the host broke in between, or the other side broke a rule. With a code, only its
    /// user may try again: each try lets a false host guess the ending once. With a pass the app may.
    Broken,
    /// This app is too old for the host or the service.
    Update,
    /// The host or the service is too old for this app.
    OtherIsOlder,
}

/// What the caller does next, in this order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuestStep {
    /// Sends a message to the service.
    Service(ToService),
    /// Sends the sealed confirmation. Count this one against [`MOST_HOSTS`].
    Confirm(ToService),
    /// The host proved itself. Drop all other attempts and send the sealed identity.
    Identify(ToService),
    /// Starts a connection and calls [`Guest::offered`] with its description.
    MakeOffer,
    /// Hands the host's description to the connection, and calls [`Guest::connected`] once it is
    /// open. The host proved that it knows the code. The service is no longer needed.
    Connect(Description),
    /// Sends a message on the control channel.
    Control(Control),
    /// Shows the code of the request and waits for the host's user, who is called `host`.
    ShowRequest { code: RequestCode, host: Name },
    /// The host's user let the guest in. The caller stores the pass and then receives the `project`
    /// of this name. `id` tells who the host is, and is missing for one of an earlier build.
    Admitted {
        pass: Pass,
        project: Name,
        id: Option<HostId>,
    },
    /// The host knows the guest, who goes on receiving the project. `name` is what they were let in
    /// as, missing from a host of an earlier build.
    Welcome {
        host: Name,
        id: Option<HostId>,
        name: Option<Name>,
    },
    /// Final answer to a receipt inquiry, with no direct connection.
    Receipts(Vec<Receipt>),
    /// It is over. The caller closes the connections.
    Refused(Refusal),
}

enum Stage {
    Start,
    Joining,
    Proving(LinkId, GuestProof),
    Confirming,
    Checking(RequestCheck, Name),
    Asking,
    Returning,
    CheckingReceipts(usize),
    Offering,
    Answering(Description),
    Connecting(Binding),
    Connected(Binding),
    In,
    Over,
}

/// A guest on its way into a session.
pub struct Guest {
    way: Way,
    room: Room,
    me: Person,
    stage: Stage,
    link: Option<(LinkId, Channel)>,
}

impl Guest {
    #[must_use]
    pub fn new(way: Way, me: Person) -> Self {
        Self::at(None, way, me)
    }

    /// One that asks a host announced as `place` on the local network.
    #[must_use]
    pub fn nearby(place: &str, way: Way, me: Person) -> Self {
        Self::at(Some(place), way, me)
    }

    fn at(place: Option<&str>, way: Way, me: Person) -> Self {
        let room = way.room(place);
        let stage = Stage::Start;
        Self {
            way,
            room,
            me,
            stage,
            link: None,
        }
    }

    fn refuse(&mut self, why: Refusal) -> Vec<GuestStep> {
        self.link = None;
        self.stage = Stage::Over;
        vec![GuestStep::Refused(why)]
    }

    /// What it means that the connection ends now.
    const fn broken(&self) -> Refusal {
        match self.stage {
            Stage::Start | Stage::Joining | Stage::Proving(..) | Stage::In => Refusal::Lost,
            _ => Refusal::Broken,
        }
    }

    fn unproven(&mut self, why: Unproven) -> Vec<GuestStep> {
        self.refuse(match why {
            Unproven::Wrong => Refusal::Wrong,
            Unproven::OlderVersion => Refusal::OtherIsOlder,
            Unproven::NewerVersion => Refusal::Update,
        })
    }

    /// Hands `bytes` to the host over the service.
    fn pass(link: LinkId, bytes: &[u8]) -> Option<GuestStep> {
        let data = control::wrap(bytes)?;
        Some(GuestStep::Service(ToService::Pass { link, data }))
    }

    /// Takes a message of the service.
    pub fn service(&mut self, message: FromService) -> Vec<GuestStep> {
        match message {
            FromService::Hello { protocol, .. } if matches!(self.stage, Stage::Start) => {
                if protocol != PROTOCOL {
                    let newer = protocol > PROTOCOL;
                    return self.refuse(if newer {
                        Refusal::Update
                    } else {
                        Refusal::OtherIsOlder
                    });
                }
                self.stage = Stage::Joining;
                let room = self.room.clone();
                vec![GuestStep::Service(ToService::Join { room })]
            }
            FromService::Joined { room, link }
                if matches!(self.stage, Stage::Joining) && room == self.room =>
            {
                let (proof, message) = GuestProof::start(&room, self.way.password());
                self.stage = Stage::Proving(link, proof);
                Self::pass(link, &message).into_iter().collect()
            }
            FromService::Absent { .. } if matches!(self.stage, Stage::Joining) => {
                self.refuse(Refusal::Absent)
            }
            FromService::Busy { .. } if matches!(self.stage, Stage::Joining) => {
                self.refuse(Refusal::Busy)
            }
            FromService::Pass { link, data } => self.passed(link, &data),
            FromService::Gone { link } if self.on(link) => self.refuse(self.broken()),
            _ => Vec::new(),
        }
    }

    fn on(&self, link: LinkId) -> bool {
        matches!(self.stage, Stage::Proving(on, _) if on == link)
            || self.link.as_ref().is_some_and(|(on, _)| *on == link)
    }

    /// The connection to the service ended.
    pub fn service_lost(&mut self) -> Vec<GuestStep> {
        if self.link.is_some()
            || matches!(
                self.stage,
                Stage::Start | Stage::Joining | Stage::Proving(..)
            )
        {
            return self.refuse(self.broken());
        }
        Vec::new()
    }

    fn passed(&mut self, from: LinkId, data: &Sealed) -> Vec<GuestStep> {
        if !self.on(from) {
            return Vec::new();
        }
        let bytes = control::unwrap(data).unwrap_or_default();
        let stage = std::mem::replace(&mut self.stage, Stage::Over);
        if let Stage::Proving(link, proof) = stage {
            let seal = match proof.finish(&bytes) {
                Ok(seal) => seal,
                Err(why) => return self.unproven(why),
            };
            let (channel, sealed) = seal.seal(&[]);
            self.link = Some((link, channel));
            self.stage = Stage::Confirming;
            let data = control::wrap(&sealed).expect("an empty confirmation fits");
            return vec![GuestStep::Confirm(ToService::Pass { link, data })];
        }
        let (link, channel) = self.link.as_mut().expect("on this link");
        let Ok(clear) = channel.open(&bytes) else {
            return self.refuse(if matches!(stage, Stage::Confirming) {
                Refusal::Wrong
            } else {
                Refusal::Broken
            });
        };
        let limit = if matches!(stage, Stage::Answering(_)) {
            MAX_SEALED
        } else {
            MAX_CONTROL
        };
        let Some(reply) = control::parse(&clear, limit) else {
            return self.refuse(Refusal::Broken);
        };
        let request = match (stage, reply) {
            (Stage::Confirming, Reply::Commit { hash, host })
                if matches!(self.way, Way::Code(_)) =>
            {
                let (check, nonce) = RequestCheck::answer(*hash.as_bytes());
                self.stage = Stage::Checking(check, host);
                Request::Ask {
                    nonce: nonce.into(),
                    person: self.me.clone(),
                }
            }
            (Stage::Confirming, Reply::Identify) if matches!(self.way, Way::Pass(_)) => {
                self.stage = Stage::Returning;
                Request::Back {
                    person: self.me.clone(),
                }
            }
            (Stage::Confirming, Reply::Identify) => {
                let Way::Receipts(_, keys) = &self.way else {
                    return self.refuse(Refusal::Broken);
                };
                if keys.0.is_empty() || keys.0.len() > MAX_RECEIPTS {
                    return self.refuse(Refusal::Broken);
                }
                self.stage = Stage::CheckingReceipts(keys.0.len());
                Request::Receipts {
                    person: self.me.clone(),
                    keys: keys.clone(),
                }
            }
            (Stage::CheckingReceipts(count), Reply::Receipts(receipts))
                if count == receipts.len() =>
            {
                self.link = None;
                return vec![GuestStep::Receipts(receipts)];
            }
            (Stage::Checking(check, host), Reply::Reveal { nonce }) => {
                let Ok(code) = check.check(nonce.as_bytes(), channel) else {
                    return self.refuse(Refusal::Broken);
                };
                self.stage = Stage::Asking;
                return vec![GuestStep::ShowRequest { code, host }];
            }
            (Stage::Asking | Stage::Returning, Reply::Approved) => {
                self.stage = Stage::Offering;
                return vec![GuestStep::MakeOffer];
            }
            (Stage::Answering(offer), Reply::Answer(answer)) => {
                if Certificates::of(&offer.0, &answer.0).is_err() {
                    return self.refuse(Refusal::Broken);
                }
                self.stage = Stage::Connecting(channel.binding());
                self.link = None;
                return vec![GuestStep::Connect(answer)];
            }
            (_, Reply::Ended) => return self.refuse(Refusal::Ended),
            (_, Reply::Busy) => return self.refuse(Refusal::Busy),
            (_, Reply::Declined) => return self.refuse(Refusal::Declined),
            (_, Reply::Removed) => return self.refuse(Refusal::Removed),
            _ => return self.refuse(Refusal::Broken),
        };
        let sealed = channel.seal(&control::to_json(&request));
        let data = control::wrap(&sealed).expect("a bounded name and nonce fit");
        vec![GuestStep::Identify(ToService::Pass { link: *link, data })]
    }

    /// Takes the description of this side of the connection, after [`GuestStep::MakeOffer`].
    pub fn offered(&mut self, offer: Description) -> Vec<GuestStep> {
        let (Stage::Offering, Some((link, channel))) = (&self.stage, &mut self.link) else {
            return Vec::new();
        };
        let sealed = channel.seal(offer.0.as_bytes());
        self.stage = Stage::Answering(offer);
        let step = Self::pass(*link, &sealed);
        step.map_or_else(|| self.refuse(Refusal::Broken), |step| vec![step])
    }

    /// The connection is open.
    pub fn connected(&mut self) -> Vec<GuestStep> {
        let Stage::Connecting(binding) = &self.stage else {
            return Vec::new();
        };
        self.stage = Stage::Connected(binding.clone());
        vec![GuestStep::Control(control::say(&ToHost::Connected))]
    }

    /// The connection to the host ended, or never opened.
    pub fn disconnected(&mut self) -> Vec<GuestStep> {
        if matches!(self.stage, Stage::Over) {
            return Vec::new();
        }
        self.refuse(self.broken())
    }

    /// The host let this guest in and says who it is. One that says so and can't prove it is false.
    fn enter(
        &mut self,
        identity: Option<HostIdentity>,
        binding: &Binding,
        step: impl FnOnce(Option<HostId>) -> GuestStep,
    ) -> Vec<GuestStep> {
        let id = identity.map(|identity| identity.check(binding)).transpose();
        let Ok(id) = id else {
            return self.refuse(Refusal::Broken);
        };
        self.stage = Stage::In;
        vec![step(id)]
    }

    /// Takes a message of the control channel. One that does not belong there ends it.
    pub fn control(&mut self, message: &[u8]) -> Vec<GuestStep> {
        if self.link.is_some() {
            return self.refuse(Refusal::Broken);
        }
        let message = control::parse(message, MAX_CONTROL);
        let broken = self.broken();
        match (std::mem::replace(&mut self.stage, Stage::Over), message) {
            (Stage::Over, _) => Vec::new(),
            (
                Stage::Connected(binding),
                Some(ToGuest::Admitted {
                    pass,
                    project,
                    identity,
                }),
            ) if matches!(self.way, Way::Code(_)) => self.enter(identity, &binding, |id| {
                GuestStep::Admitted { pass, project, id }
            }),
            (
                Stage::Connected(binding),
                Some(ToGuest::Welcome {
                    host,
                    identity,
                    name,
                }),
            ) if matches!(self.way, Way::Pass(_)) => self.enter(identity, &binding, |id| {
                GuestStep::Welcome { host, id, name }
            }),
            (_, Some(ToGuest::Removed)) => self.refuse(Refusal::Removed),
            (_, Some(ToGuest::Ended)) => self.refuse(Refusal::Ended),
            (_, Some(ToGuest::Elsewhere)) => self.refuse(Refusal::Elsewhere),
            _ => self.refuse(broken),
        }
    }
}
