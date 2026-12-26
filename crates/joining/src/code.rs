//! What a guest has to know: the code of a session, or the pass it got when it was admitted.

use serde::{Deserialize, Serialize};
use signaling::{Room, CODE_SIGNS};

/// A text that is no code. Does not repeat it, since a typing mistake leaves most of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("A code has 8 letters and digits, without O, 0, I and 1.")]
pub struct NoCode;

/// The second half of a code, which only the two devices know. Never shown in a `Debug` output.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Ending(String);

impl TryFrom<String> for Ending {
    type Error = NoCode;

    fn try_from(text: String) -> Result<Self, NoCode> {
        let right = text.len() == 4 && text.bytes().all(|b| CODE_SIGNS.contains(&b));
        right.then_some(Self(text)).ok_or(NoCode)
    }
}

impl Ending {
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

/// 256 random bits, such as those a guest comes back with. Never shown in a `Debug` output.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Secret([u8; 32]);

impl Secret {
    #[must_use]
    pub fn random() -> Self {
        Self(crate::random())
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl From<[u8; 32]> for Secret {
    fn from(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl From<Secret> for String {
    fn from(secret: Secret) -> Self {
        data_encoding::BASE64URL_NOPAD.encode(&secret.0)
    }
}

impl TryFrom<String> for Secret {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let bytes = data_encoding::BASE64URL_NOPAD.decode(text.as_bytes()).ok();
        let bytes = bytes.and_then(|bytes| bytes.try_into().ok());
        bytes.map(Self).ok_or("not 32 bytes in base64")
    }
}

/// How an admitted guest comes back: a room and its secret.
///
/// Only the two and the signaling service on the internet see the room. On a local network a guest
/// asks everybody who announces a host, so there it has another one for each announced name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pass {
    pub room: Room,
    pub secret: Secret,
}

impl Pass {
    #[must_use]
    pub fn random() -> Self {
        Self {
            room: crate::random_name(),
            secret: Secret::random(),
        }
    }

    /// The room on a local network where the host is announced as `place`, or the one of a service
    /// without one. Nobody else can tell that they belong together.
    pub(crate) fn room_at(&self, place: Option<&str>) -> Room {
        let there = place.map(|place| crate::proof::room_at(self.secret.as_bytes(), place));
        there.unwrap_or_else(|| self.room.clone())
    }
}

/// 4 random [`CODE_SIGNS`], of which there are 32, so all are equally likely.
fn random_signs<T: TryFrom<String>>() -> T {
    let signs = crate::random::<4>().map(|b| char::from(CODE_SIGNS[usize::from(b % 32)]));
    let half = T::try_from(signs.iter().collect());
    half.ok().expect("the type is for 4 signs")
}

/// The code of a session, such as `4K7P-WQ2M`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Code {
    /// Where the service finds the host.
    pub room: Room,
    pub ending: Ending,
}

impl Code {
    /// A code with 40 random bits, 20 in each half.
    #[must_use]
    pub fn random() -> Self {
        Self {
            room: random_signs(),
            ending: random_signs(),
        }
    }

    /// Reads a code as somebody types or pastes it. Case, spaces and dashes don't matter.
    ///
    /// # Errors
    /// Returns [`NoCode`] for anything else than 8 signs of a code.
    pub fn parse(text: &str) -> Result<Self, NoCode> {
        let dash = |c: &char| matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}');
        let signs = text.chars().filter(|c| !c.is_whitespace() && !dash(c));
        let signs: String = signs.take(9).map(|c| c.to_ascii_uppercase()).collect();
        let (room, ending) = signs.split_at_checked(4).ok_or(NoCode)?;
        let room = Room::try_from(room.to_owned()).map_err(|_| NoCode)?;
        let ending = Ending::try_from(ending.to_owned())?;
        Ok(Self { room, ending })
    }

    /// As people read it, two groups of four with a dash between.
    #[must_use]
    pub fn text(&self) -> String {
        format!("{}-{}", self.room.as_str(), self.ending.0)
    }
}

hidden!(Ending, Secret);
