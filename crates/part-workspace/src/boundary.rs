//! The Part workspace behind the shell's `Workspace` boundary.

use crate::numbers::Field;
use crate::params::DraftMessage;
use crate::sketch_fillets::FilletMessage;
use crate::sketch_patterns::PatternMessage;
use crate::sketch_transforms::TransformMessage;
use crate::step_kind::StepKind;
use crate::{
    constraint_tool, design_panel, export, numbers, parameters, params, parts_panel,
    reference_images, sketch, sketch_fillets, sketch_patterns, sketch_transforms, Cx, PartSession,
    PartWorkspace, ViewCx,
};
use modeling_module::expression::{without_suffix, Expression, LengthUnit, Parameter};
use modeling_module::number::Unit;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::StepDraft;
use modeling_module::session_data::{
    replace_in_sketch_dialogs, replace_parameter, DeletedStep, Draft, FilletDraft, PatternDraft,
    SessionChange, SketchTool, TransformDraft,
};
use modeling_module::{shared_data, ModelingModule};
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{ChangeBuilder, DataId, DataView, ProjectView};
use std::sync::Arc;
use storage::recovery::KEPT_CHECKPOINTS;
use workspace::{Embedding, History, Panels, Read, RestoreError, Workspace};
use workspace_kit::parameters::ParamEdit;
use workspace_kit::ui::recovery::preview_held;

/// A draft kept in the recovery file, or by the tab after Cancel.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct KeptDraft {
    #[serde(with = "modeling_module::saved_draft")]
    pub draft: Draft,
    /// The draft's sketch was being edited in sketch mode.
    sketching: bool,
    /// The sketch pattern dialog open over the sketch.
    pattern: Option<PatternDraft>,
    /// The sketch fillet dialog open over the sketch.
    fillet: Option<FilletDraft>,
    /// The sketch move dialog open over the sketch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transform: Option<TransformDraft>,
    /// The step the draft edits, once it was deleted under the dialog. The recovery file leaves
    /// it out.
    #[serde(skip)]
    deleted: Option<DeletedStep>,
    /// The parameters in reach when the recovery file was written, to follow one renamed or
    /// deleted since. Empty when the draft names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parameters: Vec<Parameter>,
}

/// What the dialog of a step deleted since it opened says, that of a sketch or another step.
pub fn step_gone(sketch: bool) -> String {
    let accept = if sketch { "Finish" } else { "Accept" };
    format!("The step this dialog edited was deleted since. {accept} adds it again as a new step.")
}

impl KeptDraft {
    /// The open draft of `data` with its whole undo history.
    pub fn of(data: &DataView<ModelingModule>) -> Option<Self> {
        Some(Self::with_draft(data, data.session_data.draft.clone()?))
    }

    fn with_draft(data: &DataView<ModelingModule>, draft: Draft) -> Self {
        Self {
            sketching: data.session_data.active_sketch == Some(draft.item.id),
            draft,
            pattern: data.session_data.sketch_pattern.clone(),
            fillet: data.session_data.sketch_fillet.clone(),
            transform: data.session_data.sketch_transform.clone(),
            deleted: data.session_data.draft_deleted.clone(),
            parameters: Vec::new(),
        }
    }

    fn with_parameters(mut self, scope: &[Parameter]) -> Self {
        let checkpoints = self.draft.history.iter().chain(&self.draft.redo);
        let texts = checkpoints
            .flat_map(|checkpoint| &checkpoint.snapshot.expressions)
            .chain(&self.draft.item.expressions)
            .map(|(_, expression)| &expression.text)
            .chain(self.pattern.iter().flat_map(|edit| edit.texts.values()))
            .chain(self.fillet.iter().flat_map(|edit| edit.texts.values()))
            .chain(self.transform.iter().flat_map(|edit| edit.texts.values()))
            .map(String::as_str);
        self.parameters = workspace_kit::parameters::kept_with(texts, scope);
        self
    }

    /// The texts typed into the sketch dialogs with the unit of their field, by `change`.
    fn retype(&mut self, change: impl Fn(&str, Unit) -> String) {
        let pattern = self.pattern.iter_mut().flat_map(|edit| {
            let texts = edit.texts.iter_mut();
            texts.map(|(value, text)| (value.number().unit(), text))
        });
        let fillet = self.fillet.iter_mut().flat_map(|edit| {
            let texts = edit.texts.iter_mut();
            texts.map(|(value, text)| (sketch_fillets::fillet_unit(*value), text))
        });
        let transform = self.transform.iter_mut().flat_map(|edit| {
            let texts = edit.texts.iter_mut();
            texts.map(|(value, text)| (sketch_transforms::transform_unit(*value), text))
        });
        for (unit, text) in pattern.chain(fillet).chain(transform) {
            *text = change(text.trim(), unit);
        }
    }

