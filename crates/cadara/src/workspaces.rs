//! The workspaces a tab can show, and what the shell lends them for each call.

use crate::part::{self, PartSession, PartWorkspace};
use crate::{home, App, Message};
use modeling_module::ModelingModule;
use project::{DataId, DocumentId, ModuleId, ProjectView};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use workspace::{Context, Embedding, History, Panels, Request, ViewContext, Workspace};

/// The workspace of one tab, chosen by the module of its data.
pub enum WorkspaceState {
    Part(PartWorkspace),
}

#[derive(Debug, Clone)]
pub enum WorkspaceMessage {
    Part(part::Message),
}

/// What the shell lends the workspace of the tab on screen while it handles a message.
pub struct Lend<'a> {
    pub path: &'a Path,
    pub document: DocumentId,
    pub data: DataId,
    pub project: &'a mut project::Project,
    pub view: &'a mut Arc<ProjectView>,
    pub reg: &'a project::ModuleRegistry,
    pub viewport: &'a mut viewport::Viewport,
    pub part: &'a mut PartSession,
    pub thumbnails: &'a HashMap<DocumentId, iced::widget::image::Handle>,
    pub loading: bool,
    pub shown: bool,
    pub requests: &'a mut Vec<Request>,
}

impl Lend<'_> {
    const fn part(&mut self) -> Context<'_, PartSession> {
        Context {
            path: self.path,
            document: self.document,
            data: self.data,
            project: self.project,
            view: self.view,
            reg: self.reg,
            viewport: self.viewport,
            shared: self.part,
            thumbnails: self.thumbnails,
            loading: self.loading,
            shown: self.shown,
            requests: self.requests,
        }
    }
}

/// What the shell lends the workspace of the tab on screen while it is drawn.
#[derive(Clone, Copy)]
pub struct Show<'a> {
    pub path: &'a Path,
    pub document: DocumentId,
    pub data: DataId,
    pub project: &'a project::Project,
    pub view: &'a Arc<ProjectView>,
    pub reg: &'a project::ModuleRegistry,
    pub viewport: &'a viewport::Viewport,
    pub part: &'a PartSession,
    pub thumbnails: &'a HashMap<DocumentId, iced::widget::image::Handle>,
    pub loading: bool,
    pub shown: bool,
}

impl<'a> Show<'a> {
    const fn part(self) -> ViewContext<'a, PartSession> {
        ViewContext {
            path: self.path,
            document: self.document,
            data: self.data,
            project: self.project,
            view: self.view,
            reg: self.reg,
            viewport: self.viewport,
            shared: self.part,
            thumbnails: self.thumbnails,
            loading: self.loading,
            shown: self.shown,
        }
    }
}

impl WorkspaceState {
    /// The workspace for `data` of `view`, `None` for data no workspace edits.
    pub fn new(
        view: &ProjectView,
        cache: &Arc<model_cache::ModelCache>,
        data: DataId,
    ) -> Option<Self> {
        view.open_data_by_id::<ModelingModule>(data)?;
        Some(Self::Part(PartWorkspace::new(data, Arc::clone(cache))))
    }

