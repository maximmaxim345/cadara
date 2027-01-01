#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The Assembly workspace: places parts and joins them together.

mod animation;
mod body_materials;
mod boundary;
mod comments;
#[cfg(debug_driver)]
mod debug;
mod dialogs;
mod document;
mod drag;
mod explode;
mod export;
mod facts;
mod failures;
mod in_place;
mod inline;
mod inside;
mod joints;
mod links;
mod numbers_set;
mod offset_box;
mod option_help;
mod overlay;
mod overrides;
mod panels;
mod parameters;
mod part_menu;
mod parts_list;
mod pattern_handles;
mod patterns;
mod picker;
mod placed;
mod placing;
mod positions;
mod slide;
mod suggestions;
mod tool_help;
mod undo_names;
mod views;
mod wrongs;

texts::area!(pub(crate) words, "assembly");

pub use boundary::{Message, PickerMessage};
pub use picker::placeable;

use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

/// The Assembly workspace's context while it handles a message.
pub type Cx<'a> = workspace::Context<'a, Shared>;
/// The Assembly workspace's context while it is drawn.
pub type ViewCx<'a> = workspace::ViewContext<'a, Shared>;

/// The dialog on screen: the draft, the edited section, whether the Interference panel frames
/// the view, whether Export lies over them, the comment on a sheet, and whether Measure is open.
type DialogKey = (
    Option<Uuid>,
    Option<Uuid>,
    Option<bool>,
    bool,
    Option<u64>,
    bool,
);

