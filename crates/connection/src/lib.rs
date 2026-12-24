//! Connects the devices of a session: to the signaling service, and through it to each other.
//!
//! - [`Hosting`] and [`Visiting`] run the steps of `joining` over real connections. The caller
//!   pumps them, such as once per frame and whenever they wake it, and never waits for a network.
//! - [`Connection`] is one direct connection to another device over `WebRTC`, encrypted from one to
//!   the other. It is the [`sync::Transport`] of a peer, and has a channel of its own for `joining`.
//! - [`Socket`] is a connection to a signaling service.
//! - [`Network`] is what both run on: a thread of its own.
//!
//! The web build has none of this yet.
#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

mod settings;
pub use settings::{BadAddress, Ice, Relay, ServiceAddress};

#[cfg(not(target_arch = "wasm32"))]
mod hosting;
#[cfg(not(target_arch = "wasm32"))]
mod limits;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
mod visiting;
#[cfg(not(target_arch = "wasm32"))]
pub use {
    hosting::{HostEvent, Hosting, ServiceState, Store, Stored},
    native::{Connection, Network, Socket},
    visiting::{GuestEvent, NotJoined, Visiting},
};

/// Called when there is something to pump, from another thread.
pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Messages one pump takes of a service, so that one that never stops can't hold the app.
#[cfg(not(target_arch = "wasm32"))]
const AT_ONCE: usize = 16;

/// What happened on a [`Connection`].
#[derive(Clone, PartialEq, Eq)]
pub enum ConnectionEvent {
    /// The description of this side, with all addresses it can be reached at.
    Described(joining::Description),
    /// All channels are open.
    Open,
    /// A message on the channel for `joining`.
    Control(Vec<u8>),
    /// It is lost or could not be made. Nothing comes after this.
    Closed,
}

impl std::fmt::Debug for ConnectionEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Described(_) => "Described",
            Self::Open => "Open",
            Self::Control(_) => "Control",
            Self::Closed => "Closed",
        })
    }
}