    pub fn viewport_plugins(&self, embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin> {
        match self {
            Self::Part(part) => Workspace::viewport_plugins(part, embedding),
        }
    }

    pub fn toolbar(&self, show: Show<'_>) -> Vec<icara::ToolGroup<WorkspaceMessage>> {
        match self {
            Self::Part(part) => Workspace::toolbar(part, &show.part())
                .into_iter()
                .map(|group| group.map(WorkspaceMessage::Part))
                .collect(),
        }
    }

    pub fn history(&self, show: Show<'_>) -> History<WorkspaceMessage> {
        match self {
            Self::Part(part) => Workspace::history(part, &show.part()).map(WorkspaceMessage::Part),
        }
    }

    pub fn panels<'a>(&'a self, show: Show<'a>) -> Panels<'a, WorkspaceMessage> {
        match self {
            Self::Part(part) => {
                let panels = Workspace::panels(part, &show.part());
                let map =
                    |element: iced::Element<'a, part::Message>| element.map(WorkspaceMessage::Part);
                Panels {
                    annotations: panels.annotations.into_iter().map(map).collect(),
                    empty_state: panels.empty_state.map(map),
                    side: panels.side.into_iter().map(map).collect(),
                    overlays: panels.overlays.into_iter().map(map).collect(),
                    title_menu: panels
                        .title_menu
                        .into_iter()
                        .map(|item| item.map(&WorkspaceMessage::Part))
                        .collect(),
                }
            }
        }
    }

    pub fn update(
        &mut self,
        mut lend: Lend<'_>,
        message: WorkspaceMessage,
    ) -> iced::Task<WorkspaceMessage> {
        let WorkspaceMessage::Part(message) = message;
        match self {
            Self::Part(part) => {
                Workspace::update(part, &mut lend.part(), message).map(WorkspaceMessage::Part)
            }
        }
    }

    pub fn refresh(&mut self, mut lend: Lend<'_>) -> iced::Task<WorkspaceMessage> {
        match self {
            Self::Part(part) => {
                Workspace::refresh(part, &mut lend.part()).map(WorkspaceMessage::Part)
            }
        }
    }

    pub fn shortcut(
        &self,
        show: Show<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<WorkspaceMessage> {
        match self {
            Self::Part(part) => {
                Workspace::shortcut(part, &show.part(), key, modifiers).map(WorkspaceMessage::Part)
            }
        }
    }

    pub fn subscription(&self, show: Show<'_>) -> iced::Subscription<WorkspaceMessage> {
        match self {
            Self::Part(part) => {
                Workspace::subscription(part, &show.part()).map(WorkspaceMessage::Part)
            }
        }
    }

    pub fn undo(&mut self, mut lend: Lend<'_>, redo: bool) {
        match self {
            Self::Part(part) => Workspace::undo(part, &mut lend.part(), redo),
        }
    }

    pub fn escape(&mut self, mut lend: Lend<'_>) {
        match self {
            Self::Part(part) => Workspace::escape(part, &mut lend.part()),
        }
    }

    pub fn enter(&mut self, mut lend: Lend<'_>) {
        match self {
            Self::Part(part) => Workspace::enter(part, &mut lend.part()),
        }
    }

    pub fn leave(&mut self, mut lend: Lend<'_>) {
        match self {
            Self::Part(part) => Workspace::leave(part, &mut lend.part()),
        }
    }

    pub fn unfinished(&self, show: Show<'_>) -> Option<String> {
        match self {
            Self::Part(part) => Workspace::unfinished(part, &show.part()),
        }
    }

    pub fn discard(&mut self, mut lend: Lend<'_>) {
        match self {
            Self::Part(part) => Workspace::discard(part, &mut lend.part()),
        }
    }

    /// Whether `data` has an open draft the recovery file keeps, read without an open tab.
    pub fn has_draft(module: ModuleId, view: &ProjectView, data: DataId) -> bool {
        module == ModuleId::from_module::<ModelingModule>() && PartWorkspace::has_draft(view, data)
    }

    /// The open draft of `data` for the recovery file, read without an open tab.
    ///
    /// # Errors
    /// Returns the [`serde_json::Error`] of a draft that fails to serialize.
    pub fn kept_draft(
        module: ModuleId,
        view: &ProjectView,
        data: DataId,
    ) -> Result<Option<serde_json::Value>, serde_json::Error> {
        if module == ModuleId::from_module::<ModelingModule>() {
            PartWorkspace::kept_draft(view, data)
        } else {
            Ok(None)
        }
    }

    /// Reopens a draft that [`WorkspaceState::kept_draft`] kept.
    ///
    /// # Errors
    /// Returns [`workspace::RestoreError`] when `data` is gone, its module has
    /// no workspace, or `draft` does not decode.
    pub fn restore_draft(
        module: ModuleId,
        view: &ProjectView,
        data: DataId,
        draft: serde_json::Value,
        held: bool,
        cb: &mut project::ChangeBuilder,
    ) -> Result<(), workspace::RestoreError> {
        if module == ModuleId::from_module::<ModelingModule>() {
            PartWorkspace::restore_draft(view, data, draft, held, cb)
        } else {
            Err(workspace::RestoreError::Gone)
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn debug_message(
        &mut self,
        mut lend: Lend<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<WorkspaceMessage>> {
        match self {
            Self::Part(part) => Workspace::debug_message(part, &mut lend.part(), name, arg)
                .map(|task| task.map(WorkspaceMessage::Part)),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn debug_dump(&self, show: Show<'_>, command: &str) -> Vec<String> {
        match self {
            Self::Part(part) => Workspace::debug_dump(part, &show.part(), command),
        }
    }
}

/// Pointer events of the workspaces, for events the debug driver replays.
#[cfg(not(target_arch = "wasm32"))]
pub fn event(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    part::event(event, status).map(|m| Message::Workspace(WorkspaceMessage::Part(m)))
}

impl App {
    /// Runs `call` on the workspace of the tab on screen, then handles its requests, `None` while no tab is open.
    pub(crate) fn with_workspace<R>(
        &mut self,
        call: impl FnOnce(&mut WorkspaceState, Lend<'_>) -> R,
    ) -> Option<R> {
        let index = self.active_doc?;
        let mut requests = Vec::new();
        let result = {
            let tab = &mut self.tabs[index];
            let lend = Lend {
                path: &tab.path,
                document: tab.document,
                data: tab.data,
                project: &mut self.project,
                view: &mut self.project_view,
                reg: &self.reg,
                viewport: &mut tab.viewport,
                part: &mut self.part_session,
                thumbnails: self.thumbnails.handles(),
                loading: !self.loading_attachments.is_empty(),
                shown: self.active_tab == home::ActiveTab::Document,
                requests: &mut requests,
            };
            call(&mut tab.workspace, lend)
        };
        for request in requests {
            self.handle_request(request);
        }
        Some(result)
    }

    /// The workspace of the tab on screen with what the shell lends it to draw, `None` while no tab is open.
    pub(crate) fn shown_workspace(&self) -> Option<(&WorkspaceState, Show<'_>)> {
        self.tab_workspace(self.active_doc?)
    }

    /// The workspace of the tab at `index` with what the shell lends it to draw.
    pub(crate) fn tab_workspace(&self, index: usize) -> Option<(&WorkspaceState, Show<'_>)> {
        let tab = self.tabs.get(index)?;
        let (project, view) = self.project_of(&tab.path)?;
        let show = Show {
            path: &tab.path,
            document: tab.document,
            data: tab.data,
            project,
            view,
            reg: &self.reg,
            viewport: &tab.viewport,
            part: &self.part_session,
            thumbnails: self.thumbnails.handles(),
            loading: !self.loading_attachments.is_empty(),
            shown: self.active_doc == Some(index) && self.active_tab == home::ActiveTab::Document,
        };
        Some((&tab.workspace, show))
    }

    /// Routes a workspace message to the workspace of the tab on screen.
    pub(crate) fn update_workspace(&mut self, message: WorkspaceMessage) -> iced::Task<Message> {
        self.with_workspace(|workspace, lend| workspace.update(lend, message))
            .map_or_else(iced::Task::none, |task| task.map(Message::Workspace))
    }

    fn handle_request(&mut self, request: Request) {
        match request {
            Request::OpenTab { document, data } => {
                if let Some(path) = self.project_path().map(Path::to_path_buf) {
                    self.open_data(&path, document, data);
                }
            }
            Request::FileError(error) => self.report_file_error(error),
            Request::Thumbnails => {
                if let Some(path) = self.project_path().map(Path::to_path_buf) {
                    self.refresh_missing_thumbnails_in(&path);
                }
            }
        }
    }
}
