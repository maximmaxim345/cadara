//! A kind of document known only to this test, a round post of some height,
//! goes through every place the app reaches a kind: its document is created,
//! saved and opened again, its thumbnail renders, a Web Worker replica builds
//! it, and two of its tabs take messages and shortcuts and keep a draft
//! across a restart.
#![cfg(debug_driver)]

use cadara_lib::harness::{Kinds, WorkspaceHarness};
use model_cache::{KindBuild, ModelCache, Remote, Replica, Shown, Soon};
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::transfer::{Reader, Writer};
use module::{DataSection, Module};
use project::{ChangeBuilder, DataId, ModuleId, ProjectView, TrackedProjectView};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use workspace::{Context, History, Panels, RestoreError, ViewContext, Workspace};
use workspace_kit::kinds::{Kind, KindWorkspace, WorkspaceMessage};

#[derive(Debug, Clone, Default)]
struct PostModule;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Post {
    height: u32,
}

impl Default for Post {
    fn default() -> Self {
        Self { height: 20 }
    }
}

impl DataSection for Post {
    type Args = u32;

    fn apply(&mut self, height: u32) {
        self.height = height;
    }

    fn undo_history_name(_: &u32) -> String {
        "Height".into()
    }
}

/// The height a draft shows before it is accepted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct PostSession {
    draft: Option<u32>,
}

impl DataSection for PostSession {
    type Args = Option<u32>;

    fn apply(&mut self, draft: Option<u32>) {
        self.draft = draft;
    }

