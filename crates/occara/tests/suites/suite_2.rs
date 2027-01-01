// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../pipe_shell.rs"]
mod pipe_shell;
#[path = "../planar_solid.rs"]
mod planar_solid;
#[path = "../regions.rs"]
mod regions;
#[path = "../remove_faces.rs"]
mod remove_faces;
#[path = "../ridges.rs"]
mod ridges;
#[path = "../rim_sweep.rs"]
mod rim_sweep;
#[path = "../same_domain.rs"]
mod same_domain;
#[path = "../scale.rs"]
mod scale;
#[path = "../shape_state.rs"]
mod shape_state;
#[path = "../spline_edge.rs"]
mod spline_edge;
#[path = "../split.rs"]
mod split;
#[path = "../steady_shell.rs"]
mod steady_shell;
#[path = "../step.rs"]
mod step;
#[path = "../step_colors.rs"]
mod step_colors;
#[path = "../step_first_read.rs"]
mod step_first_read;
#[path = "../step_order.rs"]
mod step_order;
#[path = "../step_tree.rs"]
mod step_tree;
#[path = "../tangent_loft.rs"]
mod tangent_loft;
#[path = "../thicken.rs"]
mod thicken;
#[path = "../thread_safety.rs"]
mod thread_safety;
#[path = "../topology.rs"]
mod topology;
#[path = "../two_sided_faces.rs"]
mod two_sided_faces;
#[path = "../uneven_chamfer.rs"]
mod uneven_chamfer;
#[path = "../unwinding.rs"]
mod unwinding;
#[path = "../volume_properties.rs"]
mod volume_properties;
#[path = "../whole_surface.rs"]
mod whole_surface;
