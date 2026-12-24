//! What all sessions of the app share.

use connection::{Network, Relay, ServiceAddress, Wake};
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Weak};
use storage::fs::Hold;
use uuid::Uuid;

/// How the devices of a session find each other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The signaling service.
    pub service: Option<ServiceAddress>,
    pub relay: Option<Relay>,
    /// Whether to look on the local network and to be found there. A browser never does.
    pub local_network: bool,
}

impl Settings {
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
}

/// The network of the app and the settings for it.
pub struct Device {
    pub(crate) network: Network,
    /// The projects root, where the windows of this device agree on who hosts.
    pub(crate) root: PathBuf,
    /// Sessions that start or connect from now on use these.
    pub settings: Settings,
    #[cfg(not(target_arch = "wasm32"))]
    nearby: Weak<connection::Nearby>,
}

impl Device {
    /// One for the projects root `root`. `wake` is called when there is something to pump,
    /// natively from another thread.
    ///
    /// # Errors
    /// Returns the [`std::io::Error`] of a system that gives no thread.
    pub fn new(wake: Wake, root: PathBuf, settings: Settings) -> std::io::Result<Self> {
        Ok(Self::on(Network::new(wake)?, root, settings))
    }

    /// One that reaches nothing but this device, for tests and debug sessions.
    ///
    /// # Errors
    /// Returns the [`std::io::Error`] of a system that gives no thread.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn within_this_device(
        wake: Wake,
        root: PathBuf,
        settings: Settings,
    ) -> std::io::Result<Self> {
        Ok(Self::on(Network::within_this_device(wake)?, root, settings))
    }

    /// One on `network`, such as one that stays within this device in a test.
    #[must_use]
    pub const fn on(network: Network, root: PathBuf, settings: Settings) -> Self {
        Self {
            network,
            root,
            settings,
            #[cfg(not(target_arch = "wasm32"))]
            nearby: Weak::new(),
        }
    }

    /// Keeps the other windows of this device from hosting `project`, such as while the caller
    /// reads what they stored. `None` while one of them hosts it, or this one does.
    #[must_use]
    pub fn hold(&self, project: Uuid) -> Option<Hold> {
        storage::fs::store().hold(&storage::layout::hosting_path(&self.root, project))
    }

    /// Waits up to a few seconds until everybody was told what was said last, before the app ends.
    /// The caller dropped its sessions.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn finish(self) {
        self.network.finish();
    }

    /// The announcement on the local network, which all hosts of this device share. It ends with
    /// the last of them.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn nearby(&mut self) -> Option<Arc<connection::Nearby>> {
        if !self.settings.local_network {
            return None;
        }
        if let Some(nearby) = self.nearby.upgrade() {
            return Some(nearby);
        }
        match connection::Nearby::new(&self.network) {
            Ok(nearby) => {
                let nearby = Arc::new(nearby);
                self.nearby = Arc::downgrade(&nearby);
                Some(nearby)
            }
            Err(e) => {
                log::warn!("nobody finds this device on the local network: {e}");
                None
            }
        }
    }

    /// Looks for hosts on the local network.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn search(&self) -> Option<connection::Search> {
        let looks = self.settings.local_network;
        looks.then(|| connection::Search::new(&self.network))
    }

    #[cfg(target_arch = "wasm32")]
    #[allow(
        clippy::unused_self,
        reason = "a browser finds nobody on the local network"
    )]
    pub(crate) const fn search(&self) -> Option<connection::Search> {
        None
    }
}
