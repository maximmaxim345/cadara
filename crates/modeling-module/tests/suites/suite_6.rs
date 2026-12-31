// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../region_limit.rs"]
mod region_limit;
#[path = "../region_point.rs"]
mod region_point;
#[path = "../regions.rs"]
mod regions;
#[path = "../renames.rs"]
mod renames;
#[path = "../reordered_bodies.rs"]
mod reordered_bodies;
#[path = "../repair.rs"]
mod repair;
#[path = "../replace_import.rs"]
mod replace_import;
#[path = "../resized_circles.rs"]
mod resized_circles;
#[path = "../revolve.rs"]
mod revolve;
#[path = "../revolve_tool.rs"]
mod revolve_tool;
#[path = "../rib.rs"]
mod rib;
#[path = "../rollback.rs"]
mod rollback;
#[path = "../rounded_axes.rs"]
mod rounded_axes;
#[path = "../saved_defaults.rs"]
mod saved_defaults;
#[path = "../saved_version.rs"]
mod saved_version;
#[path = "../scale.rs"]
mod scale;
#[path = "../section_view.rs"]
mod section_view;
#[path = "../session.rs"]
mod session;
#[path = "../settled.rs"]
mod settled;
#[path = "../shared_names.rs"]
mod shared_names;
#[path = "../sheet_metal_error_sizes.rs"]
mod sheet_metal_error_sizes;
#[path = "../shell_feature.rs"]
mod shell_feature;
#[path = "../shell_split_face.rs"]
mod shell_split_face;
#[path = "../sketch_changes.rs"]
mod sketch_changes;
#[path = "../sketch_collapse.rs"]
mod sketch_collapse;
#[path = "../sketch_collinear.rs"]
mod sketch_collinear;
#[path = "../sketch_commit.rs"]
mod sketch_commit;
#[path = "../sketch_drag.rs"]
mod sketch_drag;
#[path = "../sketch_fillets.rs"]
mod sketch_fillets;
#[path = "../sketch_fix.rs"]
mod sketch_fix;
#[path = "../sketch_freedom.rs"]
mod sketch_freedom;
#[path = "../sketch_offset.rs"]
mod sketch_offset;
#[path = "../sketch_patterns.rs"]
mod sketch_patterns;
#[path = "../sketch_planes.rs"]
mod sketch_planes;
