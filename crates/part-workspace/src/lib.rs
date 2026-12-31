#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The Part workspace: models one part step by step, with dialogs, drafts,
//! sketch tools, the Design tree and its panels.

mod align;
mod chamfer_sizes;
mod comments;
mod constraint_tool;
#[cfg(debug_driver)]
mod debug;
mod design_panel;
mod dialogs;
mod dimension;
mod document;
mod draft;
mod draw_size;
mod draw_tools;
mod drawing_import;
mod export;
mod facts;
mod failed_step;
mod fillet_sets;
mod flat_pattern;
mod folders;
mod glyph_rows;
mod glyphs;
mod history;
mod in_place;
mod keys;
mod loft_sections;
mod lost_picks;
mod manipulator;
mod material_dialog;
mod material_view;
mod more_options;
mod numbers;
mod numbers_set;
mod open_outline;
mod option_help;
mod parameters;
mod params;
mod parts_panel;
mod pattern_boxes;
mod pattern_directions;
mod pick_list;
mod pick_roles;
mod reference_images;
mod row_selection;
mod section_numbers;
mod selection;
mod selection_handle;
mod size_field;
mod sketch;
mod sketch_dialog;
mod sketch_fillets;
mod sketch_help;
mod sketch_losses;
mod sketch_patterns;
mod sketch_plane;
mod sketch_polygons;
mod sketch_texts;
mod sketch_transforms;
mod step_kind;
mod suggestions;
mod switches;
mod thread_dialog;
mod tool_fit;
mod tool_help;
mod toolbar;
mod tree_rows;
mod value_box;
mod view_controls;
mod views;

mod boundary;
mod refresh;
mod replace_file;

#[cfg(debug_driver)]
pub use boundary::event;
pub use boundary::Message;
#[cfg(debug_driver)]
pub use flat_pattern::laying_flat;

use std::sync::Arc;
use uuid::Uuid;

/// The Part workspace's context while it handles a message.
pub type Cx<'a> = workspace::Context<'a, PartSession>;
/// The Part workspace's context while it is drawn.
pub type ViewCx<'a> = workspace::ViewContext<'a, PartSession>;

