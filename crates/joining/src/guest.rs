//! What a guest does, from a code or a pass to an open connection the host lets in.

use crate::code::{Code, Pass};
use crate::control::{
    self, Control, Description, Name, Person, Reply, ToGuest, ToHost, MAX_CONTROL,
};
use crate::proof::{self, Certificates, GuestProof, RequestCheck, RequestCode, Unproven};
use signaling::{FromService, LinkId, Room, Sealed, ToService, MAX_SEALED, PROTOCOL};

/// Hosts one typed code may be offered to at most, such as those on the local network. Each can
/// test one ending with the offer of a guest, so a device that plays many gets no more guesses.
pub const MOST_HOSTS: usize = 5;

/// With what a guest comes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// Asks the host's user to be let in. A user types it for one [`Guest`], or for up to
    /// [`MOST_HOSTS`] at once.
    Code(Code),
    /// Was let in before.
    Pass(Pass),
}

impl Way {
    fn room(&self, place: Option<&str>) -> Room {
        match self {
            Self::Code(code) => code.room.clone(),
            Self::Pass(pass) => pass.room_at(place),
        }
    }

    const fn password(&self) -> &[u8] {
        match self {
            Self::Code(code) => code.ending.as_bytes(),
            Self::Pass(pass) => pass.secret.as_bytes(),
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
    /// of this name.
    Admitted { pass: Pass, project: Name },
    /// The host knows the guest, who goes on receiving the project.
    Welcome { host: Name },
    /// It is over. The caller closes the connections.
    Refused(Refusal),
}

enum Stage {
    Start,
    Joining,
    Proving(LinkId, GuestProof),
    Offering(LinkId, proof::ToHost),
    Answering(LinkId, proof::FromHost, Description),
    Connecting(Certificates),
    /// Connected with a code, waits for the hash of the host's nonce.
    Listening(Certificates),
    /// Waits for the host's nonce, bound by its hash.
    Checking(RequestCheck, Certificates, Name),
    Asking,
    Returning,
    In,
    Over,
}

/// A guest on its way into a session.
pub struct Guest {
    way: Way,
    room: Room,
    me: Person,
    stage: Stage,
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
        }
    }

    fn refuse(&mut self, why: Refusal) -> Vec<GuestStep> {
        self.stage = Stage::Over;
        vec![GuestStep::Refused(why)]
    }