    /// The draft as the recovery file keeps it: with only the newest checkpoints and without the
    /// mark of a merged sketch, which the committed step gives again.
    fn for_recovery(data: &DataView<ModelingModule>) -> Option<Self> {
        let draft = data.session_data.draft.as_ref()?;
        let dropped = draft.history.len().saturating_sub(KEPT_CHECKPOINTS);
        let mut kept =
            Self::with_draft(data, draft.clone_with_recent_checkpoints(KEPT_CHECKPOINTS));
        kept.draft.item.merged = false;
        if let Some(pattern) = &mut kept.pattern {
            pattern.history = pattern.history.saturating_sub(dropped);
            pattern.preview_from = pattern.preview_from.and_then(|at| at.checked_sub(dropped));
        }
        if let Some(fillet) = &mut kept.fillet {
            fillet.history = fillet.history.saturating_sub(dropped);
            fillet.preview_from = fillet.preview_from.and_then(|at| at.checked_sub(dropped));
        }
        if let Some(transform) = &mut kept.transform {
            transform.history = transform.history.saturating_sub(dropped);
        }
        Some(kept)
    }

    /// Opens the draft in `data` again, with its preview off while `held`.
    pub fn reopen(self, data: &DataView<ModelingModule>, held: bool, cb: &mut ChangeBuilder) {
        let mut steps = data.persistent.steps().to_vec();
        let deleted = self
            .deleted
            .filter(|deleted| steps.iter().all(|s| s.id != deleted.step.id));
        steps.extend(deleted.iter().map(|deleted| deleted.step.clone()));
        let (mut draft, fits) = self.draft.rebased(&steps);
        draft.preview = !held;
        let sketch =
            matches!(draft.item.operation, ModelingOperation::Sketch(_)).then_some(draft.item.id);
        data.apply_session(SessionChange::OpenDraft(draft), cb);
        if deleted.is_some() {
            data.apply_session(SessionChange::SetDraftDeleted(deleted), cb);
        }
        let gone = step_gone(sketch.is_some());
        let notice = match (fits, held) {
            (true, false) => None,
            (false, false) => Some(gone),
            (true, true) => Some(preview_held().to_string()),
            (false, true) => Some(format!("{gone} {}", preview_held())),
        };
        if notice.is_some() {
            data.apply_session(SessionChange::NoteDraft(notice), cb);
        }
        if let Some(id) = sketch.filter(|_| self.sketching && !held) {
            data.apply_session(SessionChange::EnterSketch(id), cb);
            data.apply_session(SessionChange::SetSketchPattern(self.pattern), cb);
            data.apply_session(SessionChange::SetSketchFillet(self.fillet), cb);
            data.apply_session(SessionChange::SetSketchTransform(self.transform), cb);
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    /// Time passed or a frame was drawn for work waiting on it.
    Poll,
    Sketch(sketch::SketchMessage),
    /// Enter outside text fields: converts the ruler, else accepts the sketch.
    Confirm,
    /// D: converts the ruler, else arms the Dimension constraint.
    DimensionKey,
    /// The key of a step's tool, pressed outside a sketch.
    StepKey(StepKind),
    Constraint(constraint_tool::ConstraintMessage),
    SketchPattern(sketch_patterns::PatternMessage),
    SketchPolygon(crate::sketch_polygons::PolygonMessage),
    SketchText(crate::sketch_texts::TextMessage),
    SketchFillet(sketch_fillets::FilletMessage),
    Drawing(crate::drawing_import::DrawingMessage),
    SketchTransform(TransformMessage),
    Panel(parts_panel::PanelMessage),
    Step(design_panel::StepMessage),
    OpenMenu(design_panel::MenuTarget, iced::Point),
    CloseMenu,
    /// The pointer entered a row of the open menu.
    HoverMenu(Option<usize>),
    PickList(workspace_kit::pick_list::PickListMessage),
    /// A press outside the timeline, which takes the keys and selection from the Design panel.
    Blur,
    /// A press some widget captured.
    PointerPressed,
    Draft(params::DraftMessage),
    /// Opens or closes the list of the Hole or Thread dialog's Size field.
    ToggleSizeList,
    /// Shows the rows under the More options line of the open step dialog or folds them away.
    ToggleMoreOptions,
    Loft(crate::loft_sections::LoftMessage),
    /// Lists the sizes of one group in the open list of the Size field.
    ListSizes(modeling_module::operation::hole_size::HoleStandard),
    ReferenceImage(reference_images::ImageMessage),
    File(crate::replace_file::FileMessage),
    Analysis(workspace_kit::analysis::AnalysisMessage),
    Views(workspace_kit::views::ViewsMessage),
    Number(numbers::NumberMessage),
    /// Esc in one of the workspace's text fields.
    Escape,
    Params(parameters::ParamMessage),
    /// Keeps the repaired picks of the selected step's n-th warning with Looks right.
    AcceptRepair(usize),
    /// The pointer entered or left a status line naming a picked edge.
    HoverNamed(Option<modeling_module::topo::name::TopoName>),
    /// The dialog's size, with whether the Interference panel was drawn showing the first
    /// result of its opening.
    DialogResized(iced::Size, Option<bool>),
    Export(export::ExportMessage),
    FlatPattern(crate::flat_pattern::FlatMessage),
    Material(crate::material_dialog::MaterialMessage),
    ValueBox(crate::value_box::ValueBoxMessage),
    DrawSize(crate::draw_size::DrawSizeMessage),
    Suggest(crate::suggestions::Suggest),
    Comment(workspace_kit::comments::CommentMessage),
    /// Undoes the step whose notice says that it failed.
    UndoFailedStep,
    /// The `Select` button: disarms the sketch tool, or ends Measure and Section.
    Select,
}

/// The message for a pointer press, given whether a widget captured it.
#[must_use]
pub fn event(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_))
        | iced::Event::Touch(iced::touch::Event::FingerPressed { .. }) => {
            Some(if status == iced::event::Status::Ignored {
                Message::Blur
            } else {
                Message::PointerPressed
            })
        }
        _ => None,
    }
}

