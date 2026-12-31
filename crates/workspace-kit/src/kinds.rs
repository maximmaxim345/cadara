//! Each kind of document registered once with its workspace, and what the
//! shell lends a workspace for each call.

use crate::ui::library::LibraryState;
use crate::ui::recovery::PreviewGuards;
use crate::ui::thumbnail::Rendered;
use modeling_module::expression::LengthUnit;
use project::{ChangeBuilder, DataId, DocumentId, ModuleId, ProjectView};
use std::any::Any;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use viewport::gesture::Pointer;
use workspace::{
    ChangeName, Context, Embedding, History, NumbersSet, OthersDraft, Panels, ReadDraft, Request,
    RestoreError, ViewContext, Workspace,
};

/// A thumbnail being drawn, on a thread of its own or between the frames of a page.
pub type Drawn = iced::futures::future::LocalBoxFuture<'static, Rendered>;

/// A workspace the shell opens for the data of one module, in a tab of a document of its kind.
pub trait KindWorkspace: Workspace<Shared: Any> + Sized + 'static {
    /// The module of the data the workspace edits, whose documents are of its kind.
    type Module: module::Module;
    /// The name of the kind, like `Part`.
    const LABEL: &'static str;
    /// What the New menu says a document of the kind is.
    const DETAIL: &'static str;
    const ICON: icara::Icon;
    /// The narrowest its thumbnail still reads, in logical pixels. Narrower places show the icon.
    const THUMBNAIL_FROM: f32 = 0.0;

    /// The workspace of a new tab of `data`.
    fn open(data: DataId, cache: Arc<model_cache::ModelCache>) -> Self;

    /// The thumbnail of `data` of `view`, drawn as models and lines land in `cache`, `None` to
    /// show the model it builds to.
    fn thumbnail(
        _cache: Arc<model_cache::ModelCache>,
        _view: Arc<ProjectView>,
        _data: DataId,
    ) -> Option<Drawn> {
        None
    }

    /// What the tabs of the kind share, made once when the app starts with the app's `kinds`.
    fn shared(kinds: &Kinds, library: &LibraryState, guards: &PreviewGuards) -> Self::Shared;

    /// Gives the shell the export the workspace runs once that goes on without its dialog, which
    /// closes: when it runs for long, or at once when the workspace leaves the screen `now`.
    fn take_export(&mut self, _now: bool) -> Option<crate::export::Job> {
        None
    }

    /// Makes the tabs of the kind show the comments of everyone, if they show any.
    fn show_all_comments(_shared: &mut Self::Shared) {}

    /// What a new document of the kind records so it shows lengths in `length`, nothing for a
    /// kind without a unit of its own.
    #[must_use]
    fn start_in(_length: LengthUnit) -> Vec<PersistentArgs<Self::Module>> {
        Vec::new()
    }

    /// The user changes that make `user` from none, which a copy of a document starts with.
    fn user_changes(_user: &UserData<Self::Module>) -> Vec<UserArgs<Self::Module>> {
        Vec::new()
    }
}

type PersistentArgs<M> = <<M as module::Module>::PersistentData as module::DataSection>::Args;
type UserData<M> = <M as module::Module>::PersistentUserData;
type UserArgs<M> = <UserData<M> as module::DataSection>::Args;
/// [`Workspace::show_drafts`] of a kind.
type ShowDrafts =
    fn(&ProjectView, DataId, &[OthersDraft], &mut ChangeBuilder) -> Vec<(uuid::Uuid, String)>;

