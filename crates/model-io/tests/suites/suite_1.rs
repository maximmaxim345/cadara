// Every file brings the helpers it uses along.
#![allow(clippy::duplicate_mod)]

#[path = "../dimension.rs"]
mod dimension;
#[path = "../dxf.rs"]
mod dxf;
#[path = "../dxf_read.rs"]
mod dxf_read;
#[path = "../flat.rs"]
mod flat;
#[path = "../headless.rs"]
mod headless;
#[path = "../interlock.rs"]
mod interlock;
#[path = "../measure.rs"]
mod measure;
#[path = "../mesh_export.rs"]
mod mesh_export;
#[path = "../parts_table.rs"]
mod parts_table;
#[path = "../print.rs"]
mod print;
#[path = "../sheet.rs"]
mod sheet;
#[path = "../step_replace.rs"]
mod step_replace;
#[path = "../together.rs"]
mod together;
#[path = "../unfold.rs"]
mod unfold;
#[path = "../unfold_contour_flange.rs"]
mod unfold_contour_flange;
#[path = "../unfold_convert_to_sheet.rs"]
mod unfold_convert_to_sheet;
#[path = "../unfold_flange.rs"]
mod unfold_flange;
#[path = "../unfold_made.rs"]
mod unfold_made;
#[path = "../view.rs"]
mod view;
