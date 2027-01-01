#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Project folders and the files in them, without a UI crate: where the
//! projects root keeps them ([`layout`]), file access on disk or in the
//! browser's `IndexedDB` ([`fs`]), project logs, autosave and `.hinagata`
//! archives ([`files`]), the recovery file of open drafts ([`recovery`]), JSON
//! files several windows change ([`shared_json`]) and natively the steps being
//! built (`building`).

pub mod beside;
#[cfg(not(target_arch = "wasm32"))]
pub mod building;
pub mod files;
pub mod fs;
pub mod layout;
pub mod named;
pub mod recovery;
pub mod sandbox;
mod save;
pub mod shared_json;
pub mod sorted_json;
pub mod unused;