impl PartWorkspace {
    /// Whether `message` only looks at the data, moves the view, selects, shows and hides or gives
    /// up an edit, so it works while the tab only reads. It does so in History, and in a project
    /// whose host lets this user only view, where a dialog may be open since before.
    pub(crate) const fn reads(message: &Message) -> bool {
        use crate::parameters::ParamMessage as Param;
        use design_panel::{StepMessage as Step, TreeKey};
        match message {
            Message::Number(number) => !matches!(number, numbers::NumberMessage::SetUnits(_)),
            Message::Views(views) => views.reads(),
            Message::Step(step) => matches!(
                step,
                Step::SelectRow(_)
                    | Step::ToggleRow(_)
                    | Step::SelectRowsTo(_)
                    | Step::SelectMore(_)
                    | Step::DoneSelecting
                    | Step::ClearRowSelection
                    | Step::HideSteps(..)
                    | Step::ToggleFolder(_)
                    | Step::PressOutside(_)
                    | Step::TapOutside
                    | Step::HoverTimeline(_)
                    | Step::HoverRow(..)
                    | Step::EdgeScroll(_)
                    | Step::TreeShown
                    | Step::CancelDeleteStep
                    | Step::CancelStep
                    | Step::TreeKey(
                        TreeKey::Up
                            | TreeKey::Down
                            | TreeKey::GrowUp
                            | TreeKey::GrowDown
                            | TreeKey::Collapse
                            | TreeKey::Open
                            | TreeKey::ToggleVisibility
                    )
            ),
            Message::Comment(comment) => comment.reads(),
            Message::Params(param) => {
                matches!(
                    param,
                    Param::Select(_) | Param::ShowUses(_) | Param::CancelDelete
                )
            }
            Message::Sketch(sketch) => matches!(
                sketch,
                sketch::SketchMessage::HoverGlyph(_) | sketch::SketchMessage::LeaveGlyph(_)
            ),
            Message::SketchPattern(pattern) => matches!(pattern, PatternMessage::Cancel),
            Message::SketchPolygon(polygon) => {
                matches!(polygon, crate::sketch_polygons::PolygonMessage::Cancel)
            }
            Message::SketchText(text) => {
                matches!(text, crate::sketch_texts::TextMessage::Cancel)
            }
            Message::SketchFillet(fillet) => matches!(fillet, FilletMessage::Cancel),
            Message::Drawing(drawing) => {
                matches!(drawing, crate::drawing_import::DrawingMessage::Cancel)
            }
            Message::SketchTransform(transform) => matches!(transform, TransformMessage::Cancel),
            Message::Loft(loft) => {
                use crate::loft_sections::LoftMessage as Loft;
                matches!(loft, Loft::Select(_) | Loft::Hover(..) | Loft::EdgeScroll(_))
            }
            Message::ReferenceImage(image) => {
                matches!(image, reference_images::ImageMessage::CancelPicked)
            }
            Message::File(file) => matches!(file, crate::replace_file::FileMessage::Drop),
            Message::Material(material) => {
                use crate::material_dialog::MaterialMessage as Material;
                matches!(material, Material::Cancel | Material::CancelDelete)
            }
            Message::DrawSize(size) => {
                matches!(size, crate::draw_size::DrawSizeMessage::Cancel)
            }
            Message::FlatPattern(flat) => flat.reads(),
            Message::Poll
            // Enter refuses itself where it would accept a step or open a row.
            | Message::Confirm
            | Message::Panel(_)
            | Message::OpenMenu(..)
            | Message::CloseMenu
            | Message::HoverMenu(_)
            | Message::PickList(_)
            | Message::Blur
            | Message::PointerPressed
            | Message::Analysis(_)
            | Message::Escape
            | Message::HoverNamed(_)
            | Message::DialogResized(..)
            | Message::Export(_)
            | Message::ToggleMoreOptions
            | Message::Select => true,
            Message::DimensionKey
            | Message::StepKey(_)
            | Message::Constraint(_)
            | Message::Draft(_)
            | Message::ToggleSizeList
            | Message::ListSizes(_)
            | Message::AcceptRepair(_)
            | Message::ValueBox(_)
            | Message::Suggest(_)
            | Message::UndoFailedStep => false,
        }
    }

