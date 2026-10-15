//! The Part workspace behind the shell's `Workspace` boundary.

use crate::part::design_panel::StepMessage;
use crate::part::params::DraftMessage;
use crate::part::sketch_patterns::PatternMessage;
use crate::part::step_kind::StepKind;
use crate::part::{
    constraint_tool, design_panel, export, inserts, joints, numbers, parameters, params,
    parts_panel, reference_images, section, sketch, sketch_patterns, Cx, PartSession,
    PartWorkspace, ViewCx,
};
use crate::ui::recovery::{KEPT_CHECKPOINTS, PREVIEW_HELD};
use modeling_module::operation::ModelingOperation;
use modeling_module::session_data::{Draft, SessionChange};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{ChangeBuilder, DataId, ProjectView};
use std::sync::Arc;
use workspace::{Embedding, History, Panels, Read, RestoreError, Workspace};

/// Notice in the dialog of a kept draft whose edited step was deleted.
const STEP_GONE: &str =
    "The step this dialog edited was deleted since. Finish adds it again as a new step.";

/// A draft kept in the recovery file.
#[derive(serde::Serialize, serde::Deserialize)]
struct KeptDraft {
    draft: Draft,
    /// The draft's sketch was being edited in sketch mode.
    sketching: bool,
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
    Constraint(constraint_tool::ConstraintMessage),
    SketchPattern(sketch_patterns::PatternMessage),
    Panel(parts_panel::PanelMessage),
    Step(design_panel::StepMessage),
    OpenMenu(design_panel::MenuTarget, iced::Point),
    CloseMenu,
    /// The pointer entered a row of the open menu.
    HoverMenu(Option<usize>),
    /// A press outside the timeline, which takes the keys and selection from the Design panel.
    Blur,
    /// A press some widget captured.
    PointerPressed,
    Draft(params::DraftMessage),
    ReferenceImage(reference_images::ImageMessage),
    Insert(inserts::InsertMessage),
    InsertPicker(inserts::PickerMessage),
    Section(section::SectionMessage),
    Number(numbers::NumberMessage),
    /// Esc in one of the workspace's text fields.
    Escape,
    Params(parameters::ParamMessage),
    Joint(joints::JointMessage),
    /// Keeps the repaired picks of the selected step as they resolve now.
    AcceptRepair,
    DialogResized(iced::Size),
    Export(export::ExportMessage),
    /// Opens or closes the Measure panel.
    ToggleMeasure,
    FitView,
    /// Looks straight onto the active sketch's plane.
    LookAt,
    SetView(StandardView),
    ToggleProjection,
}

