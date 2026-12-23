//! Data thumbnails: rendered from the model of each data on worker threads,
//! or between frames in the browser from models its Web Worker builds,
//! cached in memory and under `.library/thumbnails`.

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
use std::path::PathBuf;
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

/// Loaded thumbnails, each of the branch its project shows, and the renders still running.
#[derive(Default)]
pub struct Thumbnails {
    handles: HashMap<project::DataId, iced::widget::image::Handle>,
    /// Data whose stored thumbnail was looked up already.
    looked_up: HashSet<project::DataId>,
    /// The branch the newest render of each data shows.
    running: HashMap<project::DataId, project::BranchId>,
    /// Renders asked for while one was running, redone once it finishes.
    queued: HashMap<project::DataId, PathBuf>,
    /// Data whose last render had nothing to show.
    blank: HashSet<project::DataId>,
    /// Data on screen, when it was shown or last rendered, and the log length then.
    last_refresh: Option<(project::DataId, Instant, usize)>,
    queue: Option<Queue>,
    /// Jobs asked for before the render worker started.
    waiting: Vec<Job>,
}

impl Thumbnails {
    pub fn handle(&self, data: project::DataId) -> Option<iced::widget::image::Handle> {
        self.handles.get(&data).cloned()
    }

    pub const fn handles(&self) -> &HashMap<project::DataId, iced::widget::image::Handle> {
        &self.handles
    }

    /// Forgets the thumbnails `of` accepts, which show another branch from now on.
    pub fn forget(&mut self, of: impl Fn(project::DataId) -> bool) {
        self.handles.retain(|data, _| !of(*data));
        self.looked_up.retain(|data| !of(*data));
        self.running.retain(|data, _| !of(*data));
        self.queued.retain(|data, _| !of(*data));
        self.blank.retain(|data| !of(*data));
        self.last_refresh.take_if(|(data, _, _)| of(*data));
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
    Rendered(project::DataId, project::BranchId, Rendered),
}

/// Job queue of the render worker.
#[derive(Clone)]
pub struct Queue(mpsc::UnboundedSender<Job>);

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

/// Render of one data of `view`, built in its project's `cache`.
struct Job {
    view: Arc<project::ProjectView>,
    cache: Arc<model_cache::ModelCache>,
    data: project::DataId,
    branch: project::BranchId,
}

impl Job {
    #[cfg(not(target_arch = "wasm32"))]
    fn run(self) -> Event {
        let rendered = render(&self.cache, &self.view, self.data);
        stored(self.data, self.branch, rendered)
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
        stored(self.data, self.branch, rendered)
    }
}

/// Removes the stored thumbnails of the deleted `branch`. Those of Main carry no branch, so they
/// stay.
pub fn remove_of_branch(branch: project::BranchId) {
    let store = storage::fs::store();
    let root = storage::layout::projects_root();
    let end = format!("-{}.png", branch.uuid());
    let listed = store.list(&storage::layout::thumbnails_dir(&root));
    for entry in listed.unwrap_or_default() {
        let name = entry.path.file_name().and_then(std::ffi::OsStr::to_str);
        if name.is_some_and(|name| name.ends_with(&end)) {
            let _ = store.remove_file(&entry.path);
        }
    }
}

fn stored(data: project::DataId, branch: project::BranchId, rendered: Rendered) -> Event {
    if let Rendered::Image(pixels) = &rendered {
        if let Err(e) = store(data, branch, pixels) {
            log::error!("storing a thumbnail failed: {e}");
        }
    }
    Event::Rendered(data, branch, rendered)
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
            .field("handles", &self.handles.len())
            .field("running", &self.running)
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

/// Writes `pixels` as the stored thumbnail of `data` on `branch`.
fn store(
    data: project::DataId,
    branch: project::BranchId,
    pixels: &[u8],
) -> Result<(), image::ImageError> {
    let path = storage::layout::thumbnail_path(&storage::layout::projects_root(), data, branch);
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
    Ok(storage::fs::store().write_atomic(&path, &png)?)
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
            self.thumbnails.last_refresh,
            Some((last, _, seen)) if last == data && seen == log_len
        );
        self.thumbnails.last_refresh = Some((data, Instant::now(), log_len));
        if !unchanged {
            self.refresh_with_users(&path, data);
        }
    }

