//! Introduces two peers of a session to each other (`docs/signaling.md`).
//!
//! A host waits in a [`Room`], a guest joins it, and the service passes a few sealed messages
//! between them, with which they build a connection of their own. The service reads none of them
//! and stores nothing.
//!
//! - [`ToService`] and [`FromService`] are its messages, also for the web.
//! - [`Rooms`] is what it does with them, without a network or a clock.
//! - `Service` (not on the web) runs it over `WebSocket`, with a small STUN responder that tells a
//!   peer its public address. The program `cadara-signaling` runs one, and so does the desktop app
//!   for its local network.
#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

mod message;
mod rooms;
#[cfg(not(target_arch = "wasm32"))]
mod service;
pub mod stun;

pub use message::{
    Claim, FromService, Invalid, LinkId, Room, Sealed, ToService, Unreadable, CODE_SIGNS,
    MAX_MESSAGE, MAX_SEALED, PROTOCOL,
};
pub use rooms::{Action, Conn, Limits, Rooms};
#[cfg(not(target_arch = "wasm32"))]
pub use service::{Options, Service, StartError};
