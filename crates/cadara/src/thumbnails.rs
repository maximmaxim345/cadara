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

/// Loaded thumbnails of one project and the renders still running.
#[derive(Default)]
struct OfProject {
    handles: Handles,
    /// Data whose stored thumbnail was looked up already.
    looked_up: HashSet<project::DataId>,
    /// Data showing the thumbnail an older version stored for every project holding its id.
    shared: HashSet<project::DataId>,
    running: HashSet<project::DataId>,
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
    Rendered(PathBuf, project::DataId, Rendered),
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
}

impl Job {
    #[cfg(not(target_arch = "wasm32"))]
    fn run(self) -> Event {
        let rendered = render(&self.cache, &self.view, self.data);
        stored(self.path, self.data, rendered)
    }

    /// Renders once the model cache's worker built the model, which the page waits for without blocking.
    #[cfg(target_arch = "wasm32")]
    async fn run(self) -> Event {
        let rendered = match unbuilt(&self.cache, &self.view, self.data) {
            Some(rendered) => rendered,
            None => loop {
                let landed = workspace_kit::background::landed();
                match self.cache.built_soon(&self.view, self.data) {
                    model_cache::Soon::Built(built) => break rendered(built),
                    model_cache::Soon::Failed => break Rendered::Failed,
                    model_cache::Soon::Building => landed.await,
                }
            },
        };
        stored(self.path, self.data, rendered)
    }
}

fn stored(path: PathBuf, data: project::DataId, rendered: Rendered) -> Event {
    if let Rendered::Image(pixels) = &rendered {
        if let Err(e) = store(&path, data, pixels) {
            log::error!("storing a thumbnail failed: {e}");
        }
    }
    Event::Rendered(path, data, rendered)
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

/// The thumbnail of `data` of `view`, built in `cache` where asked.
#[cfg(not(target_arch = "wasm32"))]
pub fn render(
    cache: &model_cache::ModelCache,
    view: &Arc<project::ProjectView>,
    data: project::DataId,
) -> Rendered {
    unbuilt(cache, view, data).unwrap_or_else(|| rendered(cache.built(view, data)))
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

/// Rasterizes `built`, with the mesh sent along with it when it has one.
fn rendered(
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
            Some(thumbnail::render(
                &positions,
                &indices,
                thumbnail::WIDTH,
                thumbnail::HEIGHT,
            ))
        }
        Some(_) => None,
        None => render_shape(&built.shape),
    };
    pixels.map_or(Rendered::Empty, Rendered::Image)
}

/// Thumbnail pixels of `shape`, `None` when it has no faces to show.
pub fn render_shape(shape: &occara::shape::Shape) -> Option<Vec<u8>> {
    if shape.is_null() {
        return None;
    }
    let (positions, indices) = if shape.triangulated(modeling_module::VIEW_DEFLECTION) {
        let mesh = shape.mesh_mapped(modeling_module::VIEW_DEFLECTION).ok()?;
        (mesh.vertices().to_vec(), mesh.indices().to_vec())
    } else {
        // Threads of the native build mesh a copy, never the triangulations the views share.
        #[cfg(not(target_arch = "wasm32"))]
        let shape = &shape.deep_copy().ok()?;
        let mesh = shape.mesh().ok()?;
        let positions = mesh
            .vertices()
            .iter()
            .map(|p| [p.x(), p.y(), p.z()])
            .collect();
        (positions, mesh.indices())
    };
    if indices.is_empty() {
        return None;
    }
    Some(thumbnail::render(
        &positions,
        &indices,
        thumbnail::WIDTH,
        thumbnail::HEIGHT,
    ))
}

