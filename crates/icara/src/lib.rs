#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! Widget library and design language for the `CADara` user interface.
//!
//! The visual language: a light paper-gray canvas,
//! floating panels with rounded corners and thin dark outlines, serif
//! panel headings, and grouped pill-shaped tool buttons.

mod action_row;
pub mod button;
pub mod canvas_clipboard;
pub mod card;
pub mod card_row;
pub mod choice_field;
mod choice_row;
pub mod code_field;
pub mod color_picker;
mod covered;
pub mod density;
pub mod dialog;
pub mod dimension_line;
pub mod drag_bar;
mod drop_below;
mod ellipsized;
pub mod explorer;
pub mod field;
pub mod finger_tap;
mod first_input;
pub mod floating;
pub mod focus;
pub mod fonts;
pub mod gallery;
pub mod grab;
pub mod guide;
mod held_height;
mod help_tip;
pub mod hit_area;
pub mod icon;
pub mod inline_text;
pub mod interface_size;
pub mod keep_focus;
mod let_through;
pub mod menu;
pub mod modifiers;
mod mouse_enter;
mod names_button;
mod note_line;
pub mod one_line;
mod option_help;
pub mod overflow;
pub mod panel;
pub mod paragraph_field;
mod point_out;
pub mod pointer;
mod press_tip;
mod rested_on;
mod resting;
pub mod ring_marks;
mod rows_in_view;
pub mod scroll_lock;
pub mod scrollable;
pub mod search;
mod second_press;
mod select_on_focus;
pub mod selection_field;
mod share;
pub mod share_column;
pub mod shield;
mod show_field;
pub mod side_scroll;
pub mod size_key;
pub mod slider;
pub mod status;
pub mod suggestion_bar;
pub mod swipe;
pub mod system_keyboard;
pub mod tab;
pub mod tab_between;
mod tag_pill;
pub mod tap_area;
pub mod tap_outside;
pub mod text_area;
pub mod text_field;
pub mod theme;
pub mod tile_grid;
pub mod timeline;
mod tip_overlay;
pub mod toolbar;
pub mod tooltip;
pub mod touch_hover;
mod touch_tip;
pub mod tree_row;
pub mod two_finger_tap;
mod unfold;
pub mod value_box;

texts::area!(words, "controls");