/// The Part workspace of one tab.
// Dialog and panel flags are independent of each other.
#[allow(clippy::struct_excessive_bools)]
pub struct PartWorkspace {
    data: project::DataId,
    cache: Arc<model_cache::ModelCache>,
    /// Open row menu and where it opens.
    menu: Option<(design_panel::MenuTarget, iced::Point)>,
    /// Entry of the open menu whose submenu shows.
    menu_submenu: Option<usize>,
    /// The open Material dialog.
    material: Option<material_dialog::MaterialDialog>,
    /// The material of each body the Parts panel shows.
    body_materials: std::cell::RefCell<material_dialog::BodyMaterials>,
    /// The open Export dialog.
    export: Option<export::ExportDialog>,
    /// The outline the Export dialog shows of the picked face or sketch.
    outlines: workspace_kit::export::OutlineCache,
    /// The open Flat pattern dialog.
    flat_pattern: Option<flat_pattern::FlatTool>,
    /// Constraint selected via its viewport glyph.
    selected_constraint: Option<Uuid>,
    /// Step whose dialog is open.
    selected_step: Option<Uuid>,
    /// Name of the open draft, shown as its dialog title.
    rename_draft: String,
    /// Offset field contents of the sketch dialog.
    value_input: String,
    /// Draft input that viewport picks go to.
    active_field: Option<crate::selection::PickField>,
    /// The active field was opened by Pick again, so a click on a body it holds may confirm it.
    picks_again: bool,
    /// Viewport picks the active field last read.
    read_picks: Option<crate::selection::PickSnapshot>,
    /// The picks of the active field the view doesn't show, most since the model lost them.
    unshown_picks: Vec<modeling_module::step_error::ListPick>,
    /// The model the picks of the active field were last shown in.
    picks_shown_in: Option<std::sync::Arc<modeling_module::persistent_data::BuiltModel>>,
    /// The clicks on faces for their edges since the draft opened, in the order of its undo steps.
    face_clicks: Vec<crate::chamfer_sizes::FaceClick>,
    /// Text typed into the draft dialog's number fields.
    numbers: std::collections::BTreeMap<crate::numbers::Number, String>,
    /// How the assembly around an inline part reads its parameters.
    host_reads: workspace_kit::documents::HostReads,
    /// The units the texts being typed are in, `None` before the first update.
    typed_in: Option<modeling_module::expression::Units>,
    /// The number fields typed into since the dialog opened.
    numbers_edited: std::collections::BTreeSet<crate::numbers::Number>,
    /// Whether the user picked or flipped the Direction and the Direction 2 of the drafted linear pattern, which a picked feature then keeps.
    direction_set: [bool; 2],
    /// Whether the user picked the Direction and the Direction 2 of the drafted linear pattern.
    axes_picked: [bool; 2],
    /// The draft's step when the view left, which tells a view coming back that another view of
    /// the same draft changed it.
    left_draft: Option<modeling_module::persistent_data::Step>,
    /// What the step dialog keeps beside its draft: the running undo batch and a pending End face.
    dialog: modeling_module::tool::StepDialog,
    /// The step whose rows under More options stay open, since one of them was changed.
    more_kept: Option<Uuid>,
    /// The rows of the Loft dialog's section list.
    loft_rows: crate::loft_sections::LoftRows,
    /// The extrude whose Accept waits for its build.
    /// The new Thread step and the Hole step whose walls it takes once the model holds them.
    printable: Option<(Uuid, Uuid)>,
    /// The To next extrude whose Accept waits for its build.
    accept_on_land: Option<modeling_module::operation::ModelingOperation>,
    /// The open list of the Hole or Thread dialog's Size field.
    size_list: Option<size_field::SizeList>,
    /// Typed distance of the drafted image's calibration, `None` while it is not calibrating.
    calibration: Option<crate::reference_images::CalibrationInput>,
    /// The file picked to replace that of the open Import dialog.
    new_file: Option<crate::replace_file::NewFile>,
    /// Typed teeth of the other gear in the Gear dialog's calculator, which no step holds.
    partner_teeth: String,
    /// What `partner_teeth` held before the typing into it began.
    partner_before: String,
    /// Rows selected in the Design panel.
    rows: crate::row_selection::RowSelection,
    /// Folders the rollback marker held open when its drag started, which stay open until it ends.
    kept_open: Option<Vec<Uuid>>,
    /// The image file picked for a new reference image, until its dialog opens.
    picked_image: Option<crate::reference_images::PickedImage>,
    /// Body row selected in the Parts panel.
    body_selected: Option<modeling_module::body::BodyId>,
    /// The view offers the origin planes of an empty part without a tool.
    origin_planes: bool,
    /// The Design panel takes the tree keys, set by a press inside it.
    tree_focused: bool,
    /// Inline rename in progress in the timeline.
    renaming: Option<crate::design_panel::Renaming>,
    /// The Section and Measure tools.
    analysis: workspace_kit::analysis::Analysis,
    /// The Views panel: its row menu and the name being typed.
    views: workspace_kit::views::Views,
    /// Sketch draft waiting for a plane picked in the view.
    plane_pick: Option<crate::sketch_plane::PlanePick>,
    /// Typed text of the sketch dialog's offset field.
    offset_input: String,
    /// The next drawn shape becomes construction geometry.
    construction_armed: bool,
    /// The sketch tool a double press locked, armed until it ends.
    locked_tool: Option<modeling_module::session_data::SketchTool>,
    /// The last press on a sketch tool's button, for telling a double press.
    tool_press: Option<(
        modeling_module::session_data::SketchTool,
        iced::time::Instant,
    )>,
    /// Constraint message the sketch dialog shows for a while.
    sketch_notice: Option<crate::constraint_tool::SketchNotice>,
    /// The step last accepted although it failed, while its notice shows.
    failed_step: Option<crate::failed_step::FailedStep>,
    /// When the prompt highlight after a rejected pick ends.
    prompt_blink: Option<iced::time::Instant>,
    /// Dimension whose value is being typed.
    dimension_edit: Option<crate::dimension::DimensionEdit>,
    /// The pick field of the open sketch pattern dialog that clicks go to.
    pattern_field: Option<modeling_module::tool::sketch_pattern::PatternField>,
    /// Clicks go to the open fillet dialog's corners.
    fillet_picking: bool,
    /// The curve the fillet dialog took as the first of a corner, waiting for the second.
    fillet_curve: Option<Uuid>,
    /// The fillet dialog number being typed into, with the dialog as typing found it.
    fillet_typing: Option<(
        modeling_module::operation::sketch_fillet::FilletValue,
        modeling_module::session_data::FilletDraft,
    )>,
    /// The fillet dialog number Tab moved typing to.
    fillet_target: Option<modeling_module::operation::sketch_fillet::FilletValue>,
    /// The field of the open move dialog that clicks go to.
    transform_field: Option<crate::sketch_transforms::TransformField>,
    /// The move dialog number being typed into, with the dialog as typing found it.
    transform_typing: Option<(
        modeling_module::operation::sketch_transform::TransformValue,
        modeling_module::session_data::TransformDraft,
    )>,
    /// The move dialog number Tab moved typing to.
    transform_target: Option<modeling_module::operation::sketch_transform::TransformValue>,
    /// The sketch the open move dialog started from.
    move_start: Option<crate::sketch_transforms::MoveStart>,
    /// Constraint glyph under the cursor.
    hovered_glyph: Option<Uuid>,
    /// The sketch element last under the cursor, while the cursor is on it or near the glyphs it shows.
    held_glyphs: Option<modeling_workspace::viewport::sketch_mode::SketchPick>,
    /// Steps waiting for the confirmation to delete them.
    confirm_delete_steps: Option<Vec<Uuid>>,
    params: crate::parameters::ParamsUi,
    /// The saved camera and open draft of a newly shown document still wait to be shown.
    restore_pending: bool,
    /// The draft Cancel closed last, which Undo opens again.
    cancelled: Option<
        workspace_kit::history::Cancelled<
            boundary::KeptDraft,
            std::collections::BTreeMap<crate::numbers::Number, String>,
        >,
    >,
    /// The draft as Undo last opened it again, which Cancel keeps again only once it changed.
    reopened: Option<modeling_module::session_data::Draft>,
    /// The step the open dialog edits, as this window last saw it, and the heads of the history
    /// it had then.
    edited: Option<(
        modeling_module::session_data::DeletedStep,
        Vec<project::LogKey>,
    )>,
    /// The step of the open dialog whose deletion was looked up in the history.
    looked_up: Option<Uuid>,
    /// Picks were last checked against a model standing in for one still building.
    recheck_picks: bool,
    /// The new step whose sketch was not read as walked yet, with the region it picked by itself.
    only_region: Option<(Uuid, modeling_module::profile::RegionRef)>,
    /// The active field seeds its picks once the model without the draft's preview lands.
    seed_on_land: bool,
    /// A finished step until its model lands, which new steps take their sizes from unless it
    /// failed, and where the history stood after its Accept, `None` when that changed nothing.
    accepted: Option<(
        Uuid,
        modeling_module::operation::ModelingOperation,
        Option<project::HistoryMark>,
    )>,
    /// The dialog shown on the last refresh.
    dialog_frame: workspace_kit::view_frame::DialogFrame<crate::view_controls::DialogKey>,
    /// How the shown document and selection fit each tool, see `tool_fit`.
    tool_fits: std::cell::RefCell<crate::tool_fit::FitCache>,
    suggestion_cache: std::cell::RefCell<crate::suggestions::SuggestionCache>,
    /// Where the constraint glyphs of the active sketch lie.
    glyph_rows: std::cell::RefCell<crate::glyphs::GlyphRows>,
    /// The closed shapes of each sketch as a lesson last counted them.
    lesson_shapes: std::cell::RefCell<Vec<(Uuid, crate::facts::Shapes)>>,
    /// The last sketch the sketch dialog showed and how its solve ended.
    solved_sketch: std::cell::RefCell<crate::sketch_dialog::SolvedState>,
    /// The rows the Parameters panel last showed.
    parameter_rows: std::cell::RefCell<Option<crate::parameters::ShownRows>>,
    /// The sketch and fillet dialog the fillet blocker last judged, with its answer.
    fillet_blocked: std::cell::RefCell<crate::sketch_fillets::BlockedState>,
    /// The walls the end model leaves without the real thread of a Hole step.
    unthreaded: std::cell::RefCell<crate::thread_dialog::Unthreaded>,
    /// The sketch and pattern the pattern dialog last judged, with its answers.
    judged_pattern: std::cell::RefCell<Option<crate::sketch_patterns::JudgedPattern>>,
    transform_built: std::cell::RefCell<crate::sketch_transforms::TransformState>,
    /// The draft's number being typed into.
    number_edit: Option<crate::value_box::NumberEdit>,
    /// The number of the open step dialog Tab moved typing to.
    number_target: Option<crate::numbers::Number>,
    /// The pointer rests on the Design timeline.
    timeline_hovered: bool,
    /// What the Design tree last scrolled to.
    shown_rows: crate::design_panel::ShownRows,
    /// The step whose Design tree row the pointer rests on, with the place of that row in the
    /// timeline when the pointer entered it.
    hovered_row: Option<(Uuid, usize)>,
    /// The body whose Parts row the pointer rests on, with the place of that row when the
    /// pointer entered it.
    hovered_part: Option<(modeling_module::body::BodyId, usize)>,
    /// The timeline holds back its tip how to leave the draft until the pointer leaves it.
    finish_tip_held: bool,
    /// The number whose dialog field has the focus.
    focused_number: Option<crate::numbers::Number>,
    /// The sketch pattern dialog's number whose field has the focus.
    focused_pattern: Option<modeling_module::operation::sketch_pattern::PatternValue>,
    /// The sketch pattern dialog's number being typed into.
    pattern_edit: Option<crate::sketch_patterns::PatternEdit>,
    /// The pattern value as a drag of its handle found it, which Esc puts back.
    pattern_drag_start: Option<crate::sketch_patterns::PatternEdit>,
    /// The sketch pattern dialog's number Tab moved typing to.
    pattern_target: Option<modeling_module::operation::sketch_pattern::PatternValue>,
    /// The polygon dialog's Sides field has the focus.
    polygon_focused: bool,
    /// A DXF drawing being imported.
    drawing: Option<crate::drawing_import::DrawingImport>,
    /// What the polygon dialog's Sides held when typing into it started.
    polygon_typing: Option<(u32, Option<String>)>,
    /// What the text dialog's Height held when typing into it started.
    text_typing: Option<(f64, Option<String>)>,
    /// The font files opened since the tab opened, which the Text dialog keeps offering.
    opened_fonts: Vec<modeling_module::operation::sketch_text::SketchFont>,
    /// The drag on the selection's handle in progress.
    selection_drag: Option<crate::selection_handle::SelectionDrag>,
    /// The open draft when the handle drag in progress first moved.
    value_drag_start: Option<crate::params::ValueDragStart>,
    /// The number a handle drag rests at zero on, and whether that turned the draft's preview off.
    zero_rest: Option<(crate::numbers::Number, bool)>,
    /// A typed draft number changed the model, which frames into the free view.
    typed_fit_pending: bool,
    /// A pick or the end of a handle drag changed the sketch pattern, which frames its copies into the free view.
    pattern_fit_pending: bool,
    /// The preview of a drawing changed, which frames it into the free view, also when it shows small.
    drawing_fit_pending: bool,
    draw_size: crate::draw_size::DrawSize,
    comments: workspace_kit::comments::Comments,
    /// What the pins of the comments were last looked up in.
    pins_looked_up: Option<crate::comments::LookedUp>,
}