    /// Renders `data` and every data placing it.
    pub(crate) fn refresh_with_users(&mut self, path: &std::path::Path, data: project::DataId) {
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
        path: &std::path::Path,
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

    /// The primary data of `document`, read from the loaded projects or the Projects page listing.
    fn primary_of(&self, document: project::DocumentId) -> Option<project::DataId> {
        std::iter::once(&self.project_view)
            .chain(self.open_projects.iter().map(|open| &open.view))
            .find_map(|view| Some(view.open_document(document)?.primary()))
            .or_else(|| {
                self.home_listing
                    .projects
                    .iter()
                    .flat_map(|project| &project.documents)
                    .find(|entry| entry.id == document)
                    .map(|entry| entry.primary)
            })
    }

    /// Preview of a document at the given size.
    pub(crate) fn document_preview(
        &self,
        document: project::DocumentId,
        width: f32,
        height: f32,
    ) -> iced::Element<'static, Message> {
        let handle = self
            .primary_of(document)
            .and_then(|data| self.thumbnails.handles.get(&data));
        icara::thumbnail(
            handle,
            Kind::placeholder(self.kind_of(document)),
            width,
            height,
        )
    }

    /// The kind of `document`, read from the loaded projects or the Projects page listing.
    fn kind_of(&self, document: project::DocumentId) -> Option<Kind> {
        std::iter::once(&self.project_view)
            .chain(self.open_projects.iter().map(|open| &open.view))
            .find_map(|view| Some(view.open_document(document)?.kind()))
            .or_else(|| {
                self.home_listing
                    .projects
                    .iter()
                    .flat_map(|project| &project.documents)
                    .find(|entry| entry.id == document)
                    .map(|entry| entry.kind)
            })
            .flatten()
            .and_then(crate::workspaces::kind_of)
    }

    /// The branch the project holding `data` shows, Main while no listed project holds it.
    pub(crate) fn branch_showing(&self, data: project::DataId) -> project::BranchId {
        std::iter::once((&self.project, &self.project_view))
            .chain(
                self.open_projects
                    .iter()
                    .map(|open| (&open.project, &open.view)),
            )
            .find(|(_, view)| view.module_of(data).is_some())
            .map(|(project, _)| project.current_branch())
            .or_else(|| {
                self.home_listing
                    .projects
                    .iter()
                    .find(|project| {
                        project.documents.iter().any(|d| {
                            d.primary == data || d.parts.iter().any(|part| part.data == data)
                        })
                    })
                    .map(|project| project.branch)
            })
            .unwrap_or_default()
    }

    /// Loads stored thumbnails of the primary data of `documents` not looked up yet.
    pub(crate) fn load_thumbnails(
        &mut self,
        documents: impl IntoIterator<Item = project::DocumentId>,
    ) {
        let data: Vec<project::DataId> = documents
            .into_iter()
            .filter_map(|document| self.primary_of(document))
            .collect();
        self.load_data_thumbnails(data);
    }

    /// Loads stored thumbnails of `data` not looked up yet.
    pub(crate) fn load_data_thumbnails(&mut self, data: impl IntoIterator<Item = project::DataId>) {
        let root = storage::layout::projects_root();
        for data in data {
            if !self.thumbnails.looked_up.insert(data) {
                continue;
            }
            let decoded = storage::fs::store()
                .read(&storage::layout::thumbnail_path(
                    &root,
                    data,
                    self.branch_showing(data),
                ))
                .ok()
                .and_then(|bytes| {
                    image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()
                })
                .map(image::DynamicImage::into_rgba8);
            if let Some(pixels) = decoded {
                let handle = iced::widget::image::Handle::from_rgba(
                    pixels.width(),
                    pixels.height(),
                    pixels.into_raw(),
                );
                self.thumbnails.handles.insert(data, handle);
            }
        }
    }

    /// Renders the thumbnail of a data of the open project at `path`,
    /// again once the render already running for it finishes.
    pub(crate) fn refresh_thumbnail(&mut self, path: &std::path::Path, data: project::DataId) {
        let (Some((project, view)), Some(cache)) =
            (self.project_of(path), self.model_cache_of(path))
        else {
            return;
        };
        let job = Job {
            view: Arc::clone(view),
            cache: Arc::clone(cache),
            data,
            branch: project.current_branch(),
        };
        if self.thumbnails.running.contains_key(&data) {
            self.thumbnails.queued.insert(data, path.to_path_buf());
            return;
        }
        self.thumbnails.running.insert(data, job.branch);
        self.thumbnails.submit(job);
    }

