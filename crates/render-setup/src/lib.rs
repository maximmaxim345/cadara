#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The render setup of a document: the views its users save under a name and recall.

mod saved_view;

pub use saved_view::SavedView;