impl PartWorkspace {
    /// The workspace of the part `data`, building its models in `cache`.
    #[allow(clippy::too_many_lines, reason = "one line per field")]
    pub fn new(data: project::DataId, cache: Arc<model_cache::ModelCache>) -> Self {
        Self {
            data,
            cache,
            menu: None,
            menu_submenu: None,
            material: None,
            body_materials: std::cell::RefCell::default(),
            export: None,
            outlines: workspace_kit::export::OutlineCache::default(),
            flat_pattern: None,
            selected_constraint: None,
            selected_step: None,
            rename_draft: String::new(),
            edited: None,
            looked_up: None,
            value_input: String::new(),
            active_field: None,
            picks_again: false,
            read_picks: None,
            unshown_picks: Vec::new(),
            picks_shown_in: None,
            face_clicks: Vec::new(),
            numbers: std::collections::BTreeMap::new(),
            host_reads: workspace_kit::documents::HostReads::default(),
            typed_in: None,
            numbers_edited: std::collections::BTreeSet::new(),
            direction_set: [false; 2],
            axes_picked: [false; 2],
            left_draft: None,
            dialog: modeling_module::tool::StepDialog::default(),
            more_kept: None,
            loft_rows: crate::loft_sections::LoftRows::default(),
            accept_on_land: None,
            calibration: None,
            new_file: None,
            partner_teeth: crate::dialogs::PARTNER_TEETH.into(),
            partner_before: String::new(),
            rows: crate::row_selection::RowSelection::default(),
            kept_open: None,
            picked_image: None,
            body_selected: None,
            origin_planes: false,
            tree_focused: false,
            renaming: None,
            analysis: workspace_kit::analysis::Analysis::default(),
            views: workspace_kit::views::Views::default(),
            plane_pick: None,
            offset_input: String::new(),
            construction_armed: false,
            locked_tool: None,
            tool_press: None,
            sketch_notice: None,
            failed_step: None,
            prompt_blink: None,
            dimension_edit: None,
            pattern_field: None,
            fillet_picking: false,
            fillet_curve: None,
            fillet_typing: None,
            fillet_target: None,
            transform_field: None,
            transform_typing: None,
            transform_target: None,
            move_start: None,
            hovered_glyph: None,
            held_glyphs: None,
            confirm_delete_steps: None,
            params: crate::parameters::ParamsUi::default(),
            restore_pending: true,
            cancelled: None,
            reopened: None,
            recheck_picks: false,
            only_region: None,
            seed_on_land: false,
            accepted: None,
            dialog_frame: workspace_kit::view_frame::DialogFrame::default(),
            tool_fits: std::cell::RefCell::default(),
            suggestion_cache: std::cell::RefCell::default(),
            glyph_rows: std::cell::RefCell::default(),
            lesson_shapes: std::cell::RefCell::default(),
            solved_sketch: std::cell::RefCell::default(),
            parameter_rows: std::cell::RefCell::default(),
            fillet_blocked: std::cell::RefCell::default(),
            unthreaded: std::cell::RefCell::default(),
            judged_pattern: std::cell::RefCell::default(),
            transform_built: std::cell::RefCell::default(),
            number_edit: None,
            size_list: None,
            printable: None,
            number_target: None,
            timeline_hovered: false,
            shown_rows: crate::design_panel::ShownRows::default(),
            hovered_row: None,
            hovered_part: None,
            finish_tip_held: false,
            focused_number: None,
            focused_pattern: None,
            pattern_edit: None,
            pattern_drag_start: None,
            pattern_target: None,
            polygon_focused: false,
            drawing: None,
            polygon_typing: None,
            text_typing: None,
            opened_fonts: Vec::new(),
            selection_drag: None,
            zero_rest: None,
            typed_fit_pending: false,
            pattern_fit_pending: false,
            drawing_fit_pending: false,
            draw_size: crate::draw_size::DrawSize::default(),
            value_drag_start: None,
            comments: workspace_kit::comments::Comments::default(),
            pins_looked_up: None,
        }
    }
}

