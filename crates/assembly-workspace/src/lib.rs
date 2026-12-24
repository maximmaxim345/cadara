#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The Assembly workspace: places parts and joins them together.

mod animation;
mod boundary;
#[cfg(debug_driver)]
mod debug;
mod dialogs;
mod document;
mod drag;
mod export;
mod in_place;
mod inline;
mod joints;
mod links;
mod offset_box;
mod overlay;
mod overrides;
mod panels;
mod parameters;
mod picker;
mod placed;
mod positions;
mod suggestions;

pub use boundary::{Message, PickerMessage, OPEN_DIALOG_TIP};
pub use picker::placeable;

use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

/// The Assembly workspace's context while it handles a message.
pub type Cx<'a> = workspace::Context<'a, Shared>;
/// The Assembly workspace's context while it is drawn.
pub type ViewCx<'a> = workspace::ViewContext<'a, Shared>;

/// The Assembly workspace of one tab.
pub struct AssemblyWorkspace {
    data: project::DataId,
    cache: Arc<model_cache::ModelCache>,
    analysis: workspace_kit::analysis::Analysis,
    /// The open Insert picker.
    picker: Option<picker::InsertPicker>,
    /// The open Export dialog.
    export: Option<workspace_kit::export::Choices>,
    /// Open row menu and where it opens.
    menu: Option<(panels::RowTarget, iced::Point)>,
    /// Inline rename in progress in the Parts or Joints panel.
    renaming: Option<(panels::RowTarget, String)>,
    /// Instance waiting for the confirmation to delete it with its joints, or inline part with its instances.
    confirm_delete: Option<panels::RowTarget>,
    /// The joint snap field clicks in the view pick into.
    field: Option<joints::SnapField>,
    /// Viewport snap picks the active field last wrote, to tell a new click from them.
    shown_picks: Vec<modeling_workspace::viewport::state::SnapPick>,
    /// What the Joint dialog keeps beside its draft.
    joint_dialog: assembly_module::tool::joint::JointDialog,
    /// Text typed into the open dialog's number fields.
    numbers: BTreeMap<dialogs::Number, String>,
    /// The units the texts being typed are in, `None` before the first update.
    typed_in: Option<modeling_module::expression::Units>,
    /// How the assembly's parameters read.
    reads: workspace_kit::documents::HostReads,
    /// The number of the open dialog Tab moved typing to.
    number_target: Option<dialogs::Number>,
    /// The number whose dialog field has the focus, or takes it for a key typed into it.
    focused_number: Option<dialogs::Number>,
    /// The number typed into since its field took the focus, whose Enter keeps the value.
    typed_number: Option<dialogs::Number>,
    /// What the draft held for `typed_number` when typing into it started.
    typed_from: Option<dialogs::Held>,
    /// The Offset when typing into the offset arrow's value box started, while it is typed into.
    offset_box: Option<dialogs::Held>,
    /// Text typed into the open dialog's parameter fields, by parameter id.
    typed_overrides: BTreeMap<Uuid, String>,
    /// The parameter field typed into since it took the focus, whose Enter keeps the value.
    typed_override: Option<Uuid>,
    /// Text typed into the open dialog's fields of a flexible instance's joints.
    typed_positions: BTreeMap<positions::Position, String>,
    /// The joint field with the focus, and whether it was typed into since it took it.
    typed_position: Option<(positions::Position, bool)>,
    /// The field the newest draft undo step groups typing in, extended while it continues.
    batch: module::tool::Batches<dialogs::Batch>,
    /// The joint's angle and offset from before the batch typing a limit began.
    limit_start: Option<(f64, [f64; 3], assembly_module::swing::Swing)>,
    /// Joint row under the pointer, whose snaps and parts show, or motion link row.
    hovered_joint: Option<Uuid>,
    /// Joint or motion link row selected by a press, while the view selects nothing.
    selected_joint: Option<Uuid>,
    /// The saved camera of a newly shown assembly still waits to be shown.
    restore_pending: bool,
    /// The draft Cancel closed last, which Undo opens again.
    cancelled: Option<
        workspace_kit::history::Cancelled<boundary::KeptDraft, BTreeMap<dialogs::Number, String>>,
    >,
    /// The draft as Undo last opened it again, which Cancel keeps again only once it changed.
    reopened: Option<assembly_module::session::AssemblyDraft>,
    /// The draft's dialog, the Section panel or the Interference panel shown on the last update.
    dialog_frame:
        workspace_kit::view_frame::DialogFrame<(Option<Uuid>, Option<Uuid>, Option<bool>)>,
    /// Height of the open dialog, for the free part of the view.
    dialog_height: f32,
    /// The instance whose Move draft the drag of its handle opened, until the drag ends.
    handle_draft: Option<Uuid>,
    /// The joint draft just got both snaps, so the view keeps the parts it joins in view once it shows them.
    joined_fit: bool,
    /// Where the parts were placed before an undo or redo, so the view brings the parts it placed elsewhere into view once they build.
    history_fit: Option<Vec<(Uuid, nalgebra::Isometry3<f64>)>>,
    /// The live drag of a part through the loops that hold it.
    linkage: Option<drag::LinkageDragged>,
    /// The joints playing through their motion.
    animation: Option<animation::Animation>,
    params: parameters::ParamsUi,
}