    pub(crate) fn handle(&mut self, cx: &mut Cx<'_>, message: Message) -> iced::Task<Message> {
        if let Some(task) = self.gate(cx, &message) {
            return task;
        }
        match message {
            Message::Poll => {}
            Message::HoverMenu(submenu) => self.menu_submenu = submenu,
            Message::Sketch(message) => return self.update_sketch(cx, &message),
            Message::Panel(message) => self.update_panels(cx, message),
            Message::Views(message) => return self.update_views(cx, message),
            Message::Params(message) => return self.update_parameters(cx, message),
            Message::Number(message) => return self.update_numbers(cx, message),
            Message::Confirm => return self.confirm(cx),
            Message::DimensionKey => return self.dimension_key(cx),
            Message::StepKey(kind) => return self.step_key(cx, kind),
            Message::Escape => {
                self.escape_key(cx);
            }
            Message::Select if Self::session(&cx.read()).active_sketch.is_some() => {
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
            }
            Message::Select if self.material.is_some() => {
                self.escape_material(&cx.read());
            }
            Message::Select => {
                self.close_flat_pattern(&cx.read());
                let measured = self.analysis.measuring();
                if !self.analysis.disarm(cx.viewport) {
                    self.notify(workspace_kit::history::KEEPS_CHANGES.into());
                }
                if measured {
                    self.release_fields(&cx.read());
                }
            }
            Message::Analysis(workspace_kit::analysis::AnalysisMessage::BoxSelect) => {
                let task = self.handle(cx, Message::Select);
                self.update_analysis(
                    &cx.read(),
                    workspace_kit::analysis::AnalysisMessage::BoxSelect,
                );
                return task;
            }
            Message::Analysis(message) => {
                self.update_analysis(&cx.read(), message);
            }
            Message::Constraint(message) => return self.update_constraints(cx, &message),
            Message::SketchPattern(PatternMessage::EditBox(value)) => {
                return self.edit_pattern_box(cx, value);
            }
            Message::SketchPattern(message) => self.update_sketch_pattern(cx, message),
            Message::SketchPolygon(message) => self.update_sketch_polygon(cx, message),
            Message::SketchText(message) => return self.update_sketch_text(cx, message),
            Message::SketchFillet(message) => self.update_sketch_fillet(cx, message),
            Message::Drawing(message) => return self.update_drawing(cx, message),
            Message::SketchTransform(message) => self.update_sketch_transform(cx, message),
            Message::Step(message) => return self.update_tree(cx, &message),
            Message::OpenMenu(target, position) => self.open_menu(&cx.read(), &target, position),
            Message::CloseMenu => self.menu = None,
            Message::PickList(message) => workspace_kit::pick_list::update(cx.viewport, &message),
            Message::Blur => {
                // A press anywhere can move focus off the number field being typed into.
                self.dialog.batch.end();
                self.blur_tree();
            }
            Message::PointerPressed => self.dialog.batch.end(),
            Message::Draft(DraftMessage::AddStep(StepKind::Image)) => {
                return self.pick_reference_image(cx);
            }
            Message::ToggleSizeList => return self.toggle_size_list(cx),
            Message::ToggleMoreOptions => return self.toggle_more_options(cx),
            Message::Draft(DraftMessage::AddStep(StepKind::Import)) => {
                cx.request(workspace::Request::ImportFile { data: cx.data });
            }
            Message::ListSizes(standard) => return self.list_sizes(&cx.read(), standard),
            Message::ReferenceImage(message) => self.update_reference_image(cx, &message),
            Message::File(message) => return self.update_file(cx, message),
            Message::Draft(message) => {
                self.update_params(cx, &message);
                if matches!(message, DraftMessage::AddRadius) {
                    return crate::fillet_sets::show_last_set();
                }
            }
            Message::Loft(message) => return self.update_loft_sections(cx, &message),
            Message::AcceptRepair(n) => self.accept_repair(cx, n),
            Message::HoverNamed(name) => Self::hover_named(&cx.read(), name),
            Message::Export(message) => self.update_export(cx, message),
            Message::FlatPattern(message) => self.update_flat_pattern(cx, message),
            Message::Material(message) => self.update_material(cx, message),
            Message::DialogResized(size, framed) => self.dialog_resized(cx, size, framed),
            Message::ValueBox(message) => return self.update_value_box(cx, &message),
            Message::DrawSize(message) => return self.update_draw_size(&cx.read(), message),
            Message::Suggest(suggest) => return self.suggest(cx, suggest),
            Message::Comment(message) => return self.update_comments(cx, message),
            Message::UndoFailedStep => self.undo_failed_step(cx),
        }
        iced::Task::none()
    }

