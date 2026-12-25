//! Data thumbnails: rendered from the model of each data on worker threads,
//! or between frames in the browser from models its Web Worker builds,
//! cached for each project in memory and under `.library/thumbnails`.

use crate::{App, Message};
use assembly_module::AssemblyModule;
use iced::futures::channel::mpsc;
#[cfg(not(target_arch = "wasm32"))]
use iced::futures::{channel::oneshot, FutureExt};
use iced::futures::{stream, Stream, StreamExt};
use iced::time::{Duration, Instant};
use image::ImageEncoder;
use modeling_module::ModelingModule;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use workspace_kit::kinds::Kind;
use workspace_kit::ui::library::{DocumentEntry, ProjectCard};
use workspace_kit::ui::thumbnail;

/// Shortest wait between refreshes of the document on screen.
const REFRESH: Duration = Duration::from_secs(60);

/// What rendering a document produced.
#[derive(Debug, Clone)]
pub enum Rendered {
    Image(Vec<u8>),
    /// The document holds no geometry.
    Empty,
    /// The model did not build, so the last good thumbnail stays.
    Failed,
}

type Handles = HashMap<project::DataId, iced::widget::image::Handle>;

/// Loaded thumbnails of the branch one project shows and the renders still running.
#[derive(Default)]
struct OfProject {
    handles: Handles,
    /// Data whose stored thumbnail was looked up already.
    looked_up: HashSet<project::DataId>,
    /// Data showing the thumbnail an older version stored for every project holding its id.
    shared: HashSet<project::DataId>,
    /// The branch the newest render of each data shows.
    running: HashMap<project::DataId, project::BranchId>,
    /// Data asked for while its render was running, redone once it finishes.
    queued: HashSet<project::DataId>,
    /// Data whose last render had nothing to show.
    blank: HashSet<project::DataId>,
}

/// The thumbnails of every project, by its folder, as a copy or an import holds the same data ids.
#[derive(Default)]
pub struct Thumbnails {
    projects: HashMap<PathBuf, OfProject>,
    /// What a project without thumbnails lends.
    none: Handles,
    /// Data on screen with its project, when it was shown or last rendered, and the log length then.
    last_refresh: Option<(PathBuf, project::DataId, Instant, usize)>,
    /// The view of the open project whose colors the thumbnails were last checked against.
    colors_of: Option<(PathBuf, Arc<project::ProjectView>)>,
    queue: Option<Queue>,
    /// Jobs asked for before the render worker started.
    waiting: Vec<Job>,
}

impl Thumbnails {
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

    /// Runs the next job waiting for the render worker on this thread.
    #[cfg(all(debug_driver, not(target_arch = "wasm32")))]
    pub(crate) fn run_waiting(&mut self) -> Option<Event> {
        (!self.waiting.is_empty()).then(|| self.waiting.remove(0).run())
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
                *thumbnails = OfProject::default();
            }
        }
        self.last_refresh.take_if(|(path, ..)| of(path));
        self.colors_of.take_if(|(path, _)| of(path));
    }

    fn submit(&mut self, job: Job) {
        match &self.queue {
            Some(Queue(queue)) => {
                let _ = queue.unbounded_send(job);
            }
            None => self.waiting.push(job),
        }
    }
}

/// What the render worker reports.
#[derive(Debug, Clone)]
pub enum Event {
    /// The worker runs and takes jobs through this queue.
    Started(Queue),
    Rendered(PathBuf, project::DataId, project::BranchId, Rendered),
}

/// Job queue of the render worker.
#[derive(Clone)]
pub struct Queue(mpsc::UnboundedSender<Job>);

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

/// Render of one data of `view` of the project at `path`, built in its `cache`.
struct Job {
    path: PathBuf,
    view: Arc<project::ProjectView>,
    cache: Arc<model_cache::ModelCache>,
    data: project::DataId,
    branch: project::BranchId,
}

impl Job {
    #[cfg(not(target_arch = "wasm32"))]
    fn run(self) -> Event {
        let rendered = render(&self.cache, &self.view, self.data);
        stored(self.path, self.data, self.branch, rendered)
    }

