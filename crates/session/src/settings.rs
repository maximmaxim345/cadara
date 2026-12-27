//! How the devices of a session find each other, and the file that keeps what the user chose.

use crate::{read_state, ReadStateError};
use connection::{Relay, ServiceAddress};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

/// Version of the file.
const VERSION: u32 = 1;

/// How the devices of a session find each other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The signaling service.
    pub service: Option<ServiceAddress>,
    pub relay: Option<Relay>,
    /// Whether to look on the local network and to be found there. A browser never does.
    pub local_network: bool,
}

/// What the file holds. Only a missing service follows the one of the build.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    /// Empty when the user wants no service, and missing when they use the one of the build.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    service: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    relay: Option<StoredRelay>,
    local_network: bool,
}

/// Only a missing field can select the defaults. An explicit JSON `null` is invalid.
fn present<'de, D, T>(from: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(from).map(Some)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRelay {
    address: String,
    user: String,
    password: String,
}

impl Settings {
    /// The signaling service, unless it is the one everybody with this build uses anyway.
    #[must_use]
    pub fn own_service(&self) -> Option<&ServiceAddress> {
        let service = self.service.as_ref()?;
        (Self::of_this_build().service.as_ref() != Some(service)).then_some(service)
    }

    /// Those of a build: the service named by `CADARA_SIGNALING_URL` when it was compiled, if any.
    #[must_use]
    pub fn of_this_build() -> Self {
        let service = option_env!("CADARA_SIGNALING_URL").filter(|address| !address.is_empty());
        let service = service.and_then(|address| {
            let parsed = ServiceAddress::parse(address);
            parsed
                .inspect_err(|e| {
                    log::error!("the signaling service of this build is unusable: {e}");
                })
                .ok()
        });
        Self {
            service,
            relay: None,
            local_network: true,
        }
    }

    /// Those the user chose on this install, or those of the build when there is no file.
    ///
    /// # Errors
    /// Returns [`ReadStateError`] when the file or an address in it doesn't read.
    pub fn stored(root: &Path) -> Result<Self, ReadStateError> {
        Self::read(&storage::layout::connection_path(root)).map(|(settings, _)| settings)
    }

    /// Reads the settings and whether the service follows the one of the build.
    fn read(path: &Path) -> Result<(Self, bool), ReadStateError> {
        let store = storage::fs::store();
        let bytes = match store.read(path) {
            Ok(bytes) => bytes,
            // In the browser a directory also reads as NotFound.
            Err(e) if e.kind() == io::ErrorKind::NotFound && !store.exists(path) => {
                return Ok((Self::of_this_build(), true));
            }
            Err(e) => return Err(e.into()),
        };
        let file: File = read_state(&bytes, VERSION)?;
        if file.version != VERSION {
            return Err(ReadStateError::Damaged);
        }
        let service = match file.service.as_deref() {
            None => Self::of_this_build().service,
            Some("") => None,
            Some(address) => {
                Some(ServiceAddress::parse(address).map_err(|_| ReadStateError::Damaged)?)
            }
        };
        let relay = file
            .relay
            .map(|relay| Relay::new(&relay.address, &relay.user, &relay.password))
            .transpose()
            .map_err(|_| ReadStateError::Damaged)?;
        let settings = Self {
            service,
            relay,
            local_network: file.local_network,
        };
        Ok((settings, file.service.is_none()))
    }

    /// Keeps these for the next start.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the write.
    pub fn store(&self, root: &Path) -> io::Result<()> {
        let path = storage::layout::connection_path(root);
        let service = if self.service.is_some() {
            self.own_service()
                .map(|address| address.as_str().to_owned())
        } else {
            // Even in a build without a service, clearing one must keep it off in later builds.
            let keeps_default = Self::of_this_build().service.is_none()
                && matches!(Self::read(&path), Ok((_, true)));
            (!keeps_default).then(String::new)
        };
        let file = File {
            version: VERSION,
            service,
            relay: self.relay.as_ref().map(|relay| StoredRelay {
                address: relay.address().to_owned(),
                user: relay.user().to_owned(),
                password: relay.password().to_owned(),
            }),
            local_network: self.local_network,
        };
        let store = storage::fs::store();
        store.create_dir_all(&storage::layout::library_dir(root))?;
        store.write_atomic(&path, &serde_json::to_vec_pretty(&file)?)
    }
}
