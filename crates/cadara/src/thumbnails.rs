//! Data thumbnails: rendered from the model of each data on worker threads,
//! or between frames in the browser from models its Web Worker builds,
//! cached for each project in memory and under `.library/thumbnails`.

use crate::{App, Message};
use assembly_module::AssemblyModule;
use iced::futures::channel::mpsc;
#[cfg(not(target_arch = "wasm32"))]
use iced::futures::{channel::oneshot, executor::block_on, FutureExt};
use iced::futures::{stream, Stream, StreamExt};
use iced::time::{Duration, Instant};
use image::ImageEncoder;
use model_cache::{Content, Contents};
use modeling_module::ModelingModule;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use workspace_kit::documents;
use workspace_kit::kinds::Kind;
use workspace_kit::ui::library::{DocumentEntry, ProjectCard};
use workspace_kit::ui::thumbnail;
pub use workspace_kit::ui::thumbnail::Rendered;

/// Shortest wait between refreshes of the document on screen.
const REFRESH: Duration = Duration::from_secs(60);

type Handles = HashMap<project::DataId, iced::widget::image::Handle>;

/// Loaded thumbnails of the branch one project shows and the renders still running.
#[derive(Default)]
struct OfProject {
    handles: Handles,
    /// Data whose stored thumbnail was looked up already.
    looked_up: HashSet<project::DataId>,
    /// What the last finished render of a data was of, also when it had nothing to show.
    /// None for one an older version stored or a render that lacked an attachment.
    rendered: HashMap<project::DataId, Content>,
    /// What a render of a missing or outdated thumbnail was last asked for, so none is asked for
    /// twice.
    asked: HashMap<project::DataId, Content>,
    /// What too many starts began to render without finishing.
    given_up: HashMap<project::DataId, Content>,
    /// The branch the newest render of each data shows.
    running: HashMap<project::DataId, project::BranchId>,
    /// Data asked for while its render was running, redone once it finishes.
    queued: HashSet<project::DataId>,
    /// The data whose thumbnail the card of the project showed last.
    on_card: Option<project::DataId>,
    /// Whether the stored thumbnails were searched for one the card can start with.
    card_searched: bool,
    /// Its page has to ask for them again, as [`Thumbnails::forget`] dropped them.
    forgotten: bool,
}

impl OfProject {
    /// Whether the thumbnail of `data` shows `content`, or a render of it was asked for already.
    fn settled(&self, data: project::DataId, content: &Content) -> bool {
        self.running.contains_key(&data)
            || self.rendered.get(&data) == Some(content)
            || self.asked.get(&data) == Some(content)
    }

    /// Whether `data` is known to have no thumbnail, built from `content`, which is `None` for one
    /// that nothing builds.
    fn has_none(&self, data: project::DataId, content: Option<&Content>) -> bool {
        self.looked_up.contains(&data)
            && !self.handles.contains_key(&data)
            && !self.running.contains_key(&data)
            && content.is_none_or(|content| {
                self.settled(data, content) || self.given_up.get(&data) == Some(content)
            })
    }
}

/// What the card of a project shows.
struct OnCard<'a> {
    /// The document whose thumbnail it shows, or the icon of its kind while that has none.
    shown: Option<&'a DocumentEntry>,
    /// The document whose thumbnail takes its place once it is there.
    awaited: Option<&'a DocumentEntry>,
}

/// The thumbnails of every project, by its folder, as a copy or an import holds the same data ids.
#[derive(Default)]
pub struct Thumbnails {
    projects: HashMap<PathBuf, OfProject>,
    /// What a project without thumbnails lends.
    none: Handles,
    last_refresh: Option<LastRefresh>,
    /// The outdated thumbnail the Projects page renders now, one at a time.
    renewing: Option<(PathBuf, project::DataId)>,
    /// The thumbnails the search results or the recent documents showed last.
    dropdown: Vec<(PathBuf, project::DataId)>,
    /// The rows of a project page in view whose thumbnail waits, in the order they came into it.
    in_view: Vec<(PathBuf, project::DataId)>,
    /// The view of the open project whose colors the thumbnails were last checked against.
    colors_of: Option<(PathBuf, Arc<project::ProjectView>)>,
    queue: Option<Queue>,
    /// Jobs no render worker took yet.
    waiting: Vec<Job>,
    /// How many jobs the render worker holds.
    rendering: usize,
    /// Set by the harness to order the jobs as in the browser.
    browser_order: bool,
    /// How many times a render was asked for, for the harness.
    #[cfg(debug_driver)]
    pub asked_for: usize,
}

/// The data on screen when it was shown or last rendered.
#[derive(Debug, Clone)]
struct LastRefresh {
    /// The folder of its project.
    project: PathBuf,
    data: project::DataId,
    at: Instant,
    seen: (u64, usize),
    /// The parts modeled inside it then.
    parts: BTreeSet<project::DataId>,
}

/// The parts modeled inside the assembly `data`.
fn parts_inside(view: &project::ProjectView, data: project::DataId) -> BTreeSet<project::DataId> {
    (view.open_data_by_id::<AssemblyModule>(data))
        .iter()
        .flat_map(|assembly| assembly.persistent.parts())
        .map(|part| part.data)
        .collect()
}

impl Thumbnails {
    /// Whether the parts of an assembly are built one by one before it, as in the browser, whose
    /// worker answers nothing else while it builds.
    const fn parts_first(&self) -> bool {
        cfg!(target_arch = "wasm32") || self.browser_order
    }

    /// The thumbnail of `data` of the project at `path`.
    pub fn handle(
        &self,
        path: &Path,
        data: project::DataId,
    ) -> Option<iced::widget::image::Handle> {
        self.handles(path).get(&data).cloned()
    }

    /// The thumbnails of the project at `path`.
    pub fn handles(&self, path: &Path) -> &Handles {
        self.projects.get(path).map_or(&self.none, |of| &of.handles)
    }

    fn of(&mut self, path: &Path) -> &mut OfProject {
        self.projects.entry(path.to_path_buf()).or_default()
    }

    /// Shows `handle` for `data` until a render of its own lands.
    pub fn show_until_rendered(
        &mut self,
        path: &Path,
        data: project::DataId,
        handle: iced::widget::image::Handle,
    ) {
        let of = self.of(path);
        of.looked_up.insert(data);
        of.handles.insert(data, handle);
    }

    /// The data of the jobs waiting for the render worker.
    #[cfg(all(debug_driver, not(target_arch = "wasm32")))]
    pub(crate) fn waiting_data(&self) -> Vec<project::DataId> {
        self.waiting.iter().map(|job| job.data).collect()
    }

    #[cfg(debug_driver)]
    pub fn renders(&self, data: project::DataId) -> bool {
        self.projects
            .values()
            .any(|of| of.running.contains_key(&data))
    }

    /// Forgets the thumbnails of the projects `of` accepts, which show another branch from now on.
    pub fn forget(&mut self, of: impl Fn(&Path) -> bool) {
        for (path, thumbnails) in &mut self.projects {
            if of(path) {
                *thumbnails = OfProject {
                    forgotten: true,
                    ..OfProject::default()
                };
            }
        }
        self.waiting.retain(|job| !of(&job.path));
        self.renewing.take_if(|(path, _)| of(path));
        self.last_refresh.take_if(|last| of(&last.project));
        self.colors_of.take_if(|(path, _)| of(path));
    }

    fn waits(&self, path: &Path, data: project::DataId) -> bool {
        self.waiting.iter().any(|job| job.of(path, data))
    }

