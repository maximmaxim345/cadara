#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]
#![cfg(not(target_arch = "wasm32"))]

//! The local connection and the vocabulary shared by the desktop window and its MCP helper.
//! Only the window knows about projects, modeling or storage.

pub mod policy;
pub mod setup;
pub mod transport;
