//! Document thumbnails: rendered from each document's model on worker threads,
//! or between frames in the browser, cached in memory and under
//! `.library/thumbnails`.

use crate::ui::{library, storage, thumbnail};
use crate::{App, Message};
use iced::futures::channel::mpsc;
#[cfg(not(target_arch = "wasm32"))]
use iced::futures::{channel::oneshot, FutureExt};
use iced::futures::{stream, Stream, StreamExt};
use iced::time::{Duration, Instant};
use image::ImageEncoder;
use modeling_module::ModelingModule;
use modeling_workspace::inserts::{users_of, ViewInputs};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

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

/// Loaded thumbnails and the renders still running.
#[derive(Default)]
pub struct Thumbnails {
    handles: HashMap<project::DocumentId, iced::widget::image::Handle>,
    /// Documents whose stored thumbnail was looked up already.
    looked_up: HashSet<project::DocumentId>,
    running: HashSet<project::DocumentId>,
    /// Renders asked for while one was running, redone once it finishes.
    queued: HashMap<project::DocumentId, PathBuf>,
    /// Documents whose last render had nothing to show.
    blank: HashSet<project::DocumentId>,
    /// Document on screen, when it was shown or last rendered, and the log length then.
    last_refresh: Option<(project::DocumentId, Instant, usize)>,
    queue: Option<Queue>,
    /// Jobs asked for before the render worker started.
    waiting: Vec<Job>,
}

impl Thumbnails {
    pub fn handle(&self, document: project::DocumentId) -> Option<iced::widget::image::Handle> {
        self.handles.get(&document).cloned()
    }