    /// The dialog of the section being edited.
    fn section_dialog<'a>(&'a self, cx: &ViewCx<'a>) -> Option<icara::Dialog<'a, Message>> {
        self.analysis.section_dialog(
            |plane| Self::section_plane_label(cx, plane),
            self.number_field(
                cx,
                Field::SectionOffset,
                "Offset",
                self.analysis.section_offset_input().unwrap_or_default(),
                None,
                None,
            ),
            Message::Analysis,
        )
    }

    /// What stands at places of the model in the view, under every panel.
    fn annotations<'a>(&'a self, cx: &ViewCx<'a>) -> Vec<iced::Element<'a, Message>> {
        use iced::widget::{container, stack};
        use iced::Length::Fill;

        vec![
            icara::let_through(
                stack(self.annotation_overlays(cx)).width(Fill).height(Fill),
                Self::chain_spots(cx),
            ),
            container(Self::chain_end_mark(cx)).into(),
            stack(Self::section_number_marks(cx))
                .width(Fill)
                .height(Fill)
                .into(),
            container(self.inspect_overlay(cx).filter(|_| self.export.is_none())).into(),
            container(workspace_kit::box_select::overlay(cx.viewport)).into(),
            self.comment_pins(cx),
        ]
    }

    /// The open dialog of the part on screen, the comment sheet behind all others.
    fn dialog<'a>(&'a self, cx: &ViewCx<'a>) -> Option<workspace::Dialog<'a, Message>> {
        self.export_dialog(cx)
            .or_else(|| {
                let side = || {
                    self.section_dialog(cx)
                        .or_else(|| self.flat_pattern_dialog(cx))
                        .or_else(|| self.material_dialog(cx))
                };
                let content = self.param_dialog(cx).or_else(side);
                content.map(workspace::Dialog::unmeasured)
            })
            .map(|dialog| {
                dialog.measure(&self.dialog_key(cx), |size| {
                    Message::DialogResized(size, None)
                })
            })
            .or_else(|| {
                self.analysis
                    .measure_panel(Self::units(cx), |part| match part {
                        workspace_kit::analysis::MeasuredPart::Body(body) => {
                            Self::part_title(cx, &modeling_module::body::PartId::Body(body.clone()))
                        }
                        workspace_kit::analysis::MeasuredPart::Placed(_) => "Part".into(),
                    })
                    .map(|panel| {
                        workspace::Dialog::measured(
                            panel.map(Message::Analysis),
                            &self.dialog_key(cx),
                            |size| Message::DialogResized(size, None),
                        )
                    })
            })
            .or_else(|| self.comment_sheet(cx))
            .or_else(|| self.interference_dialog(cx))
    }

    /// The document page's layers of the part on screen.
    #[allow(clippy::too_many_lines)]
    fn layers<'a>(&'a self, cx: &ViewCx<'a>) -> Panels<'a, Message> {
        use iced::widget::container;

        let bar = self.suggestion_bar(cx);
        let dialog = self.dialog(cx);
        let exporting = self.export.is_some();
        let waiting = |side: workspace::SidePanel<'a, Message>| {
            side.each(|panel| icara::waiting_panel(panel, exporting))
        };
        let overlays: [Option<iced::Element<'a, Message>>; 13] = [
            self.comment_card(cx).filter(|_| !exporting),
            self.ruler_overlay(cx),
            self.pick_tip(cx).filter(|_| !exporting),
            self.inference_tip(cx),
            self.menu_layer(cx),
            Self::pick_list_layer(cx),
            self.open_view_menu(cx),
            self.delete_parameter_dialog(cx),
            self.delete_step_dialog(cx),
            self.delete_material_dialog(cx),
            Self::drag_label(cx),
            self.value_box(cx)
                .or_else(|| self.pattern_boxes(cx))
                .filter(|_| !exporting),
            self.draw_size_overlay(cx),
        ];
        Panels {
            annotations: self.annotations(cx),
            empty_state: None,
            side: [
                Some(waiting(self.design_panel(cx).into())),
                Some(self.parts_panel(cx).into()),
                self.comments_panel(cx).map(|panel| waiting(panel.into())),
                self.views_side(cx).map(waiting),
                Some(waiting(self.parameters_side(cx))),
            ]
            .into_iter()
            .flatten()
            .collect(),
            view_controls: Some(Self::view_controls(cx)),
            dialog,
            overlays: overlays
                .into_iter()
                .map(|layer| container(layer).into())
                .collect(),
            asks: self.confirms_delete(),
            title_menu: Self::units_menu_items(cx),
            strip: self.tool_strip(cx),
            controls: None,
            bar,
            notice: self
                .sketch_notice
                .as_ref()
                .map(|n| n.text.clone().into())
                .or_else(|| self.picked_image_notice(cx))
                .or_else(|| self.failed_step_notice(cx)),
        }
    }
}

