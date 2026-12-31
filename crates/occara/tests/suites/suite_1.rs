// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../binary.rs"]
mod binary;
#[path = "../boolean.rs"]
mod boolean;
#[path = "../changing_fillet.rs"]
mod changing_fillet;
#[path = "../closed_loft.rs"]
mod closed_loft;
#[path = "../closest.rs"]
mod closest;
#[path = "../closest_in_a_mold.rs"]
mod closest_in_a_mold;
#[path = "../coil.rs"]
mod coil;
#[path = "../distance.rs"]
mod distance;
#[path = "../distance_within.rs"]
mod distance_within;
#[path = "../draft.rs"]
mod draft;
#[path = "../edge_part.rs"]
mod edge_part;
#[path = "../ellipse_edge.rs"]
mod ellipse_edge;
#[path = "../face_volumes.rs"]
mod face_volumes;
#[path = "../fillet_corner.rs"]
mod fillet_corner;
#[path = "../fillet_errors.rs"]
mod fillet_errors;
#[path = "../flat_sides.rs"]
mod flat_sides;
#[path = "../growth.rs"]
mod growth;
#[path = "../hidden_lines.rs"]
mod hidden_lines;
#[path = "../history.rs"]
mod history;
#[path = "../kernel_errors.rs"]
mod kernel_errors;
#[path = "../loft.rs"]
mod loft;
#[path = "../make_bottle.rs"]
mod make_bottle;
#[path = "../meshing.rs"]
mod meshing;
#[path = "../move_faces.rs"]
mod move_faces;
#[path = "../offset_faces.rs"]
mod offset_faces;
#[path = "../outer_centroid.rs"]
mod outer_centroid;
#[path = "../outline_offset.rs"]
mod outline_offset;
