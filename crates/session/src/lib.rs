//! The live session of a project (`docs/specs/sessions.md`), without a UI.
//!
//! - [`HostSession`] runs the session of a project of this device: it lets guests in, says what
//!   each may write and passes on what they write.
//! - [`GuestSession`] takes part in the session of somebody else, from the code to every later
//!   time the project is open.
//! - [`Device`] is what all sessions of the app share: the network and the [`Settings`] for it.
//!
//! Both hold the connections (`connection`) and the [`sync::Peer`] of one project. The caller owns
//! the project and lends it for each `pump`, which never waits for a network. What a session keeps
//! lies in a file of the project folder ([`storage::layout::HOST_STATE`],
//! [`storage::layout::JOIN_STATE`]), which holds secrets and is in no export and no copy. Which
//! files stay on this device lies beside it, also for copies ([`storage::layout::WITHHELD`]).
#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

mod device;
mod files;
mod guest;
mod host;
mod settings;
mod withheld;

pub use connection::{BadAddress, NotJoined, Relay, ServiceAddress, ServiceState};
pub use device::Device;
pub use files::DeviceFiles;
pub use guest::{GuestNews, GuestSession, Over, Stage, Trouble};
pub use host::{
    HostNews, HostSession, HostedElsewhere, NotLetIn, NotStarted, Participant, Request, Service,
};
pub use joining::{Caller, Code, Name, Person, Refusal, CODE_SIGNS};
pub use settings::Settings;
pub use sync::Waited;
pub use withheld::{keep_withheld_of_copy, withheld_in};

/// The code both screens show for one request, such as "HNC-PG5".
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "String", into = "String")]
pub struct RequestCode(String);

impl From<String> for RequestCode {
    /// Reads one a session kept. Older builds wrote a space in place of the dash.
    fn from(kept: String) -> Self {
        Self(kept.replace(' ', "-"))
    }
}

impl From<RequestCode> for String {
    fn from(code: RequestCode) -> Self {
        code.0
    }
}

impl RequestCode {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for RequestCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RequestCode")
    }
}

/// Error reading back what a session kept.
#[derive(Debug, thiserror::Error)]
pub enum ReadStateError {
    #[error("The file could not be read: {0}.")]
    Io(#[from] std::io::Error),
    #[error("The file is damaged.")]
    Damaged,
    #[error("The file is from a newer version of Hinagata.")]
    Newer,
    /// The address of the signaling service in it is one this build does not use.
    #[error(transparent)]
    Address(#[from] BadAddress),
    #[error(transparent)]
    Admission(#[from] project::ReadBesideError),
}

/// Reads the version of a state file before anything else of it, then the file.
fn read_state<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    version: u32,
) -> Result<T, ReadStateError> {
    #[derive(serde::Deserialize)]
    struct Version {
        version: u32,
    }
    // Their errors would repeat what the file holds.
    let read: Version = serde_json::from_slice(bytes).map_err(|_| ReadStateError::Damaged)?;
    if read.version > version {
        return Err(ReadStateError::Newer);
    }
    serde_json::from_slice(bytes).map_err(|_| ReadStateError::Damaged)
}