impl workspace_kit::kinds::KindWorkspace for PartWorkspace {
    type Module = ModelingModule;
    const LABEL: &'static str = "Part";
    const DETAIL: &'static str = "One part, modeled step by step";
    const ICON: icara::Icon = icara::Icon::Part;

    fn open(data: DataId, cache: Arc<model_cache::ModelCache>) -> Self {
        Self::new(data, cache)
    }

    fn shared(
        _kinds: &workspace_kit::kinds::Kinds,
        library: &workspace_kit::ui::library::LibraryState,
        guards: &workspace_kit::ui::recovery::PreviewGuards,
    ) -> PartSession {
        PartSession::new(library, guards.clone())
    }

    fn take_export(&mut self, now: bool) -> Option<workspace_kit::export::Job> {
        crate::export::ExportDialog::take_export(&mut self.export, now)
    }

    fn show_all_comments(shared: &mut PartSession) {
        shared.comments.show_all();
    }

    fn start_in(length: LengthUnit) -> Vec<ModelingTransaction> {
        ModelingTransaction::start_in(length).into_iter().collect()
    }

    fn user_changes(
        user: &modeling_module::persistent_user_data::PersistentUserData,
    ) -> Vec<modeling_module::persistent_user_data::UserChange> {
        user.changes()
    }
}

impl Workspace for PartWorkspace {
    type Message = Message;
    type Shared = PartSession;

