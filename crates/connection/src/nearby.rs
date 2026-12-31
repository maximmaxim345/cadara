//! The local network, on which two desktop apps find each other without a service on the internet:
//! the app of a host is a signaling service itself and announces it.

use crate::{Network, ServiceAddress};
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use signaling::{Limits, Options, Service};
use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

const KIND: &str = "_cadara._tcp.local.";
/// Hosts a search tells of at most, so that a device that plays many costs no more.
const MOST_FOUND: usize = 16;
/// Addresses it takes of one host.
const MOST_ADDRESSES: usize = 4;
/// How long the thread of the network may take to listen.
const PATIENCE: Duration = Duration::from_secs(5);

/// Why this device can't be found on its local network.
#[derive(Debug, thiserror::Error)]
pub enum NotNearby {
    #[error("The service for the local network did not start: {0}")]
    Service(#[from] signaling::StartError),
    #[error("The service for the local network has no address: {0}")]
    Address(#[from] std::io::Error),
    #[error("This device can't be announced on the local network: {0}")]
    Announcement(#[from] mdns_sd::Error),
    #[error("The service for the local network did not answer.")]
    Silent,
}

/// What finds and announces, on a thread of its own that ends with it.
struct Finder(ServiceDaemon);

impl Finder {
    fn new(only_this_device: bool) -> Result<Self, mdns_sd::Error> {
        let finder = Self(ServiceDaemon::new()?);
        if only_this_device {
            finder.0.disable_interface(IfKind::All)?;
            finder.0.enable_interface(IfKind::LoopbackV4)?;
        } else {
            // It would only lead to the guest's own device.
            finder.0.disable_interface(IfKind::LoopbackV4)?;
            // The service listens on IPv4.
            finder.0.disable_interface(IfKind::IPv6)?;
        }
        Ok(finder)
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        // It also takes an announcement back.
        let _ = self.0.shutdown();
    }
}

/// This device as a signaling service that others on its local network find, until it is dropped.
/// The announcement tells nothing but a port. All sessions of this device share one.
pub struct Nearby {
    address: ServiceAddress,
    name: String,
    _finder: Finder,
    /// Dropped to end the service.
    _stop: oneshot::Sender<()>,
    _network: Network,
}

impl Nearby {
    /// Starts the service on a free port and announces it.
    ///
    /// Success does not mean that others can find this device: nothing tells when the system
    /// refuses the announcement, as macOS does without the user's permission.
    ///
    /// # Errors
    /// Returns [`NotNearby`] when the service can't listen or a thread does not start.
    pub fn new(network: &Network) -> Result<Self, NotNearby> {
        let only_this_device = network.is_within_this_device();
        let everywhere = if only_this_device {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        let options = Options {
            listen: SocketAddr::from((everywhere, 0)),
            stun: None,
            behind_proxy: false,
            // The web app reaches no listener without TLS, and other pages have no business here.
            refuse_pages: true,
            limits: Limits {
                // Anybody on the network may use them up, and an app started from the Finder of
                // macOS has 256 file handles for everything.
                connections: 100,
                rooms: 5_000,
                rooms_per_address: 5_000,
                opens_per_minute: 5_000,
                misses_per_minute: 5_000,
                only_own_hosts: true,
                ..Limits::default()
            },
        };
        let (started, starts) = std::sync::mpsc::sync_channel(1);
        let (stop, stopped) = oneshot::channel::<()>();
        network.spawn(async move {
            let service = match Service::bind(options).await {
                Ok(service) => service,
                Err(error) => {
                    let _ = started.send(Err(error.into()));
                    return;
                }
            };
            let _ = started.send(service.address().map_err(NotNearby::from));
            tokio::select! {
                () = service.run() => {}
                _ = stopped => {}
            }
        });
        let at = starts.recv_timeout(PATIENCE);
        let port = at.map_err(|_| NotNearby::Silent)??.port();

        let finder = Finder::new(only_this_device)?;
        // Neither the name of the device nor one that stays the same.
        let name = Uuid::new_v4().simple().to_string();
        let host = format!("{name}.local.");
        let own = if only_this_device { "127.0.0.1" } else { "" };
        let mut info = ServiceInfo::new(KIND, &name, &host, own, port, None)?;
        // Nobody else has this name.
        info.set_requires_probe(false);
        let info = if only_this_device {
            info
        } else {
            info.enable_addr_auto()
        };
        finder.0.register(info)?;
        Ok(Self {
            address: ServiceAddress::here(SocketAddr::from((Ipv4Addr::LOCALHOST, port))),
            name,
            _finder: finder,
            _stop: stop,
            _network: network.clone(),
        })
    }

    /// Where the hosts of this device listen.
    #[must_use]
    pub const fn address(&self) -> &ServiceAddress {
        &self.address
    }

    /// The random name it is announced as, another one each time.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// A host announced on the local network, by whoever says so.
#[derive(Clone, Debug)]
pub struct Found {
    /// The name it is announced as.
    pub name: String,
    /// Any of them may lead to it.
    pub addresses: Vec<ServiceAddress>,
}

/// Looks for hosts on the local network, until it is dropped.
pub struct Search {
    found: mpsc::Receiver<Found>,
    /// Dropped to end it.
    _stop: oneshot::Sender<()>,
    _network: Network,
}

impl Search {
    /// Starts to look. Without access to the local network it finds nobody.
    #[must_use]
    pub fn new(network: &Network) -> Self {
        let (to_app, found) = mpsc::channel(MOST_FOUND);
        let (stop, stopped) = oneshot::channel::<()>();
        let only_this_device = network.is_within_this_device();
        let wake = network.waker();
        network.spawn(async move {
            let search = async {
                let finder = Finder::new(only_this_device)?;
                let events = finder.0.browse(KIND)?;
                let mut names = HashSet::new();
                while let Ok(event) = events.recv_async().await {
                    let ServiceEvent::ServiceResolved(host) = event else {
                        continue;
                    };
                    let name = host.get_fullname();
                    if names.contains(name) || names.len() == MOST_FOUND {
                        continue;
                    }
                    let at = host.get_addresses_v4().into_iter();
                    let at = at.filter(|ip| usable(*ip, only_this_device));
                    let at = at.map(|ip| ServiceAddress::here((ip, host.get_port()).into()));
                    let addresses: Vec<_> = at.take(MOST_ADDRESSES).collect();
                    if !addresses.is_empty() {
                        names.insert(name.to_owned());
                        let name = name.strip_suffix(KIND).unwrap_or(name);
                        let name = name.trim_end_matches('.').to_owned();
                        let _ = to_app.send(Found { name, addresses }).await;
                        wake();
                    }
                }
                Ok::<_, mdns_sd::Error>(())
            };
            tokio::select! {
                result = search => if let Err(error) = result {
                    log::info!("Nobody can be found on the local network: {error}");
                },
                _ = stopped => {}
            }
        });
        Self {
            found,
            _stop: stop,
            _network: network.clone(),
        }
    }

    /// One that found `hosts` already, for tests.
    #[must_use]
    pub fn found_already(network: &Network, hosts: Vec<Found>) -> Self {
        let (to_app, found) = mpsc::channel(hosts.len().max(1));
        for host in hosts {
            let _ = to_app.try_send(host);
        }
        Self {
            found,
            _stop: oneshot::channel().0,
            _network: network.clone(),
        }
    }

    pub(crate) fn found(&mut self) -> Option<Found> {
        self.found.try_recv().ok()
    }
}

/// Whether `ip` can be another device on a local network. Anybody may announce anything, also the
/// guest's own device or one on the internet.
const fn usable(ip: Ipv4Addr, only_this_device: bool) -> bool {
    if only_this_device {
        ip.is_loopback()
    } else {
        ip.is_private() || ip.is_link_local()
    }
}
