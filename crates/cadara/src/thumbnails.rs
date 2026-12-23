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
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use workspace_kit::documents;
use workspace_kit::kinds::Kind;
use workspace_kit::ui::thumbnail;
pub use workspace_kit::ui::thumbnail::Rendered;

/// Shortest wait between refreshes of the document on screen.
const REFRESH: Duration = Duration::from_secs(60);

/// Loaded thumbnails and the renders still running.
#[derive(Default)]
pub struct Thumbnails {
    handles: HashMap<project::DataId, iced::widget::image::Handle>,
    /// Data whose stored thumbnail was looked up already.
    looked_up: HashSet<project::DataId>,
    running: HashSet<project::DataId>,
    /// Renders asked for while one was running, redone once it finishes.
    queued: HashMap<project::DataId, PathBuf>,
    /// Data whose last render had nothing to show.
    blank: HashSet<project::DataId>,
    last_refresh: Option<LastRefresh>,
    queue: Option<Queue>,
    /// Jobs asked for before the render worker started.
    waiting: Vec<Job>,
}

/// The data on screen when it was shown or last rendered.
#[derive(Debug, Clone)]
struct LastRefresh {
    data: project::DataId,
    at: Instant,
    log_len: usize,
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
    pub fn handle(&self, data: project::DataId) -> Option<iced::widget::image::Handle> {
        self.handles.get(&data).cloned()
    }

    pub const fn handles(&self) -> &HashMap<project::DataId, iced::widget::image::Handle> {
        &self.handles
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
    Rendered(project::DataId, Rendered),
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
}

impl Job {
    #[cfg(not(target_arch = "wasm32"))]
    fn run(self) -> Event {
        stored(self.data, render(&self.cache, &self.view, self.data))
    }

