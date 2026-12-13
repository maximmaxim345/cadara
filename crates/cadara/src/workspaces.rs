//! The workspaces a tab can show, and what the shell lends them for each call.

use crate::assembly::{self, AssemblyWorkspace};
use crate::part::{self, PartSession, PartWorkspace};
use crate::project_io::ErrorOn;
use crate::{home, App, Message};
use assembly_module::AssemblyModule;
use modeling_module::ModelingModule;
use project::{DataId, DocumentId, ModuleId, ProjectView};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use workspace::{Context, Embedding, History, Panels, Request, ViewContext, Workspace};

/// What a document is, set by the module of its primary data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Part,
    Assembly,
}

impl Kind {
    /// The kind of data of `module`, `None` for modules no workspace edits.
    pub fn of(module: ModuleId) -> Option<Self> {
        if module == ModuleId::from_module::<ModelingModule>() {
            Some(Self::Part)
        } else if module == ModuleId::from_module::<AssemblyModule>() {
            Some(Self::Assembly)
        } else {
            None
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Part => "Part",
            Self::Assembly => "Assembly",
        }
    }

    pub const fn icon(self) -> icara::Icon {
        match self {
            Self::Part => icara::Icon::Part,
            Self::Assembly => icara::Icon::Assembly,
        }
    }

    /// What a preview of a document of `kind` shows while it has no thumbnail.
    pub fn placeholder(kind: Option<Self>) -> icara::Icon {
        kind.map_or(icara::Icon::Part, Self::icon)
    }
}

/// The workspace of one tab, chosen by the module of its data.
#[expect(
    clippy::large_enum_variant,
    reason = "one per open tab, created when the tab opens"
)]
pub enum WorkspaceState {
    Part(PartWorkspace),
    Assembly(AssemblyWorkspace),
}