/// What a document is, set by the module of its primary data, with everything the shell needs of it.
#[derive(Clone, Copy)]
pub struct Kind {
    module: fn() -> ModuleId,
    label: &'static str,
    detail: &'static str,
    icon: icara::Icon,
    thumbnail_from: f32,
    create: fn(&ProjectView, &mut ChangeBuilder, project::Path, LengthUnit) -> (DocumentId, DataId),
    shared: fn(&Kinds, &LibraryState, &PreviewGuards) -> Box<dyn Any>,
    show_all_comments: fn(&mut dyn Any),
    open: fn(DataId, Arc<model_cache::ModelCache>) -> Box<dyn Dispatch>,
    thumbnail: fn(Arc<model_cache::ModelCache>, Arc<ProjectView>, DataId) -> Option<Drawn>,
    has_draft: fn(&ProjectView, DataId) -> bool,
    copy_user: fn([&ProjectView; 2], DataId, DataId, &mut ChangeBuilder),
    kept_draft: fn(&ProjectView, DataId) -> Result<Option<String>, serde_json::Error>,
    restore_draft: fn(
        &ProjectView,
        DataId,
        serde_json::Value,
        bool,
        &mut ChangeBuilder,
    ) -> Result<(), RestoreError>,
    shares_draft: fn(&ProjectView, DataId) -> bool,
    shared_draft: fn(&ProjectView, DataId) -> Option<serde_json::Value>,
    read_draft: fn(&serde_json::Value) -> Option<ReadDraft>,
    show_drafts: ShowDrafts,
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
            thumbnail_from: W::THUMBNAIL_FROM,
            create: create::<W>,
            shared: shared::<W>,
            show_all_comments: show_all_comments::<W>,
            open: open::<W>,
            thumbnail: W::thumbnail,
            has_draft: W::has_draft,
            copy_user: copy_user::<W>,
            kept_draft: W::kept_draft,
            restore_draft: W::restore_draft,
            shares_draft: W::shares_draft,
            shared_draft: W::shared_draft,
            read_draft: W::read_draft,
            show_drafts: W::show_drafts,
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

    /// Makes the tabs of the kind, which share `shared`, show the comments of everyone.
    pub fn show_all_comments(self, shared: &mut dyn Any) {
        (self.show_all_comments)(shared);
    }

    /// Whether its thumbnail still reads at `width` logical pixels.
    #[must_use]
    pub fn thumbnail_reads_at(self, width: f32) -> bool {
        width >= self.thumbnail_from
    }