    /// Takes the job at `index`, or while it has parts to build one that builds the first of
    /// them: the part's own render, if that waits too.
    fn take(&mut self, index: usize) -> Job {
        self.rendering += 1;
        let job = &self.waiting[index];
        let part = job.parts.first().copied().filter(|_| self.parts_first());
        let taken = match part {
            None => self.waiting.remove(index),
            Some(part) => {
                let (path, source, branch) = (job.path.clone(), job.source.clone(), job.branch);
                let own = self.waiting.iter().position(|job| job.of(&path, part));
                own.map_or_else(
                    || Job {
                        path,
                        source,
                        data: part,
                        branch,
                        parts: Vec::new(),
                        renders: false,
                        document: None,
                    },
                    |own| self.waiting.remove(own),
                )
            }
        };
        for job in &mut self.waiting {
            if job.path == taken.path {
                job.parts.retain(|part| *part != taken.data);
            }
        }
        taken
    }

    /// Drops what waits for the project at `path`.
    fn drop_waiting(&mut self, path: &Path) {
        self.waiting.retain(|job| job.path != path);
        self.renewing.take_if(|(renewed, _)| renewed == path);
    }
}

/// What the render worker reports.
#[derive(Debug, Clone)]
pub enum Event {
    /// The worker runs and takes jobs through this queue.
    Started(Queue),
    /// The row of a data came into view on the page of its project, or left it.
    InView(PathBuf, project::DataId, bool),
    /// A job that only built a part ended.
    Freed,
    /// The project stored at this folder is read, to render the data of it next.
    Read(PathBuf, project::DataId, project::BranchId, Loaded),
    Rendered(
        PathBuf,
        project::DataId,
        project::BranchId,
        Rendered,
        Option<Content>,
    ),
}

/// Job queue of the render worker.
#[derive(Clone)]
pub struct Queue(mpsc::UnboundedSender<Job>);

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

/// Where the document of a job lies in the project, by which waiting jobs are ordered.
struct DocumentOrder {
    id: project::DocumentId,
    path: project::Path,
    depth: usize,
    name: String,
}

impl DocumentOrder {
    fn of(view: &project::ProjectView, data: project::DataId) -> Option<Self> {
        let id = view.owner_of(data)?;
        let path = view.open_document(id)?.path()?.clone();
        Some(Self {
            id,
            depth: workspace_kit::ui::library::folder_names(&path.parent()).len(),
            name: path.get_name().to_lowercase(),
            path,
        })
    }
}

/// Render of one data of the project at `path`.
struct Job {
    path: PathBuf,
    source: Source,
    /// Unknown before a stored project is read. Kept, since finding it searches all documents
    /// and every free worker orders all waiting jobs.
    document: Option<DocumentOrder>,
    data: project::DataId,
    /// The branch it shows.
    branch: project::BranchId,
    /// The data it places, directly or through others, still to be built before it.
    parts: Vec<project::DataId>,
    /// Whether it renders the data, or only builds it.
    renders: bool,
}

/// Where a render takes its project from.
#[derive(Clone)]
enum Source {
    Loaded(Loaded),
    /// The stored log, to be read with these modules, for a project that is not open.
    Stored(project::ModuleRegistry, Arc<model_cache::ModelCache>),
}

/// A project to render from, its models built in `cache`.
#[derive(Clone)]
pub struct Loaded {
    view: Arc<project::ProjectView>,
    cache: Arc<model_cache::ModelCache>,
    /// Whether it holds every attachment its log names.
    whole: bool,
}

impl std::fmt::Debug for Loaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loaded").finish_non_exhaustive()
    }
}

