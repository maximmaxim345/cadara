// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../sweep_along_edges.rs"]
mod sweep_along_edges;
#[path = "../sweep_corners.rs"]
mod sweep_corners;
#[path = "../sweep_options.rs"]
mod sweep_options;
#[path = "../sweep_part.rs"]
mod sweep_part;
#[path = "../sweep_round_profile.rs"]
mod sweep_round_profile;
#[path = "../text_on_curves.rs"]
mod text_on_curves;
#[path = "../thicken.rs"]
mod thicken;
#[path = "../thin_walls.rs"]
mod thin_walls;
#[path = "../thread_safety.rs"]
mod thread_safety;
#[path = "../thread_step.rs"]
mod thread_step;
#[path = "../to_next_side.rs"]
mod to_next_side;
#[path = "../topo_naming.rs"]
mod topo_naming;
#[path = "../touching_bodies.rs"]
mod touching_bodies;
#[path = "../transfer.rs"]
mod transfer;
#[path = "../trim_names.rs"]
mod trim_names;
#[path = "../trim_picks.rs"]
mod trim_picks;
#[path = "../undo_together.rs"]
mod undo_together;
#[path = "../unique_names.rs"]
mod unique_names;
#[path = "../unnumbered.rs"]
mod unnumbered;
#[path = "../user_state_copy.rs"]
mod user_state_copy;
#[path = "../user_test_projects.rs"]
mod user_test_projects;
#[path = "../view_state.rs"]
mod view_state;
#[path = "../walk.rs"]
mod walk;
#[path = "../walk_cache.rs"]
mod walk_cache;
#[path = "../writes_state.rs"]
mod writes_state;