/// The Assembly workspace of one tab.
pub struct AssemblyWorkspace {
    data: project::DataId,
    cache: Arc<model_cache::ModelCache>,
    analysis: workspace_kit::analysis::Analysis,
    placed_materials: std::cell::RefCell<body_materials::PlacedMaterials>,
    /// The Views panel: its row menu and the name being typed.
    views: workspace_kit::views::Views,
    /// The open Insert picker.
    picker: Option<picker::InsertPicker>,
    /// The Parts panel showing quantities instead of its instance rows.
    parts_list: Option<parts_list::PartsList>,
    /// The open Export dialog.
    export: Option<export::ExportDialog>,
    /// The outline the Export dialog shows of the picked face.
    outlines: workspace_kit::export::OutlineCache,
    /// Open row menu and where it opens.
    menu: Option<(panels::RowTarget, iced::Point)>,
    /// The menu of a part in the view, open while the view's pick list is about one.
    part_menu: part_menu::PartMenu,
    /// Inline rename in progress in the Parts, Joints or Views panel.
    renaming: Option<(panels::RowTarget, String)>,
    /// Instance waiting for the confirmation to delete it with its joints, or inline part with its instances.
    confirm_delete: Option<panels::RowTarget>,
    /// The joint snap field clicks in the view pick into.
    field: Option<joints::SnapField>,
    /// Viewport snap picks the active field last wrote, to tell a new click from them.
    shown_picks: Vec<modeling_workspace::viewport::state::SnapPick>,
    /// What the Joint dialog keeps beside its draft.
    joint_dialog: assembly_module::tool::joint::JointDialog,
    /// The field of the Pattern dialog clicks in the view pick into.
    pattern_field: Option<assembly_module::tool::pattern::PatternField>,
    /// The parts the Parts field last marked in the view, to tell a new click from them.
    shown_parts: Vec<Uuid>,
    /// The new part whose dialog shows the numbers that place it.
    position_open: Option<Uuid>,
    /// What the Pattern dialog keeps beside its draft, `None` until it is read off a draft that
    /// came back without it.
    pattern_dialog: Option<assembly_module::tool::pattern::PatternDialog>,
    /// The joints the parts of the open Pattern dialog or the selected part can fill holes by.
    holes: Option<patterns::SeenHoles>,
    /// The patterns whose copies have rows in the Parts panel.
    open_patterns: std::collections::BTreeSet<Uuid>,
    /// The placed assemblies whose parts have rows in the Parts panel, each as the instances down
    /// to it.
    open_inside: std::collections::BTreeSet<Vec<Uuid>>,
    /// The parts inside placed assemblies the view had selected last, to tell a new selection from
    /// them.
    shown_inside: Vec<Vec<Uuid>>,
    /// Text typed into the open dialog's number fields.
    numbers: BTreeMap<dialogs::Number, String>,
    /// The units the texts being typed are in, `None` before the first update.
    typed_in: Option<modeling_module::expression::Units>,
    /// How the assembly's parameters read.
    reads: workspace_kit::documents::HostReads,
    /// The number of the open dialog typing goes to, the one entered or Tabbed to last.
    number_target: Option<dialogs::Number>,
    /// The part parameter field typing goes to in place of a number, the one entered last.
    override_target: Option<Uuid>,
    /// The part parameter field that has the focus, or takes it for a key typed into it.
    focused_override: Option<Uuid>,
    /// The number whose dialog field has the focus, or takes it for a key typed into it.
    focused_number: Option<dialogs::Number>,
    /// The number typed into since its field took the focus, whose Enter keeps the value.
    typed_number: Option<dialogs::Number>,
    /// What the draft held for `typed_number` when typing into it started.
    typed_from: Option<dialogs::Held>,
    /// The number whose value box in the view is typed into, with what the draft held for it when
    /// typing started.
    typed_box: Option<(dialogs::Number, dialogs::Held)>,
    /// The live drag of a handle of the open Pattern dialog.
    pattern_drag: Option<assembly_module::tool::pattern::PatternDialog>,
    /// Text typed into the open dialog's parameter fields, by parameter id.
    typed_overrides: BTreeMap<Uuid, overrides::TypedOverride>,
    /// The parameter field typed into since it took the focus, whose Enter keeps the value.
    typed_override: Option<Uuid>,
    /// Text typed into the open dialog's fields of a flexible instance's joints.
    typed_positions: BTreeMap<positions::Position, String>,
    /// The joint field with the focus, and whether it was typed into since it took it.
    typed_position: Option<(positions::Position, bool)>,
    /// The field the newest draft undo step groups typing in, extended while it continues.
    batch: module::tool::Batches<dialogs::Batch>,
    /// The joint's angle and offset from before the batch typing a limit began.
    limit_start: Option<assembly_module::tool::numbers::JointStart>,
    /// The drafted joint as the last build with it stood, with that build's errors of it, which
    /// hold while a snap field picks and the view builds without the joint.
    checked_joint: Option<(
        assembly_module::joint::Joint,
        Vec<assembly_module::build::JointError>,
    )>,
    /// The red ghost of where the drafted joint alone would place its part, kept with the
    /// part's built model and that placement while they hold.
    conflict_ghost: Option<joints::ConflictGhost>,
    /// Joint row under the pointer, whose snaps and parts show, or motion link row.
    hovered_joint: Option<Uuid>,
    /// Joint or motion link row selected by a press, while the view selects nothing.
    selected_joint: Option<Uuid>,
    /// The part Insert placed last, until something else is selected or a dialog opens.
    inserted: Option<Uuid>,
    /// The part Insert placed last, while its place waits for the models that decide it.
    placing: Option<placing::Placing>,
    /// The saved camera of a newly shown assembly still waits to be shown.
    restore_pending: bool,
    /// The draft Cancel closed last, which Undo opens again.
    cancelled: Option<workspace_kit::history::Cancelled<boundary::KeptDraft, document::KeptFields>>,
    /// The draft as Undo last opened it again, which Cancel keeps again only once it changed.
    reopened: Option<assembly_module::session::AssemblyDraft>,
    /// The item the open dialog edits, as this window last saw it, and the heads of the
    /// history it had then.
    edited: Option<(assembly_module::session::DraftItem, Vec<project::LogKey>)>,
    /// The item of the open dialog whose deletion was looked up in the history.
    looked_up: Option<Uuid>,
    /// The draft's dialog, the Section panel, the Interference panel or Export shown on the last update.
    dialog_frame: workspace_kit::view_frame::DialogFrame<DialogKey>,
    /// Height of the open dialog, for the free part of the view.
    dialog_height: f32,
    /// The instance whose Move draft the drag of its handle opened, until the drag ends.
    handle_draft: Option<Uuid>,
    /// The joint draft just got both snaps, so the view keeps the parts it joins in view once it shows them.
    joined_fit: bool,
    /// Where the parts showed before an undo or redo or an exploded view, so the view brings the parts shown elsewhere into view once they build.
    history_fit: Option<Vec<(Uuid, nalgebra::Isometry3<f64>)>>,
    /// The live drag of a part through the loops that hold it.
    linkage: Option<drag::LinkageDragged>,
    /// The joints playing through their motion.
    animation: Option<animation::Animation>,
    /// What the Explode dialog keeps beside its draft.
    explode: explode::ExplodeDialog,
    /// The view still draws the parts where an exploded view put them.
    drawn_apart: bool,
    /// Where each exploded view was slid to, its play and what its trail lines read.
    slides: slide::Slides,
    params: parameters::ParamsUi,
    comments: workspace_kit::comments::Comments,
    placed_pins: comments::PlacedPins,
}