    fn undo_history_name(_: &Option<u32>) -> String {
        "Draft".into()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Nothing;

impl DataSection for Nothing {
    type Args = ();

    fn apply(&mut self, (): ()) {}

    fn undo_history_name((): &()) -> String {
        String::new()
    }
}

impl Module for PostModule {
    type PersistentData = Post;
    type PersistentUserData = Nothing;
    type SessionData = PostSession;
    type SharedData = Nothing;

    fn name() -> String {
        "Post".into()
    }

    fn uuid() -> uuid::Uuid {
        uuid::uuid!("6e0b7c49-3d1f-4a52-9a0e-7f3c2b8d5e14")
    }

    fn version() -> u32 {
        1
    }
}

/// What a build of a post makes besides its model, which must cross the worker too.
#[derive(Debug, PartialEq, Eq)]
struct Built {
    height: u32,
}

#[derive(Serialize, Deserialize)]
struct Written {
    model: modeling_module::transfer::ModelIndex,
    height: u32,
}

#[derive(Debug)]
struct PostKind;

fn model(height: u32) -> Arc<BuiltModel> {
    let axis = occara::geom::PlaneAxis::new(
        &occara::geom::Point::new(0.0, 0.0, 0.0),
        &occara::geom::Direction::new(0.0, 0.0, 1.0).unwrap(),
    );
    let shape = occara::shape::Shape::cylinder(&axis, 10.0, f64::from(height)).unwrap();
    Arc::new(BuiltModel {
        shape,
        ..PersistentData::default().build()
    })
}

impl model_cache::Kind for PostKind {
    fn module(&self) -> ModuleId {
        ModuleId::from_module::<PostModule>()
    }

    fn build(&self, cx: &KindBuild<'_>) -> Result<Shown, model_cache::SourceError> {
        let post = cx
            .view()
            .open_data_by_id::<PostModule>(cx.data())
            .ok_or(model_cache::SourceError::Missing)?;
        let draft = if cx.shown() {
            post.session_data().draft
        } else {
            None
        };
        let height = draft.unwrap_or(post.persistent().height);
        Ok(Shown::with(model(height), Arc::new(Built { height })))
    }

    fn plain_session(&self, view: &ProjectView, data: DataId) -> Option<bool> {
        Some(
            view.open_data_by_id::<PostModule>(data)?
                .session_data
                .draft
                .is_none(),
        )
    }

    fn same_session(&self, built: &ProjectView, view: &ProjectView, data: DataId) -> bool {
        let draft = |view: &ProjectView| {
            view.open_data_by_id::<PostModule>(data)
                .map(|post| post.session_data.draft)
        };
        draft(built) == draft(view)
    }

    fn read(&self, view: &TrackedProjectView, data: DataId, session: bool) {
        if let Some(post) = view.open_data_by_id::<PostModule>(data) {
            if session {
                let _ = post.session_data();
            } else {
                let _ = post.persistent();
            }
        }
    }

    fn empty(&self) -> Shown {
        Shown::new(Arc::new(PersistentData::default().build()))
    }

    fn write(&self, shown: &Shown, writer: &mut Writer) -> serde_json::Value {
        serde_json::to_value(Written {
            model: writer.model(shown.model()),
            height: shown.output::<Built>().unwrap().height,
        })
        .unwrap()
    }

    fn read_written(&self, written: serde_json::Value, reader: &Reader) -> Option<Shown> {
        let written: Written = serde_json::from_value(written).ok()?;
        Some(Shown::with(
            Arc::clone(reader.model(written.model)?),
            Arc::new(Built {
                height: written.height,
            }),
        ))
    }
}

#[derive(Debug, Clone)]
enum PostMessage {
    /// Ten millimeters taller.
    Taller,
    /// Shows `height` as a draft, or no draft.
    Draft(Option<u32>),
}

/// What every tab of a post shares.
#[derive(Default)]
struct PostShared {
    /// The messages all tabs of posts handled.
    handled: usize,
}

struct PostWorkspace {
    data: DataId,
    cache: Arc<ModelCache>,
}

impl PostWorkspace {
    fn height(&self, view: &ProjectView) -> u32 {
        view.open_data_by_id::<PostModule>(self.data)
            .unwrap()
            .persistent
            .height
    }
}

impl Workspace for PostWorkspace {
    type Message = PostMessage;
    type Shared = PostShared;

    fn viewport_plugins(
        &self,
        embedding: &workspace::Embedding,
    ) -> Vec<viewport::DynamicViewportPlugin> {
        vec![viewport::DynamicViewportPlugin::new(
            modeling_workspace::viewport::ModelingViewportPlugin {
                data_uuid: self.data,
                cache: modeling_workspace::viewport::SharedCache(Arc::clone(&self.cache)),
                embedding: embedding.clone(),
            }
            .into(),
        )
        .unwrap()]
    }

    fn toolbar(&self, _cx: &ViewContext<'_, PostShared>) -> Vec<icara::ToolGroup<PostMessage>> {
        Vec::new()
    }

    fn history(&self, _cx: &ViewContext<'_, PostShared>) -> History<PostMessage> {
        History {
            label: "Post",
            can_undo: true,
            can_redo: true,
            undo_tip: None,
            redo_tip: None,
            undo_name: None,
            redo_name: None,
            export: None,
            export_tip: None,
            print: None,
            print_tip: None,
            finish: None,
            can_finish: false,
        }
    }

    fn panels<'a>(&'a self, cx: &ViewContext<'a, PostShared>) -> Panels<'a, PostMessage> {
        Panels {
            annotations: Vec::new(),
            empty_state: None,
            side: Vec::new(),
            view_controls: None,
            dialog: None,
            overlays: Vec::new(),
            asks: false,
            title_menu: Vec::new(),
            bar: None,
            strip: Vec::new(),
            controls: None,
            notice: Some(format!("handled {}", cx.shared.handled).into()),
        }
    }

    fn typed(&self, _cx: &ViewContext<'_, PostShared>) -> Vec<workspace::Typed> {
        Vec::new()
    }

    fn update(
        &mut self,
        cx: &mut Context<'_, PostShared>,
        message: PostMessage,
    ) -> iced::Task<PostMessage> {
        cx.shared.handled += 1;
        let post = cx.view.open_data_by_id::<PostModule>(self.data).unwrap();
        let mut cb = ChangeBuilder::from(&**cx.view);
        match message {
            PostMessage::Taller => {
                post.apply_persistent(self.height(cx.view) + 10, &mut cb);
            }
            PostMessage::Draft(draft) => post.apply_session(draft, &mut cb),
        }
        cx.commit(cb);
        iced::Task::none()
    }

    fn refresh(&mut self, _cx: &mut Context<'_, PostShared>) -> iced::Task<PostMessage> {
        iced::Task::none()
    }

    fn shortcut(
        &self,
        _cx: &ViewContext<'_, PostShared>,
        key: &iced::keyboard::Key,
        _modifiers: iced::keyboard::Modifiers,
    ) -> Option<PostMessage> {
        (key.as_ref() == iced::keyboard::Key::Character("t")).then_some(PostMessage::Taller)
    }

    fn subscription(&self, _cx: &ViewContext<'_, PostShared>) -> iced::Subscription<PostMessage> {
        iced::Subscription::none()
    }

    fn pointer(
        &self,
        viewport: &viewport::Viewport,
        read: &mut dyn FnMut(viewport::gesture::Pointer<'_>),
    ) {
        workspace_kit::view_frame::pointer(viewport, read);
    }

    fn undo(&mut self, cx: &mut Context<'_, PostShared>, redo: bool) -> Option<String> {
        cx.step_history(redo);
        None
    }

    fn escape(&mut self, _cx: &mut Context<'_, PostShared>) -> bool {
        false
    }

    fn close_menu(&mut self) -> bool {
        false
    }

    fn enter(&mut self, _cx: &mut Context<'_, PostShared>) {}

    fn leave(&mut self, _cx: &mut Context<'_, PostShared>) {}

    fn has_draft(view: &ProjectView, data: DataId) -> bool {
        view.open_data_by_id::<PostModule>(data)
            .is_some_and(|post| post.session_data.draft.is_some())
    }

    fn kept_draft(view: &ProjectView, data: DataId) -> Result<Option<String>, serde_json::Error> {
        view.open_data_by_id::<PostModule>(data)
            .and_then(|post| post.session_data.draft)
            .map(|draft| storage::sorted_json::to_string(&draft))
            .transpose()
    }

    fn restore_draft(
        view: &ProjectView,
        data: DataId,
        draft: serde_json::Value,
        _held: bool,
        cb: &mut ChangeBuilder,
    ) -> Result<(), RestoreError> {
        let post = view
            .open_data_by_id::<PostModule>(data)
            .ok_or(RestoreError::Gone)?;
        post.apply_session(Some(serde_json::from_value(draft)?), cb);
        Ok(())
    }

    fn debug_message(
        &mut self,
        cx: &mut Context<'_, PostShared>,
        name: &str,
        _arg: &str,
    ) -> Option<iced::Task<PostMessage>> {
        (name == "taller").then(|| self.update(cx, PostMessage::Taller))
    }

    fn debug_dump(&self, cx: &ViewContext<'_, PostShared>, _command: &str) -> Vec<String> {
        let shown = self.cache.shown(cx.view, self.data).unwrap();
        vec![format!(
            "height {} shown {}",
            self.height(cx.view),
            shown.output::<Built>().unwrap().height
        )]
    }
}

impl KindWorkspace for PostWorkspace {
    type Module = PostModule;
    const LABEL: &'static str = "Post";
    const DETAIL: &'static str = "A round post of some height";
    const ICON: icara::Icon = icara::Icon::Part;

    fn open(data: DataId, cache: Arc<ModelCache>) -> Self {
        Self { data, cache }
    }

    fn shared(
        _kinds: &workspace_kit::kinds::Kinds,
        _library: &workspace_kit::ui::library::LibraryState,
        _guards: &workspace_kit::ui::recovery::PreviewGuards,
    ) -> PostShared {
        PostShared::default()
    }
}

const POST: Kind = Kind::of_workspace::<PostWorkspace>();

/// The app's modules and kinds with the post added on each side.
fn kinds() -> Kinds {
    let mut registry = modules::registry();
    registry.register::<PostModule>();
    Kinds {
        registry,
        builds: modules::kinds().with(PostKind),
        workspaces: cadara_lib::workspaces::kinds().with(POST),
        background: None,
    }
}

fn height(tab: &WorkspaceHarness, data: DataId) -> u32 {
    tab.view()
        .open_data_by_id::<PostModule>(data)
        .unwrap()
        .persistent
        .height
}

/// Holds the requests the page sends until the test serves them.
#[derive(Debug, Default)]
struct Wire(Mutex<Vec<(u64, Vec<u8>)>>);

impl Remote for Wire {
    fn send(&self, id: u64, request: Vec<u8>) {
        self.0.lock().unwrap().push((id, request));
    }

    fn draw(&self, _id: u64, _request: Vec<u8>) {}

    fn forget(&self, _id: u64) {}

    fn read(&self, _id: u64, _file: &[u8], _to_store: bool) {}

    fn drop_read(&self, _id: u64) {}

    fn compare(&self, _id: u64, _request: Vec<u8>) {}

    fn restart(&self) {
        self.0.lock().unwrap().clear();
    }

    fn first_away(&self) -> bool {
        true
    }
}

#[test]
fn a_post_is_created_saved_reopened_and_thumbnailed() {
    let mut tab = WorkspaceHarness::create(kinds(), POST, "/Post 1");
    let data = tab.data();
    let document = tab.view().owner_of(data).unwrap();
    assert_eq!(
        tab.view().open_document(document).unwrap().kind(),
        Some(ModuleId::from_module::<PostModule>())
    );
    tab.msg("taller");
    assert_eq!(tab.dump(), ["height 30 shown 30"]);
    assert!(tab.thumbnail().is_some(), "a post renders a thumbnail");

    let folder = tempfile_folder();
    tab.save(&folder);
    let reopened = WorkspaceHarness::load_with(kinds(), &folder, data);
    assert_eq!(height(&reopened, data), 30);
    assert_eq!(reopened.dump(), ["height 30 shown 30"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_post_built_in_a_worker_replica_lands_with_what_its_kind_built() {
    let tab = WorkspaceHarness::create(kinds(), POST, "/Post 1");
    let (view, data, kinds) = (Arc::clone(tab.view()), tab.data(), kinds());
    let wire = Arc::new(Wire::default());
    let page = Arc::new(ModelCache::remote(kinds.builds.clone(), wire.clone()));
    let mut replica = Replica::new(kinds.builds.clone());
    assert!(matches!(page.built_soon(&view, data), Soon::Building));
    let requests = std::mem::take(&mut *wire.0.lock().unwrap());
    for (id, request) in requests {
        let mut land = |reply: Vec<u8>| assert!(page.land(id, Some(&reply)));
        replica.serve(&request, &kinds.registry, &mut land).unwrap();
    }
    let Some(Soon::Built(Ok(shown))) = page.shown_soon(&view, data) else {
        panic!("the replica's post landed");
    };
    assert_eq!(
        shown.output::<Built>().as_deref(),
        Some(&Built { height: 20 })
    );
    assert!(!shown.model().shape.is_null());
}

#[test]
fn two_post_tabs_share_their_state_and_keep_their_drafts() {
    let mut tabs = WorkspaceHarness::create(kinds(), POST, "/Post 1");
    let first = tabs.data();
    let second = tabs.create_tab(POST, "/Post 2");
    assert_eq!(tabs.data(), second);

    tabs.key("t");
    tabs.show_tab_of(first);
    tabs.send(WorkspaceMessage::of::<PostWorkspace>(PostMessage::Draft(
        Some(55),
    )));
    assert_eq!((height(&tabs, first), height(&tabs, second)), (20, 30));
    assert_eq!(tabs.notice().as_deref(), Some("handled 2"));
    assert_eq!(tabs.dump(), ["height 20 shown 55"]);
    let drafts = |data| kinds().workspaces.has_draft(tabs.view(), data);
    assert_eq!((drafts(first), drafts(second)), (true, false));

    let folder = tempfile_folder();
    tabs.save(&folder);
    let reopened = WorkspaceHarness::load_with(kinds(), &folder, first);
    assert_eq!(reopened.dump(), ["height 20 shown 55"]);
    assert_eq!(reopened.notice().as_deref(), Some("handled 0"));
    std::fs::remove_dir_all(&folder).unwrap();
}

fn tempfile_folder() -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("cadara-third-kind-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}
