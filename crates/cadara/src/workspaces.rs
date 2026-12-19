//! The kinds of document the app opens, each registered once with its
//! workspace, and what the shell lends a workspace for each call.

use crate::assembly::AssemblyWorkspace;
use crate::part::PartWorkspace;
use crate::project_io::ErrorOn;
use crate::ui::library::LibraryState;
use crate::ui::recovery::PreviewGuards;
use crate::{home, App, Message};
use project::{ChangeBuilder, DataId, DocumentId, ModuleId, ProjectView};
use std::any::Any;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use workspace::{
    Context, Embedding, History, Panels, Request, RestoreError, ViewContext, Workspace,
};

/// The Part workspace, modeling one design.
pub const PART: Kind = Kind::of_workspace::<PartWorkspace>();
/// The Assembly workspace, placing and joining parts.
pub const ASSEMBLY: Kind = Kind::of_workspace::<AssemblyWorkspace>();

/// Every kind of document the app opens, in the order its New menus list them.
const APP_KINDS: &[Kind] = &[PART, ASSEMBLY];

/// The kinds of document the app opens.
#[must_use]
pub const fn kinds() -> Kinds {
    Kinds::new(APP_KINDS)
}

/// The app's kind of data of `module`, `None` for modules no workspace edits.
#[must_use]
pub fn kind_of(module: ModuleId) -> Option<Kind> {
    kinds().of(module)
}

/// A workspace the shell opens for the data of one module, in a tab of a document of its kind.
pub trait KindWorkspace: Workspace<Shared: Any> + Sized + 'static {
    /// The module of the data the workspace edits, whose documents are of its kind.
    type Module: module::Module;
    /// The name of the kind, like `Part`.
    const LABEL: &'static str;
    /// What the New menu says a document of the kind is.
    const DETAIL: &'static str;
    const ICON: icara::Icon;

    /// The workspace of a new tab of `data`.
    fn open(data: DataId, cache: Arc<model_cache::ModelCache>) -> Self;

    /// What the tabs of the kind share, made once when the app starts with the app's `kinds`.
    fn shared(kinds: &Kinds, library: &LibraryState, guards: &PreviewGuards) -> Self::Shared;
}

/// What a document is, set by the module of its primary data, with everything the shell needs of it.
#[derive(Clone, Copy)]
pub struct Kind {
    module: fn() -> ModuleId,
    label: &'static str,
    detail: &'static str,
    icon: icara::Icon,
    create: fn(&ProjectView, &mut ChangeBuilder, project::Path) -> (DocumentId, DataId),
    shared: fn(&Kinds, &LibraryState, &PreviewGuards) -> Box<dyn Any>,
    open: fn(DataId, Arc<model_cache::ModelCache>) -> Box<dyn Dispatch>,
    has_draft: fn(&ProjectView, DataId) -> bool,
    kept_draft: fn(&ProjectView, DataId) -> Result<Option<serde_json::Value>, serde_json::Error>,
    restore_draft: fn(
        &ProjectView,
        DataId,
        serde_json::Value,
        bool,
        &mut ChangeBuilder,
    ) -> Result<(), RestoreError>,
}

impl Kind {
    /// The kind whose documents `W` edits.
    #[must_use]
    pub const fn of_workspace<W: KindWorkspace>() -> Self {
        Self {
            module: ModuleId::from_module::<W::Module>,
            label: W::LABEL,
            detail: W::DETAIL,
            icon: W::ICON,
            create: create::<W::Module>,
            shared: shared::<W>,
            open: open::<W>,
            has_draft: W::has_draft,
            kept_draft: W::kept_draft,
            restore_draft: W::restore_draft,
        }
    }

    #[must_use]
    pub fn module(self) -> ModuleId {
        (self.module)()
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        self.label
    }

    /// What the New menu says a document of the kind is.
    #[must_use]
    pub const fn detail(self) -> &'static str {
        self.detail
    }

    #[must_use]
    pub const fn icon(self) -> icara::Icon {
        self.icon
    }

    /// What a preview of a document of `kind` shows while it has no thumbnail.
    #[must_use]
    pub fn placeholder(kind: Option<Self>) -> icara::Icon {
        kind.map_or(icara::Icon::Part, Self::icon)
    }

    /// Plans a new document of this kind at `at`, returning it and its primary data.
    pub fn create(
        self,
        view: &ProjectView,
        cb: &mut ChangeBuilder,
        at: project::Path,
    ) -> (DocumentId, DataId) {
        (self.create)(view, cb, at)
    }
}

impl PartialEq for Kind {
    fn eq(&self, other: &Self) -> bool {
        self.module() == other.module()
    }
}

impl Eq for Kind {}

impl std::fmt::Debug for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label)
    }
}