    /// Renders once the model cache's worker built the model, which the page waits for without blocking.
    #[cfg(target_arch = "wasm32")]
    async fn run(self) -> Event {
        if let Some(drawn) = drawn(&self.cache, &self.view, self.data) {
            return stored(self.data, drawn.await);
        }
        let rendered = match unbuilt(&self.cache, &self.view, self.data) {
            Some(rendered) => rendered,
            None => {
                let mut awaited = model_cache::Awaited::default();
                loop {
                    let landed = workspace_kit::background::landed();
                    match awaited.built_now(&self.cache, &self.view, self.data) {
                        model_cache::Soon::Built(built) => break rendered(built),
                        model_cache::Soon::Failed => break Rendered::Failed,
                        model_cache::Soon::Building => landed.await,
                    }
                }
            }
        };
        stored(self.data, rendered)
    }
}

fn stored(data: project::DataId, rendered: Rendered) -> Event {
    if let Rendered::Image(pixels) = &rendered {
        if let Err(e) = store(data, pixels) {
            log::error!("storing a thumbnail failed: {e}");
        }
    }
    Event::Rendered(data, rendered)
}

/// Renders running at once, leaving cores free for a document opened meanwhile. The lines of a
/// drawing are worked out on threads of their own besides.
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
    cache: &Arc<model_cache::ModelCache>,
    view: &Arc<project::ProjectView>,
    data: project::DataId,
) -> Rendered {
    if let Some(drawn) = drawn(cache, view, data) {
        return iced::futures::executor::block_on(drawn);
    }
    unbuilt(cache, view, data).unwrap_or_else(|| rendered(cache.built(view, data)))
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

/// Writes `pixels` as the stored thumbnail of `data`.
fn store(data: project::DataId, pixels: &[u8]) -> Result<(), image::ImageError> {
    let path = storage::layout::thumbnail_path(&storage::layout::projects_root(), data);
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
        let unchanged = (self.thumbnails.last_refresh.as_ref())
            .is_some_and(|last| last.data == data && last.log_len == log_len);
        if !unchanged {
            self.refresh_with_users(&path, data);
        }
        self.note_refresh(data);
    }

    /// Notes that the thumbnail of `data` on screen is that of the project as it is now.
    fn note_refresh(&mut self, data: project::DataId) {
        self.thumbnails.last_refresh = Some(LastRefresh {
            data,
            at: Instant::now(),
            log_len: self.project.log_len(),
            parts: parts_inside(&self.project_view, data),
        });
    }

    /// Renders `data` and every data placing or drawing it. Of the parts modeled inside it, renders
    /// those reading its parameters with what draws them, and what draws one that came or went
    /// since `data` was last rendered.
    pub(crate) fn refresh_with_users(&mut self, path: &std::path::Path, data: project::DataId) {
        let Some(view) = self.project_view_of(path) else {
            return;
        };
        let mut outdated = view.users(data);
        if let Some(last) = (self.thumbnails.last_refresh.as_ref()).filter(|l| l.data == data) {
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
        self.preview(
            self.primary_of(document),
            self.kind_of(document),
            width,
            height,
        )
    }

    /// The thumbnail of `data`, or the icon of its `kind` where it has none or would not read.
    pub(crate) fn preview(
        &self,
        data: Option<project::DataId>,
        kind: Option<Kind>,
        width: f32,
        height: f32,
    ) -> iced::Element<'static, Message> {
        let handle = data
            .filter(|_| kind.is_none_or(|kind| kind.thumbnail_reads_at(width)))
            .and_then(|data| self.thumbnails.handles.get(&data));
        icara::thumbnail(handle, Kind::placeholder(kind), width, height)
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
                .read(&storage::layout::thumbnail_path(&root, data))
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
        let (Some(view), Some(cache)) = (
            self.project_view_of(path).map(Arc::clone),
            self.model_cache_of(path).map(Arc::clone),
        ) else {
            return;
        };
        if !self.thumbnails.running.insert(data) {
            self.thumbnails.queued.insert(data, path.to_path_buf());
            return;
        }
        self.thumbnails.submit(Job { view, cache, data });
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
            .any(|d| self.thumbnails.running.contains(&d.primary()))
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
        self.load_data_thumbnails(data.iter().copied());
        for data in data {
            let known = self.thumbnails.handles.contains_key(&data)
                || self.thumbnails.blank.contains(&data)
                || self.thumbnails.running.contains(&data);
            if !known {
                self.refresh_thumbnail(path, data);
            }
        }
    }

    /// Renders what waits for the render worker, for the harness, which starts none.
    #[cfg(debug_driver)]
    pub(crate) fn draw_waiting_thumbnails(&mut self) -> Vec<project::DataId> {
        let mut drawn = Vec::new();
        while let Some(job) = self.thumbnails.waiting.pop() {
            drawn.push(job.data);
            self.update_thumbnails(job.run());
        }
        drawn
    }

    /// Hands waiting jobs to the render worker once it runs, and takes finished renders.
    pub(crate) fn update_thumbnails(&mut self, event: Event) {
        let (data, rendered) = match event {
            Event::Started(queue) => {
                self.thumbnails.queue = Some(queue);
                for job in std::mem::take(&mut self.thumbnails.waiting) {
                    self.thumbnails.submit(job);
                }
                return;
            }
            Event::Rendered(data, rendered) => (data, rendered),
        };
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
                .as_ref()
                .is_some_and(|last| last.log_len != self.project.log_len())
    }

    /// Notes the data on screen, and natively refreshes it once a minute while it changes.
    pub(crate) fn poll_thumbnails(&mut self) {
        let (Some(index), Some(path)) = (self.active_doc, self.project_path()) else {
            return;
        };
        let path = path.to_path_buf();
        let data = self.tabs[index].data;
        match &self.thumbnails.last_refresh {
            Some(last) if last.data == data => {
                if cfg!(not(target_arch = "wasm32"))
                    && last.log_len != self.project.log_len()
                    && last.at.elapsed() >= REFRESH
                {
                    self.refresh_with_users(&path, data);
                    self.note_refresh(data);
                }
            }
            _ => self.note_refresh(data),
        }
    }
}
