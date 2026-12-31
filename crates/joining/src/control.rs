//! What the two sides tell each other on the control channel of their connection, and what they
//! pass through the service before.

use crate::code::{Pass, Secret};
use crate::proof::HostIdentity;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use signaling::Sealed;
use uuid::Uuid;

texts::area!(words, "joining");

/// The most bytes of one message on the control channel, checked before it is parsed.
pub const MAX_CONTROL: usize = 2 * 1024;

/// The most characters of a display name.
pub const MAX_NAME: usize = 60;

/// A text that is no [`Name`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{}", words::joining_bad_name(MAX_NAME))]
pub struct BadName;

/// The display name of a user, which can stand in a sentence: it shows, on one line, is not too long
/// and has none of the characters that turn the direction of the text after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Name(String);

/// Whether `c` can't stand in a name inside a sentence: it is a control character, breaks the line
/// or turns the direction of the text after it.
#[must_use]
pub const fn unfit(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}')
        || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

impl Name {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Name {
    type Error = BadName;

    fn try_from(text: String) -> Result<Self, BadName> {
        // Blank, though `char::is_whitespace` does not count them.
        let blank = |c| {
            matches!(
                c,
                '\u{ad}' | '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            ) || matches!(c, '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2800}')
                || matches!(c, '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}')
                || matches!(c, '\u{feff}' | '\u{ffa0}' | '\u{e0000}'..='\u{e0fff}')
        };
        let name = text.trim();
        let shows = name.chars().any(|c| !c.is_whitespace() && !blank(c));
        let long = name.chars().nth(MAX_NAME).is_some();
        if !shows || long || name.contains(unfit) {
            return Err(BadName);
        }
        Ok(Self(name.to_owned()))
    }
}

/// Who asks. Both only label: anybody may write any name, and everyone in a session knows
/// everyone's user id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub user: Uuid,
    pub name: Name,
}

/// A message for the control channel.
#[derive(Clone, PartialEq, Eq)]
pub struct Control(Vec<u8>);

impl Control {
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// The description of one side of a `WebRTC` connection (SDP), with all its addresses.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Description(pub String);

hidden!(Control, Description);

/// At most 160 pairs of a clock and a session id, even with 20 digit clocks and
/// a full name, fit in one sealed message. A longer list needs another link.
pub const MAX_RECEIPTS: usize = 160;

/// Keys of the guest's own entries, in the order to answer them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inquiry(pub Vec<(u64, Uuid)>);

hidden!(Inquiry);

/// One status per key. All have the same size so the service cannot tell the answer by length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Receipt {
    #[serde(rename = "s")]
    Stored,
    #[serde(rename = "h")]
    Held,
    #[serde(rename = "r")]
    Refused,
}

/// From the guest over the sealed signaling link.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    Ask { nonce: Secret, person: Person },
    Back { person: Person },
    Receipts { person: Person, keys: Inquiry },
}

/// From the host over the same link. Only the answer contains addresses.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Commit { hash: Secret, host: Name },
    Identify,
    Reveal { nonce: Secret },
    Approved,
    Receipts(Vec<Receipt>),
    Answer(Description),
    Ended,
    Busy,
    Declined,
    Removed,
}

/// From the guest over the direct connection. Its identity is already fixed.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToHost {
    Connected,
}

/// From the host over the direct connection.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToGuest {
    Admitted {
        pass: Pass,
        project: Name,
        /// Hosts of earlier builds have none, and guests of those skip it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identity: Option<HostIdentity>,
    },
    Welcome {
        host: Name,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identity: Option<HostIdentity>,
        /// What the guest called themselves when they were let in, under which they write. As new
        /// as `identity`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<Name>,
    },
    Removed,
    Ended,
    Elsewhere,
}

/// Reads a message of the other side, or `None` when this version does not have it.
pub fn parse<T: DeserializeOwned>(message: &[u8], most: usize) -> Option<T> {
    let fits = message.len() <= most;
    fits.then(|| serde_json::from_slice(message).ok()).flatten()
}

pub fn to_json(message: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(message).expect("the messages hold only text")
}

/// `message` for the control channel.
pub fn say(message: &impl Serialize) -> Control {
    Control(to_json(message))
}

/// `bytes` as the service passes them on, or `None` when they are too many.
pub fn wrap(bytes: &[u8]) -> Option<Sealed> {
    let text = data_encoding::BASE64URL_NOPAD.encode(bytes);
    Sealed::try_from(text).ok()
}

pub fn unwrap(sealed: &Sealed) -> Option<Vec<u8>> {
    let text = sealed.as_str().as_bytes();
    data_encoding::BASE64URL_NOPAD.decode(text).ok()
}
