#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Widget library and design language for the `CADara` user interface.
//!
//! The visual language follows `docs/mockups`: a light paper-gray canvas,
//! floating panels with rounded corners and thin dark outlines, serif
//! panel headings, and grouped pill-shaped tool buttons.

pub mod panel;
pub mod tab;
pub mod theme;

pub use panel::{dialog, panel};
pub use tab::tab;
pub use theme::{
    heading, icon_button, pill_button, segment_button, theme, tool_button, toolbar_group,
};
