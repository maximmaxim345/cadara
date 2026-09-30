//! Document thumbnails: rendered off the UI thread from each document's
//! model, cached in memory and under `.library/thumbnails`.

use crate::ui::{library, storage, thumbnail};
use crate::{App, Message};
use iced::time::{Duration, Instant};
use image::ImageEncoder;
use modeling_module::ModelingModule;
use modeling_workspace::inserts::{users_of, ProjectInserts};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};

/// Shortest wait between refreshes of the document on screen.
const REFRESH: Duration = Duration::from_secs(60);

/// What rendering a document produced.
enum Rendered {
    Image(Vec<u8>),
    /// The document holds no geometry.
    Empty,
    /// The model did not build, so the last good thumbnail stays.
    Failed,
}

/// Loaded thumbnails and the renders still running.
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
    sender: mpsc::Sender<(project::DocumentId, Rendered)>,
    receiver: mpsc::Receiver<(project::DocumentId, Rendered)>,
}

impl Default for Thumbnails {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            handles: HashMap::new(),
            looked_up: HashSet::new(),
            running: HashSet::new(),
            queued: HashMap::new(),
            blank: HashSet::new(),
            last_refresh: None,
            sender,
            receiver,
        }
    }
}

impl Thumbnails {
    pub fn handle(&self, document: project::DocumentId) -> Option<iced::widget::image::Handle> {
        self.handles.get(&document).cloned()
    }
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
        .build_with(&ProjectInserts::of_view(view, document));
    if !built.errors.is_empty() {
        return Rendered::Failed;
    }
    if built.shape.is_null() {
        return Rendered::Empty;
    }
    let mesh = built.shape.mesh();
    let indices = mesh.indices();
    if indices.is_empty() {
        return Rendered::Empty;
    }
    let positions: Vec<[f64; 3]> = mesh
        .vertices()
        .iter()
        .map(|p| [p.x(), p.y(), p.z()])
        .collect();
    Rendered::Image(thumbnail::render(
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
        // wasm has no threads to render off the UI thread.
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let Some(view) = self.project_view_of(path).map(Arc::clone) else {
            return;
        };
        if !self.thumbnails.running.insert(document) {
            self.thumbnails.queued.insert(document, path.to_path_buf());
            return;
        }
        let sender = self.thumbnails.sender.clone();
        let job = move || {
            let rendered = render(&view, document);
            if let Rendered::Image(pixels) = &rendered {
                if let Err(e) = store(document, pixels) {
                    log::error!("storing a thumbnail failed: {e}");
                }
            }
            let _ = sender.send((document, rendered));
        };
        std::thread::spawn(job);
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

    /// Takes finished renders and refreshes the changing document on screen once a minute.
    pub(crate) fn poll_thumbnails(&mut self) {
        while let Ok((document, rendered)) = self.thumbnails.receiver.try_recv() {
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
        let (Some(index), Some(path)) = (self.active_doc, self.project_path()) else {
            return;
        };
        let path = path.to_path_buf();
        let document = self.tabs[index].document_id;
        let log_len = self.project.log_len();
        match self.thumbnails.last_refresh {
            Some((last, at, seen)) if last == document => {
                if seen != log_len && at.elapsed() >= REFRESH {
                    self.thumbnails.last_refresh = Some((document, Instant::now(), log_len));
                    self.refresh_with_users(&path, document);
                }
            }
            _ => self.thumbnails.last_refresh = Some((document, Instant::now(), log_len)),
        }
    }
}
