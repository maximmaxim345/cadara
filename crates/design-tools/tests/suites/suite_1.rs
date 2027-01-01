// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod, clippy::module_inception)]

#[path = "../assembly_edit.rs"]
mod assembly_edit;
#[path = "../assembly_explosions.rs"]
mod assembly_explosions;
#[path = "../assembly_moving.rs"]
mod assembly_moving;
#[path = "../coils.rs"]
mod coils;
#[path = "../dependencies.rs"]
mod dependencies;
#[path = "../drawing_assembly.rs"]
mod drawing_assembly;
#[path = "../drawing_edit.rs"]
mod drawing_edit;
#[path = "../drawing_layout.rs"]
mod drawing_layout;
#[path = "../effect_ids.rs"]
mod effect_ids;
#[path = "../formula_refusals.rs"]
mod formula_refusals;
#[path = "../inline_parts.rs"]
mod inline_parts;
#[path = "../library.rs"]
mod library;
#[path = "../names_in_messages.rs"]
mod names_in_messages;
#[path = "../part_patterns.rs"]
mod part_patterns;
#[path = "../part_solid_inputs.rs"]
mod part_solid_inputs;
#[path = "../part_solids.rs"]
mod part_solids;
#[path = "../pattern_changes.rs"]
mod pattern_changes;
#[path = "../rectangle.rs"]
mod rectangle;
#[path = "../reducer.rs"]
mod reducer;
#[path = "../regular_polygon.rs"]
mod regular_polygon;
#[path = "../round_profile.rs"]
mod round_profile;
#[path = "../sketch_edit.rs"]
mod sketch_edit;
#[path = "../sketch_health.rs"]
mod sketch_health;
#[path = "../sketch_modify.rs"]
mod sketch_modify;
#[path = "../sketch_quality.rs"]
mod sketch_quality;
#[path = "../sketch_relations.rs"]
mod sketch_relations;
#[path = "../slot.rs"]
mod slot;
#[path = "../spline.rs"]
mod spline;
#[path = "../sweep.rs"]
mod sweep;
#[path = "../thread_safety.rs"]
mod thread_safety;
#[path = "../through_hole.rs"]
mod through_hole;