    pub const fn handles(&self) -> &HashMap<project::DocumentId, iced::widget::image::Handle> {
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
    Rendered(project::DocumentId, Rendered),
}

/// Job queue of the render worker.
#[derive(Clone)]
pub struct Queue(mpsc::UnboundedSender<Job>);

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

/// Render of one document of `view`.
struct Job {
    view: Arc<project::ProjectView>,
    document: project::DocumentId,
}

impl Job {
    fn run(self) -> Event {
        let rendered = render(&self.view, self.document);
        if let Rendered::Image(pixels) = &rendered {
            if let Err(e) = store(self.document, pixels) {
                log::error!("storing a thumbnail failed: {e}");
            }
        }
        Event::Rendered(self.document, rendered)
    }
}

/// Runs the jobs sent to the queue it starts with, each on its own thread,
/// or one at a time in the browser.
fn worker() -> impl Stream<Item = Event> {
    let (queue, jobs) = mpsc::unbounded::<Job>();
    #[cfg(not(target_arch = "wasm32"))]
    let rendered = jobs
        .flat_map_unordered(None, |job| {
            let (done, result) = oneshot::channel();
            std::thread::spawn(move || {
                let _ = done.send(job.run());
            });
            result.into_stream()
        })
        .filter_map(|result| std::future::ready(result.ok()));
    #[cfg(target_arch = "wasm32")]
    let rendered = jobs.then(|job| async move {
        yield_to_browser().await;
        job.run()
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

/// Builds and rasterizes one document of `view`.
fn render(view: &project::ProjectView, document: project::DocumentId) -> Rendered {
    let Some(doc) = view.open_document(document) else {
        return Rendered::Failed;
    };
    let Some(design) = doc.open_data_by_type::<ModelingModule>().next() else {
        return Rendered::Empty;
    };
    let built = design
        .persistent
        .build_with(&ViewInputs::of_view(view, document));
    if !built.errors.is_empty() {
        return Rendered::Failed;
    }
    render_shape(&built.shape).map_or(Rendered::Empty, Rendered::Image)
}

/// Thumbnail pixels of `shape`, `None` when it has no faces to show.
pub fn render_shape(shape: &occara::shape::Shape) -> Option<Vec<u8>> {
    if shape.is_null() {
        return None;
    }
    let mesh = shape.mesh();
    let indices = mesh.indices();
    if indices.is_empty() {
        return None;
    }
    let positions: Vec<[f64; 3]> = mesh
        .vertices()
        .iter()
        .map(|p| [p.x(), p.y(), p.z()])
        .collect();
    Some(thumbnail::render(
        &positions,
        &indices,
        thumbnail::WIDTH,
        thumbnail::HEIGHT,
    ))
}

/// Writes `pixels` as the stored thumbnail of `document`.
fn store(document: project::DocumentId, pixels: &[u8]) -> Result<(), image::ImageError> {
    let path = library::thumbnail_path(&library::projects_root(), document);
    if let Some(dir) = path.parent() {
        storage::create_dir_all(dir)?;
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        pixels,
        thumbnail::WIDTH,
        thumbnail::HEIGHT,
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(storage::write_atomic(&path, &png)?)
}

impl App {
    /// Renders the document on screen when it changed while shown, for leaving its tab.
    pub(crate) fn refresh_shown_thumbnail(&mut self) {
        let (Some(index), Some(path)) = (self.active_doc, self.project_path()) else {
            return;
        };
        let (path, document) = (path.to_path_buf(), self.tabs[index].document_id);
        let log_len = self.project.log_len();
        let unchanged = matches!(
            self.thumbnails.last_refresh,
            Some((last, _, seen)) if last == document && seen == log_len
        );
        self.thumbnails.last_refresh = Some((document, Instant::now(), log_len));
        if !unchanged {
            self.refresh_with_users(&path, document);
        }
    }

    /// Renders `document` and every document inserting it.
    pub(crate) fn refresh_with_users(
        &mut self,
        path: &std::path::Path,
        document: project::DocumentId,
    ) {
        let users = self
            .project_view_of(path)
            .map(|view| users_of(view, document))
            .unwrap_or_default();
        self.refresh_thumbnail(path, document);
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
        let importers: Vec<project::DocumentId> = view
            .documents()
            .map(|d| d.id)
            .filter(|document| {
                modeling_workspace::inserts::design_of(&view, *document).is_some_and(|design| {
                    design.steps().iter().any(|step| {
                        matches!(&step.operation, ModelingOperation::Import(import)
                            if attachments.contains(&import.attachment))
                    })
                })
            })
            .collect();
        for document in importers {
            self.refresh_with_users(path, document);
        }
    }

    /// Preview of a document at the given size.
    pub(crate) fn document_preview(
        &self,
        document: project::DocumentId,
        width: f32,
        height: f32,
    ) -> iced::Element<'static, Message> {
        icara::thumbnail(self.thumbnails.handles.get(&document), width, height)
    }

    /// Loads stored thumbnails of `documents` not looked up yet.
    pub(crate) fn load_thumbnails(
        &mut self,
        documents: impl IntoIterator<Item = project::DocumentId>,
    ) {
        let root = library::projects_root();
        for document in documents {
            if !self.thumbnails.looked_up.insert(document) {
                continue;
            }
            let decoded = storage::read(&library::thumbnail_path(&root, document))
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
                self.thumbnails.handles.insert(document, handle);
            }
        }
    }

    /// Renders the thumbnail of a document of the open project at `path`,
    /// again once the render already running for it finishes.
    pub(crate) fn refresh_thumbnail(
        &mut self,
        path: &std::path::Path,
        document: project::DocumentId,
    ) {
        let Some(view) = self.project_view_of(path).map(Arc::clone) else {
            return;
        };
        if !self.thumbnails.running.insert(document) {
            self.thumbnails.queued.insert(document, path.to_path_buf());
            return;
        }
        self.thumbnails.submit(Job { view, document });
    }

    /// Renders every document of the page's project that has no thumbnail yet.
    pub(crate) fn refresh_missing_thumbnails(&mut self) {
        if let Some(path) = self.home_view.project_path().map(PathBuf::from) {
            self.refresh_missing_thumbnails_in(&path);
        }
    }

    /// Renders every document of the project at `path` that has no thumbnail yet.
    pub(crate) fn refresh_missing_thumbnails_in(&mut self, path: &std::path::Path) {
        let Some(view) = self.project_view_of(path).map(Arc::clone) else {
            return;
        };
        let documents: Vec<_> = view.documents().map(|d| d.id).collect();
        self.load_thumbnails(documents.iter().copied());
        for document in documents {
            let known = self.thumbnails.handles.contains_key(&document)
                || self.thumbnails.blank.contains(&document);
            if !known {
                self.refresh_thumbnail(path, document);
            }
        }
    }

    /// Hands waiting jobs to the render worker once it runs, and takes finished renders.
    pub(crate) fn update_thumbnails(&mut self, event: Event) {
        let (document, rendered) = match event {
            Event::Started(queue) => {
                self.thumbnails.queue = Some(queue);
                for job in std::mem::take(&mut self.thumbnails.waiting) {
                    self.thumbnails.submit(job);
                }
                return;
            }
            Event::Rendered(document, rendered) => (document, rendered),
        };
        self.thumbnails.running.remove(&document);
        if matches!(rendered, Rendered::Image(_)) {
            self.thumbnails.blank.remove(&document);
        } else {
            self.thumbnails.blank.insert(document);
        }
        match rendered {
            Rendered::Image(pixels) => {
                self.thumbnails.handles.insert(
                    document,
                    iced::widget::image::Handle::from_rgba(
                        thumbnail::WIDTH,
                        thumbnail::HEIGHT,
                        pixels,
                    ),
                );
            }
            Rendered::Empty => {
                self.thumbnails.handles.remove(&document);
                let _ = storage::remove_file(&library::thumbnail_path(
                    &library::projects_root(),
                    document,
                ));
            }
            Rendered::Failed => {}
        }
        if let Some(path) = self.thumbnails.queued.remove(&document) {
            self.refresh_thumbnail(&path, document);
        }
    }

    /// The document on screen changed since its last render, which [`Self::poll_thumbnails`] catches up on natively.
    pub(crate) fn thumbnail_outdated(&self) -> bool {
        cfg!(not(target_arch = "wasm32"))
            && self.active_doc.is_some()
            && self
                .thumbnails
                .last_refresh
                .is_some_and(|(_, _, seen)| seen != self.project.log_len())
    }

    /// Notes the document on screen, and natively refreshes it once a minute while it changes.
    pub(crate) fn poll_thumbnails(&mut self) {
        let (Some(index), Some(path)) = (self.active_doc, self.project_path()) else {
            return;
        };
        let path = path.to_path_buf();
        let document = self.tabs[index].document_id;
        let log_len = self.project.log_len();
        match self.thumbnails.last_refresh {
            Some((last, at, seen)) if last == document => {
                if cfg!(not(target_arch = "wasm32")) && seen != log_len && at.elapsed() >= REFRESH {
                    self.thumbnails.last_refresh = Some((document, Instant::now(), log_len));
                    self.refresh_with_users(&path, document);
                }
            }
            _ => self.thumbnails.last_refresh = Some((document, Instant::now(), log_len)),
        }
    }
}