    /// Renders once the model cache's worker built the model, which the page waits for without blocking.
    #[cfg(target_arch = "wasm32")]
    async fn run(self) -> Event {
        let rendered = match unbuilt(&self.cache, &self.view, self.data) {
            Some(rendered) => rendered,
            None => loop {
                let landed = workspace_kit::background::landed();
                match self.cache.built_soon(&self.view, self.data) {
                    model_cache::Soon::Built(_) if self.cache.is_partial(&self.view, self.data) => {
                        break Rendered::Failed
                    }
                    model_cache::Soon::Built(built) => {
                        break rendered(&self.view, self.data, built)
                    }
                    model_cache::Soon::Failed => break Rendered::Failed,
                    model_cache::Soon::Building => landed.await,
                }
            },
        };
        stored(self.path, self.data, self.branch, rendered)
    }
}

/// Removes the stored thumbnails of the deleted `branch` of the project at `path`. Those of Main
/// carry no branch, so they stay.
pub fn remove_of_branch(path: &Path, branch: project::BranchId) {
    let store = storage::fs::store();
    let root = storage::layout::projects_root();
    let end = format!("-{}.png", branch.uuid());
    let listed = store.list(&storage::layout::project_thumbnails_dir(&root, path));
    for entry in listed.unwrap_or_default() {
        let name = entry.path.file_name().and_then(std::ffi::OsStr::to_str);
        if name.is_some_and(|name| name.ends_with(&end)) {
            let _ = store.remove_file(&entry.path);
        }
    }
}

fn stored(
    path: PathBuf,
    data: project::DataId,
    branch: project::BranchId,
    rendered: Rendered,
) -> Event {
    if let Rendered::Image(pixels) = &rendered {
        if let Err(e) = store(&path, data, branch, pixels) {
            log::error!("storing a thumbnail failed: {e}");
        }
    }
    Event::Rendered(path, data, branch, rendered)
}

/// Renders running at once, leaving cores free for a document opened meanwhile.
#[cfg(not(target_arch = "wasm32"))]
const RENDERS_AT_ONCE: usize = 4;

