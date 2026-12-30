// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../incremental_view.rs"]
mod incremental_view;
#[path = "../lamport_clock.rs"]
mod lamport_clock;
#[path = "../migration.rs"]
mod migration;
#[path = "../move_data.rs"]
mod move_data;
#[path = "../multi_user.rs"]
mod multi_user;
#[path = "../part_reads.rs"]
mod part_reads;
#[path = "../path.rs"]
mod path;
#[path = "../read_only.rs"]
mod read_only;
#[path = "../receive.rs"]
mod receive;
#[path = "../references.rs"]
mod references;
#[path = "../replica.rs"]
mod replica;
#[path = "../serde.rs"]
mod serde;
#[path = "../sessions.rs"]
mod sessions;
#[path = "../snapshots.rs"]
mod snapshots;
#[path = "../test_common.rs"]
mod test_common;
#[path = "../thread_safety.rs"]
mod thread_safety;
#[path = "../time_travel.rs"]
mod time_travel;
#[path = "../tracked.rs"]
mod tracked;
#[path = "../undo_redo.rs"]
mod undo_redo;
#[path = "../user.rs"]
mod user;
#[path = "../version_2_entries.rs"]
mod version_2_entries;
#[path = "../viewer.rs"]
mod viewer;
