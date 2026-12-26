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

/// What the file holds. A build that names another service changes it for all who chose none.
#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    /// Empty when the user wants no service, and missing when they use the one of the build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relay: Option<StoredRelay>,
    local_network: bool,
}

#[derive(Serialize, Deserialize)]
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

    /// Those the user chose on this install, whose projects root is `root`, else those of the
    /// build. An address this version can't use counts as not chosen.
    ///
    /// # Errors
    /// Returns [`ReadStateError`] when there is a file that does not read.
    pub fn stored(root: &Path) -> Result<Self, ReadStateError> {
        let build = Self::of_this_build();
        let path = storage::layout::connection_path(root);
        if !storage::fs::store().exists(&path) {
            return Ok(build);
        }
        let file: File = read_state(&storage::fs::store().read(&path)?, VERSION)?;
        let service = match file.service.as_deref() {
            None => build.service,
            Some("") => None,
            Some(address) => ServiceAddress::parse(address).ok().or(build.service),
        };
        let relay = file
            .relay
            .and_then(|relay| Relay::new(&relay.address, &relay.user, &relay.password).ok());
        Ok(Self {
            service,
            relay,
            local_network: file.local_network,
        })
    }

    /// Keeps these for the next start.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the write.
    pub fn store(&self, root: &Path) -> io::Result<()> {
        let address = self.service.as_ref().map(ServiceAddress::as_str);
        let file = File {
            version: VERSION,
            service: (self.service != Self::of_this_build().service)
                .then(|| address.unwrap_or_default().to_owned()),
            relay: self.relay.as_ref().map(|relay| StoredRelay {
                address: relay.address().to_owned(),
                user: relay.user().to_owned(),
                password: relay.password().to_owned(),
            }),
            local_network: self.local_network,
        };
        let store = storage::fs::store();
        store.create_dir_all(&storage::layout::library_dir(root))?;
        let path = storage::layout::connection_path(root);
        store.write_atomic(&path, &serde_json::to_vec_pretty(&file)?)
    }
}