impl Loaded {
    /// The project stored at `path` on `branch`, without its kept drafts, which no thumbnail shows.
    #[allow(clippy::future_not_send)]
    async fn stored(
        path: &Path,
        branch: project::BranchId,
        reg: &project::ModuleRegistry,
        cache: Arc<model_cache::ModelCache>,
    ) -> Result<Self, storage::files::LoadError> {
        let bytes = storage::fs::store().read(&storage::layout::log_path(path))?;
        let mut project = storage::files::deserialize_project(&bytes, reg)?;
        project.switch_branch(branch);
        let root = storage::layout::projects_root();
        for id in project.missing_attachments() {
            let read = storage::fs::store()
                .read_blob(&storage::layout::attachment_path(&root, id))
                .await
                .and_then(|stored| storage::layout::stored_attachment(&stored));
            match read {
                Ok(bytes) => {
                    if let Err(e) = project.insert_attachment(id, bytes) {
                        log::error!("the stored attachment {id} is unusable: {e}");
                    }
                }
                Err(e) => log::error!("reading the attachment {id} failed: {e}"),
            }
        }
        Ok(Self {
            view: Arc::new(project.create_view(reg)?),
            cache,
            whole: project.missing_attachments().is_empty(),
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn build(&self, data: project::DataId) -> std::future::Ready<()> {
        let _ = self.cache.built(&self.view, data);
        std::future::ready(())
    }

    /// Waits until the model cache's worker built the model, without blocking the page.
    #[cfg(target_arch = "wasm32")]
    async fn build(&self, data: project::DataId) {
        loop {
            let landed = workspace_kit::background::landed();
            match self.cache.built_soon(&self.view, data) {
                model_cache::Soon::Built(_) | model_cache::Soon::Failed => return,
                model_cache::Soon::Building => landed.await,
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::future_not_send)]
    async fn render(&self, data: project::DataId) -> Rendered {
        render_soon(&self.cache, &self.view, data).await
    }

    /// Renders once the model cache's worker built the model, which the page waits for without blocking.
    #[cfg(target_arch = "wasm32")]
    async fn render(&self, data: project::DataId) -> Rendered {
        if let Some(drawn) = drawn(&self.cache, &self.view, data) {
            return drawn.await;
        }
        if let Some(rendered) = unbuilt(&self.cache, &self.view, data) {
            return rendered;
        }
        let mut awaited = model_cache::Awaited::default();
        loop {
            let landed = workspace_kit::background::landed();
            match awaited.built_now(&self.cache, &self.view, data) {
                model_cache::Soon::Built(_) if self.cache.is_partial(&self.view, data) => {
                    return Rendered::Failed
                }
                model_cache::Soon::Built(built) => return rendered(&self.view, data, built),
                model_cache::Soon::Failed => return Rendered::Failed,
                model_cache::Soon::Building => landed.await,
            }
        }
    }
}

impl Job {
    fn of(&self, path: &Path, data: project::DataId) -> bool {
        self.data == data && self.path == path
    }

    #[allow(clippy::future_not_send)]
    async fn run(self) -> Event {
        let Self {
            path,
            source,
            data,
            branch,
            renders,
            ..
        } = self;
        let loaded = match source {
            Source::Loaded(loaded) => loaded,
            Source::Stored(reg, cache) => {
                return match Loaded::stored(&path, branch, &reg, cache).await {
                    Ok(loaded) => Event::Read(path, data, branch, loaded),
                    Err(e) => {
                        log::error!("rendering a thumbnail of {} failed: {e}", path.display());
                        Event::Rendered(path, data, branch, Rendered::Failed, None)
                    }
                };
            }
        };
        if !renders {
            loaded.build(data).await;
            return Event::Freed;
        }
        let rendered = loaded.render(data).await;
        // A missing attachment may still arrive and a step left out build again, which changes no content.
        let whole = loaded.whole && !loaded.cache.is_partial(&loaded.view, data);
        let content = Contents::new(&loaded.view).of(data).filter(|_| whole);
        if let Err(e) = store(&path, data, branch, &rendered, content.as_ref()) {
            log::error!("storing a thumbnail failed: {e}");
        }
        Event::Rendered(path, data, branch, rendered, content)
    }
}

/// Removes the stored thumbnails of the deleted `branch` of the project at `path`. Those of Main
/// carry no branch, so they stay.
pub fn remove_of_branch(path: &Path, branch: project::BranchId) {
    let store = storage::fs::store();
    let root = storage::layout::projects_root();
    let ends = ["png", "json"].map(|kind| format!("-{}.{kind}", branch.uuid()));
    let listed = store.list(&storage::layout::project_thumbnails_dir(&root, path));
    for entry in listed.unwrap_or_default() {
        let name = entry.path.file_name().and_then(std::ffi::OsStr::to_str);
        if name.is_some_and(|name| ends.iter().any(|end| name.ends_with(end))) {
            let _ = store.remove_file(&entry.path);
        }
    }
}

/// What `data` places, directly or through others, each after what it places itself.
fn parts_of(view: &project::ProjectView, data: project::DataId) -> Vec<project::DataId> {
    fn visit(
        view: &project::ProjectView,
        data: project::DataId,
        seen: &mut HashSet<project::DataId>,
        parts: &mut Vec<project::DataId>,
    ) {
        for part in view.references(data) {
            if seen.insert(part) {
                visit(view, part, seen, parts);
                parts.push(part);
            }
        }
    }
    let mut parts = Vec::new();
    visit(view, data, &mut HashSet::from([data]), &mut parts);
    parts
}

/// How thumbnails look. Raise it whenever the same model renders to another picture or a kind
/// starts to render, so every stored thumbnail counts as outdated.
const LOOK: u32 = 2;

/// Renders of one content the Projects page starts without seeing one finish, so a model that
/// ends the app or never finishes doesn't do so at every start.
const MAX_STARTS: u32 = 3;

/// What a stored thumbnail of one branch shows, kept beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Note {
    look: u32,
    content: Content,
    /// Hash of the file of the thumbnail, `None` when there is none, so a note never speaks for
    /// a file another window or version wrote.
    file: Option<String>,
    /// The build of the app in which the model failed to build, so the file is an older one.
    failed_in: Option<String>,
    /// Renders of the content the Projects page started and that have not finished.
    starts: u32,
}

impl Note {
    fn read(project: &Path, data: project::DataId, branch: project::BranchId) -> Option<Self> {
        let root = storage::layout::projects_root();
        let path = storage::layout::thumbnail_note_path(&root, project, data, branch);
        serde_json::from_slice(&storage::fs::store().read(&path).ok()?).ok()
    }

    fn write(
        &self,
        project: &Path,
        data: project::DataId,
        branch: project::BranchId,
    ) -> std::io::Result<()> {
        let root = storage::layout::projects_root();
        let path = storage::layout::thumbnail_note_path(&root, project, data, branch);
        if let Some(dir) = path.parent() {
            storage::fs::store().create_dir_all(dir)?;
        }
        storage::fs::store().write_atomic(&path, &serde_json::to_vec(self)?)
    }

    /// Whether a render of the content finished and left `file`.
    fn holds(&self, file: Option<&[u8]>) -> bool {
        self.look == LOOK
            && self.starts == 0
            && self.file == file.map(hash)
            && self
                .failed_in
                .as_ref()
                .is_none_or(|build| build == crate::BUILD_ID)
    }
}

/// Notes beside the stored thumbnail of `data` on `branch` that a render of `content` starts, `false` when
/// too many did without finishing.
fn note_start(
    project: &Path,
    data: project::DataId,
    branch: project::BranchId,
    content: &Content,
) -> bool {
    let before = Note::read(project, data, branch)
        .filter(|note| note.look == LOOK && note.content == *content);
    let starts = before.map_or(0, |note| note.starts) + 1;
    if starts > MAX_STARTS {
        return false;
    }
    let note = Note {
        look: LOOK,
        content: content.clone(),
        file: None,
        failed_in: None,
        starts,
    };
    if let Err(e) = note.write(project, data, branch) {
        log::error!("noting the render of a thumbnail failed: {e}");
    }
    true
}

fn hash(file: &[u8]) -> String {
    storage::fs::Revision::of(file).hex()
}

/// Renders running at once, leaving cores free for a document opened meanwhile. The browser runs
/// one, as the Web Worker of a project builds one model at a time. The lines of a drawing are
/// worked out on threads of their own besides.
const RENDERS_AT_ONCE: usize = if cfg!(target_arch = "wasm32") { 1 } else { 4 };

/// Runs the jobs sent to the queue it starts with, a few at once on their own
/// threads, or one at a time in the browser.
fn worker() -> impl Stream<Item = Event> {
    let (queue, jobs) = mpsc::unbounded::<Job>();
    #[cfg(not(target_arch = "wasm32"))]
    let rendered = jobs.flat_map_unordered(RENDERS_AT_ONCE, |job| {
        let (done, result) = oneshot::channel();
        let (path, data, branch) = (job.path.clone(), job.data, job.branch);
        let died = if job.renders {
            Event::Rendered(path, data, branch, Rendered::Failed, None)
        } else {
            Event::Freed
        };
        workspace_kit::background::spawn_kernel_work(move || {
            let _ = done.send(block_on(job.run()));
        });
        let result = result.map(|result| result.unwrap_or(died));
        result.into_stream()
    });
    #[cfg(target_arch = "wasm32")]
    let rendered = jobs.then(|job| async move {
        yield_to_browser().await;
        job.run().await
    });
    stream::once(std::future::ready(Event::Started(Queue(queue)))).chain(rendered)
}

/// Lets the browser handle input and draw before the next render blocks it.
#[cfg(target_arch = "wasm32")]
#[allow(clippy::future_not_send)]
async fn yield_to_browser() {
    let timeout = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window()
            .expect("the app runs in a browser window")
            .set_timeout_with_callback(&resolve);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(timeout).await;
}

pub fn subscription() -> iced::Subscription<Message> {
    iced::Subscription::run(worker).map(Message::Thumbnails)
}

impl std::fmt::Debug for Thumbnails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Thumbnails")
            .field("projects", &self.projects.len())
            .finish_non_exhaustive()
    }
}

/// The thumbnail of `data` of `view`, for the harness.
#[cfg(all(debug_driver, not(target_arch = "wasm32")))]
pub fn render(
    cache: &Arc<model_cache::ModelCache>,
    view: &Arc<project::ProjectView>,
    data: project::DataId,
) -> Rendered {
    block_on(render_soon(cache, view, data))
}

/// The thumbnail of `data` of `view`, built in `cache` where asked. A model that leaves out a
/// step, also of a part it places, fails, so the last thumbnail stays.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::future_not_send)]
async fn render_soon(
    cache: &Arc<model_cache::ModelCache>,
    view: &Arc<project::ProjectView>,
    data: project::DataId,
) -> Rendered {
    if let Some(drawn) = drawn(cache, view, data) {
        return drawn.await;
    }
    unbuilt(cache, view, data).unwrap_or_else(|| {
        let built = cache.built(view, data);
        if cache.is_partial(view, data) {
            return Rendered::Failed;
        }
        rendered(view, data, built)
    })
}

/// The thumbnail the workspace of `data` draws itself, `None` when it shows a model.
fn drawn(
    cache: &Arc<model_cache::ModelCache>,
    view: &Arc<project::ProjectView>,
    data: project::DataId,
) -> Option<workspace_kit::kinds::Drawn> {
    crate::workspaces::kind_of(view.module_of(data)?)?.thumbnail(cache, view, data)
}

/// What `data` of `view` renders to without building, `None` when `cache` builds a model of it.
fn unbuilt(
    cache: &model_cache::ModelCache,
    view: &project::ProjectView,
    data: project::DataId,
) -> Option<Rendered> {
    if view.owner_of(data).is_none() {
        return Some(Rendered::Failed);
    }
    cache
        .kinds()
        .of_data(view, data)
        .is_none()
        .then_some(Rendered::Empty)
}

/// Rasterizes `built`, the model of `data` in `view`, with the mesh sent along with it when it
/// has one.
fn rendered(
    view: &project::ProjectView,
    data: project::DataId,
    built: Result<
        Arc<modeling_module::persistent_data::BuiltModel>,
        assembly_module::build::SourceError,
    >,
) -> Rendered {
    let Ok(built) = built else {
        return Rendered::Failed;
    };
    if !built.errors.is_empty() {
        return Rendered::Failed;
    }
    let sent = built
        .derived
        .get(model_mesh::rich_mesh::RichMesh::from_bytes);
    let pixels = match sent {
        Some(sent) if !sent.mesh.indices.is_empty() => {
            let positions: Vec<[f64; 3]> = sent
                .mesh
                .vertices
                .iter()
                .map(|v| v.as_dvec3().to_array())
                .collect();
            let indices: Vec<usize> = sent.mesh.indices.iter().map(|i| *i as usize).collect();
            let bases = bases(materials::of_bodies(view, data, &built));
            let base = |triangle: usize| {
                let body = sent.bodies[indices[triangle * 3]] as usize;
                bases.get(body).copied().unwrap_or(thumbnail::BASE)
            };
            Some(pixels(&positions, &indices, base))
        }
        Some(_) => None,
        None => render_shape(
            &built.shape,
            &bases(materials::of_solids(view, data, &built)),
        ),
    };
    pixels.map_or(Rendered::Empty, Rendered::Image)
}

/// The color each of `bodies` draws in.
fn bases(bodies: Vec<Option<Arc<materials::Resolved>>>) -> Vec<[f32; 3]> {
    bodies
        .into_iter()
        .map(|body| {
            body.and_then(|body| body.look())
                .map_or(thumbnail::BASE, |look| {
                    thumbnail::material_base(materials::srgb8(look.base_color))
                })
        })
        .collect()
}

fn pixels(positions: &[[f64; 3]], indices: &[usize], base: impl Fn(usize) -> [f32; 3]) -> Vec<u8> {
    thumbnail::render(
        positions,
        indices,
        base,
        thumbnail::WIDTH,
        thumbnail::HEIGHT,
    )
}

/// Thumbnail pixels of `shape`, its n-th solid in the n-th of `bases` and everything else in the
/// color of a body without a material. `None` when it has no faces to show.
fn render_shape(shape: &occara::shape::Shape, bases: &[[f32; 3]]) -> Option<Vec<u8>> {
    if shape.is_null() {
        return None;
    }
    let deflection = modeling_module::VIEW_DEFLECTION;
    let mesh = if shape.triangulated(deflection) {
        shape.mesh_mapped(deflection)
    } else {
        // Threads of the native build mesh a copy, never the triangulations the views share.
        #[cfg(not(target_arch = "wasm32"))]
        let shape = &shape.deep_copy().ok()?;
        shape.triangulate_bounded(deflection).ok()?;
        shape.mesh_mapped(deflection)
    }
    .ok()?;
    if mesh.indices().is_empty() {
        return None;
    }
    let bases = triangle_bases(shape, &mesh, bases);
    let base = |triangle: usize| bases.get(triangle).copied().unwrap_or(thumbnail::BASE);
    Some(pixels(mesh.vertices(), mesh.indices(), base))
}

/// The color of each triangle of `mesh`, a mesh of `shape` or of a copy of it, from the color of
/// each solid.
fn triangle_bases(
    shape: &occara::shape::Shape,
    mesh: &occara::shape::MappedMesh,
    solids: &[[f32; 3]],
) -> Vec<[f32; 3]> {
    use occara::shape::Shape;
    if solids.iter().all(|base| *base == thumbnail::BASE) {
        return Vec::new();
    }
    let of_face: HashMap<u64, [f32; 3]> = shape
        .solids()
        .iter()
        .zip(solids)
        .flat_map(|(solid, base)| {
            solid
                .faces()
                .map(|face| (Shape::from_face(&face).identity_hash(), *base))
        })
        .collect();
    let mut bases = vec![thumbnail::BASE; mesh.indices().len() / 3];
    for (span, face) in mesh.face_spans().iter().zip(shape.faces()) {
        if let Some(base) = of_face.get(&Shape::from_face(&face).identity_hash()) {
            bases[span.start / 3..(span.start + span.count) / 3].fill(*base);
        }
    }
    bases
}

/// Stores what `data` on `branch` of `project` rendered to with a note of the `content` it shows, dropping
/// the thumbnail an older version stored. A failed render leaves the last good one.
fn store(
    project: &Path,
    data: project::DataId,
    branch: project::BranchId,
    rendered: &Rendered,
    content: Option<&Content>,
) -> Result<(), image::ImageError> {
    let root = storage::layout::projects_root();
    let path = storage::layout::thumbnail_path(&root, project, data, branch);
    // The older version knew no branches, so it showed Main.
    let shared = (branch == project::BranchId::main())
        .then(|| storage::layout::shared_thumbnail_path(&root, data));
    let file = match rendered {
        Rendered::Image(pixels) => {
            if let Some(dir) = path.parent() {
                storage::fs::store().create_dir_all(dir)?;
            }
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png).write_image(
                pixels,
                thumbnail::WIDTH,
                thumbnail::HEIGHT,
                image::ExtendedColorType::Rgba8,
            )?;
            storage::fs::store().write_atomic(&path, &png)?;
            if let Some(shared) = &shared {
                let _ = storage::fs::store().remove_file(shared);
            }
            Some(png)
        }
        Rendered::Empty => {
            for file in std::iter::once(&path).chain(&shared) {
                let _ = storage::fs::store().remove_file(file);
            }
            None
        }
        Rendered::Failed => storage::fs::store().read(&path).ok(),
    };
    if let Some(content) = content {
        let note = Note {
            look: LOOK,
            content: content.clone(),
            file: file.as_deref().map(hash),
            failed_in: matches!(rendered, Rendered::Failed).then(|| crate::BUILD_ID.to_string()),
            starts: 0,
        };
        note.write(project, data, branch)?;
    }
    Ok(())
}