    /// The thumbnail its workspace draws of `data`, `None` to show the model it builds to.
    #[must_use]
    pub fn thumbnail(
        self,
        cache: &Arc<model_cache::ModelCache>,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Option<Drawn> {
        (self.thumbnail)(Arc::clone(cache), Arc::clone(view), data)
    }

    /// Plans a new document of this kind at `at` that shows lengths in `length`, returning it and
    /// its primary data.
    pub fn create(
        self,
        view: &ProjectView,
        cb: &mut ChangeBuilder,
        at: project::Path,
        length: LengthUnit,
    ) -> (DocumentId, DataId) {
        (self.create)(view, cb, at, length)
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

fn create<W: KindWorkspace>(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    at: project::Path,
    length: LengthUnit,
) -> (DocumentId, DataId) {
    let mut planned = view.create_document::<W::Module>(cb, at);
    let mut data = planned.primary_data::<W::Module>();
    for change in W::start_in(length) {
        data.apply_persistent(change);
    }
    (planned.id, planned.primary)
}

fn copy_user<W: KindWorkspace>(
    [source, target]: [&ProjectView; 2],
    from: DataId,
    to: DataId,
    cb: &mut ChangeBuilder,
) {
    let (Some(from), Some(to)) = (
        source.open_data_by_id::<W::Module>(from),
        target.open_data_by_id::<W::Module>(to),
    ) else {
        return;
    };
    for change in W::user_changes(from.persistent_user) {
        to.apply_persistent_user(change, cb);
    }
}

fn shared<W: KindWorkspace>(
    kinds: &Kinds,
    library: &LibraryState,
    guards: &PreviewGuards,
) -> Box<dyn Any> {
    Box::new(W::shared(kinds, library, guards))
}

fn show_all_comments<W: KindWorkspace>(shared: &mut dyn Any) {
    let shared = shared.downcast_mut();
    W::show_all_comments(shared.expect("the shell lends a kind what its own tabs share"));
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
    #[must_use]
    pub fn shared(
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
            read_only: None,
        })
    }

    /// Plans the user state of `from` in the first of `views` for `to` in the second, its copy,
    /// which starts with none. Both are the same view for a copy in the same project.
    pub fn copy_user_state(
        &self,
        views: [&ProjectView; 2],
        from: DataId,
        to: DataId,
        cb: &mut ChangeBuilder,
    ) {
        if let Some(kind) = views[0].module_of(from).and_then(|module| self.of(module)) {
            (kind.copy_user)(views, from, to, cb);
        }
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
    ) -> Result<Option<String>, serde_json::Error> {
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

    /// Whether others in a live session may have a draft of `data` to draw.
    #[must_use]
    pub fn shares_draft(&self, view: &ProjectView, data: DataId) -> bool {
        let kind = view.module_of(data).and_then(|module| self.of(module));
        kind.is_some_and(|kind| (kind.shares_draft)(view, data))
    }

    /// The open draft of `data` as others in a live session draw it.
    #[must_use]
    pub fn shared_draft(&self, view: &ProjectView, data: DataId) -> Option<serde_json::Value> {
        let kind = self.of(view.module_of(data)?)?;
        (kind.shared_draft)(view, data)
    }

    /// Reads the draft somebody else has open in a data of `module`, see [`Workspace::read_draft`].
    #[must_use]
    pub fn read_draft(&self, module: ModuleId, draft: &serde_json::Value) -> Option<ReadDraft> {
        (self.of(module)?.read_draft)(draft)
    }

    /// Draws the drafts of others in `data`, see [`Workspace::show_drafts`].
    pub fn show_drafts(
        &self,
        view: &ProjectView,
        data: DataId,
        drafts: &[OthersDraft],
        cb: &mut ChangeBuilder,
    ) -> Vec<(uuid::Uuid, String)> {
        let kind = view.module_of(data).and_then(|module| self.of(module));
        kind.map_or_else(Vec::new, |kind| (kind.show_drafts)(view, data, drafts, cb))
    }
}

/// A message of the workspace of one kind, which only a workspace of that kind takes.
#[derive(Debug)]
pub struct WorkspaceMessage(Box<dyn AnyMessage>);

trait AnyMessage: std::fmt::Debug + Send {
    fn clone_box(&self) -> Box<dyn AnyMessage>;
    fn as_any(&self) -> &dyn Any;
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

    fn as_any(&self) -> &dyn Any {
        self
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
    /// The instance of an assembly the data is edited at in place, `None` in its own tab.
    pub in_place: Option<workspace::InPlace>,
    pub requests: &'a mut Vec<Request>,
    pub read_only: Option<workspace::ReadOnly>,
    pub export_stamp: Option<&'a str>,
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
            in_place: self.in_place.clone(),
            requests: self.requests,
            read_only: self.read_only.clone(),
            export_stamp: self.export_stamp,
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
    /// The instance of an assembly the data is edited at in place, `None` in its own tab.
    pub in_place: Option<&'a workspace::InPlace>,
    pub read_only: Option<&'a workspace::ReadOnly>,
}

impl<'a> Show<'a> {
    fn context<S: 'static>(&self) -> ViewContext<'a, S> {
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
            in_place: self.in_place,
            read_only: self.read_only,
        }
    }
}

/// The calls of [`Workspace`] with the messages and shared state of every kind alike.
trait Dispatch {
    fn viewport_plugins(&self, embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin>;
    fn toolbar(&self, show: &Show<'_>) -> Vec<icara::ToolGroup<WorkspaceMessage>>;
    fn history(&self, show: &Show<'_>) -> History<WorkspaceMessage>;
    fn panels<'a>(&'a self, show: &Show<'a>) -> Panels<'a, WorkspaceMessage>;
    fn update(&mut self, lend: Lend<'_>, message: WorkspaceMessage)
        -> iced::Task<WorkspaceMessage>;
    fn refresh(&mut self, lend: Lend<'_>) -> iced::Task<WorkspaceMessage>;
    fn shortcut(
        &self,
        show: &Show<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<WorkspaceMessage>;
    fn subscription(&self, show: &Show<'_>) -> iced::Subscription<WorkspaceMessage>;
    fn pointer(&self, viewport: &viewport::Viewport, read: &mut dyn FnMut(Pointer<'_>));
    fn facts(&self, show: &Show<'_>) -> workspace::Facts;
    fn typed(&self, show: &Show<'_>) -> Vec<workspace::Typed>;
    fn undo(&mut self, lend: Lend<'_>, redo: bool) -> Option<String>;
    fn escape(&mut self, lend: Lend<'_>) -> bool;
    fn close_menu(&mut self) -> bool;
    fn asks(&self) -> bool;
    fn side_panels_hidden(&mut self);
    fn notice_end(&mut self) -> Option<&mut iced::time::Instant>;
    fn reads_only(&self, message: &WorkspaceMessage) -> bool;
    fn change_name(
        &self,
        show: &Show<'_>,
        others: &[&ProjectView],
        changes: &[project::Change],
    ) -> Option<ChangeName>;
    fn numbers_set(
        &self,
        before: &ProjectView,
        after: &ProjectView,
        data: DataId,
    ) -> Option<NumbersSet>;
    fn enter(&mut self, lend: Lend<'_>);
    fn point_changed(&mut self, lend: Lend<'_>);
    fn select_object(&mut self, lend: Lend<'_>, object: Option<&serde_json::Value>) -> bool;
    fn leave(&mut self, lend: Lend<'_>);
    fn take_export(&mut self, now: bool) -> Option<crate::export::Job>;
    fn close(&mut self, lend: Lend<'_>);
    #[cfg(debug_driver)]
    fn debug_message(
        &mut self,
        lend: Lend<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<WorkspaceMessage>>;
    #[cfg(debug_driver)]
    fn debug_dump(&self, show: &Show<'_>, command: &str) -> Vec<String>;
}

impl<W: KindWorkspace> Dispatch for W {
    fn viewport_plugins(&self, embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin> {
        Workspace::viewport_plugins(self, embedding)
    }

    fn toolbar(&self, show: &Show<'_>) -> Vec<icara::ToolGroup<WorkspaceMessage>> {
        Workspace::toolbar(self, &show.context())
            .into_iter()
            .map(|group| group.map(WorkspaceMessage::of::<W>))
            .collect()
    }

    fn history(&self, show: &Show<'_>) -> History<WorkspaceMessage> {
        Workspace::history(self, &show.context()).map(WorkspaceMessage::of::<W>)
    }

    fn panels<'a>(&'a self, show: &Show<'a>) -> Panels<'a, WorkspaceMessage> {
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
            let mut cx = lend.context();
            if cx.refuses(Workspace::reads_only(self, &message)) {
                return iced::Task::none();
            }
            Workspace::update(self, &mut cx, message).map(WorkspaceMessage::of::<W>)
        })
    }

    fn refresh(&mut self, mut lend: Lend<'_>) -> iced::Task<WorkspaceMessage> {
        Workspace::refresh(self, &mut lend.context()).map(WorkspaceMessage::of::<W>)
    }

    fn shortcut(
        &self,
        show: &Show<'_>,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<WorkspaceMessage> {
        Workspace::shortcut(self, &show.context(), key, modifiers).map(WorkspaceMessage::of::<W>)
    }

    fn subscription(&self, show: &Show<'_>) -> iced::Subscription<WorkspaceMessage> {
        Workspace::subscription(self, &show.context()).map(WorkspaceMessage::of::<W>)
    }

    fn pointer(&self, viewport: &viewport::Viewport, read: &mut dyn FnMut(Pointer<'_>)) {
        Workspace::pointer(self, viewport, read);
    }

    fn facts(&self, show: &Show<'_>) -> workspace::Facts {
        Workspace::facts(self, &show.context())
    }

    fn typed(&self, show: &Show<'_>) -> Vec<workspace::Typed> {
        Workspace::typed(self, &show.context())
    }

    fn undo(&mut self, mut lend: Lend<'_>, redo: bool) -> Option<String> {
        Workspace::undo(self, &mut lend.context(), redo)
    }

    fn escape(&mut self, mut lend: Lend<'_>) -> bool {
        Workspace::escape(self, &mut lend.context())
    }

    fn close_menu(&mut self) -> bool {
        Workspace::close_menu(self)
    }

    fn asks(&self) -> bool {
        Workspace::asks(self)
    }

    fn side_panels_hidden(&mut self) {
        Workspace::side_panels_hidden(self);
    }

    fn notice_end(&mut self) -> Option<&mut iced::time::Instant> {
        Workspace::notice_end(self)
    }

    fn reads_only(&self, message: &WorkspaceMessage) -> bool {
        message
            .0
            .as_any()
            .downcast_ref()
            .is_some_and(|message| Workspace::reads_only(self, message))
    }

    fn change_name(
        &self,
        show: &Show<'_>,
        others: &[&ProjectView],
        changes: &[project::Change],
    ) -> Option<ChangeName> {
        Workspace::change_name(self, &show.context(), others, changes)
    }

    fn numbers_set(
        &self,
        before: &ProjectView,
        after: &ProjectView,
        data: DataId,
    ) -> Option<NumbersSet> {
        Workspace::numbers_set(self, before, after, data)
    }

    fn enter(&mut self, mut lend: Lend<'_>) {
        Workspace::enter(self, &mut lend.context());
    }

    fn point_changed(&mut self, mut lend: Lend<'_>) {
        Workspace::point_changed(self, &mut lend.context());
    }

    fn select_object(&mut self, mut lend: Lend<'_>, object: Option<&serde_json::Value>) -> bool {
        Workspace::select_object(self, &mut lend.context(), object)
    }

    fn leave(&mut self, mut lend: Lend<'_>) {
        Workspace::leave(self, &mut lend.context());
    }

    fn take_export(&mut self, now: bool) -> Option<crate::export::Job> {
        KindWorkspace::take_export(self, now)
    }

    fn close(&mut self, mut lend: Lend<'_>) {
        Workspace::close(self, &mut lend.context());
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
    fn debug_dump(&self, show: &Show<'_>, command: &str) -> Vec<String> {
        Workspace::debug_dump(self, &show.context(), command)
    }
}

/// The workspace of one tab, chosen by the kind of its data.
pub struct WorkspaceState {
    kind: Kind,
    workspace: Box<dyn Dispatch>,
    /// Why the workspace only reads its data, `None` while it may write.
    read_only: Option<workspace::ReadOnly>,
}

impl WorkspaceState {
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// Has only what reads the data take presses, the rest greyed with `why`, until told `None`.
    pub fn set_read_only(&mut self, why: Option<workspace::ReadOnly>) {
        self.read_only = why;
    }

    /// Why the workspace only reads its data, `None` while it may write.
    #[must_use]
    pub const fn read_only(&self) -> Option<&workspace::ReadOnly> {
        self.read_only.as_ref()
    }

    /// What `changes`, one entry of the log, did to the data `show` shows, as Undo names it.
    #[must_use]
    pub fn change_name(
        &self,
        show: Show<'_>,
        others: &[&ProjectView],
        changes: &[project::Change],
    ) -> Option<ChangeName> {
        self.workspace.change_name(&show, others, changes)
    }

    /// The numbers that differ in `data` between the views right `before` and `after` a change.
    #[must_use]
    pub fn numbers_set(
        &self,
        before: &ProjectView,
        after: &ProjectView,
        data: DataId,
    ) -> Option<NumbersSet> {
        self.workspace.numbers_set(before, after, data)
    }

    /// Whether `message` of a tool, the title menu or a shortcut works here.
    #[must_use]
    pub fn allows(&self, message: &WorkspaceMessage) -> bool {
        self.read_only.is_none() || self.workspace.reads_only(message)
    }

    /// A viewport of `view` drawing with this workspace's plugins.
    ///
    /// # Panics
    /// Panics when the pipeline refuses the workspace's plugins.
    #[must_use]
    pub fn viewport(&self, view: &Arc<ProjectView>) -> viewport::Viewport {
        let mut viewport = viewport::Viewport::new(Arc::clone(view));
        viewport.pipeline = self.pipeline(&Embedding::default());
        viewport
    }

    /// A pipeline drawing this workspace's data at `in_place` in its own frame, at `placement`
    /// inside the data of `host`, which draws dimmed around it without the instance `hosting` leads to.
    ///
    /// # Panics
    /// Panics when a pipeline refuses a workspace's plugins.
    #[must_use]
    pub fn embedded_pipeline(
        &self,
        host: &Self,
        hosting: workspace::Hosting,
        in_place: workspace::InPlace,
        placement: nalgebra::Isometry3<f64>,
    ) -> viewport::ViewportPipeline {
        let mut pipeline = self.pipeline(&Embedding {
            placement,
            in_place: Some(in_place),
            ..Embedding::default()
        });
        pipeline.set_host(Some(host.pipeline(&Embedding {
            mode: workspace::DrawMode::Dimmed,
            hosting: Some(hosting),
            ..Embedding::default()
        })));
        pipeline
    }

    /// A pipeline of this workspace's plugins drawing with `embedding`.
    fn pipeline(&self, embedding: &Embedding) -> viewport::ViewportPipeline {
        let mut pipeline = viewport::ViewportPipeline::default();
        for plugin in self.viewport_plugins(embedding) {
            pipeline
                .add_dynamic_plugin(plugin)
                .expect("a fresh pipeline accepts the plugins of one workspace");
        }
        pipeline
    }

    #[must_use]
    pub fn viewport_plugins(&self, embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin> {
        self.workspace.viewport_plugins(embedding)
    }

    #[must_use]
    pub fn toolbar(&self, show: Show<'_>) -> Vec<icara::ToolGroup<WorkspaceMessage>> {
        let mut groups = self.workspace.toolbar(&show);
        if let Some(why) = &self.read_only {
            let keep = |message: &WorkspaceMessage| self.workspace.reads_only(message);
            for tool in groups.iter_mut().flat_map(|group| &mut group.tools) {
                if tool.on_press.as_ref().is_some_and(|message| !keep(message)) {
                    tool.on_press = None;
                    tool.active = false;
                    tool.pressed = false;
                    tool.tip = Some(why.text.to_string());
                }
                tool.variants = std::mem::take(&mut tool.variants)
                    .into_iter()
                    .map(|item| item.greyed_unless(&keep, why.short))
                    .collect();
                tool.search_entries = std::mem::take(&mut tool.search_entries)
                    .into_iter()
                    .map(|entry| entry.greyed_unless(&keep, &why.text))
                    .collect();
            }
        }
        groups
    }

    #[must_use]
    pub fn history(&self, show: Show<'_>) -> History<WorkspaceMessage> {
        let history = self.workspace.history(&show);
        let Some(why) = &self.read_only else {
            return history;
        };
        History {
            can_undo: false,
            can_redo: false,
            undo_tip: Some(why.text.clone()),
            redo_tip: Some(why.text.clone()),
            undo_name: None,
            redo_name: None,
            finish: None,
            can_finish: false,
            ..history
        }
    }

    #[must_use]
    pub fn panels<'a>(&'a self, show: Show<'a>) -> Panels<'a, WorkspaceMessage> {
        let panels = self.workspace.panels(&show);
        let Some(why) = &self.read_only else {
            return panels;
        };
        let keep = |message: &WorkspaceMessage| self.workspace.reads_only(message);
        Panels {
            title_menu: panels
                .title_menu
                .into_iter()
                .map(|item| item.greyed_unless(&keep, why.short))
                .collect(),
            bar: None,
            strip: Vec::new(),
            // A viewer slides an exploded view apart, in History only its eye shows it.
            controls: panels
                .controls
                .filter(|_| *why != workspace::ReadOnly::HISTORY),
            ..panels
        }
    }

    /// Hands `message` to the workspace, which drops a message of another kind, and while read
    /// only refuses every message that does more than read, saying why.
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
        self.workspace.shortcut(&show, key, modifiers)
    }

    pub fn subscription(&self, show: Show<'_>) -> iced::Subscription<WorkspaceMessage> {
        self.workspace.subscription(&show)
    }

    /// Runs `read` on how the view reads the pointer, `None` before the view drew.
    pub fn pointer<R>(
        &self,
        viewport: &viewport::Viewport,
        read: impl FnOnce(Pointer<'_>) -> R,
    ) -> Option<R> {
        let (mut read, mut out) = (Some(read), None);
        self.workspace.pointer(viewport, &mut |pointer| {
            out = read.take().map(|read| read(pointer));
        });
        out
    }

    /// What the shell's lessons ask about the data.
    #[must_use]
    pub fn facts(&self, show: Show<'_>) -> workspace::Facts {
        self.workspace.facts(&show)
    }

    /// What the user typed for things of the data and did not save yet.
    #[must_use]
    pub fn typed(&self, show: Show<'_>) -> Vec<workspace::Typed> {
        self.workspace.typed(&show)
    }

    pub fn undo(&mut self, lend: Lend<'_>, redo: bool) -> Option<String> {
        self.workspace.undo(lend, redo)
    }

    /// Backs out one level, `false` when nothing was left to back out of.
    pub fn escape(&mut self, lend: Lend<'_>) -> bool {
        self.workspace.escape(lend)
    }

    pub fn close_menu(&mut self) -> bool {
        self.workspace.close_menu()
    }

    #[must_use]
    pub fn asks(&self) -> bool {
        self.workspace.asks()
    }

    pub fn side_panels_hidden(&mut self) {
        self.workspace.side_panels_hidden();
    }

    pub fn notice_end(&mut self) -> Option<&mut iced::time::Instant> {
        self.workspace.notice_end()
    }

    pub fn enter(&mut self, lend: Lend<'_>) {
        self.workspace.enter(lend);
    }

    /// Takes up the copy of another point in History.
    pub fn point_changed(&mut self, lend: Lend<'_>) {
        self.workspace.point_changed(lend);
    }

    /// Selects `object` as the module of the data names it, or nothing, `false` when the data
    /// shown has no such object.
    pub fn select_object(&mut self, lend: Lend<'_>, object: Option<&serde_json::Value>) -> bool {
        self.workspace.select_object(lend, object)
    }

    pub fn leave(&mut self, lend: Lend<'_>) {
        self.workspace.leave(lend);
    }

    /// Takes over the export the workspace runs once that goes on without its dialog, at once when
    /// the workspace leaves the screen `now`.
    pub fn take_export(&mut self, now: bool) -> Option<crate::export::Job> {
        self.workspace.take_export(now)
    }

    pub fn close(&mut self, lend: Lend<'_>) {
        self.workspace.close(lend);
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
        self.workspace.debug_dump(&show, command)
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
        side: panels
            .side
            .into_iter()
            .map(|panel| panel.map(wrap))
            .collect(),
        view_controls: panels.view_controls.map(map),
        dialog: panels.dialog.map(|dialog| dialog.map(wrap)),
        overlays: panels.overlays.into_iter().map(map).collect(),
        asks: panels.asks,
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
        controls: panels.controls.map(|controls| workspace::Controls {
            content: map(controls.content),
            height: controls.height,
        }),
        notice: panels.notice.map(|notice| notice.map(wrap)),
    }
}