fn create<M: module::Module>(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    at: project::Path,
) -> (DocumentId, DataId) {
    let planned = view.create_document::<M>(cb, at);
    (planned.id, planned.primary)
}

fn shared<W: KindWorkspace>(
    kinds: &Kinds,
    library: &LibraryState,
    guards: &PreviewGuards,
) -> Box<dyn Any> {
    Box::new(W::shared(kinds, library, guards))
}

fn open<W: KindWorkspace>(data: DataId, cache: Arc<model_cache::ModelCache>) -> Box<dyn Dispatch> {
    Box::new(W::open(data, cache))
}

/// The kinds of document a shell opens, one per module.
#[derive(Debug, Clone, Default)]
pub struct Kinds(Cow<'static, [Kind]>);

impl Kinds {
    /// The kinds of `kinds`.
    #[must_use]
    pub const fn new(kinds: &'static [Kind]) -> Self {
        Self(Cow::Borrowed(kinds))
    }

    /// These kinds and `kind`, which replaces a kind of the same module.
    #[must_use]
    pub fn with(mut self, kind: Kind) -> Self {
        let kinds = self.0.to_mut();
        kinds.retain(|known| *known != kind);
        kinds.push(kind);
        self
    }

    /// The kind of data of `module`, `None` for modules no workspace edits.
    #[must_use]
    pub fn of(&self, module: ModuleId) -> Option<Kind> {
        self.0.iter().find(|kind| kind.module() == module).copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = Kind> + '_ {
        self.0.iter().copied()
    }

    /// The shared state of each kind, by module.
    pub(crate) fn shared(
        &self,
        library: &LibraryState,
        guards: &PreviewGuards,
    ) -> HashMap<ModuleId, Box<dyn Any>> {
        self.iter()
            .map(|kind| (kind.module(), (kind.shared)(self, library, guards)))
            .collect()
    }

    /// The workspace for `data` of `view`, `None` for data no workspace edits.
    pub fn workspace(
        &self,
        view: &ProjectView,
        cache: &Arc<model_cache::ModelCache>,
        data: DataId,
    ) -> Option<WorkspaceState> {
        let kind = self.of(view.module_of(data)?)?;
        Some(WorkspaceState {
            kind,
            workspace: (kind.open)(data, Arc::clone(cache)),
        })
    }

    /// Whether `data` has an open draft the recovery file keeps, read without an open tab.
    #[must_use]
    pub fn has_draft(&self, view: &ProjectView, data: DataId) -> bool {
        view.module_of(data)
            .and_then(|module| self.of(module))
            .is_some_and(|kind| (kind.has_draft)(view, data))
    }

    /// The open draft of `data` for the recovery file, read without an open tab.
    ///
    /// # Errors
    /// Returns the [`serde_json::Error`] of a draft that fails to serialize.
    pub fn kept_draft(
        &self,
        module: ModuleId,
        view: &ProjectView,
        data: DataId,
    ) -> Result<Option<serde_json::Value>, serde_json::Error> {
        self.of(module)
            .map_or(Ok(None), |kind| (kind.kept_draft)(view, data))
    }

    /// Reopens a draft that [`Kinds::kept_draft`] kept.
    ///
    /// # Errors
    /// Returns [`RestoreError`] when `data` is gone, its module has
    /// no workspace, or `draft` does not decode.
    pub fn restore_draft(
        &self,
        module: ModuleId,
        view: &ProjectView,
        data: DataId,
        draft: serde_json::Value,
        held: bool,
        cb: &mut ChangeBuilder,
    ) -> Result<(), RestoreError> {
        self.of(module).map_or(Err(RestoreError::Gone), |kind| {
            (kind.restore_draft)(view, data, draft, held, cb)
        })
    }
}

/// A message of the workspace of one kind, which only a workspace of that kind takes.
#[derive(Debug)]
pub struct WorkspaceMessage(Box<dyn AnyMessage>);

trait AnyMessage: std::fmt::Debug + Send {
    fn clone_box(&self) -> Box<dyn AnyMessage>;
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
    fn type_name(&self) -> &'static str;
}

impl<M: Clone + std::fmt::Debug + Send + 'static> AnyMessage for M {
    fn clone_box(&self) -> Box<dyn AnyMessage> {
        Box::new(self.clone())
    }

    fn type_name(&self) -> &'static str {
        std::any::type_name::<M>()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

impl Clone for WorkspaceMessage {
    fn clone(&self) -> Self {
        Self(self.0.clone_box())
    }
}

impl WorkspaceMessage {
    /// `message` for the workspace `W`.
    pub fn of<W: KindWorkspace>(message: W::Message) -> Self {
        Self(Box::new(message))
    }

    /// The message as an `M`, `None` when it is the message of another kind.
    fn take<M: 'static>(self) -> Option<M> {
        let sent = self.0.type_name();
        let taken = self.0.into_any().downcast().ok().map(|message| *message);
        if taken.is_none() && cfg!(debug_assertions) {
            log::debug!(
                "a workspace taking {} dropped a {sent}",
                std::any::type_name::<M>()
            );
        }
        taken
    }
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
    /// What the tabs of the workspace's kind share.
    pub shared: &'a mut dyn Any,
    pub thumbnails: &'a HashMap<DataId, iced::widget::image::Handle>,
    pub loading: bool,
    pub shown: bool,
    pub layout: workspace::Layout,
    pub requests: &'a mut Vec<Request>,
}

