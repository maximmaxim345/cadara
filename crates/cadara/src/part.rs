//! The part workspace's state, per document tab and shared by all its tabs:
//! dialogs, drafts, sketch tools, the Design tree and its panels.

pub mod constraint_tool;
#[cfg(not(target_arch = "wasm32"))]
pub mod debug;
pub mod design_panel;
pub mod dialogs;
pub mod dimension;
pub mod document;
pub mod draft;
pub mod export;
pub mod glyphs;
pub mod history;
pub mod inserts;
pub mod joints;
pub mod keys;
pub mod measure;
pub mod numbers;
pub mod parameters;
pub mod params;
pub mod parts_panel;
pub mod reference_images;
pub mod section;
pub mod selection;
pub mod sketch;
pub mod sketch_dialog;
pub mod sketch_patterns;
pub mod sketch_plane;
pub mod step_kind;
pub mod toolbar;
pub mod view_controls;

use uuid::Uuid;

/// What the part workspace keeps per document tab.
// Dialog and panel flags are independent of each other.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
pub struct PartState {
    /// Constraint selected via its viewport glyph.
    pub selected_constraint: Option<Uuid>,
    /// Step whose dialog is open.
    pub selected_step: Option<Uuid>,
    /// Name of the open draft, shown as its dialog title.
    pub rename_draft: String,
    /// Offset field contents of the sketch dialog.
    pub value_input: String,
    /// Newly created step awaiting Accept or Cancel in its dialog.
    pub pending_step: Option<Uuid>,
    /// Draft input that viewport picks go to.
    pub active_field: Option<crate::part::selection::PickField>,
    /// Viewport picks the active field last read.
    pub read_picks: Option<crate::part::selection::PickSnapshot>,
    /// Text typed into the draft dialog's number fields.
    pub numbers: std::collections::BTreeMap<crate::part::numbers::Number, String>,
    /// A number field was typed into since the dialog opened.
    pub numbers_edited: bool,
    /// What the newest draft undo step groups, extended while it continues.
    pub draft_batch: Option<crate::part::draft::DraftBatch>,
    /// `To face` is chosen for the extrude but no face is picked yet.
    pub end_face_pending: bool,
    /// Typed distance of the drafted image's calibration, `None` while it is not calibrating.
    pub calibration: Option<crate::part::reference_images::CalibrationInput>,
    /// Row selected in the Design panel.
    pub tree_selected: Option<Uuid>,
    /// Body row selected in the Parts panel, inserts select through the viewport.
    pub body_selected: Option<modeling_module::body::BodyId>,
    /// The Design panel takes the tree keys, set by a press inside it.
    pub tree_focused: bool,
    /// Inline rename in progress in the timeline.
    pub renaming: Option<crate::part::design_panel::Renaming>,
    /// The document picker of a new insert is open.
    pub insert_picker: Option<crate::part::inserts::InsertPicker>,
    /// The Section Analysis panel is open.
    pub section: Option<crate::part::section::SectionPanel>,
    /// The open Measure panel and what it measured.
    pub measure: Option<crate::part::measure::MeasureTool>,
    /// Sketch draft waiting for a plane picked in the view.
    pub plane_pick: Option<crate::part::sketch_plane::PlanePick>,
    /// Typed text of the sketch dialog's offset field.
    pub offset_input: String,
    /// The next drawn shape becomes construction geometry.
    pub construction_armed: bool,
    /// Constraint message the sketch dialog shows for a while.
    pub sketch_notice: Option<crate::part::constraint_tool::SketchNotice>,
    /// When the prompt highlight after a rejected pick ends.
    pub prompt_blink: Option<iced::time::Instant>,
    /// Dimension whose value is being typed.
    pub dimension_edit: Option<crate::part::dimension::DimensionEdit>,
    /// The open sketch pattern dialog.
    pub sketch_pattern: Option<crate::part::sketch_patterns::PatternEdit>,
    /// Constraint glyph under the cursor.
    pub hovered_glyph: Option<Uuid>,
    /// Sketch clicks already seen, see `ModelingViewportState::sketch_clicks`.
    pub seen_sketch_clicks: u32,
    /// Why the last reorder of the selected step was refused.
    pub reorder_notice: Option<String>,
    /// Step waiting for the confirmation to delete it.
    pub confirm_delete_step: Option<Uuid>,
    pub params: crate::part::parameters::ParamsUi,
    /// The saved camera and open draft of a newly shown document still wait to be shown.
    pub restore_pending: bool,
    /// A reopened sketch waits for its dialog's size to frame the view.
    pub reframe_pending: bool,
}

/// The part workspace's state shared by all its tabs.
// Panel flags are independent of each other.
#[allow(clippy::struct_excessive_bools)]
pub struct PartSession {
    /// Design tree collapsed to its heading.
    pub design_collapsed: bool,
    /// Parts panel collapsed to its heading.
    pub parts_collapsed: bool,
    /// Parameters panel collapsed to its heading.
    pub params_collapsed: bool,
    /// Height of the open parameter dialog, for the free part of the view.
    pub dialog_height: f32,
    pub last_sizes: crate::part::draft::LastSizes,
    /// Every constraint glyph shows, kept in the library state for all documents.
    pub show_constraints: bool,
    /// Sketches cut away the model in front of their plane, for this session.
    pub sketch_slice: bool,
    /// The Joint dialog's first-use explanation was dismissed on this machine.
    pub joint_intro_dismissed: bool,
    pub source_bodies: crate::part::inserts::SourceBodies,
}
