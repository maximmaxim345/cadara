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
pub mod dimension_line;
pub mod explorer;
pub mod field;
pub mod icon;
pub mod inline_text;
pub mod menu;
pub mod panel;
pub mod search;
pub mod select_on_focus;
pub mod selection_field;
pub mod shield;
pub mod tab;
pub mod theme;
pub mod timeline;
pub mod tooltip;
pub mod tree_row;

pub use card::{aside_card, card, card_row, card_title, display_heading, under_construction_card};
pub use dimension_line::dimension_line;
pub use explorer::{empty_prompt, empty_state, file_row, thumbnail, FileRow, RowLead};
pub use field::{checkbox, error_line, prompt_line, value_field};
pub use icon::{eye_toggle, icon, icon_toggle, Icon};
pub use inline_text::{commit_outside, inline_text};
pub use menu::{context_menu, menu_item, menu_separator, MenuItem};
pub use panel::{collapsible_panel, dialog, dialog_footer, hairline, panel, title_box};
pub use search::{breadcrumb, results_dropdown, search_field, wordmark, SearchResult};
pub use select_on_focus::select_on_focus;
pub use selection_field::selection_field;
pub use shield::shield;
pub use tab::{document_tab, ellipsize_middle, tab, tab_strip};
pub use theme::{
    captioned_group, cube_face_button, error_banner, glyph_button, header_band_style, heading,
    icon_button, labeled_button, link_button, pill_button, segment_button, theme, tip, tool_button,
    toolbar_group, with_tip, CUBE_FACE_WIDTH, DIALOG_WIDTH, SIDE_PANEL_WIDTH,
};
pub use timeline::{timeline, RailMark};
pub use tooltip::tooltip;
pub use tree_row::{error_badge, tree_row, RowIcon, RowState};