impl Lend<'_> {
    fn context<S: 'static>(&mut self) -> Context<'_, S> {
        Context {
            path: self.path,
            document: self.document,
            data: self.data,
            project: self.project,
            view: self.view,
            reg: self.reg,
            viewport: self.viewport,
            shared: self
                .shared
                .downcast_mut()
                .expect("the shell lends a workspace what the tabs of its kind share"),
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
    /// What the tabs of the workspace's kind share.
    pub shared: &'a dyn Any,
    pub thumbnails: &'a HashMap<DataId, iced::widget::image::Handle>,
    pub loading: bool,
    pub shown: bool,
    pub layout: workspace::Layout,
}

impl<'a> Show<'a> {
    fn context<S: 'static>(self) -> ViewContext<'a, S> {
        ViewContext {
            path: self.path,
            document: self.document,
            data: self.data,
            project: self.project,
            view: self.view,
            reg: self.reg,
            viewport: self.viewport,
            shared: self
                .shared
                .downcast_ref()
                .expect("the shell lends a workspace what the tabs of its kind share"),
            thumbnails: self.thumbnails,
            loading: self.loading,
            shown: self.shown,
            layout: self.layout,
        }
    }
}

/// The calls of [`Workspace`] with the messages and shared state of every kind alike.
trait Dispatch {
    fn viewport_plugins(&self, embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin>;
    fn toolbar(&self, show: Show<'_>) -> Vec<icara::ToolGroup<WorkspaceMessage>>;
    fn history(&self, show: Show<'_>) -> History<WorkspaceMessage>;
    fn panels<'a>(&'a self, show: Show<'a>) -> Panels<'a, WorkspaceMessage>;
    fn update(&mut self, lend: Lend<'_>, message: WorkspaceMessage)
        -> iced::Task<WorkspaceMessage>;
    fn refresh(&mut self, lend: Lend<'_>) -> iced::Task<WorkspaceMessage>;
    fn shortcut(
        &self,
        show: Show<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<WorkspaceMessage>;
    fn subscription(&self, show: Show<'_>) -> iced::Subscription<WorkspaceMessage>;
    fn undo(&mut self, lend: Lend<'_>, redo: bool) -> Option<String>;
    fn escape(&mut self, lend: Lend<'_>);
    fn close_menu(&mut self) -> bool;
    fn enter(&mut self, lend: Lend<'_>);
    fn leave(&mut self, lend: Lend<'_>);
    #[cfg(debug_driver)]
    fn debug_message(
        &mut self,
        lend: Lend<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<WorkspaceMessage>>;
    #[cfg(debug_driver)]
    fn debug_dump(&self, show: Show<'_>, command: &str) -> Vec<String>;
}

impl<W: KindWorkspace> Dispatch for W {
    fn viewport_plugins(&self, embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin> {
        Workspace::viewport_plugins(self, embedding)
    }

    fn toolbar(&self, show: Show<'_>) -> Vec<icara::ToolGroup<WorkspaceMessage>> {
        Workspace::toolbar(self, &show.context())
            .into_iter()
            .map(|group| group.map(WorkspaceMessage::of::<W>))
            .collect()
    }

    fn history(&self, show: Show<'_>) -> History<WorkspaceMessage> {
        Workspace::history(self, &show.context()).map(WorkspaceMessage::of::<W>)
    }

    fn panels<'a>(&'a self, show: Show<'a>) -> Panels<'a, WorkspaceMessage> {
        map_panels(
            Workspace::panels(self, &show.context()),
            WorkspaceMessage::of::<W>,
        )
    }

    fn update(
        &mut self,
        mut lend: Lend<'_>,
        message: WorkspaceMessage,
    ) -> iced::Task<WorkspaceMessage> {
        message.take().map_or_else(iced::Task::none, |message| {
            Workspace::update(self, &mut lend.context(), message).map(WorkspaceMessage::of::<W>)
        })
    }

    fn refresh(&mut self, mut lend: Lend<'_>) -> iced::Task<WorkspaceMessage> {
        Workspace::refresh(self, &mut lend.context()).map(WorkspaceMessage::of::<W>)
    }

    fn shortcut(
        &self,
        show: Show<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<WorkspaceMessage> {
        Workspace::shortcut(self, &show.context(), key, modifiers).map(WorkspaceMessage::of::<W>)
    }

    fn subscription(&self, show: Show<'_>) -> iced::Subscription<WorkspaceMessage> {
        Workspace::subscription(self, &show.context()).map(WorkspaceMessage::of::<W>)
    }

    fn undo(&mut self, mut lend: Lend<'_>, redo: bool) -> Option<String> {
        Workspace::undo(self, &mut lend.context(), redo)
    }

    fn escape(&mut self, mut lend: Lend<'_>) {
        Workspace::escape(self, &mut lend.context());
    }

    fn close_menu(&mut self) -> bool {
        Workspace::close_menu(self)
    }

    fn enter(&mut self, mut lend: Lend<'_>) {
        Workspace::enter(self, &mut lend.context());
    }

    fn leave(&mut self, mut lend: Lend<'_>) {
        Workspace::leave(self, &mut lend.context());
    }

    #[cfg(debug_driver)]
    fn debug_message(
        &mut self,
        mut lend: Lend<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<WorkspaceMessage>> {
        Workspace::debug_message(self, &mut lend.context(), name, arg)
            .map(|task| task.map(WorkspaceMessage::of::<W>))
    }

    #[cfg(debug_driver)]
    fn debug_dump(&self, show: Show<'_>, command: &str) -> Vec<String> {
        Workspace::debug_dump(self, &show.context(), command)
    }
}

/// The workspace of one tab, chosen by the kind of its data.
pub struct WorkspaceState {
    kind: Kind,
    workspace: Box<dyn Dispatch>,
}

impl WorkspaceState {
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// A viewport of `view` drawing with this workspace's plugins.
    ///
    /// # Panics
    /// Panics when the pipeline refuses the workspace's plugins.
    #[must_use]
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

    #[must_use]
    pub fn viewport_plugins(&self, embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin> {
        self.workspace.viewport_plugins(embedding)
    }

    #[must_use]
    pub fn toolbar(&self, show: Show<'_>) -> Vec<icara::ToolGroup<WorkspaceMessage>> {
        self.workspace.toolbar(show)
    }

    #[must_use]
    pub fn history(&self, show: Show<'_>) -> History<WorkspaceMessage> {
        self.workspace.history(show)
    }

    #[must_use]
    pub fn panels<'a>(&'a self, show: Show<'a>) -> Panels<'a, WorkspaceMessage> {
        self.workspace.panels(show)
    }

    /// Hands `message` to the workspace, which drops a message of another kind.
    pub fn update(
        &mut self,
        lend: Lend<'_>,
        message: WorkspaceMessage,
    ) -> iced::Task<WorkspaceMessage> {
        self.workspace.update(lend, message)
    }

    pub fn refresh(&mut self, lend: Lend<'_>) -> iced::Task<WorkspaceMessage> {
        self.workspace.refresh(lend)
    }

    #[must_use]
    pub fn shortcut(
        &self,
        show: Show<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<WorkspaceMessage> {
        self.workspace.shortcut(show, key, modifiers)
    }

    pub fn subscription(&self, show: Show<'_>) -> iced::Subscription<WorkspaceMessage> {
        self.workspace.subscription(show)
    }

    pub fn undo(&mut self, lend: Lend<'_>, redo: bool) -> Option<String> {
        self.workspace.undo(lend, redo)
    }

    pub fn escape(&mut self, lend: Lend<'_>) {
        self.workspace.escape(lend);
    }

    pub fn close_menu(&mut self) -> bool {
        self.workspace.close_menu()
    }

    pub fn enter(&mut self, lend: Lend<'_>) {
        self.workspace.enter(lend);
    }

    pub fn leave(&mut self, lend: Lend<'_>) {
        self.workspace.leave(lend);
    }

    #[cfg(debug_driver)]
    pub fn debug_message(
        &mut self,
        lend: Lend<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<WorkspaceMessage>> {
        self.workspace.debug_message(lend, name, arg)
    }

    #[cfg(debug_driver)]
    #[must_use]
    pub fn debug_dump(&self, show: Show<'_>, command: &str) -> Vec<String> {
        self.workspace.debug_dump(show, command)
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
pub(crate) fn event(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    crate::part::event(event, status)
        .map(|m| Message::Workspace(WorkspaceMessage::of::<PartWorkspace>(m)))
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
                shared: &mut **self
                    .shared
                    .get_mut(&tab.workspace.kind().module())
                    .expect("every kind of an open tab has its shared state"),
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
            shared: &**self
                .shared
                .get(&tab.workspace.kind().module())
                .expect("every kind of an open tab has its shared state"),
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
