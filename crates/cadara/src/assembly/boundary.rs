//! The Assembly workspace behind the shell's `Workspace` boundary.

use crate::assembly::{AssemblyWorkspace, Cx, Shared, ViewCx};
use assembly_module::AssemblyModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{ChangeBuilder, DataId, ProjectView};
use std::sync::Arc;
use workspace::{Embedding, History, Panels, RestoreError, Workspace};

/// Tip of the empty state's actions until they work.
const NOT_YET: &str = "Not available yet";

#[derive(Debug, Clone)]
pub enum Message {
    /// A frame was drawn while the camera turns.
    Poll,
}

impl Workspace for AssemblyWorkspace {
    type Message = Message;
    type Shared = Shared;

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

    fn toolbar(&self, _cx: &ViewCx<'_>) -> Vec<icara::ToolGroup<Message>> {
        Vec::new()
    }

    fn history(&self, _cx: &ViewCx<'_>) -> History<Message> {
        History {
            label: "Document",
            can_undo: true,
            can_redo: true,
            undo_tip: None,
            redo_tip: None,
            export: None,
        }
    }

    fn panels<'a>(&'a self, cx: &ViewCx<'a>) -> Panels<'a, Message> {
        let empty = cx
            .view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .is_none_or(|data| data.persistent.instances().is_empty());
        let pill = |label| icara::tooltip(icara::pill_button(label, None), NOT_YET);
        Panels {
            annotations: Vec::new(),
            empty_state: empty.then(|| {
                icara::empty_state_with(
                    "Start with a new part, or insert one from this project",
                    [pill("New part"), pill("Insert")],
                )
            }),
            side: Vec::new(),
            overlays: Vec::new(),
            title_menu: Vec::new(),
        }
    }

    fn update(&mut self, _cx: &mut Cx<'_>, message: Message) -> iced::Task<Message> {
        match message {
            Message::Poll => iced::Task::none(),
        }
    }

    fn refresh(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        cx.viewport.update(cx.view.clone());
        self.cache.retain(cx.view);
        crate::view_frame::sync_free_frame(cx.viewport, crate::view_frame::COLUMN_INSETS);
        iced::Task::none()
    }

    fn shortcut(
        &self,
        _cx: &ViewCx<'_>,
        _key: &iced::keyboard::Key,
        _modifiers: iced::keyboard::Modifiers,
    ) -> Option<Message> {
        None
    }

    fn subscription(&self, cx: &ViewCx<'_>) -> iced::Subscription<Message> {
        if cx.shown && crate::view_frame::animating(cx.viewport) {
            iced::window::frames().map(|_| Message::Poll)
        } else {
            iced::Subscription::none()
        }
    }

    fn undo(&mut self, cx: &mut Cx<'_>, redo: bool) {
        cx.step_history(redo);
    }

    fn escape(&mut self, _cx: &mut Cx<'_>) {}

    fn enter(&mut self, _cx: &mut Cx<'_>) {}

    fn leave(&mut self, cx: &mut Cx<'_>) {
        cx.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::release_pointer);
    }

    fn unfinished(&self, _cx: &ViewCx<'_>) -> Option<String> {
        None
    }

    fn discard(&mut self, _cx: &mut Cx<'_>) {}

    fn has_draft(_view: &ProjectView, _data: DataId) -> bool {
        false
    }

    fn kept_draft(
        _view: &ProjectView,
        _data: DataId,
    ) -> Result<Option<serde_json::Value>, serde_json::Error> {
        Ok(None)
    }

    fn restore_draft(
        _view: &ProjectView,
        _data: DataId,
        _draft: serde_json::Value,
        _held: bool,
        _cb: &mut ChangeBuilder,
    ) -> Result<(), RestoreError> {
        Ok(())
    }
}
