//! The addresses a user enters under `Connection settings…`.

use signaling::MAX_SEALED;
use std::net::Ipv4Addr;
use url::{Host, Url};

texts::area!(words, "sessions");

/// An address the app can't use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BadAddress {
    #[error("{}", words::sessions_service_address_error())]
    Service,
    /// One without encryption that may lead through the internet, where anybody on the way sees the
    /// first half of the code and can keep people apart.
    #[error("{}", words::sessions_service_unencrypted())]
    Unencrypted,
    #[error("{}", words::sessions_relay_address_error())]
    Relay,
}

/// The address of a signaling service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceAddress(Url);

impl ServiceAddress {
    /// Takes `wss://`, and natively also `ws://` for a service on the local network.
    ///
    /// # Errors
    /// Returns [`BadAddress::Unencrypted`] for `ws://` to anywhere else, and
    /// [`BadAddress::Service`] for what is no address of a service.
    pub fn parse(text: &str) -> Result<Self, BadAddress> {
        let url = Url::parse(text.trim()).map_err(|_| BadAddress::Service)?;
        let plain = url.scheme() == "ws" && cfg!(not(target_arch = "wasm32"));
        let secret = !url.username().is_empty() || url.password().is_some();
        if !(plain || url.scheme() == "wss") || url.host().is_none() || secret {
            return Err(BadAddress::Service);
        }
        if plain && !url.host().is_some_and(|host| is_local(&host)) {
            return Err(BadAddress::Unencrypted);
        }
        Ok(Self(url))
    }

    /// One on this device or on its local network.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn here(at: std::net::SocketAddr) -> Self {
        Self(Url::parse(&format!("ws://{at}")).expect("an address and a port make a URL"))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Where its STUN responder answers, on the UDP port `port`.
    #[must_use]
    pub fn stun(&self, port: u16) -> String {
        let host = self.0.host().map(|host| host.to_string());
        format!("stun:{}:{port}", host.unwrap_or_default())
    }
}

/// Whether `host` can only be this device or one on a network of the user's, also one of a VPN. A
/// name counts when none on the internet can be like it.
fn is_local(host: &Host<&str>) -> bool {
    let v4 = |ip: Ipv4Addr| {
        // Shared among the customers of a carrier or the devices of a VPN such as Tailscale.
        let shared = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
        ip.is_loopback() || ip.is_private() || ip.is_link_local() || shared
    };
    match host {
        Host::Ipv4(ip) => v4(*ip),
        Host::Ipv6(ip) => ip.to_ipv4_mapped().map_or_else(
            || ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
            v4,
        ),
        Host::Domain(name) => {
            let name = name.trim_end_matches('.');
            let last = name.rsplit('.').next();
            // One label is a name the router or the system knows.
            !name.contains('.')
                || name.ends_with(".home.arpa")
                || matches!(last, Some("local" | "localhost" | "lan" | "internal"))
        }
    }
}

/// A relay (TURN) of the user, for networks that let no direct connection through.
#[derive(Clone, PartialEq, Eq)]
pub struct Relay {
    pub(crate) address: String,
    pub(crate) user: String,
    pub(crate) password: String,
    /// Distinct from a relay configured with an empty password.
    password_missing: bool,
}

impl Relay {
    /// # Errors
    /// Returns [`BadAddress::Relay`] when `address` is not one of a relay.
    pub fn new(address: &str, user: &str, password: &str) -> Result<Self, BadAddress> {
        let address = address.trim();
        let (scheme, rest) = address.split_once(':').ok_or(BadAddress::Relay)?;
        // A relay has no `//`, with which `Url` reads host and port.
        let url = Url::parse(&format!("wss://{rest}")).map_err(|_| BadAddress::Relay)?;
        let named = match url.host() {
            Some(Host::Domain(name)) => !name.is_empty(),
            host => host.is_some(),
        };
        let known = matches!(scheme, "turn" | "turns") && !rest.starts_with('/');
        // The browser keeps this address across reloads. It must not carry a password.
        if cfg!(target_arch = "wasm32") && rest.contains('@') {
            return Err(BadAddress::Relay);
        }
        let query = matches!(url.query(), None | Some("transport=udp" | "transport=tcp"));
        let bare = url.path() == "/" && url.fragment().is_none() && url.username().is_empty();
        let fits = address.len() + user.len() + password.len() < MAX_SEALED;
        if !(known && named && query && bare && fits) {
            return Err(BadAddress::Relay);
        }
        Ok(Self {
            address: address.to_owned(),
            user: user.to_owned(),
            password: password.to_owned(),
            password_missing: false,
        })
    }

    /// A relay whose password must be entered again before it can be used.
    ///
    /// # Errors
    /// Returns [`BadAddress::Relay`] for an invalid address.
    #[cfg(target_arch = "wasm32")]
    pub fn awaiting_password(address: &str, user: &str) -> Result<Self, BadAddress> {
        let mut relay = Self::new(address, user, "")?;
        relay.password_missing = true;
        Ok(relay)
    }

    /// Keeps connections paused when saved settings cannot be used. The incomplete
    /// address makes Save require an explicit correction or removal.
    #[cfg(target_arch = "wasm32")]
    #[must_use]
    pub fn invalid() -> Self {
        Self {
            address: "turn:".into(),
            user: String::new(),
            password: String::new(),
            password_missing: true,
        }
    }

    /// Whether this relay also needs a replacement address.
    #[must_use]
    pub fn needs_address(&self) -> bool {
        self.password_missing && self.address == "turn:"
    }

    #[must_use]
    pub const fn needs_password(&self) -> bool {
        self.password_missing
    }

    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    #[must_use]
    pub fn user(&self) -> &str {
        &self.user
    }

    #[must_use]
    pub fn password(&self) -> &str {
        &self.password
    }
}

impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(texts::untranslated("Relay"))
    }
}

/// What helps two devices to find a way to each other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ice {
    /// A STUN address, which tells this device its public one.
    pub stun: Option<String>,
    pub relay: Option<Relay>,
}