impl AssemblyWorkspace {
    /// The workspace of the assembly `data`, building its models in `cache`.
    pub fn new(data: project::DataId, cache: Arc<model_cache::ModelCache>) -> Self {
        Self {
            data,
            cache,
            analysis: workspace_kit::analysis::Analysis::default(),
            placed_materials: std::cell::RefCell::default(),
            views: workspace_kit::views::Views::default(),
            picker: None,
            parts_list: None,
            export: None,
            outlines: workspace_kit::export::OutlineCache::default(),
            menu: None,
            part_menu: part_menu::PartMenu::default(),
            renaming: None,
            confirm_delete: None,
            field: None,
            shown_picks: Vec::new(),
            joint_dialog: assembly_module::tool::joint::JointDialog::default(),
            pattern_field: None,
            shown_parts: Vec::new(),
            position_open: None,
            pattern_dialog: None,
            holes: None,
            open_patterns: std::collections::BTreeSet::new(),
            open_inside: std::collections::BTreeSet::new(),
            shown_inside: Vec::new(),
            numbers: BTreeMap::new(),
            typed_in: None,
            reads: workspace_kit::documents::HostReads::default(),
            typed_number: None,
            typed_from: None,
            typed_box: None,
            pattern_drag: None,
            number_target: None,
            override_target: None,
            focused_override: None,
            focused_number: None,
            typed_overrides: BTreeMap::new(),
            typed_override: None,
            typed_positions: BTreeMap::new(),
            typed_position: None,
            batch: module::tool::Batches::default(),
            limit_start: None,
            checked_joint: None,
            conflict_ghost: None,
            hovered_joint: None,
            selected_joint: None,
            inserted: None,
            placing: None,
            restore_pending: true,
            cancelled: None,
            reopened: None,
            edited: None,
            looked_up: None,
            dialog_frame: workspace_kit::view_frame::DialogFrame::default(),
            dialog_height: 0.0,
            joined_fit: false,
            history_fit: None,
            handle_draft: None,
            linkage: None,
            animation: None,
            explode: explode::ExplodeDialog::default(),
            drawn_apart: false,
            slides: slide::Slides::default(),
            params: parameters::ParamsUi::default(),
            comments: workspace_kit::comments::Comments::default(),
            placed_pins: comments::PlacedPins::default(),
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
    /// The Views and Parameters panels folded or opened.
    pub look_ups: workspace_kit::look_up::LookUps,
    /// The Joint dialog's first-use explanation was dismissed on this machine.
    pub joint_intro_dismissed: bool,
    /// The Joint dialog shows its limits, for this session.
    pub limits_open: bool,
    /// Drafts whose preview crashed the app or still waits for its first drawn build, shared with the Part workspace.
    pub preview_guards: workspace_kit::ui::recovery::PreviewGuards,
    /// Names of the parts, joints, patterns, motion links and exploded views this session deleted, by id, for the
    /// Undo tip that brings them back.
    pub deleted_names: std::collections::HashMap<Uuid, String>,
    /// The open or closed Comments panel and the comments not posted yet.
    pub comments: workspace_kit::comments::CommentSession,
}