/// Writes `pixels` as the stored thumbnail of `data` of `project`, dropping the one an older
/// version stored.
fn store(project: &Path, data: project::DataId, pixels: &[u8]) -> Result<(), image::ImageError> {
    let root = storage::layout::projects_root();
    let path = storage::layout::thumbnail_path(&root, project, data);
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
    let _ = storage::fs::store().remove_file(&storage::layout::shared_thumbnail_path(&root, data));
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

    /// Loads the stored thumbnail of the primary data of `document` of the project at `path`,
    /// once.
    pub(crate) fn load_thumbnail(&mut self, path: &Path, document: project::DocumentId) {
        if let Some(data) = self.primary_of(path, document) {
            self.load_data_thumbnail(path, data);
        }
    }

    /// Loads the stored thumbnail of `data` of the project at `path`, once. The one an older
    /// version stored stands in until the project renders its own.
    pub(crate) fn load_data_thumbnail(&mut self, path: &Path, data: project::DataId) {
        let of = self.thumbnails.of(path);
        if !of.looked_up.insert(data) {
            return;
        }
        let root = storage::layout::projects_root();
        let own = read_thumbnail(&storage::layout::thumbnail_path(&root, path, data));
        if let Some(handle) = own {
            of.handles.insert(data, handle);
        } else if let Some(handle) =
            read_thumbnail(&storage::layout::shared_thumbnail_path(&root, data))
        {
            of.handles.insert(data, handle);
            of.shared.insert(data);
        }
    }

    /// Renders the thumbnail of a data of the open project at `path`,
    /// again once the render already running for it finishes.
    pub(crate) fn refresh_thumbnail(&mut self, path: &Path, data: project::DataId) {
        let (Some(view), Some(cache)) = (
            self.project_view_of(path).map(Arc::clone),
            self.model_cache_of(path).map(Arc::clone),
        ) else {
            return;
        };
        let of = self.thumbnails.of(path);
        if !of.running.insert(data) {
            of.queued.insert(data);
            return;
        }
        self.thumbnails.submit(Job {
            path: path.to_path_buf(),
            view,
            cache,
            data,
        });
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
        view.documents().any(|d| of.running.contains(&d.primary()))
    }

    /// Renders every document of the page's project that has no thumbnail yet.
    pub(crate) fn refresh_missing_thumbnails(&mut self) {
        if let Some(path) = self.home_view.project_path().map(PathBuf::from) {
            self.refresh_missing_thumbnails_in(&path);
        }
    }

    /// Renders every document and inline part of the project at `path` that has no thumbnail yet.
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
        for data in data {
            self.load_data_thumbnail(path, data);
            let of = self.thumbnails.of(path);
            let known = (of.handles.contains_key(&data) && !of.shared.contains(&data))
                || of.blank.contains(&data)
                || of.running.contains(&data);
            if !known {
                self.refresh_thumbnail(path, data);
            }
        }
    }

    /// Renders what waits for a render worker, for the harness, which starts none.
    #[cfg(debug_driver)]
    pub(crate) fn render_waiting_thumbnails(&mut self) {
        while let Some(job) = self.thumbnails.waiting.pop() {
            self.update_thumbnails(job.run());
        }
    }

    /// Hands waiting jobs to the render worker once it runs, and takes finished renders.
    pub(crate) fn update_thumbnails(&mut self, event: Event) {
        let (path, data, rendered) = match event {
            Event::Started(queue) => {
                self.thumbnails.queue = Some(queue);
                for job in std::mem::take(&mut self.thumbnails.waiting) {
                    self.thumbnails.submit(job);
                }
                return;
            }
            Event::Rendered(path, data, rendered) => (path, data, rendered),
        };
        let Some(of) = self.thumbnails.projects.get_mut(&path) else {
            // The render of a project moved or deleted meanwhile stored under its old folder.
            self.forget_thumbnails(&path);
            return;
        };
        if !of.running.remove(&data) {
            return;
        }
        if matches!(rendered, Rendered::Image(_)) {
            of.blank.remove(&data);
        } else {
            of.blank.insert(data);
        }
        if !matches!(rendered, Rendered::Failed) {
            of.shared.remove(&data);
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
                let root = storage::layout::projects_root();
                for file in [
                    storage::layout::thumbnail_path(&root, &path, data),
                    storage::layout::shared_thumbnail_path(&root, data),
                ] {
                    let _ = storage::fs::store().remove_file(&file);
                }
            }
            Rendered::Failed => {}
        }
        if of.queued.remove(&data) {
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
        for data in running {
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

    /// Notes the data on screen, and natively refreshes it once a minute while it changes.
    pub(crate) fn poll_thumbnails(&mut self) {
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