#[derive(Debug, Clone)]
pub enum WorkspaceMessage {
    Part(part::Message),
    Assembly(assembly::Message),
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
    pub assembly: &'a mut assembly::Shared,
    pub thumbnails: &'a HashMap<DataId, iced::widget::image::Handle>,
    pub loading: bool,
    pub shown: bool,
    pub layout: workspace::Layout,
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
            layout: self.layout,
            requests: self.requests,
        }
    }

    const fn assembly(&mut self) -> Context<'_, assembly::Shared> {
        Context {
            path: self.path,
            document: self.document,
            data: self.data,
            project: self.project,
            view: self.view,
            reg: self.reg,
            viewport: self.viewport,
            shared: self.assembly,
            thumbnails: self.thumbnails,
            loading: self.loading,
            shown: self.shown,
            layout: self.layout,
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
    pub assembly: &'a assembly::Shared,
    pub thumbnails: &'a HashMap<DataId, iced::widget::image::Handle>,
    pub loading: bool,
    pub shown: bool,
    pub layout: workspace::Layout,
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
            layout: self.layout,
        }
    }

    const fn assembly(self) -> ViewContext<'a, assembly::Shared> {
        ViewContext {
            path: self.path,
            document: self.document,
            data: self.data,
            project: self.project,
            view: self.view,
            reg: self.reg,
            viewport: self.viewport,
            shared: self.assembly,
            thumbnails: self.thumbnails,
            loading: self.loading,
            shown: self.shown,
            layout: self.layout,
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
        let cache = Arc::clone(cache);
        Some(match Kind::of(view.module_of(data)?)? {
            Kind::Part => Self::Part(PartWorkspace::new(data, cache)),
            Kind::Assembly => Self::Assembly(AssemblyWorkspace::new(data, cache)),
        })
    }

    /// A viewport of `view` drawing with this workspace's plugins.
    pub fn viewport(&self, view: &Arc<ProjectView>) -> viewport::Viewport {
        let mut viewport = viewport::Viewport::new(Arc::clone(view));
        for plugin in self.viewport_plugins(&Embedding::default()) {
            viewport
                .pipeline
                .add_dynamic_plugin(plugin)
                .expect("a fresh pipeline accepts the plugins of one workspace");
        }
        viewport
    }

    pub fn viewport_plugins(&self, embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin> {
        match self {
            Self::Part(part) => Workspace::viewport_plugins(part, embedding),
            Self::Assembly(assembly) => Workspace::viewport_plugins(assembly, embedding),
        }
    }

    pub fn toolbar(&self, show: Show<'_>) -> Vec<icara::ToolGroup<WorkspaceMessage>> {
        match self {
            Self::Part(part) => Workspace::toolbar(part, &show.part())
                .into_iter()
                .map(|group| group.map(WorkspaceMessage::Part))
                .collect(),
            Self::Assembly(assembly) => Workspace::toolbar(assembly, &show.assembly())
                .into_iter()
                .map(|group| group.map(WorkspaceMessage::Assembly))
                .collect(),
        }
    }

    pub fn history(&self, show: Show<'_>) -> History<WorkspaceMessage> {
        match self {
            Self::Part(part) => Workspace::history(part, &show.part()).map(WorkspaceMessage::Part),
            Self::Assembly(assembly) => {
                Workspace::history(assembly, &show.assembly()).map(WorkspaceMessage::Assembly)
            }
        }
    }

    pub fn panels<'a>(&'a self, show: Show<'a>) -> Panels<'a, WorkspaceMessage> {
        match self {
            Self::Part(part) => map_panels(
                Workspace::panels(part, &show.part()),
                WorkspaceMessage::Part,
            ),
            Self::Assembly(assembly) => map_panels(
                Workspace::panels(assembly, &show.assembly()),
                WorkspaceMessage::Assembly,
            ),
        }
    }

    pub fn update(
        &mut self,
        mut lend: Lend<'_>,
        message: WorkspaceMessage,
    ) -> iced::Task<WorkspaceMessage> {
        match (&mut *self, message) {
            (Self::Part(part), WorkspaceMessage::Part(message)) => {
                Workspace::update(part, &mut lend.part(), message).map(WorkspaceMessage::Part)
            }
            (Self::Assembly(assembly), WorkspaceMessage::Assembly(message)) => {
                Workspace::update(assembly, &mut lend.assembly(), message)
                    .map(WorkspaceMessage::Assembly)
            }
            _ => iced::Task::none(),
        }
    }

    pub fn refresh(&mut self, mut lend: Lend<'_>) -> iced::Task<WorkspaceMessage> {
        match self {
            Self::Part(part) => {
                Workspace::refresh(part, &mut lend.part()).map(WorkspaceMessage::Part)
            }
            Self::Assembly(assembly) => {
                Workspace::refresh(assembly, &mut lend.assembly()).map(WorkspaceMessage::Assembly)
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
            Self::Assembly(assembly) => {
                Workspace::shortcut(assembly, &show.assembly(), key, modifiers)
                    .map(WorkspaceMessage::Assembly)
            }
        }
    }

    pub fn subscription(&self, show: Show<'_>) -> iced::Subscription<WorkspaceMessage> {
        match self {
            Self::Part(part) => {
                Workspace::subscription(part, &show.part()).map(WorkspaceMessage::Part)
            }
            Self::Assembly(assembly) => {
                Workspace::subscription(assembly, &show.assembly()).map(WorkspaceMessage::Assembly)
            }
        }
    }

    pub fn undo(&mut self, mut lend: Lend<'_>, redo: bool) -> Option<String> {
        match self {
            Self::Part(part) => Workspace::undo(part, &mut lend.part(), redo),
            Self::Assembly(assembly) => Workspace::undo(assembly, &mut lend.assembly(), redo),
        }
    }

    pub fn escape(&mut self, mut lend: Lend<'_>) {
        match self {
            Self::Part(part) => Workspace::escape(part, &mut lend.part()),
            Self::Assembly(assembly) => Workspace::escape(assembly, &mut lend.assembly()),
        }
    }

    pub fn close_menu(&mut self) -> bool {
        match self {
            Self::Part(part) => Workspace::close_menu(part),
            Self::Assembly(assembly) => Workspace::close_menu(assembly),
        }
    }

    pub fn enter(&mut self, mut lend: Lend<'_>) {
        match self {
            Self::Part(part) => Workspace::enter(part, &mut lend.part()),
            Self::Assembly(assembly) => Workspace::enter(assembly, &mut lend.assembly()),
        }
    }

    pub fn leave(&mut self, mut lend: Lend<'_>) {
        match self {
            Self::Part(part) => Workspace::leave(part, &mut lend.part()),
            Self::Assembly(assembly) => Workspace::leave(assembly, &mut lend.assembly()),
        }
    }

    pub fn unfinished(&self, show: Show<'_>) -> Option<String> {
        match self {
            Self::Part(part) => Workspace::unfinished(part, &show.part()),
            Self::Assembly(assembly) => Workspace::unfinished(assembly, &show.assembly()),
        }
    }

    pub fn discard(&mut self, mut lend: Lend<'_>) {
        match self {
            Self::Part(part) => Workspace::discard(part, &mut lend.part()),
            Self::Assembly(assembly) => Workspace::discard(assembly, &mut lend.assembly()),
        }
    }

    /// Whether `data` has an open draft the recovery file keeps, read without an open tab.
    pub fn has_draft(module: ModuleId, view: &ProjectView, data: DataId) -> bool {
        match Kind::of(module) {
            Some(Kind::Part) => PartWorkspace::has_draft(view, data),
            Some(Kind::Assembly) => AssemblyWorkspace::has_draft(view, data),
            None => false,
        }
    }

    /// Whether `data` of `view` has an open draft the recovery file keeps.
    pub fn data_has_draft(view: &ProjectView, data: DataId) -> bool {
        view.module_of(data)
            .is_some_and(|module| Self::has_draft(module, view, data))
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
        match Kind::of(module) {
            Some(Kind::Part) => PartWorkspace::kept_draft(view, data),
            Some(Kind::Assembly) => AssemblyWorkspace::kept_draft(view, data),
            None => Ok(None),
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
        match Kind::of(module) {
            Some(Kind::Part) => PartWorkspace::restore_draft(view, data, draft, held, cb),
            Some(Kind::Assembly) => AssemblyWorkspace::restore_draft(view, data, draft, held, cb),
            None => Err(workspace::RestoreError::Gone),
        }
    }

    #[cfg(debug_driver)]
    pub fn debug_message(
        &mut self,
        mut lend: Lend<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<WorkspaceMessage>> {
        match self {
            Self::Part(part) => Workspace::debug_message(part, &mut lend.part(), name, arg)
                .map(|task| task.map(WorkspaceMessage::Part)),
            Self::Assembly(assembly) => {
                Workspace::debug_message(assembly, &mut lend.assembly(), name, arg)
                    .map(|task| task.map(WorkspaceMessage::Assembly))
            }
        }
    }

    #[cfg(debug_driver)]
    pub fn debug_dump(&self, show: Show<'_>, command: &str) -> Vec<String> {
        match self {
            Self::Part(part) => Workspace::debug_dump(part, &show.part(), command),
            Self::Assembly(assembly) => Workspace::debug_dump(assembly, &show.assembly(), command),
        }
    }
}

/// `panels` of a workspace sending `wrap` of its messages.
fn map_panels<'a, M: 'a>(
    panels: Panels<'a, M>,
    wrap: fn(M) -> WorkspaceMessage,
) -> Panels<'a, WorkspaceMessage> {
    let map = |element: iced::Element<'a, M>| element.map(wrap);
    Panels {
        annotations: panels.annotations.into_iter().map(map).collect(),
        empty_state: panels.empty_state.map(map),
        side: panels.side.into_iter().map(map).collect(),
        side_folded: panels.side_folded.map(map),
        view_controls: panels.view_controls.map(map),
        dialog: panels.dialog.map(|dialog| dialog.map(wrap)),
        overlays: panels.overlays.into_iter().map(map).collect(),
        title_menu: panels
            .title_menu
            .into_iter()
            .map(|item| item.map(&wrap))
            .collect(),
        bar: panels.bar.map(|bar| bar.map(wrap)),
        strip: panels
            .strip
            .into_iter()
            .map(|tool| tool.map(wrap))
            .collect(),
        notice: panels.notice,
    }
}

/// Pointer events of the workspaces, for events the debug driver replays.
#[cfg(debug_driver)]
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
        let layout = self.page().layout();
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
                assembly: &mut self.assembly_shared,
                thumbnails: self.thumbnails.handles(),
                loading: !self.loading_attachments.is_empty(),
                shown: self.active_tab == home::ActiveTab::Document,
                layout,
                requests: &mut requests,
            };
            call(&mut tab.workspace, lend)
        };
        for request in requests {
            self.handle_request(request);
        }
        Some(result)
    }

    /// Whether a modal dialog on screen, like Export, lets only Undo and Redo through.
    pub(crate) fn history_only(&self) -> bool {
        self.shown_workspace().is_some_and(|(workspace, show)| {
            workspace
                .panels(show)
                .dialog
                .is_some_and(|dialog| dialog.modal)
        })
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
            assembly: &self.assembly_shared,
            thumbnails: self.thumbnails.handles(),
            loading: !self.loading_attachments.is_empty(),
            shown: self.active_doc == Some(index) && self.active_tab == home::ActiveTab::Document,
            layout: self.page().layout(),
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
            Request::FileError(error) => {
                let on = self
                    .tab()
                    .map_or(ErrorOn::Shell, |tab| ErrorOn::Tab(tab.data));
                self.report_error_on(error, on);
            }
            Request::Thumbnails => {
                if let Some(path) = self.project_path().map(Path::to_path_buf) {
                    self.refresh_missing_thumbnails_in(&path);
                }
            }
            Request::ForceTouchDensity(forced) => self.force_touch_density(forced),
            Request::Notice(text) => {
                let tab = self.tab().map(|tab| tab.data);
                if matches!(self.file_error, Some((_, _, ErrorOn::Tab(on))) if Some(on) == tab) {
                    self.file_error = None;
                }
                self.show_notice(text);
            }
            Request::ShowDialogInputs if self.sheet.collapsed => {
                self.sheet
                    .update(self.page(), crate::layout::SheetMessage::Set(false));
            }
            Request::ShowView if self.page().small() => self.panels_shown = false,
            Request::ShowDialogInputs | Request::ShowView => {}
            Request::HideDialogPopover => self.sheet.chip_open = false,
        }
    }
}