    /// Whether a thumbnail of a document of the page's project is being rendered.
    #[cfg(debug_driver)]
    pub(crate) fn page_thumbnails_rendering(&self) -> bool {
        let Some(view) = self
            .home_view
            .project_path()
            .and_then(|path| self.project_view_of(path))
        else {
            return false;
        };
        view.documents()
            .any(|d| self.thumbnails.running.contains_key(&d.primary()))
    }

    /// Renders every document of the page's project that has no thumbnail yet.
    pub(crate) fn refresh_missing_thumbnails(&mut self) {
        if let Some(path) = self.home_view.project_path().map(PathBuf::from) {
            self.refresh_missing_thumbnails_in(&path);
        }
    }

    /// Renders every document and inline part of the project at `path` that has no thumbnail yet.
    pub(crate) fn refresh_missing_thumbnails_in(&mut self, path: &std::path::Path) {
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
            self.refresh_missing_thumbnail(path, data);
        }
    }

    /// Renders `data` of the project at `path` when it has no thumbnail yet.
    pub(crate) fn refresh_missing_thumbnail(
        &mut self,
        path: &std::path::Path,
        data: project::DataId,
    ) {
        self.load_data_thumbnails([data]);
        let known = self.thumbnails.handles.contains_key(&data)
            || self.thumbnails.blank.contains(&data)
            || self.thumbnails.running.contains_key(&data);
        if !known {
            self.refresh_thumbnail(path, data);
        }
    }

    /// Hands waiting jobs to the render worker once it runs, and takes finished renders.
    pub(crate) fn update_thumbnails(&mut self, event: Event) {
        let (data, branch, rendered) = match event {
            Event::Started(queue) => {
                self.thumbnails.queue = Some(queue);
                for job in std::mem::take(&mut self.thumbnails.waiting) {
                    self.thumbnails.submit(job);
                }
                return;
            }
            Event::Rendered(data, branch, rendered) => (data, branch, rendered),
        };
        if self.thumbnails.running.get(&data) != Some(&branch) {
            // The project shows another branch since.
            return;
        }
        self.thumbnails.running.remove(&data);
        if matches!(rendered, Rendered::Image(_)) {
            self.thumbnails.blank.remove(&data);
        } else {
            self.thumbnails.blank.insert(data);
        }
        match rendered {
            Rendered::Image(pixels) => {
                self.thumbnails.handles.insert(
                    data,
                    iced::widget::image::Handle::from_rgba(
                        thumbnail::WIDTH,
                        thumbnail::HEIGHT,
                        pixels,
                    ),
                );
            }
            Rendered::Empty => {
                self.thumbnails.handles.remove(&data);
                let _ = storage::fs::store().remove_file(&storage::layout::thumbnail_path(
                    &storage::layout::projects_root(),
                    data,
                    branch,
                ));
            }
            Rendered::Failed => {}
        }
        if let Some(path) = self.thumbnails.queued.remove(&data) {
            self.refresh_thumbnail(&path, data);
        }
    }

    /// The data on screen changed since its last render, which [`Self::poll_thumbnails`] catches up on natively.
    pub(crate) fn thumbnail_outdated(&self) -> bool {
        cfg!(not(target_arch = "wasm32"))
            && self.active_doc.is_some()
            && self
                .thumbnails
                .last_refresh
                .is_some_and(|(_, _, seen)| seen != self.project.log_len())
    }

    /// Notes the data on screen, and natively refreshes it once a minute while it changes.
    pub(crate) fn poll_thumbnails(&mut self) {
        let (Some(index), Some(path)) = (self.active_doc, self.project_path()) else {
            return;
        };
        let path = path.to_path_buf();
        let data = self.tabs[index].data;
        let log_len = self.project.log_len();
        match self.thumbnails.last_refresh {
            Some((last, at, seen)) if last == data => {
                if cfg!(not(target_arch = "wasm32")) && seen != log_len && at.elapsed() >= REFRESH {
                    self.thumbnails.last_refresh = Some((data, Instant::now(), log_len));
                    self.refresh_with_users(&path, data);
                }
            }
            _ => self.thumbnails.last_refresh = Some((data, Instant::now(), log_len)),
        }
    }
}
