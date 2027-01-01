// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../ahead.rs"]
mod ahead;
#[path = "../background.rs"]
mod background;
#[path = "../cache.rs"]
mod cache;
#[path = "../content.rs"]
mod content;
#[path = "../flexible.rs"]
mod flexible;
#[path = "../held_models.rs"]
mod held_models;
#[path = "../hosting.rs"]
mod hosting;
#[path = "../hosting_at_depth.rs"]
mod hosting_at_depth;
#[path = "../lines.rs"]
mod lines;
#[path = "../notes.rs"]
mod notes;
#[path = "../others_drafts.rs"]
mod others_drafts;
#[path = "../overrides.rs"]
mod overrides;
#[path = "../parameters.rs"]
mod parameters;
#[path = "../parts_list.rs"]
mod parts_list;
#[path = "../remote.rs"]
mod remote;
#[path = "../renamed.rs"]
mod renamed;
#[path = "../resolved_materials.rs"]
mod resolved_materials;
#[path = "../shelf.rs"]
mod shelf;
#[path = "../thread_safety.rs"]
mod thread_safety;
#[path = "../unbuilt_changes.rs"]
mod unbuilt_changes;
