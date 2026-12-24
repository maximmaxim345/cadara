#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Project folders and the files in them, without a UI crate: where the
//! projects root keeps them ([`layout`]), file access on disk or in the
//! browser's `IndexedDB` ([`fs`]), project logs, autosave and `.cadara`
//! archives ([`files`]), the recovery file of open drafts ([`recovery`]), and
//! JSON files several windows change ([`shared_json`]).

pub mod files;
pub mod fs;
pub mod layout;
pub mod recovery;
pub mod shared_json;