/// The message for a pointer press, given whether a widget captured it.
pub fn event(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => {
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
    pub(crate) fn handle(&mut self, cx: &mut Cx<'_>, message: Message) -> iced::Task<Message> {
        if let Some(task) = self.gate(cx, &message) {
            return task;
        }
        match message {
            Message::Poll => {}
            Message::HoverMenu(submenu) => self.menu_submenu = submenu,
            Message::Sketch(message) => return self.update_sketch(cx, &message),
            Message::Panel(message) => self.update_panels(cx, message),
            Message::Params(message) => return self.update_parameters(cx, message),
            Message::Number(message) => return self.update_numbers(cx, message),
            Message::Confirm => return self.confirm(cx),
            Message::DimensionKey => return self.dimension_key(cx),
            Message::Escape => {
                self.escape_key(cx);
            }
            Message::Section(message) => self.update_section(&cx.read(), message),
            Message::Constraint(message) => return self.update_constraints(cx, &message),
            Message::SketchPattern(message) => self.update_sketch_pattern(cx, message),
            Message::Step(message) => return self.update_tree(cx, &message),
            Message::OpenMenu(target, position) => self.open_menu(&cx.read(), &target, position),
            Message::CloseMenu => self.menu = None,
            Message::Blur => {
                // A press anywhere can move focus off the number field being typed into.
                self.draft_batch = None;
                self.blur_tree();
            }
            Message::PointerPressed => self.draft_batch = None,
            Message::Draft(DraftMessage::AddStep(StepKind::Image)) => {
                return self.pick_reference_image(cx);
            }
            Message::ReferenceImage(message) => self.update_reference_image(cx, &message),
            Message::Draft(message) => self.update_params(cx, &message),
            Message::InsertPicker(message) => self.update_insert_picker(cx, message),
            Message::Insert(message) => self.update_inserts(cx, &message),
            Message::Joint(message) => self.update_joints(cx, &message),
            Message::AcceptRepair => self.accept_repair(cx),
            Message::Export(message) => self.update_export(cx, message),
            Message::ToggleMeasure => self.toggle_measure(&cx.read()),
            Message::FitView => Self::fit_view(&cx.read()),
            Message::LookAt => Self::look_at(&cx.read()),
            Message::DialogResized(size) => cx.shared.dialog_height = size.height,
            Message::SetView(view) => Self::set_view(&cx.read(), view),
            Message::ToggleProjection => Self::toggle_projection(&cx.read()),
        }
        iced::Task::none()
    }

    /// The document page's layers of the part on screen.
    fn layers<'a>(&'a self, cx: &ViewCx<'a>) -> Panels<'a, Message> {
        use icara::shield;
        use iced::widget::{container, stack};
        use iced::Length::Fill;

        let dialog_padding = iced::Padding {
            top: crate::PANEL_TOP,
            left: design_panel::DIALOG_LEFT,
            right: 0.0,
            bottom: crate::COLUMN_MARGIN,
        };
        let empty =
            Self::steps(cx).is_empty() && Self::draft(cx).is_none() && self.insert_picker.is_none();
        let overlays: [Option<iced::Element<'a, Message>>; 13] = [
            Some(self.view_controls(cx)),
            self.ruler_overlay(cx),
            self.plane_tip(cx),
            Self::inference_tip(cx),
            self.param_dialog(cx).map(|dialog| {
                let dialog = iced::widget::sensor(shield(dialog))
                    .key(self.selected_step)
                    .on_show(Message::DialogResized)
                    .on_resize(Message::DialogResized);
                container(dialog).padding(dialog_padding).into()
            }),
            self.section_dialog(cx)
                .map(|dialog| container(shield(dialog)).padding(dialog_padding).into()),
            self.measure_panel(cx)
                .map(|panel| container(shield(panel)).padding(dialog_padding).into()),
            self.insert_picker(cx),
            self.menu_layer(cx),
            self.export_dialog(cx),
            self.delete_parameter_dialog(cx),
            self.delete_step_dialog(cx),
            Self::drag_label(cx),
        ];
        Panels {
            annotations: vec![
                stack(self.annotation_overlays(cx))
                    .width(Fill)
                    .height(Fill)
                    .into(),
                container(self.measure_overlay(cx)).into(),
            ],
            empty_state: empty.then(|| {
                icara::empty_state(
                    "Start with a sketch, or insert a part from this project",
                    [
                        (
                            "Sketch",
                            Message::Draft(DraftMessage::AddStep(StepKind::Sketch)),
                        ),
                        (
                            "Insert",
                            Message::Draft(DraftMessage::AddStep(StepKind::Insert)),
                        ),
                    ],
                )
            }),
            side: vec![
                self.design_panel(cx),
                self.parts_panel(cx),
                self.parameters_panel(cx),
            ],
            overlays: overlays
                .into_iter()
                .map(|layer| container(layer).into())
                .collect(),
            title_menu: Self::units_menu_items(cx),
        }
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
                embedding: *embedding,
            }
            .into(),
        )
        .expect("the modeling plugin is a viewport plugin")]
    }

    fn toolbar(&self, cx: &ViewCx<'_>) -> Vec<icara::ToolGroup<Message>> {
        self.toolbar_groups(cx)
    }

    fn history(&self, cx: &ViewCx<'_>) -> History<Message> {
        Self::history_group(cx)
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
        _cx: &ViewCx<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<Message> {
        crate::part::keys::shortcut(key, modifiers)
    }

    fn subscription(&self, cx: &ViewCx<'_>) -> iced::Subscription<Message> {
        use iced::time;
        let mut subscriptions = vec![iced::event::listen_with(|e, status, _window| {
            event(&e, status)
        })];
        if self.sketch_notice.is_some() || self.prompt_blink.is_some() {
            subscriptions.push(time::every(time::Duration::from_millis(20)).map(|_| Message::Poll));
        }
        if cx.shown && Self::animating(cx) {
            subscriptions.push(iced::window::frames().map(|_| Message::Poll));
        }
        iced::Subscription::batch(subscriptions)
    }

    fn undo(&mut self, cx: &mut Cx<'_>, redo: bool) {
        // The pattern dialog takes Undo as its Cancel, and the delete confirm waits for an answer.
        if self.sketch_pattern.is_some() {
            if !redo {
                self.update_sketch_pattern(cx, PatternMessage::Cancel);
            }
        } else if self.confirm_delete_step.is_none() {
            self.undo_redo(cx, !redo);
        }
    }

    fn escape(&mut self, cx: &mut Cx<'_>) {
        self.escape_key(cx);
    }

    fn enter(&mut self, cx: &mut Cx<'_>) {
        if self.restore_pending {
            Self::restore_hidden(cx);
        }
        if Self::draft(&cx.read()).is_some_and(|d| d.preview) {
            Self::arm_preview_guard(cx);
        }
    }

    fn leave(&mut self, cx: &mut Cx<'_>) {
        Self::disarm_preview_guard(cx);
        Self::save_view(cx);
        // A tab in the background misses the release of a drag in progress.
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.l_button_pressed = false;
                s.r_button_pressed = false;
                s.dragging = false;
                s.press_position = None;
                s.manipulator_drag = None;
                s.value_drag = None;
            });
    }

    fn unfinished(&self, cx: &ViewCx<'_>) -> Option<String> {
        let pending = self.pending_step?;
        let data = cx.view.open_data_by_id::<ModelingModule>(cx.data)?;
        let steps = data.persistent.steps();
        steps
            .iter()
            .find(|s| s.id == pending)
            .map(|s| inserts::step_title(cx.view, &cx.shared.source_bodies, steps, s))
    }

    fn discard(&mut self, cx: &mut Cx<'_>) {
        let _ = self.update_tree(cx, &StepMessage::CancelStep);
    }

    fn has_draft(view: &ProjectView, data: DataId) -> bool {
        view.open_data_by_id::<ModelingModule>(data)
            .is_some_and(|data| data.session_data.draft.is_some())
    }

    fn kept_draft(
        view: &ProjectView,
        data: DataId,
    ) -> Result<Option<serde_json::Value>, serde_json::Error> {
        let Some(data) = view.open_data_by_id::<ModelingModule>(data) else {
            return Ok(None);
        };
        let Some(mut draft) = data.session_data.draft.clone() else {
            return Ok(None);
        };
        for steps in [&mut draft.history, &mut draft.redo] {
            steps.drain(..steps.len().saturating_sub(KEPT_CHECKPOINTS));
        }
        let kept = KeptDraft {
            sketching: data.session_data.active_sketch == Some(draft.step.id),
            draft,
        };
        serde_json::to_value(kept).map(Some)
    }

    fn restore_draft(
        view: &ProjectView,
        data: DataId,
        draft: serde_json::Value,
        held: bool,
        cb: &mut ChangeBuilder,
    ) -> Result<(), RestoreError> {
        let kept: KeptDraft = serde_json::from_value(draft)?;
        let data = view
            .open_data_by_id::<ModelingModule>(data)
            .ok_or(RestoreError::Gone)?;
        let (mut draft, fits) = kept.draft.rebased(data.persistent.steps());
        draft.preview = !held;
        let sketch =
            matches!(draft.step.operation, ModelingOperation::Sketch(_)).then_some(draft.step.id);
        data.apply_session(SessionChange::OpenDraft(draft), cb);
        let notice = match (fits, held) {
            (true, false) => None,
            (false, false) => Some(STEP_GONE.to_string()),
            (true, true) => Some(PREVIEW_HELD.to_string()),
            (false, true) => Some(format!("{STEP_GONE} {PREVIEW_HELD}")),
        };
        if notice.is_some() {
            data.apply_session(SessionChange::NoteDraft(notice), cb);
        }
        if let Some(id) = sketch.filter(|_| kept.sketching && !held) {
            data.apply_session(SessionChange::EnterSketch(id), cb);
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn debug_message(
        &mut self,
        cx: &mut Cx<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<Message>> {
        self.run_debug_message(cx, name, arg)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn debug_dump(&self, cx: &ViewCx<'_>, command: &str) -> Vec<String> {
        self.debug_lines(cx, command)
    }
}