fn picture(file: &[u8]) -> Option<iced::widget::image::Handle> {
    let pixels = image::load_from_memory_with_format(file, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    Some(iced::widget::image::Handle::from_rgba(
        pixels.width(),
        pixels.height(),
        pixels.into_raw(),
    ))
}

impl App {
    /// Renders the data on screen when it changed while shown, for leaving its tab.
    pub(crate) fn refresh_shown_thumbnail(&mut self) {
        let (Some(index), Some(path)) = (self.active_doc, self.project_path()) else {
            return;
        };
        let (path, data) = (path.to_path_buf(), self.tabs[index].data);
        let unchanged = (self.thumbnails.last_refresh.as_ref()).is_some_and(|last| {
            last.project == path && last.data == data && !self.drawing_changed(last.seen)
        });
        if !unchanged {
            self.refresh_with_users(&path, data);
        }
        self.note_refresh(path, data);
    }

    /// Notes that the thumbnail of `data` on screen is that of the project as it is now.
    fn note_refresh(&mut self, path: PathBuf, data: project::DataId) {
        self.thumbnails.last_refresh = Some(LastRefresh {
            project: path,
            data,
            at: Instant::now(),
            seen: self.log_mark(),
            parts: parts_inside(&self.project_view, data),
        });
    }

    /// Renders `data` and every data placing or drawing it. Of the parts modeled inside it, renders
    /// those reading its parameters with what draws them, and what draws one that came or went
    /// since `data` was last rendered.
    pub(crate) fn refresh_with_users(&mut self, path: &Path, data: project::DataId) {
        let Some(view) = self.project_view_of(path) else {
            return;
        };
        let mut outdated = view.users(data);
        if let Some(last) = (self.thumbnails.last_refresh.as_ref())
            .filter(|last| last.project == path && last.data == data)
        {
            for part in last.parts.symmetric_difference(&parts_inside(view, data)) {
                outdated.extend(view.users(*part));
            }
        }
        if let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) {
            let assembly = assembly.persistent;
            for parameter in assembly.parameters().iter() {
                for part in documents::reading_parts(view, assembly, &parameter.name) {
                    outdated.insert(part);
                    outdated.extend(view.users(part));
                }
            }
        }
        outdated.remove(&data);
        self.refresh_thumbnail(path, data);
        for data in outdated {
            self.refresh_thumbnail(path, data);
        }
    }

    /// Renders every data of the project at `path` that may build differently than in `before`.
    pub(crate) fn refresh_outdated(
        &mut self,
        path: &std::path::Path,
        before: &project::ProjectView,
    ) {
        let outdated = self
            .project_view_of(path)
            .map_or_default(|view| view.outdated_since(before));
        for data in outdated {
            self.refresh_thumbnail(path, data);
        }
    }

    /// Renders the documents of the project at `path` that import one of
    /// `attachments` or write with it, which a render before their arrival showed without them.
    pub(crate) fn refresh_importers(
        &mut self,
        path: &Path,
        attachments: &std::collections::BTreeSet<project::AttachmentId>,
    ) {
        use modeling_module::operation::ModelingOperation;
        let Some(view) = self.project_view_of(path).map(Arc::clone) else {
            return;
        };
        let importers: Vec<project::DataId> = view
            .documents()
            .filter(|document| {
                document
                    .open_data_by_type::<ModelingModule>()
                    .next()
                    .is_some_and(|design| {
                        design
                            .persistent
                            .steps()
                            .iter()
                            .any(|step| match &step.operation {
                                ModelingOperation::Import(import) => {
                                    attachments.contains(&import.attachment)
                                        || import
                                            .names
                                            .is_some_and(|names| attachments.contains(&names))
                                }
                                ModelingOperation::Sketch(sketch) => {
                                    sketch.font_files().iter().any(|f| attachments.contains(f))
                                }
                                _ => false,
                            })
                    })
            })
            .map(|document| document.primary())
            .collect();
        for data in importers {
            self.refresh_with_users(path, data);
        }
    }

    /// The primary data of `document` of the project at `path`, read from the loaded project or
    /// the Projects page listing.
    fn primary_of(&self, path: &Path, document: project::DocumentId) -> Option<project::DataId> {
        self.project_view_of(path)
            .and_then(|view| Some(view.open_document(document)?.primary()))
            .or_else(|| Some(self.listed_document(path, document)?.primary))
    }

    fn listed_document(
        &self,
        path: &Path,
        document: project::DocumentId,
    ) -> Option<&workspace_kit::ui::library::DocumentEntry> {
        let documents = self.home_listing.project(path)?.documents.shown();
        documents.iter().find(|entry| entry.id == document)
    }

    /// Preview of a document of the project at `path` at the given size.
    pub(crate) fn document_preview(
        &self,
        path: &Path,
        document: project::DocumentId,
        width: f32,
        height: f32,
    ) -> iced::Element<'static, Message> {
        self.preview(
            path,
            self.primary_of(path, document),
            self.kind_of(path, document),
            width,
            height,
        )
    }

    /// The thumbnail of `data`, or the icon of its `kind` where it has none or would not read.
    pub(crate) fn preview(
        &self,
        path: &Path,
        data: Option<project::DataId>,
        kind: Option<Kind>,
        width: f32,
        height: f32,
    ) -> iced::Element<'static, Message> {
        let handle = data
            .filter(|_| kind.is_none_or(|kind| kind.thumbnail_reads_at(width)))
            .and_then(|data| self.thumbnails.handles(path).get(&data));
        icara::thumbnail(handle, Kind::placeholder(kind), width, height)
    }

    /// The kind of `document` of the project at `path`, read from the loaded project or the
    /// Projects page listing.
    fn kind_of(&self, path: &Path, document: project::DocumentId) -> Option<Kind> {
        self.project_view_of(path)
            .and_then(|view| Some(view.open_document(document)?.kind()))
            .or_else(|| Some(self.listed_document(path, document)?.kind))
            .flatten()
            .and_then(crate::workspaces::kind_of)
    }

    /// The branch the project at `path` shows, Main while it is not listed.
    pub(crate) fn branch_showing(&self, path: &Path) -> project::BranchId {
        self.project_of(path)
            .map(|(project, _)| project.current_branch())
            .or_else(|| Some(self.home_listing.project(path)?.branch))
            .unwrap_or_default()
    }

    /// The document whose thumbnail stands for the project of `card`.
    pub(crate) fn card_document<'a>(&self, card: &'a ProjectCard) -> Option<&'a DocumentEntry> {
        self.on_card(card).shown
    }

    /// What `card` shows: its main document, or the next one by standing once those before are
    /// known to have no thumbnail. Until then it keeps the one it showed last.
    fn on_card<'a>(&self, card: &'a ProjectCard) -> OnCard<'a> {
        let main = card.main_document();
        let shows = |shown, awaited| OnCard { shown, awaited };
        let Some(of) = self.thumbnails.projects.get(&card.path) else {
            return shows(main, main);
        };
        let has_one = |document: &DocumentEntry| of.handles.contains_key(&document.primary);
        if main.is_none_or(has_one) {
            return shows(main, None);
        }
        let first = card.by_standing().into_iter().find(|document| {
            let content = card.contents.get(&document.primary);
            !of.has_none(document.primary, content)
        });
        match first {
            None => shows(main, None),
            Some(first) if has_one(first) => shows(Some(first), None),
            Some(first) => {
                let before = card
                    .documents
                    .shown()
                    .iter()
                    .find(|document| of.on_card == Some(document.primary) && has_one(document));
                shows(before.or(Some(first)), Some(first))
            }
        }
    }

    /// The thumbnail the card of `project` waits for, then the one it shows.
    fn card_thumbnails<'a>(
        &self,
        project: &'a ProjectCard,
    ) -> impl Iterator<Item = (&'a Path, project::DataId)> {
        let OnCard { shown, awaited } = self.on_card(project);
        let awaited = awaited.map(|document| document.primary);
        let shown = shown.map(|document| document.primary);
        let shown = shown.filter(|shown| Some(*shown) != awaited);
        let path = project.path.as_path();
        awaited
            .into_iter()
            .chain(shown)
            .map(move |data| (path, data))
    }

    /// Loads the stored thumbnails the cards choose from.
    pub(crate) fn load_card_thumbnails(&mut self) {
        let cards = self.home_listing.projects.iter();
        let paths: Vec<PathBuf> = cards.map(|card| card.path.clone()).collect();
        for path in paths {
            self.load_card_thumbnail(&path);
        }
    }

    /// Loads the stored thumbnails the card of the project at `path` chooses from, and notes the
    /// one it shows.
    fn load_card_thumbnail(&mut self, path: &Path) {
        let listed = self.home_listing.project(path);
        // One that still waits for its log may not know its documents yet.
        if listed.is_some_and(|card| !card.waits())
            && !std::mem::replace(&mut self.thumbnails.of(path).card_searched, true)
        {
            self.load_first_on_card(path);
        }
        while let Some(card) = self.home_listing.project(path) {
            let OnCard { shown, awaited } = self.on_card(card);
            let [shown, awaited] = [shown, awaited].map(|document| document.map(|d| d.primary));
            let of = self.thumbnails.of(path);
            of.on_card = shown.filter(|shown| of.handles.contains_key(shown));
            match awaited {
                Some(awaited) if !of.looked_up.contains(&awaited) => {
                    self.load_data_thumbnail(path, awaited);
                }
                _ => return,
            }
        }
    }

    /// Loads what the card of the project at `path` shows at first: the first stored thumbnail by
    /// standing, so a main document made last leaves the card a thumbnail.
    fn load_first_on_card(&mut self, path: &Path) {
        let Some(card) = self.home_listing.project(path) else {
            return;
        };
        let standing = card.by_standing().into_iter();
        let standing: Vec<_> = standing.map(|document| document.primary).collect();
        for data in standing {
            self.load_data_thumbnail(path, data);
            let of = self.thumbnails.of(path);
            if of.handles.contains_key(&data) {
                of.on_card = Some(data);
                return;
            }
        }
    }

    /// Loads the stored thumbnails a dropdown shows, each of the given data or of the primary data
    /// of the document, and renders the outdated ones next.
    pub(crate) fn load_dropdown_thumbnails(
        &mut self,
        rows: Vec<(PathBuf, project::DocumentId, Option<project::DataId>)>,
    ) {
        let rows: Vec<_> = rows
            .into_iter()
            .filter_map(|(path, document, data)| {
                let data = data.or_else(|| self.primary_of(&path, document))?;
                Some((path, data))
            })
            .collect();
        for (path, data) in &rows {
            self.load_data_thumbnail(path, *data);
        }
        self.thumbnails.dropdown = rows;
    }

    /// Loads the stored thumbnail of `data` of the project at `path`, once. The one an older
    /// version stored stands in until the project renders its own.
    pub(crate) fn load_data_thumbnail(&mut self, path: &Path, data: project::DataId) {
        if !self.thumbnails.of(path).looked_up.insert(data) {
            return;
        }
        let branch = self.branch_showing(path);
        let of = self.thumbnails.of(path);
        let root = storage::layout::projects_root();
        let read = |path: &Path| storage::fs::store().read(path).ok();
        let own = read(&storage::layout::thumbnail_path(&root, path, data, branch));
        let note = Note::read(path, data, branch);
        if let Some(note) = note.filter(|note| note.holds(own.as_deref())) {
            of.rendered.insert(data, note.content);
        }
        // The older version knew no branches, so it showed Main.
        let shared = || {
            let file = storage::layout::shared_thumbnail_path(&root, data);
            (branch == project::BranchId::main()).then(|| read(&file))?
        };
        let handle = own.as_deref().and_then(picture);
        if let Some(handle) = handle.or_else(|| picture(&shared()?)) {
            of.handles.insert(data, handle);
        }
    }

    /// Renders the thumbnail of a data of the open project at `path`,
    /// again once the render already running for it finishes.
    pub(crate) fn refresh_thumbnail(&mut self, path: &Path, data: project::DataId) {
        let (Some((project, view)), Some(cache)) =
            (self.project_of(path), self.model_cache_of(path))
        else {
            return;
        };
        let source = Source::Loaded(Loaded {
            view: Arc::clone(view),
            cache: Arc::clone(cache),
            whole: project.missing_attachments().is_empty(),
        });
        let branch = project.current_branch();
        self.submit_render(path, data, branch, source);
    }

    fn submit_render(
        &mut self,
        path: &Path,
        data: project::DataId,
        branch: project::BranchId,
        source: Source,
    ) {
        #[cfg(debug_driver)]
        {
            self.thumbnails.asked_for += 1;
        }
        let (document, parts) = match &source {
            Source::Loaded(Loaded { view, .. }) => {
                (DocumentOrder::of(view, data), parts_of(view, data))
            }
            Source::Stored(..) => (None, Vec::new()),
        };
        let waiting = &mut self.thumbnails.waiting;
        if let Some(job) = waiting.iter_mut().find(|job| job.of(path, data)) {
            job.source = source;
            job.document = document;
            job.branch = branch;
            job.parts = parts;
            self.thumbnails.of(path).running.insert(data, branch);
            return;
        }
        let of = self.thumbnails.of(path);
        if of.running.contains_key(&data) {
            of.queued.insert(data);
            return;
        }
        of.running.insert(data, branch);
        self.thumbnails.waiting.push(Job {
            path: path.to_path_buf(),
            source,
            document,
            data,
            branch,
            parts,
            renders: true,
        });
    }

    /// Whether the user waits for the model of the tab on screen, or is likely to with the next
    /// change of an open draft.
    pub(crate) fn user_waits(&self) -> bool {
        if self.active_tab != crate::home::ActiveTab::Document {
            return false;
        }
        self.tab().is_some_and(|tab| {
            let host = tab.host.as_ref().map(|host| host.at.around);
            crate::workspaces::kinds().has_draft(&self.project_view, tab.data)
                || std::iter::once(tab.data)
                    .chain(host)
                    .any(|data| self.model_cache.building(data))
        })
    }

    /// Hands the render worker the next jobs, as many as it runs at once, and none while the
    /// user waits for a model, which a render would hold up.
    pub(crate) fn start_waiting_thumbnails(&mut self) {
        if self.thumbnails.waiting.is_empty() || self.user_waits() {
            return;
        }
        while self.thumbnails.rendering < RENDERS_AT_ONCE {
            let Some(Queue(queue)) = self.thumbnails.queue.clone() else {
                return;
            };
            let Some(job) = self.next_job() else {
                return;
            };
            let _ = queue.unbounded_send(job);
        }
    }

    /// Takes the job to run next: what is on screen from top to bottom, then the other documents
    /// of the page's folder, then those of its project, the main one first, then the rest. An
    /// assembly whose parts are still to be built comes after the others on screen, and its parts
    /// come before it.
    fn next_job(&mut self) -> Option<Job> {
        let (page, folder) = match &self.home_view {
            crate::home::HomeView::Project { path, folder } => {
                (Some(path.as_path()), folder.as_ref())
            }
            _ => (None, None),
        };
        let rows = self.thumbnails.in_view.iter();
        let shown: Vec<_> = rows
            .filter(|(path, _)| page == Some(path))
            .map(|(path, data)| (path.as_path(), *data))
            .chain(self.thumbnails_on_screen())
            .collect();
        let waiting = &self.thumbnails.waiting;
        let mut mains = HashMap::new();
        for job in waiting {
            mains.entry(job.path.as_path()).or_insert_with(|| {
                let card = self.home_listing.project(&job.path)?;
                Some(card.main_document()?.primary)
            });
        }
        let groups = page.map(|page| self.document_groups(page));
        let rank = |index: &usize| {
            let job = &waiting[*index];
            let row = (job.path.as_path(), job.data);
            let place = shown.iter().position(|shown| *shown == row);
            let document = job.document.as_ref();
            let inside =
                document.is_some_and(|doc| folder.is_none_or(|folder| doc.path.is_inside(folder)));
            let group = groups
                .as_ref()
                .filter(|_| page == Some(job.path.as_path()))
                .and_then(|groups| groups.get(&document?.id).copied());
            (
                place.is_none(),
                self.thumbnails.parts_first() && !job.parts.is_empty(),
                place,
                page != Some(job.path.as_path()),
                !inside,
                mains.get(job.path.as_path()) != Some(&Some(job.data)),
                document.map_or(0, |doc| doc.depth),
                group,
                document.map(|doc| doc.name.as_str()),
            )
        };
        let next = (0..waiting.len()).min_by_key(rank)?;
        Some(self.thumbnails.take(next))
    }

    /// `preview` of the row of `data` on the page of the project at `path`, which says whether it
    /// is in view while its thumbnail waits.
    pub(crate) fn watched_row(
        &self,
        path: &Path,
        data: project::DataId,
        preview: iced::Element<'static, Message>,
    ) -> iced::Element<'static, Message> {
        if !self.thumbnails.waits(path, data) {
            return preview;
        }
        let in_view = {
            let path = path.to_path_buf();
            move |shown| Message::Thumbnails(Event::InView(path.clone(), data, shown))
        };
        iced::widget::sensor(preview)
            .key(data)
            .on_hide(in_view(false))
            .on_show(move |_| in_view(true))
            .into()
    }

    /// Forgets which rows were in view, for a page that shows others.
    pub(crate) fn forget_rows_in_view(&mut self) {
        self.thumbnails.in_view.clear();
    }

    /// The thumbnails an open dropdown and the cards of the Projects page show, from top to bottom.
    fn thumbnails_on_screen(&self) -> Vec<(&Path, project::DataId)> {
        let dropdown: &[_] = if self.home.recent_open || !self.home.search.text.is_empty() {
            &self.thumbnails.dropdown
        } else {
            &[]
        };
        dropdown
            .iter()
            .map(|(path, data)| (path.as_path(), *data))
            .chain(
                self.shown_cards()
                    .into_iter()
                    .flat_map(|card| self.card_thumbnails(card)),
            )
            .collect()
    }

    /// The thumbnails the Projects page shows, then those of the other cards.
    fn page_thumbnails(&self) -> Vec<(&Path, project::DataId)> {
        let mut thumbnails = self.thumbnails_on_screen();
        let cards = self.home_listing.projects.iter();
        for other in cards.flat_map(|card| self.card_thumbnails(card)) {
            if !thumbnails.contains(&other) {
                thumbnails.push(other);
            }
        }
        thumbnails
    }

    /// What `data` of the project at `path` is built from by the listing, when its thumbnail shows
    /// something else and nothing renders it yet.
    fn outdated(&self, path: &Path, data: project::DataId) -> Option<&Content> {
        let listed = self.home_listing.project(path)?.contents.get(&data)?;
        let of = self.thumbnails.projects.get(path)?;
        // One not read yet may show it.
        if !of.looked_up.contains(&data) {
            return None;
        }
        let settled = of.settled(data, listed) || of.given_up.get(&data) == Some(listed);
        (!settled).then_some(listed)
    }

    /// Renders the next outdated thumbnail of the Projects page, once the one before is done.
    /// The old one stays on screen until then.
    pub(crate) fn renew_thumbnails(&mut self) {
        if self.active_tab != crate::home::ActiveTab::Projects || self.thumbnails.renewing.is_some()
        {
            return;
        }
        let (path, data, branch) = loop {
            let next = self.page_thumbnails().into_iter().find_map(|(path, data)| {
                Some((path.to_path_buf(), data, self.outdated(path, data)?.clone()))
            });
            let Some((path, data, content)) = next else {
                return;
            };
            let branch = self.branch_showing(&path);
            // Its render would leave out a step the app closed on, and so give no thumbnail.
            let left_out = self
                .project_view_of(&path)
                .zip(self.model_cache_of(&path))
                .is_some_and(|(view, cache)| cache.parts_left_out(view).contains(&data));
            let of = self.thumbnails.of(&path);
            if !left_out && note_start(&path, data, branch, &content) {
                of.asked.insert(data, content);
                break (path, data, branch);
            }
            of.given_up.insert(data, content);
            self.load_card_thumbnail(&path);
        };
        self.thumbnails.renewing = Some((path.clone(), data));
        if self.project_view_of(&path).is_some() {
            self.refresh_thumbnail(&path, data);
        } else {
            let source = Source::Stored(self.reg.clone(), self.builds.model_cache());
            self.submit_render(&path, data, branch, source);
        }
    }

    /// Whether a thumbnail of the page on screen renders or waits for its turn.
    #[cfg(debug_driver)]
    pub(crate) fn page_thumbnails_rendering(&self) -> bool {
        let running = |path: &Path, data: project::DataId| {
            let of = self.thumbnails.projects.get(path);
            of.is_some_and(|of| of.running.contains_key(&data))
        };
        let cards = self.shown_cards().into_iter().any(|card| {
            self.card_thumbnails(card)
                .any(|(path, data)| running(path, data) || self.outdated(path, data).is_some())
        });
        let page = self
            .home_view
            .project_path()
            .and_then(|path| Some((path, self.project_view_of(path)?)));
        cards
            || page.is_some_and(|(path, view)| view.documents().any(|d| running(path, d.primary())))
    }

    /// Renders what the page's project lost when it forgot its thumbnails while another page was
    /// on screen.
    pub(crate) fn refresh_forgotten_thumbnails(&mut self) {
        let path = self.home_view.project_path();
        if path
            .is_some_and(|path| (self.thumbnails.projects.get(path)).is_some_and(|of| of.forgotten))
        {
            self.refresh_missing_thumbnails();
        }
    }

    /// Renders every document of the page's project whose thumbnail is missing or outdated.
    pub(crate) fn refresh_missing_thumbnails(&mut self) {
        if let Some(path) = self.home_view.project_path().map(PathBuf::from) {
            self.refresh_missing_thumbnails_in(&path);
        }
    }

    /// Renders every document and inline part of the project at `path` whose thumbnail is missing
    /// or shows something else than the project holds, but those with a step the app closed on
    /// while it built them.
    pub(crate) fn refresh_missing_thumbnails_in(&mut self, path: &Path) {
        let Some(view) = self.project_view_of(path).map(Arc::clone) else {
            return;
        };
        self.thumbnails.of(path).forgotten = false;
        // What waits from before the project opened renders with its models, built once for both.
        let waiting: Vec<_> = self
            .thumbnails
            .waiting
            .iter()
            .filter(|job| job.path == path)
            .map(|job| job.data)
            .collect();
        let left_out: HashSet<project::DataId> = self
            .model_cache_of(path)
            .map_or_default(|cache| cache.parts_left_out(&view))
            .into_iter()
            .flat_map(|part| std::iter::once(part).chain(view.users(part)))
            .collect();
        for data in waiting {
            if left_out.contains(&data) {
                (self.thumbnails.waiting).retain(|job| !job.of(path, data));
                self.thumbnails.of(path).running.remove(&data);
                (self.thumbnails.renewing).take_if(|(of, renewed)| of == path && *renewed == data);
            } else {
                self.refresh_thumbnail(path, data);
            }
        }
        let data: Vec<_> = view
            .documents()
            .flat_map(|d| {
                std::iter::once(d.primary()).chain(
                    view.open_data_by_id::<AssemblyModule>(d.primary())
                        .into_iter()
                        .flat_map(|a| a.persistent.parts().iter().map(|p| p.data)),
                )
            })
            .collect();
        let mut contents = Contents::new(&view);
        for data in data {
            self.load_data_thumbnail(path, data);
            let of = self.thumbnails.of(path);
            let Some(content) = contents.of(data) else {
                continue;
            };
            if !of.settled(data, &content) && !left_out.contains(&data) {
                of.asked.insert(data, content);
                self.refresh_thumbnail(path, data);
            }
        }
    }

    /// Renders `data` of the project at `path` when its thumbnail is missing or outdated.
    pub(crate) fn refresh_missing_thumbnail(&mut self, path: &Path, data: project::DataId) {
        self.load_data_thumbnail(path, data);
        let Some(view) = self.project_view_of(path) else {
            return;
        };
        let Some(content) = Contents::new(view).of(data) else {
            return;
        };
        let of = self.thumbnails.of(path);
        if !of.settled(data, &content) {
            of.asked.insert(data, content);
            self.refresh_thumbnail(path, data);
        }
    }

    /// Builds the parts of an assembly one by one before it, as the app in the browser does.
    #[cfg(debug_driver)]
    pub(crate) const fn build_parts_first(&mut self) {
        self.thumbnails.browser_order = true;
    }

    /// Runs the job that is next for the harness, which starts no render worker, `None` when none
    /// waits.
    #[cfg(all(debug_driver, not(target_arch = "wasm32")))]
    pub(crate) fn run_thumbnail_job(&mut self) -> Option<Event> {
        Some(block_on(self.next_job()?.run()))
    }

    /// Renders what waits for the render worker, for the harness, which starts none.
    #[cfg(all(debug_driver, not(target_arch = "wasm32")))]
    pub(crate) fn draw_waiting_thumbnails(&mut self) -> Vec<project::DataId> {
        let mut drawn = Vec::new();
        while let Some(event) = self.run_thumbnail_job() {
            if let Event::Rendered(_, data, ..) = &event {
                drawn.push(*data);
            }
            self.update_thumbnails(event);
        }
        drawn
    }

    /// Takes what the render worker reports.
    pub(crate) fn update_thumbnails(&mut self, event: Event) {
        let (path, data, branch, rendered, content) = match event {
            Event::Started(queue) => {
                self.thumbnails.queue = Some(queue);
                return;
            }
            Event::InView(path, data, shown) => {
                let row = (path, data);
                self.thumbnails.in_view.retain(|seen| *seen != row);
                if shown {
                    self.thumbnails.in_view.push(row);
                }
                return;
            }
            Event::Freed => {
                self.thumbnails.rendering -= 1;
                return;
            }
            Event::Read(path, data, branch, loaded) => {
                self.thumbnails.rendering -= 1;
                let of = self.thumbnails.projects.get_mut(&path);
                let of = of.filter(|of| of.running.get(&data) == Some(&branch));
                if let Some(of) = of {
                    of.queued.remove(&data);
                    of.running.remove(&data);
                    if self.project_view_of(&path).is_some() {
                        self.refresh_thumbnail(&path, data);
                    } else {
                        self.submit_render(&path, data, branch, Source::Loaded(loaded));
                    }
                }
                return;
            }
            Event::Rendered(path, data, branch, rendered, content) => {
                (path, data, branch, rendered, content)
            }
        };
        self.thumbnails.rendering -= 1;
        let Some(of) = self.thumbnails.projects.get_mut(&path) else {
            // The render of a project moved or deleted meanwhile stored under its old folder.
            self.forget_thumbnails(&path);
            return;
        };
        if of.running.get(&data) != Some(&branch) {
            // The project shows another branch since.
            return;
        }
        of.running.remove(&data);
        self.thumbnails
            .renewing
            .take_if(|(renewed, of)| *renewed == path && *of == data);
        if let Some(content) = content {
            // Kept when the render was of something newer than the listing asked for.
            if of.asked.get(&data) == Some(&content) {
                of.asked.remove(&data);
            }
            of.rendered.insert(data, content);
        } else {
            of.rendered.remove(&data);
        }
        match rendered {
            Rendered::Image(pixels) => {
                of.handles.insert(
                    data,
                    iced::widget::image::Handle::from_rgba(
                        thumbnail::WIDTH,
                        thumbnail::HEIGHT,
                        pixels,
                    ),
                );
            }
            Rendered::Empty => {
                of.handles.remove(&data);
            }
            Rendered::Failed => {}
        }
        let again = of.queued.remove(&data);
        if again {
            self.refresh_thumbnail(&path, data);
        }
        self.load_card_thumbnail(&path);
    }

    /// Moves the thumbnails of the project at `from` along to `to`, starting the renders
    /// running for it anew.
    pub(crate) fn move_thumbnails(&mut self, from: &Path, to: &Path) {
        self.thumbnails.drop_waiting(from);
        self.thumbnails.projects.remove(to);
        let root = storage::layout::projects_root();
        let [from_dir, to_dir] =
            [from, to].map(|project| storage::layout::project_thumbnails_dir(&root, project));
        if let Some(parent) = to_dir.parent() {
            let _ = storage::fs::store().create_dir_all(parent);
        }
        // Only what a project gone from `to` left there refuses the move.
        if storage::fs::store().rename(&from_dir, &to_dir).is_err() {
            let _ = storage::fs::store().remove_dir_all(&to_dir);
            let _ = storage::fs::store().rename(&from_dir, &to_dir);
        }
        let Some(mut of) = self.thumbnails.projects.remove(from) else {
            return;
        };
        let running = std::mem::take(&mut of.running);
        of.queued.clear();
        of.asked.clear();
        self.thumbnails.projects.insert(to.to_path_buf(), of);
        for data in running.into_keys() {
            self.refresh_thumbnail(to, data);
        }
    }

    /// Drops the thumbnails of the project at `path`, whose folder is gone or taken by another.
    pub(crate) fn forget_thumbnails(&mut self, path: &Path) {
        self.thumbnails.drop_waiting(path);
        self.thumbnails.projects.remove(path);
        let root = storage::layout::projects_root();
        let dir = storage::layout::project_thumbnails_dir(&root, path);
        let _ = storage::fs::store().remove_dir_all(&dir);
    }

    /// Whether the log from position `since` on holds more than comments, which no thumbnail shows.
    fn drawing_changed(&self, (dropped, since): (u64, usize)) -> bool {
        use project::{fixed::ANNOTATIONS_MODULE, Change, LogPayload};
        let comments = |change: &Change| match change {
            Change::EnsureData { module, .. } => *module == ANNOTATIONS_MODULE,
            Change::Transaction { id, .. } => {
                self.project_view.module_of(*id) == Some(ANNOTATIONS_MODULE)
            }
            _ => false,
        };
        dropped != self.project.times_dropped()
            || self.project.log().get(since..).is_none_or(|entries| {
                entries.iter().any(|entry| match entry.payload() {
                    LogPayload::NewSession { .. } => false,
                    LogPayload::Changes(changes) => !changes.iter().all(comments),
                    _ => true,
                })
            })
    }

    /// The data on screen changed since its last render, which [`Self::poll_thumbnails`] catches up on natively.
    pub(crate) fn thumbnail_outdated(&self) -> bool {
        cfg!(not(target_arch = "wasm32"))
            && self.active_doc.is_some()
            && self
                .thumbnails
                .last_refresh
                .as_ref()
                .is_some_and(|last| self.drawing_changed(last.seen))
    }

    /// Renders every data showing a body whose color changed since the last call, open or not. The
    /// data on screen follows once it is left, like after any change.
    fn refresh_recolored(&mut self) {
        let now = self
            .project_path()
            .map(|path| (path.to_path_buf(), Arc::clone(&self.project_view)));
        let before = std::mem::replace(&mut self.thumbnails.colors_of, now);
        let (Some((path, before)), Some((now_path, now))) = (before, &self.thumbnails.colors_of)
        else {
            return;
        };
        if path != *now_path {
            return;
        }
        let now = Arc::clone(now);
        let shown = self.active_doc.map(|index| self.tabs[index].data);
        self.refresh_recolored_in(&path, &before, &now, shown);
    }

    /// Renders every data of the project at `path` but `except` showing a body whose color changed
    /// from `before` to `now`.
    pub(crate) fn refresh_recolored_in(
        &mut self,
        path: &std::path::Path,
        before: &Arc<project::ProjectView>,
        now: &Arc<project::ProjectView>,
        except: Option<project::DataId>,
    ) {
        if Arc::ptr_eq(before, now) {
            return;
        }
        let mut stale = std::collections::BTreeSet::new();
        for part in materials::recolored(before, now) {
            stale.insert(part);
            stale.extend(now.users(part));
        }
        for data in stale {
            if Some(data) != except {
                self.refresh_thumbnail(path, data);
            }
        }
    }

    /// Notes the data on screen, and natively refreshes it once a minute while it changes.
    pub(crate) fn poll_thumbnails(&mut self) {
        self.refresh_recolored();
        let (Some(index), Some(path)) = (self.active_doc, self.project_path()) else {
            return;
        };
        let path = path.to_path_buf();
        let data = self.tabs[index].data;
        match &self.thumbnails.last_refresh {
            Some(last) if last.project == path && last.data == data => {
                if cfg!(not(target_arch = "wasm32"))
                    && last.at.elapsed() >= REFRESH
                    && self.drawing_changed(last.seen)
                {
                    self.refresh_with_users(&path, data);
                    self.note_refresh(path, data);
                }
            }
            _ => self.note_refresh(path, data),
        }
    }
}