impl AssemblyWorkspace {
    /// The workspace of the assembly `data`, building its models in `cache`.
    pub fn new(data: project::DataId, cache: Arc<model_cache::ModelCache>) -> Self {
        Self {
            data,
            cache,
            analysis: workspace_kit::analysis::Analysis::default(),
            picker: None,
            export: None,
            menu: None,
            renaming: None,
            confirm_delete: None,
            field: None,
            shown_picks: Vec::new(),
            joint_dialog: assembly_module::tool::joint::JointDialog::default(),
            numbers: BTreeMap::new(),
            typed_in: None,
            reads: workspace_kit::documents::HostReads::default(),
            typed_number: None,
            typed_from: None,
            offset_box: None,
            number_target: None,
            focused_number: None,
            typed_overrides: BTreeMap::new(),
            typed_override: None,
            typed_positions: BTreeMap::new(),
            typed_position: None,
            batch: module::tool::Batches::default(),
            limit_start: None,
            hovered_joint: None,
            selected_joint: None,
            restore_pending: true,
            cancelled: None,
            reopened: None,
            dialog_frame: workspace_kit::view_frame::DialogFrame::default(),
            dialog_height: 0.0,
            joined_fit: false,
            history_fit: None,
            handle_draft: None,
            linkage: None,
            animation: None,
            params: parameters::ParamsUi::default(),
        }
    }
}

/// The assembly workspace's state shared by all its tabs.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Default)]
pub struct Shared {
    /// The app's kinds of document, which the Insert picker and the Parts panel show.
    pub kinds: workspace_kit::kinds::Kinds,
    /// Parts panel collapsed to its heading.
    pub parts_collapsed: bool,
    /// Joints panel collapsed to its heading.
    pub joints_collapsed: bool,
    /// Sections panel collapsed to its heading.
    pub sections_collapsed: bool,
    /// Parameters panel collapsed to its heading.
    pub params_collapsed: bool,
    /// Parameters panel opened or worked in, so it stays open while the panels don't fit.
    pub params_opened: bool,
    /// The Joint dialog's first-use explanation was dismissed on this machine.
    pub joint_intro_dismissed: bool,
    /// Drafts whose preview crashed the app or still waits for its first drawn build, shared with the Part workspace.
    pub preview_guards: workspace_kit::ui::recovery::PreviewGuards,
    /// Names of the parts, joints and motion links this session deleted, by id, for the Undo tip that brings them back.
    pub deleted_names: std::collections::HashMap<Uuid, String>,
}