    /// What it means that the connection ends now.
    const fn broken(&self) -> Refusal {
        match self.stage {
            Stage::Start
            | Stage::Joining
            | Stage::Proving(..)
            | Stage::Offering(..)
            | Stage::In => Refusal::Lost,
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
            FromService::Gone { link } => match self.stage {
                Stage::Proving(on, _) | Stage::Offering(on, _) | Stage::Answering(on, ..)
                    if on == link =>
                {
                    self.refuse(self.broken())
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// The connection to the service ended.
    pub fn service_lost(&mut self) -> Vec<GuestStep> {
        match self.stage {
            Stage::Start
            | Stage::Joining
            | Stage::Proving(..)
            | Stage::Offering(..)
            | Stage::Answering(..) => self.refuse(self.broken()),
            _ => Vec::new(),
        }
    }

    fn passed(&mut self, from: LinkId, data: &Sealed) -> Vec<GuestStep> {
        let bytes = control::unwrap(data);
        match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Proving(link, proof) if link == from => {
                match bytes
                    .ok_or(Unproven::Wrong)
                    .and_then(|bytes| proof.finish(&bytes))
                {
                    Ok(seal) => {
                        self.stage = Stage::Offering(link, seal);
                        vec![GuestStep::MakeOffer]
                    }
                    Err(why) => self.unproven(why),
                }
            }
            Stage::Answering(link, seal, offer) if link == from => {
                let reply = bytes
                    .ok_or(Unproven::Wrong)
                    .and_then(|bytes| seal.open(&bytes));
                match reply.map(|reply| control::parse(&reply, MAX_SEALED)) {
                    Ok(Some(Reply::Answer(answer))) => {
                        match Certificates::of(&offer.0, &answer.0) {
                            Ok(certificates) => {
                                self.stage = Stage::Connecting(certificates);
                                vec![GuestStep::Connect(answer)]
                            }
                            Err(why) => self.unproven(why),
                        }
                    }
                    Ok(Some(Reply::Ended)) => self.refuse(Refusal::Ended),
                    Ok(Some(Reply::Busy)) => self.refuse(Refusal::Busy),
                    // It was sealed with the right key, so it is a later version.
                    Ok(None) => self.refuse(Refusal::Update),
                    Err(why) => self.unproven(why),
                }
            }
            stage => {
                self.stage = stage;
                Vec::new()
            }
        }
    }

    /// Takes the description of this side of the connection, after [`GuestStep::MakeOffer`].
    pub fn offered(&mut self, offer: Description) -> Vec<GuestStep> {
        match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Offering(link, seal) => {
                let (answer, sealed) = seal.seal(offer.0.as_bytes());
                self.stage = Stage::Answering(link, answer, offer);
                let step = Self::pass(link, &sealed);
                step.map_or_else(|| self.refuse(Refusal::Lost), |step| vec![step])
            }
            stage => {
                self.stage = stage;
                Vec::new()
            }
        }
    }

    /// The connection is open.
    pub fn connected(&mut self) -> Vec<GuestStep> {
        let Stage::Connecting(certificates) = self.stage else {
            return Vec::new();
        };
        if matches!(self.way, Way::Code(_)) {
            self.stage = Stage::Listening(certificates);
            return Vec::new();
        }
        self.stage = Stage::Returning;
        let person = self.me.clone();
        vec![GuestStep::Control(control::say(&ToHost::Back { person }))]
    }

    /// The connection to the host ended, or never opened.
    pub fn disconnected(&mut self) -> Vec<GuestStep> {
        if matches!(self.stage, Stage::Over) {
            return Vec::new();
        }
        self.refuse(self.broken())
    }

    /// Takes a message of the control channel. One that does not belong there ends it.
    pub fn control(&mut self, message: &[u8]) -> Vec<GuestStep> {
        let message = control::parse(message, MAX_CONTROL);
        let broken = self.broken();
        match (std::mem::replace(&mut self.stage, Stage::Over), message) {
            (Stage::Over, _) => Vec::new(),
            (Stage::Listening(certificates), Some(ToGuest::Commit { hash, host })) => {
                let (check, nonce) = RequestCheck::answer(*hash.as_bytes());
                self.stage = Stage::Checking(check, certificates, host);
                let (nonce, person) = (nonce.into(), self.me.clone());
                let message = ToHost::Ask { nonce, person };
                vec![GuestStep::Control(control::say(&message))]
            }
            (Stage::Checking(check, certificates, host), Some(ToGuest::Reveal { nonce })) => {
                match check.check(nonce.as_bytes(), &certificates) {
                    Ok(code) => {
                        self.stage = Stage::Asking;
                        vec![GuestStep::ShowRequest { code, host }]
                    }
                    Err(_) => self.refuse(broken),
                }
            }
            (Stage::Asking, Some(ToGuest::Admitted { pass, project })) => {
                self.stage = Stage::In;
                vec![GuestStep::Admitted { pass, project }]
            }
            (Stage::Returning, Some(ToGuest::Welcome { host })) => {
                self.stage = Stage::In;
                vec![GuestStep::Welcome { host }]
            }
            (_, Some(ToGuest::Declined)) => self.refuse(Refusal::Declined),
            (_, Some(ToGuest::Removed)) => self.refuse(Refusal::Removed),
            (_, Some(ToGuest::Ended)) => self.refuse(Refusal::Ended),
            (_, Some(ToGuest::Elsewhere)) => self.refuse(Refusal::Elsewhere),
            _ => self.refuse(broken),
        }
    }
}