    fn viewport_plugins(&self, embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin> {
        vec![viewport::DynamicViewportPlugin::new(
            modeling_workspace::viewport::ModelingViewportPlugin {
                data_uuid: self.data,
                cache: modeling_workspace::viewport::SharedCache(Arc::clone(&self.cache)),
                embedding: embedding.clone(),
            }
            .into(),
        )
        .expect("the modeling plugin is a viewport plugin")]
    }

    fn toolbar(&self, cx: &ViewCx<'_>) -> Vec<icara::ToolGroup<Message>> {
        self.toolbar_groups(cx)
    }

    fn history(&self, cx: &ViewCx<'_>) -> History<Message> {
        self.history_group(cx)
    }

    fn panels<'a>(&'a self, cx: &ViewCx<'a>) -> Panels<'a, Message> {
        self.layers(cx)
    }

    fn update(&mut self, cx: &mut Cx<'_>, message: Message) -> iced::Task<Message> {
        self.handle(cx, message)
    }

    fn refresh(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        self.catch_up(cx)
    }

    fn shortcut(
        &self,
        cx: &ViewCx<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<Message> {
        if let Some(text) = self.typed_into_number(cx, key, modifiers) {
            return Some(Message::Number(crate::numbers::NumberMessage::TypeKey(
                text,
            )));
        }
        let sketching = Self::session(cx).active_sketch.is_some();
        crate::keys::shortcut(key, modifiers, sketching)
    }

    fn subscription(&self, cx: &ViewCx<'_>) -> iced::Subscription<Message> {
        use iced::time;
        let mut subscriptions = vec![iced::event::listen_with(|e, status, _window| {
            event(&e, status)
        })];
        if self.prompt_blink.is_some() || self.typing_k_factor() {
            subscriptions.push(time::every(time::Duration::from_millis(20)).map(|_| Message::Poll));
        }
        if self.new_file_busy() || self.sketch_notice.is_some() || self.failed_step.is_some() {
            subscriptions
                .push(time::every(time::Duration::from_millis(250)).map(|_| Message::Poll));
        }
        if cx.shown && workspace_kit::view_frame::animating(cx.viewport) {
            subscriptions.push(iced::window::frames().map(|_| Message::Poll));
        }
        if cx.shown && self.comments.unsettled() {
            subscriptions
                .push(time::every(time::Duration::from_millis(100)).map(|_| Message::Poll));
        }
        iced::Subscription::batch(subscriptions)
    }

    fn pointer(
        &self,
        viewport: &viewport::Viewport,
        read: &mut dyn FnMut(viewport::gesture::Pointer<'_>),
    ) {
        workspace_kit::view_frame::pointer(viewport, read);
    }

    fn facts(&self, cx: &ViewCx<'_>) -> workspace::Facts {
        self.lesson_facts(cx)
    }

    fn typed(&self, cx: &ViewCx<'_>) -> Vec<workspace::Typed> {
        let mut typed = workspace_kit::comments::Comments::typed(cx);
        typed.extend(self.typed_name(cx));
        typed.extend(self.views.typed(cx.view, cx.document));
        typed.extend(self.params.edit.as_ref().and_then(ParamEdit::typed));
        typed
    }

    fn undo(&mut self, cx: &mut Cx<'_>, redo: bool) -> Option<String> {
        // The delete confirms wait for an answer, and the pattern and fillet dialogs take Undo as their Cancel.
        if self.confirms_delete() {
            None
        } else if Self::pattern_draft(&cx.read()).is_some() {
            if redo {
                return None;
            }
            self.update_sketch_pattern(cx, PatternMessage::Cancel);
            Some("Undid the sketch pattern".into())
        } else if Self::polygon_draft(&cx.read()).is_some() {
            if redo {
                return None;
            }
            self.update_sketch_polygon(cx, crate::sketch_polygons::PolygonMessage::Cancel);
            Some("Undid the polygon change".into())
        } else if Self::text_draft(&cx.read()).is_some() {
            if redo {
                return None;
            }
            self.cancel_text(cx);
            Some("Undid the text".into())
        } else if Self::fillet_draft(&cx.read()).is_some() {
            if redo {
                return None;
            }
            self.update_sketch_fillet(cx, FilletMessage::Cancel);
            Some("Undid the sketch fillet".into())
        } else if self.open_drawing().is_some() {
            if redo {
                return None;
            }
            let _ = self.update_drawing(cx, crate::drawing_import::DrawingMessage::Cancel);
            Some("Undid the import".into())
        } else if Self::transform_draft(&cx.read()).is_some() {
            if redo {
                return None;
            }
            self.update_sketch_transform(cx, TransformMessage::Cancel);
            Some("Undid the move".into())
        } else {
            self.undo_redo(cx, !redo)
        }
    }

    fn escape(&mut self, cx: &mut Cx<'_>) -> bool {
        self.escape_key(cx)
    }

    fn change_name(
        &self,
        cx: &ViewCx<'_>,
        others: &[&ProjectView],
        changes: &[project::Change],
    ) -> Option<workspace::ChangeName> {
        self.changes_name(cx, others, changes)
    }

    fn numbers_set(
        &self,
        before: &ProjectView,
        after: &ProjectView,
        data: DataId,
    ) -> Option<workspace::NumbersSet> {
        crate::numbers_set::numbers_set(before, after, data)
    }

    fn reads_only(&self, message: &Message) -> bool {
        Self::reads(message)
    }

    fn close_menu(&mut self) -> bool {
        self.menu.take().is_some()
            || self.analysis.close_section_menu()
            || self.views.close_menu()
            || self.views.cancel_rename()
    }

    fn asks(&self) -> bool {
        self.confirms_delete()
    }

    fn notice_end(&mut self) -> Option<&mut iced::time::Instant> {
        (self.sketch_notice.as_mut().map(|notice| &mut notice.until)).or_else(|| {
            self.failed_step
                .as_mut()
                .map(crate::failed_step::FailedStep::until)
        })
    }

    fn side_panels_hidden(&mut self) {
        self.forget_hovered_rows();
        if self.rows.more() {
            self.blur_tree();
        }
    }

    fn enter(&mut self, cx: &mut Cx<'_>) {
        if self.restore_pending {
            Self::restore_hidden(cx);
        }
        if Self::draft(&cx.read()).is_some_and(|d| d.preview) {
            Self::arm_preview_guard(cx);
        }
        self.enter_parameters(cx);
        // The part's own tab and editing it in place show one draft: a dialog the other view
        // changed takes its numbers, expressions and picks from the draft again.
        let left = self.left_draft.take();
        if left.is_some_and(|left| Self::draft(&cx.read()).is_some_and(|d| d.item != left)) {
            self.show_draft_dialog(cx);
        }
    }

    fn point_changed(&mut self, cx: &mut Cx<'_>) {
        Self::restore_hidden(cx);
        // A selection the point doesn't have would take an Esc unseen.
        self.recheck_picks = true;
        let read = cx.read();
        let part = Self::persistent(&read);
        self.rows.keep(part.steps());
        self.params
            .selected
            .take_if(|name| part.parameters().iter().all(|row| row.name != *name));
    }

    fn select_object(&mut self, cx: &mut Cx<'_>, object: Option<&serde_json::Value>) -> bool {
        self.select_named(&cx.read(), object)
    }

    fn leave(&mut self, cx: &mut Cx<'_>) {
        // A tab closes after its document went, with nothing left to read or save.
        if cx.view.module_of(cx.data).is_none() {
            cx.shared.preview_guards.disarm(cx.path, cx.data);
            return;
        }
        self.forget_hovered_rows();
        self.end_typing(cx);
        self.left_draft = Self::draft(&cx.read()).map(|d| d.item.clone());
        self.leave_parameters(cx);
        Self::disarm_preview_guard(cx);
        Self::hover_named(&cx.read(), None);
        // In place the camera belongs to the assembly, which keeps its own.
        if cx.in_place.is_none() {
            Self::save_view(cx);
        }
        cx.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::release_pointer);
    }

    fn close(&mut self, cx: &mut Cx<'_>) {
        // The data of a tab can be gone, in another session or with its document.
        if cx.view.module_of(cx.data).is_some() {
            self.keep_material(cx);
        }
    }

    fn has_draft(view: &ProjectView, data: DataId) -> bool {
        view.open_data_by_id::<ModelingModule>(data)
            .is_some_and(|data| data.session_data.draft.is_some())
    }

    fn kept_draft(view: &ProjectView, data: DataId) -> Result<Option<String>, serde_json::Error> {
        view.open_data_by_id::<ModelingModule>(data)
            .and_then(|part| {
                let outer = model_cache::outer_parameters(view, data);
                let scope = part.persistent.parameters().scoped(&outer);
                let mut kept = KeptDraft::for_recovery(&part)?.with_parameters(&scope);
                // The document may have other units once the draft comes back.
                let units = numbers::units_of(view, data, part.persistent);
                kept.retype(|text, unit| Expression::new(text, units).with_units(unit, &scope));
                Some(kept)
            })
            .map(|kept| storage::sorted_json::to_string(&kept))
            .transpose()
    }

    fn restore_draft(
        view: &ProjectView,
        data: DataId,
        draft: serde_json::Value,
        held: bool,
        cb: &mut ChangeBuilder,
    ) -> Result<(), RestoreError> {
        let mut kept: KeptDraft = serde_json::from_value(draft)?;
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .ok_or(RestoreError::Gone)?;
        let outer = model_cache::outer_parameters(view, data);
        let units = numbers::units_of(view, data, part.persistent);
        kept.retype(|text, unit| {
            without_suffix(text, units.suffix(unit)).unwrap_or_else(|| text.to_owned())
        });
        let (was, now) = (
            &kept.parameters,
            part.persistent.parameters().scoped(&outer),
        );
        // Before the draft is put on the step as it is now, which reads the new names already.
        for (from, to) in workspace_kit::parameters::recovered_replacements(was, &now) {
            replace_parameter(&mut kept.draft, &from, &to);
            replace_in_sketch_dialogs(
                kept.pattern.as_mut(),
                kept.fillet.as_mut(),
                kept.transform.as_mut(),
                &from,
                &to,
            );
        }
        kept.reopen(&part, held, cb);
        Ok(())
    }

    fn shared_draft(view: &ProjectView, data: DataId) -> Option<serde_json::Value> {
        let part = view.open_data_by_id::<ModelingModule>(data)?;
        let draft = part.session_data.draft.as_ref();
        let draft = draft.filter(|draft| draft.preview)?;
        serde_json::to_value(shared_data::OthersDraft::from(draft)).ok()
    }

    fn read_draft(draft: &serde_json::Value) -> Option<workspace::ReadDraft> {
        let draft = <shared_data::OthersDraft as serde::Deserialize>::deserialize(draft).ok()?;
        Some(std::sync::Arc::new(draft))
    }

    fn show_drafts(
        view: &ProjectView,
        data: DataId,
        drafts: &[workspace::OthersDraft],
        cb: &mut ChangeBuilder,
    ) -> Vec<(uuid::Uuid, String)> {
        let Some(part) = view.open_data_by_id::<ModelingModule>(data) else {
            return Vec::new();
        };
        let mut shown = std::collections::BTreeMap::new();
        let mut names = Vec::new();
        for one in drafts {
            let draft = one.draft.downcast_ref::<shared_data::OthersDraft>();
            let Some(draft) = draft.filter(|draft| draft.fits(part.persistent.steps())) else {
                continue;
            };
            let does = if draft.is_new() { "Adding" } else { "Editing" };
            names.push((one.id, format!("{does} {}", draft.step().name)));
            if !one.hidden {
                shown.insert(one.id, draft.clone());
            }
        }
        if part.shared_data.drafts != shown {
            part.apply_shared(shared_data::SharedChange::ShowDrafts(shown), cb);
        }
        names
    }

    #[cfg(debug_driver)]
    fn debug_message(
        &mut self,
        cx: &mut Cx<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<Message>> {
        self.run_debug_message(cx, name, arg)
    }

    #[cfg(debug_driver)]
    fn debug_dump(&self, cx: &ViewCx<'_>, command: &str) -> Vec<String> {
        self.debug_lines(cx, command)
    }
}
