// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../autosave.rs"]
mod autosave;
#[path = "../building.rs"]
mod building;
#[path = "../given.rs"]
mod given;
#[path = "../headless.rs"]
mod headless;
#[path = "../memory_fs.rs"]
mod memory_fs;
#[path = "../persistence.rs"]
mod persistence;
#[path = "../projects_root.rs"]
mod projects_root;
#[path = "../save_on_thread.rs"]
mod save_on_thread;
#[path = "../session_files.rs"]
mod session_files;
#[path = "../shared_json.rs"]
mod shared_json;
#[path = "../sorted_json.rs"]
mod sorted_json;
#[path = "../stores.rs"]
mod stores;
#[path = "../thread_safety.rs"]
mod thread_safety;
#[path = "../two_recoveries.rs"]
mod two_recoveries;
#[path = "../unused.rs"]
mod unused;
#[path = "../upgrade.rs"]
mod upgrade;