pub use button::{
    alert_pill_button, button, colored_segment_button, disclosure_link, fold_line, glyph_button,
    glyph_reach, icon_button, icon_link_button, icon_pill_button, joined_pill, joined_value,
    labeled_button, link_button, link_height, menu_button, passive_pill, pill_button,
    pill_menu_button, quiet_pill_button, row_icon_button, segment_button, steady_pill_button,
    valued_link_button, Button, GlyphButton, ICON_PILL_WIDTH,
};
pub use card::{card, card_title, cut_heading, display_heading};
pub use card_row::card_row;
pub use choice_field::{choice_field, choice_offset, Choice, ChoiceTab};
pub use choice_row::{choice_row, menu_row, menu_row_with, RowChoice};
pub use code_field::{code_field, CodeSigns};
pub use color_picker::{color_picker, Hsv};
pub use covered::covered;
pub use dialog::{Dialog, DialogChip, SheetHeight, DIALOG_INPUTS, SHEET_INPUTS};
pub use dimension_line::dimension_line;
pub use drop_below::{drop_below, drop_while_typing, open_above};
pub use ellipsized::{
    cut_line, cut_to_width, ellipsized, ellipsized_before, ellipsized_lines, ellipsized_middle,
    ellipsized_name, text_height, text_width, TEXT_FONT,
};
pub use explorer::{
    empty_state, empty_state_with, file_row, gutter_chevron, thumbnail, FileRow, Landing, RowKeys,
    RowLead,
};
pub use field::{
    bare_checkbox, checkbox, checkbox_maybe, number_checkbox, prompt_line, value_field,
    wide_text_field, ValueField,
};
pub use finger_tap::finger_tap;
pub use first_input::short_end;
pub use floating::{
    floating_accent_button, floating_button, floating_ink_button, floating_menu_button,
    panel_button, PanelButton,
};
pub use gallery::{all_tools_button, find_tools, search_tools_button, tool_gallery, FoundTool};
pub use grab::{grab, under_grabs};
pub use guide::{guide_links, guide_marks, guide_pieces, guide_text, GuideMark, GuidePiece};
pub use held_height::held_height_top;
pub use hit_area::{hit_area, hit_area_unless, touch_target};
pub use icon::{
    count_button, drawing, drawings, eye_toggle, filled_icon, icon, icon_mark, icon_toggle,
    inline_icon, mark, marks, Drawing, Icon, Mark,
};
pub use inline_text::{
    commit_outside, inline_text, inline_text_hint, on_escape, press_outside, MAX_INPUT, MAX_NAME,
};
pub use interface_size::{interface_size, zoom_pixels};
pub use keep_focus::keep_focus;
pub use let_through::let_through;
pub use menu::{
    bounded_context_menu, context_menu, menu_heading, menu_item, menu_separator, MenuItem,
};
pub use names_button::type_in_place;
pub use one_line::one_line;
pub use option_help::{option_help, ChoiceHelp, HelpMark, OptionHelp};
pub use overflow::{anchored, overflow};
pub use panel::{
    action_footer, alert_caption, caption, collapsible_panel, controls_panel, dialog_footer,
    error_banner, folded_panel, folding_footed_panel, footed_panel, hairline, heading, lone_footer,
    notice_banner, panel, title_panel, untitled_footed_panel,
};
pub use paragraph_field::{paragraph_field, Paragraph, ParagraphEdit};
pub use point_out::{
    point_out, PointOut, Pointed, CONTROL, NO_CONTROL, REPEATS, TOOLS, USER_NAMES,
};
pub use rested_on::rested_on;
pub use ring_marks::ring_marks;
pub use rows_in_view::rows_in_view;
pub use scroll_lock::scroll_lock;
pub use scrollable::{scrollable, Scrollable};
pub use search::{
    breadcrumb, breadcrumb_room, results_dropdown, results_list, search_field, SearchField,
    SearchResult,
};
pub use second_press::second_press;
pub use select_on_focus::select_on_focus;
pub use selection_field::{selection_field, PickMark, SelectionField};
pub use share_column::share_column;
pub use shield::{backdrop, inert, shield, waiting_button, waiting_panel};
pub use show_field::{show_field, show_field_operation};
pub use size_key::{size_key, SizeKey};
pub use slider::slider;
pub use status::{status_block, StatusLevel, StatusLine};
pub use suggestion_bar::{suggestion_bar, SuggestionBar, Tile};
pub use swipe::{swipe, swipe_left};
pub use system_keyboard::{name_field, system_keyboard};
pub use tab::{document_tab, tab, tab_strip, DocumentTab};
pub use tab_between::{tab_along, tab_between};
pub use tag_pill::{removable_tag, tag_labels, tag_pill, tag_row};
pub use tap_area::{tap_area, TapArea};
pub use tap_outside::tap_outside;
pub use text_area::{text_area, TextArea, TextAreaChange, TextAreaContent};
pub use text_field::{text_field, TextField};
pub use theme::theme;
pub use timeline::{show_row, timeline, DropLine, Gap, RailMark};
pub use toolbar::{
    captioned_group, fitting_toolbar, hidden_tools, more_id, more_menu, tool_strip, toolbar_group,
    Dropdown, Fit, SearchEntry, Section, Tool, ToolGroup, ToolHelp, STRIP_MORE, TOOL_STRIP_HEIGHT,
};
pub use tooltip::{
    accent_icon_tip, icon_tip, row_tooltip, side_tooltip, tip, tip_size, tooltip, TipOf,
};
pub use touch_hover::touch_hover;
pub(crate) use tree_row::{error_badge, info_badge, warning_badge};
pub use tree_row::{tree_row, NameCell, RowIcon, RowState, TreeRow};
pub use two_finger_tap::two_finger_tap;
pub use unfold::show_unfolded;
pub use value_box::{ValueBox, VALUE_BOX_HEIGHT, VALUE_BOX_WIDTH};
