#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! What the shell and every workspace share: the kinds of document and what
//! the shell lends their workspaces, the settings of the projects folder and
//! the drafts its recovery file reopens, background work, Section, Measure and
//! Interference, export, STEP files read in the background, the pick list, the free part of the view, value boxes, comments, the
//! Parameters panel, the notes of a part edited in place on its placements, named views, undo
//! notices, how materials read and what is wrong with a built model.

texts::area!(pub(crate) words, "kit");

pub mod analysis;
pub mod background;
pub mod box_select;
pub mod comments;
pub mod document_order;
pub mod documents;
pub mod export;
pub mod history;
pub mod kinds;
pub mod local_time;
pub mod look_up;
pub mod materials;
pub mod numbers_set;
pub mod parameters;
pub mod pick_list;
pub mod picked_file;
pub mod placements;
pub mod save;
pub mod step_file;
pub mod tool_help;
pub mod ui;
pub mod units;
pub mod value_box;
pub mod view_frame;
pub mod views;
pub mod wrongs;
