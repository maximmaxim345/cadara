//! What peers and the service send each other, as JSON.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fmt;

/// The version of these messages, told in [`FromService::Hello`].
pub const PROTOCOL: u32 = 1;

/// The letters and digits of a code, without O, 0, I and 1, which look alike.
pub const CODE_SIGNS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// The most bytes two peers hand each other at once.
pub const MAX_SEALED: usize = 16 * 1024;

/// The most bytes of one message, checked before it is parsed.
pub const MAX_MESSAGE: usize = MAX_SEALED + 1024;

/// A message longer than [`MAX_MESSAGE`], or one this version does not have. Says nothing of what
/// it held, since that may be half of a code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The message is not one of this version.")]
pub struct Unreadable;

/// A text that is not a [`Room`], a [`Claim`] or [`Sealed`]. Does not repeat it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The text has the wrong form.")]
pub struct Invalid;

/// The type of a text that never shows in a `Debug` output, checked when it is made or read.
macro_rules! hidden_text {
    ($(#[$doc:meta])* $name:ident, $valid:expr) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String")]
        pub struct $name(String);

        impl $name {
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = Invalid;

            fn try_from(text: String) -> Result<Self, Invalid> {
                let valid: fn(&str) -> bool = $valid;
                if valid(&text) { Ok(Self(text)) } else { Err(Invalid) }
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({} bytes)", stringify!($name), self.0.len())
            }
        }
    };
}

fn is_hex_128(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

hidden_text!(
    /// Where a host waits for guests: the first half of a code (4 of [`CODE_SIGNS`]), or the 128
    /// random bits in hex a guest who comes back was given.
    Room,
    |text| (text.len() == 4 && text.bytes().all(|b| CODE_SIGNS.contains(&b))) || is_hex_128(text)
);

hidden_text!(
    /// With which a host takes its rooms back after it lost the service, 128 random bits in hex.
    Claim,
    is_hex_128
);

hidden_text!(
    /// What one peer hands the other. The service passes it on as it is.
    Sealed,
    |text| text.len() <= MAX_SEALED
);

/// One introduction of a guest to a host, named alike towards both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LinkId(pub u64);

/// What a peer sends the service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToService {
    /// Waits for guests in `room`, also again after a lost connection, with the same `claim`.
    Open { room: Room, claim: Claim },
    /// No longer waits in `room`.
    Close { room: Room },
    /// Asks for the host in `room`.
    Join { room: Room },
    /// Hands `data` to the other peer of `link`.
    Pass { link: LinkId, data: Sealed },
    /// Is done with `link`.
    Leave { link: LinkId },
}

/// What the service sends a peer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromService {
    /// The first message, with the UDP port where the same host answers STUN requests.
    Hello { protocol: u32, stun: Option<u16> },
    /// Guests who join `room` come to this host now.
    Opened { room: Room },
    /// Another host waits in `room`.
    Taken { room: Room },
    /// The same host opened `room` over a newer connection, which has it now.
    Replaced { room: Room },
    /// A guest joined `room`.
    Guest { room: Room, link: LinkId },
    /// The host in `room` knows of this guest.
    Joined { room: Room, link: LinkId },
    /// No host waits in `room` now.
    Absent { room: Room },
    /// Too many ask at once, in `room` or from this address. Later it may work.
    Busy { room: Room },
    /// What the other peer of `link` handed over.
    Pass { link: LinkId, data: Sealed },
    /// The other peer of `link` is gone, or the link passed all it may.
    Gone { link: LinkId },
}

fn parse<T: DeserializeOwned>(text: &str) -> Result<T, Unreadable> {
    if text.len() > MAX_MESSAGE {
        return Err(Unreadable);
    }
    serde_json::from_str(text).map_err(|_| Unreadable)
}

fn to_json(message: &impl Serialize) -> String {
    serde_json::to_string(message).expect("the messages hold only text and numbers")
}

impl ToService {
    /// # Errors
    /// Returns [`Unreadable`] for a text above [`MAX_MESSAGE`] or not of this version.
    pub fn parse(text: &str) -> Result<Self, Unreadable> {
        parse(text)
    }

    #[must_use]
    pub fn to_json(&self) -> String {
        to_json(self)
    }
}

impl FromService {
    /// # Errors
    /// Returns [`Unreadable`] for a text above [`MAX_MESSAGE`] or not of this version.
    pub fn parse(text: &str) -> Result<Self, Unreadable> {
        parse(text)
    }

    #[must_use]
    pub fn to_json(&self) -> String {
        to_json(self)
    }
}