/// The part workspace's state shared by all its tabs.
// Panel flags are independent of each other.
#[allow(clippy::struct_excessive_bools)]
pub struct PartSession {
    /// Design tree collapsed to its heading.
    pub design_collapsed: bool,
    /// Parts panel collapsed to its heading.
    pub parts_collapsed: bool,
    /// The Views and Parameters panels folded or opened.
    pub look_ups: workspace_kit::look_up::LookUps,
    /// Height of the open parameter dialog, for the free part of the view.
    pub dialog_height: f32,
    pub last_sizes: modeling_module::tool::last_sizes::LastSizes,
    /// Every constraint glyph shows, kept in the library state for all documents.
    pub show_constraints: bool,
    /// The variant each Draw button runs, kept in the library state for all documents.
    pub draw_variants: workspace_kit::ui::draw_variants::DrawVariants,
    /// The side count of the next polygon drawn, kept in the library state for all documents.
    pub polygon_sides: Option<u32>,
    /// Sketches cut away the model in front of their plane, for this session.
    pub sketch_slice: bool,
    /// Drawing and point drags snap to nothing, for this session.
    pub snap_off: bool,
    /// The DXF file of a flat pattern has the bend lines, for this session.
    pub bend_lines: bool,
    /// The steps whose dialogs show the rows under their More options line, for this session.
    pub(crate) more_open: Vec<step_kind::StepKind>,
    /// Drafts whose preview crashed the app or still waits for its first drawn build.
    pub preview_guards: workspace_kit::ui::recovery::PreviewGuards,
    /// The open or closed Comments panel and the comments not posted yet.
    pub comments: workspace_kit::comments::CommentSession,
}

impl PartSession {
    /// The state of a new session, with the settings `library` keeps for all documents.
    #[must_use]
    pub fn new(
        library: &workspace_kit::ui::library::LibraryState,
        preview_guards: workspace_kit::ui::recovery::PreviewGuards,
    ) -> Self {
        Self {
            design_collapsed: false,
            parts_collapsed: false,
            look_ups: workspace_kit::look_up::LookUps::default(),
            dialog_height: 0.0,
            last_sizes: modeling_module::tool::last_sizes::LastSizes::default(),
            show_constraints: library.show_constraints,
            draw_variants: library.draw_variants,
            polygon_sides: library.polygon_sides.filter(|sides| {
                (modeling_module::operation::sketch_polygon::MIN_SIDES
                    ..=modeling_module::operation::sketch_polygon::MAX_SIDES)
                    .contains(sides)
            }),
            sketch_slice: true,
            snap_off: false,
            bend_lines: true,
            more_open: Vec::new(),
            preview_guards,
            comments: workspace_kit::comments::CommentSession::default(),
        }
    }
}