/// Runs the jobs sent to the queue it starts with, a few at once on their own
/// threads, or one at a time in the browser.
fn worker() -> impl Stream<Item = Event> {
    let (queue, jobs) = mpsc::unbounded::<Job>();
    #[cfg(not(target_arch = "wasm32"))]
    let rendered = jobs
        .flat_map_unordered(RENDERS_AT_ONCE, |job| {
            let (done, result) = oneshot::channel();
            workspace_kit::background::spawn_kernel_work(move || {
                let _ = done.send(job.run());
            });
            result.into_stream()
        })
        .filter_map(|result| std::future::ready(result.ok()));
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

/// The thumbnail of `data` of `view`, built in `cache` where asked. A model that leaves out a
/// step, also of a part it places, fails, so the last thumbnail stays.
#[cfg(not(target_arch = "wasm32"))]
pub fn render(
    cache: &model_cache::ModelCache,
    view: &Arc<project::ProjectView>,
    data: project::DataId,
) -> Rendered {
    unbuilt(cache, view, data).unwrap_or_else(|| {
        let built = cache.built(view, data);
        if cache.is_partial(view, data) {
            return Rendered::Failed;
        }
        rendered(view, data, built)
    })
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
            body.and_then(|body| Some(body.material.as_ref()?.look.base_color))
                .map_or(thumbnail::BASE, |color| {
                    thumbnail::material_base(materials::srgb8(color))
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

/// Writes `pixels` as the stored thumbnail of `data` on `branch` of `project`, dropping the one an older
/// version stored.
fn store(
    project: &Path,
    data: project::DataId,
    branch: project::BranchId,
    pixels: &[u8],
) -> Result<(), image::ImageError> {
    let root = storage::layout::projects_root();
    let path = storage::layout::thumbnail_path(&root, project, data, branch);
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
    if branch == project::BranchId::main() {
        let shared = storage::layout::shared_thumbnail_path(&root, data);
        let _ = storage::fs::store().remove_file(&shared);
    }
    Ok(())
}

fn read_thumbnail(path: &Path) -> Option<iced::widget::image::Handle> {
    let bytes = storage::fs::store().read(path).ok()?;
    let pixels = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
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
        let log_len = self.project.log_len();
        let unchanged = matches!(
            &self.thumbnails.last_refresh,
            Some((project, last, _, seen))
                if *project == path && *last == data && *seen == log_len
        );
        self.thumbnails.last_refresh = Some((path.clone(), data, Instant::now(), log_len));
        if !unchanged {
            self.refresh_with_users(&path, data);
        }
    }

    /// Renders `data` and every data placing it.
    pub(crate) fn refresh_with_users(&mut self, path: &Path, data: project::DataId) {
        let users: Vec<project::DataId> = self
            .project_view_of(path)
            .map_or_default(|view| view.users(data).into_iter().collect());
        self.refresh_thumbnail(path, data);
        for user in users {
            self.refresh_thumbnail(path, user);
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
    /// `attachments`, which a render before their arrival showed without them.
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
                        design.persistent.steps().iter().any(|step| {
                            matches!(&step.operation, ModelingOperation::Import(import)
                                if attachments.contains(&import.attachment))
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
        let documents = &self.home_listing.project(path)?.documents;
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
        let handle = self
            .primary_of(path, document)
            .and_then(|data| self.thumbnails.handles(path).get(&data));
        icara::thumbnail(
            handle,
            Kind::placeholder(self.kind_of(path, document)),
            width,
            height,
        )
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

    /// Loads the stored thumbnail of the primary data of `document` of the project at `path`,
    /// once.
    pub(crate) fn load_thumbnail(&mut self, path: &Path, document: project::DocumentId) {
        if let Some(data) = self.primary_of(path, document) {
            self.load_data_thumbnail(path, data);
        }
    }

    /// The document whose thumbnail stands for the project of `card`: the most recently edited one
    /// that has a thumbnail, or the most recently edited one while none has.
    pub(crate) fn card_document<'a>(&self, card: &'a ProjectCard) -> Option<&'a DocumentEntry> {
        let handles = self.thumbnails.handles(&card.path);
        card.documents
            .iter()
            .filter(|document| handles.contains_key(&document.primary))
            .max_by_key(|document| document.edited)
            .or_else(|| card.last_edited())
    }

    /// Loads the stored thumbnails [`Self::card_document`] chooses from, of each project from the
    /// most recently edited document down to the first that has one.
    pub(crate) fn load_card_thumbnails(&mut self) {
        let cards: Vec<(PathBuf, Vec<project::DataId>)> = self
            .home_listing
            .projects
            .iter()
            .map(|card| {
                let mut documents: Vec<_> = card.documents.iter().collect();
                documents.sort_by_key(|document| document.edited);
                let latest_first = documents.iter().rev().map(|d| d.primary).collect();
                (card.path.clone(), latest_first)
            })
            .collect();
        for (path, documents) in cards {
            for data in documents {
                self.load_data_thumbnail(&path, data);
                if self.thumbnails.handles(&path).contains_key(&data) {
                    break;
                }
            }
        }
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
        let own = read_thumbnail(&storage::layout::thumbnail_path(&root, path, data, branch));
        // The older version knew no branches, so it showed Main.
        let shared = || {
            (branch == project::BranchId::main())
                .then(|| read_thumbnail(&storage::layout::shared_thumbnail_path(&root, data)))
                .flatten()
        };
        if let Some(handle) = own {
            of.handles.insert(data, handle);
        } else if let Some(handle) = shared() {
            of.handles.insert(data, handle);
            of.shared.insert(data);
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
        let job = Job {
            path: path.to_path_buf(),
            view: Arc::clone(view),
            cache: Arc::clone(cache),
            data,
            branch: project.current_branch(),
        };
        let of = self.thumbnails.of(path);
        if of.running.contains_key(&data) {
            of.queued.insert(data);
            return;
        }
        of.running.insert(data, job.branch);
        self.thumbnails.submit(job);
    }

    /// Whether a thumbnail of a document of the page's project is being rendered.
    #[cfg(debug_driver)]
    pub(crate) fn page_thumbnails_rendering(&self) -> bool {
        let Some(path) = self.home_view.project_path() else {
            return false;
        };
        let (Some(view), Some(of)) = (
            self.project_view_of(path),
            self.thumbnails.projects.get(path),
        ) else {
            return false;
        };
        view.documents()
            .any(|d| of.running.contains_key(&d.primary()))
    }

    /// Renders every document of the page's project that has no thumbnail yet.
    pub(crate) fn refresh_missing_thumbnails(&mut self) {
        if let Some(path) = self.home_view.project_path().map(PathBuf::from) {
            self.refresh_missing_thumbnails_in(&path);
        }
    }

    /// Renders every document and inline part of the project at `path` that has no thumbnail
    /// yet, but those with a step the app closed on while it built them.
    pub(crate) fn refresh_missing_thumbnails_in(&mut self, path: &Path) {
        let Some(view) = self.project_view_of(path).map(Arc::clone) else {
            return;
        };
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
        let left_out: HashSet<project::DataId> = self
            .model_cache_of(path)
            .map_or_default(|cache| cache.parts_left_out(&view))
            .into_iter()
            .flat_map(|part| std::iter::once(part).chain(view.users(part)))
            .collect();
        for data in data {
            self.load_data_thumbnail(path, data);
            if !left_out.contains(&data) {
                self.refresh_missing_thumbnail(path, data);
            }
        }
    }

    /// Renders `data` of the project at `path` when it has no thumbnail of its own yet.
    pub(crate) fn refresh_missing_thumbnail(&mut self, path: &Path, data: project::DataId) {
        self.load_data_thumbnail(path, data);
        let of = self.thumbnails.of(path);
        let known = (of.handles.contains_key(&data) && !of.shared.contains(&data))
            || of.blank.contains(&data)
            || of.running.contains_key(&data);
        if !known {
            self.refresh_thumbnail(path, data);
        }
    }

    /// Hands waiting jobs to the render worker once it runs, and takes finished renders.
    pub(crate) fn update_thumbnails(&mut self, event: Event) {
        let (path, data, branch, rendered) = match event {
            Event::Started(queue) => {
                self.thumbnails.queue = Some(queue);
                for job in std::mem::take(&mut self.thumbnails.waiting) {
                    self.thumbnails.submit(job);
                }
                return;
            }
            Event::Rendered(path, data, branch, rendered) => (path, data, branch, rendered),
        };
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
        if matches!(rendered, Rendered::Image(_)) {
            of.blank.remove(&data);
        } else {
            of.blank.insert(data);
        }
        if !matches!(rendered, Rendered::Failed) {
            of.shared.remove(&data);
        }
        let emptied = matches!(rendered, Rendered::Empty);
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
                let root = storage::layout::projects_root();
                let own = storage::layout::thumbnail_path(&root, &path, data, branch);
                let _ = storage::fs::store().remove_file(&own);
                if branch == project::BranchId::main() {
                    let shared = storage::layout::shared_thumbnail_path(&root, data);
                    let _ = storage::fs::store().remove_file(&shared);
                }
            }
            Rendered::Failed => {}
        }
        let again = of.queued.remove(&data);
        if emptied {
            self.load_card_thumbnails();
        }
        if again {
            self.refresh_thumbnail(&path, data);
        }
    }

    /// Moves the thumbnails of the project at `from` along to `to`, starting the renders
    /// running for it anew.
    pub(crate) fn move_thumbnails(&mut self, from: &Path, to: &Path) {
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
        self.thumbnails.projects.insert(to.to_path_buf(), of);
        for data in running.into_keys() {
            self.refresh_thumbnail(to, data);
        }
    }

    /// Drops the thumbnails of the project at `path`, whose folder is gone or taken by another.
    pub(crate) fn forget_thumbnails(&mut self, path: &Path) {
        self.thumbnails.projects.remove(path);
        let root = storage::layout::projects_root();
        let dir = storage::layout::project_thumbnails_dir(&root, path);
        let _ = storage::fs::store().remove_dir_all(&dir);
    }

    /// The data on screen changed since its last render, which [`Self::poll_thumbnails`] catches up on natively.
    pub(crate) fn thumbnail_outdated(&self) -> bool {
        cfg!(not(target_arch = "wasm32"))
            && self.active_doc.is_some()
            && self
                .thumbnails
                .last_refresh
                .as_ref()
                .is_some_and(|(_, _, _, seen)| *seen != self.project.log_len())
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
        let log_len = self.project.log_len();
        match &self.thumbnails.last_refresh {
            Some((project, last, at, seen)) if *project == path && *last == data => {
                if cfg!(not(target_arch = "wasm32")) && *seen != log_len && at.elapsed() >= REFRESH
                {
                    self.thumbnails.last_refresh =
                        Some((path.clone(), data, Instant::now(), log_len));
                    self.refresh_with_users(&path, data);
                }
            }
            _ => self.thumbnails.last_refresh = Some((path, data, Instant::now(), log_len)),
        }
    }
}
