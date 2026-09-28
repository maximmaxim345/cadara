#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Widget library and design language for the `CADara` user interface.
//!
//! The visual language follows `docs/mockups`: a light paper-gray canvas,
//! floating panels with rounded corners and thin dark outlines, serif
//! panel headings, and grouped pill-shaped tool buttons.

pub mod card;
pub mod panel;
pub mod shield;
pub mod tab;
pub mod theme;

pub use card::{card, card_row, display_heading};
pub use panel::{collapsible_panel, dialog, panel};
pub use shield::shield;
pub use tab::{tab, tab_strip};
pub use theme::{
    captioned_group, cube_face_button, error_banner, glyph_button, header_band_style, heading,
    icon_button, labeled_button, pending_entry, pill_button, segment_button, theme, tool_button,
    toolbar_group, CUBE_FACE_WIDTH, DIALOG_WIDTH, SIDE_PANEL_WIDTH,
};
