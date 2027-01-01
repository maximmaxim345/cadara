//! Builds the models of the web build in a Web Worker that runs a second
//! instance of this program, so walks never stall the page.
//!
//! The page posts its compiled module to the worker, which instantiates it,
//! then sends it build requests of the model cache and files to read ahead of
//! their import, and lands the replies. A build is answered by a reply per
//! part, which the page takes in over several frames.
//! While it builds, the worker names each step it walks, so the page can
//! stop a build that never ends by ending the worker. The lines of a view it
//! works out in slices, taking builds and a word to stop between two.
//!
//! An export and an Interference check get a worker of their own, so they hold
//! up no build and Cancel or Stop can end them.

use assembly_module::interference;
use model_cache::{LinesTask, ModelCache, PartStep, Remote, Replica};
use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use wasm_bindgen::prelude::{wasm_bindgen, Closure, JsError, JsValue};
use wasm_bindgen::JsCast;
use workspace_kit::analysis::Answer;
use workspace_kit::export::ExportError;

/// The worker's script, `GLUE` standing for the URL of this program's JavaScript glue.
const SCRIPT: &str = r#"import init, { post_reads, serve_build, serve_check, serve_compare, serve_export, serve_lines, serve_read, forget_lines } from "GLUE";
let ready;
// Lets the messages that came meanwhile in, which a promise alone does not.
const { port1, port2 } = new MessageChannel();
const paused = [];
port1.onmessage = () => paused.shift()();
const pause = () => new Promise((resolve) => {
  paused.push(resolve);
  port2.postMessage(0);
});
// Requests wait here in turn, so a file dropped before its turn is never read.
const waiting = [];
const next = () => {
  const { id, request, file, new_file, compare, lines, forget } = waiting.shift() ?? {};
  if (forget !== undefined) {
    forget_lines(forget);
    return;
  }
  if (id === undefined) {
    return;
  }
  if (lines) {
    // They pause, so the requests after them get their turn.
    Promise.resolve().then(() => serve_lines(id, lines, pause)).then(
      (reply) => self.postMessage({ id, lines: true, reply }, [reply.buffer]),
      (error) => self.postMessage({ id, lines: true, failed: String(error) }),
    );
    return;
  }
  const serve = () => {
    if (file || new_file) return serve_read(id, file ?? new_file, !file);
    return compare ? serve_compare(id, compare) : serve_build(id, request);
  };
  Promise.resolve().then(serve).then(
    // A build posted its parts itself.
    (reply) => reply ? self.postMessage({ id, reply }, [reply.buffer]) : self.postMessage({ id, answered: true }),
    (error) => self.postMessage({ id, failed: String(error) }),
  ).then(() => request && post_reads());
};
self.onmessage = (event) => {
  const { module, exports, check, request, drop, forget } = event.data;
  if (module) {
    ready = init({ module_or_path: module }).then(
      () => self.postMessage({ ready: true }),
      (error) => {
        self.postMessage({ startFailed: String(error) });
        return new Promise(() => {});
      },
    );
    return;
  }
  if (exports || check) {
    ready.then(() => (exports ? serve_export(request) : serve_check(request))).then(
      (reply) => self.postMessage({ reply }, [reply.buffer]),
      (error) => self.postMessage({ failed: String(error) }),
    );
    return;
  }
  if (forget !== undefined && !waiting.some(({ id }) => id === forget)) {
    ready.then(() => forget_lines(forget));
    return;
  }
  if (drop !== undefined) {
    const at = waiting.findIndex(({ id }) => id === drop);
    if (at >= 0) {
      waiting.splice(at, 1);
    }
    return;
  }
  waiting.push(event.data);
  // A timer, so the messages that came during the last build are taken before the next request.
  ready.then(() => setTimeout(next));
};
"#;

/// A worker serving one model cache, with its event handlers.
struct Slot {
    worker: web_sys::Worker,
    cache: Weak<ModelCache>,
    /// Whether the worker started this program, after which its failures are those of a build.
    ready: Cell<bool>,
    /// The parts of builds the page has not taken in, with their requests.
    parts: RefCell<VecDeque<(u64, js_sys::Uint8Array)>>,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_error: Closure<dyn FnMut(web_sys::Event)>,
}

thread_local! {
    /// The workers of the open projects, kept here since their handles never leave the page's thread.
    static WORKERS: RefCell<HashMap<u64, Slot>> = RefCell::new(HashMap::new());
    static SCRIPT_URL: Option<String> = script_url();
    static REPLICA: RefCell<Option<(Replica, project::ModuleRegistry)>> = const { RefCell::new(None) };
    /// How long the page took in parts since its last frame, in milliseconds, `None` when a
    /// frame passed since.
    static TAKING: Cell<Option<f64>> = const { Cell::new(None) };
    /// The request the worker serves, which the steps it walks are posted under.
    static SERVING: Cell<f64> = const { Cell::new(0.0) };
    /// The requests for lines the worker works on, until the page forgets them.
    static DRAWING: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    /// Whether a worker did not start since the app last asked.
    static NOT_STARTED: Cell<bool> = const { Cell::new(false) };
}

/// Notes that the page does the work of a worker that did not start.
fn note_not_started() {
    NOT_STARTED.set(true);
    workspace_kit::background::wake();
}

/// Whether a worker did not start since this was last called.
pub fn take_not_started() -> bool {
    NOT_STARTED.take()
}

static NEXT_WORKER: AtomicU64 = AtomicU64::new(0);

/// A model cache building in a worker of its own, started on its first
/// request, `None` when the page names no glue for it.
pub fn model_cache() -> Option<Arc<ModelCache>> {
    SCRIPT_URL.with(Option::is_some).then(|| {
        let worker = NEXT_WORKER.fetch_add(1, Ordering::Relaxed);
        Arc::new_cyclic(|cache| {
            ModelCache::remote(
                modules::kinds(),
                Arc::new(WorkerRemote {
                    worker,
                    cache: Weak::clone(cache),
                }),
            )
        })
    })
}

/// The URL of the worker's script, made from the glue URL the page sets as `cadaraGlue`.
fn script_url() -> Option<String> {
    let glue = js_sys::Reflect::get(&js_sys::global(), &"cadaraGlue".into())
        .ok()?
        .as_string()?;
    let script = SCRIPT.replace("GLUE", &glue);
    // Chrome refuses module workers from Blob URLs on a page opened from a file.
    if glue.starts_with("data:") {
        return Some(format!(
            "data:text/javascript;charset=utf-8,{}",
            js_sys::encode_uri_component(&script)
        ));
    }
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("text/javascript");
    let blob = web_sys::Blob::new_with_str_sequence_and_options(
        &js_sys::Array::of1(&script.into()),
        &options,
    )
    .ok()?;
    web_sys::Url::create_object_url_with_blob(&blob).ok()
}

fn start(worker: u64, cache: Weak<ModelCache>) -> Option<Slot> {
    let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event| {
        reply(worker, &event);
    });
    let on_error = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| died(worker));
    Some(Slot {
        worker: launch(&on_message, &on_error)?,
        cache,
        ready: Cell::new(false),
        parts: RefCell::default(),
        _on_message: on_message,
        _on_error: on_error,
    })
}

/// A worker loading this program, which answers through the handlers given.
fn launch(
    on_message: &Closure<dyn FnMut(web_sys::MessageEvent)>,
    on_error: &Closure<dyn FnMut(web_sys::Event)>,
) -> Option<web_sys::Worker> {
    let url = SCRIPT_URL.with(Clone::clone)?;
    let options = web_sys::WorkerOptions::new();
    options.set_type(web_sys::WorkerType::Module);
    let worker = web_sys::Worker::new_with_options(&url, &options)
        .inspect_err(|e| log::error!("starting a worker failed: {e:?}"))
        .ok()?;
    worker.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    worker.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    let start = js_sys::Object::new();
    js_sys::Reflect::set(&start, &"module".into(), &wasm_bindgen::module()).ok()?;
    worker.post_message(&start).ok()?;
    Some(worker)
}

/// Lands the worker's reply, after replacing a worker that failed on a build.
fn reply(worker: u64, event: &web_sys::MessageEvent) {
    let data = event.data();
    let field = |name: &str| js_sys::Reflect::get(&data, &name.into()).ok();
    if let Some(failed) = field("startFailed").and_then(|failed| failed.as_string()) {
        log::error!("the build worker failed to start, models build on the page: {failed}");
        abandon(worker);
        return;
    }
    if field("ready").is_some_and(|ready| ready.is_truthy()) {
        WORKERS.with(|w| {
            if let Some(slot) = w.borrow().get(&worker) {
                slot.ready.set(true);
            }
        });
        return;
    }
    let bytes = |name| field(name).and_then(|b| b.dyn_into::<js_sys::Uint8Array>().ok());
    if let Some(read) = bytes("read") {
        let file = field("of").and_then(|id| id.as_string()?.parse().ok());
        if let Some(file) = file {
            keep_read(worker, file, read.to_vec());
        }
        return;
    }
    let Some(id) = field("id").and_then(|id| id.as_f64()) else {
        return;
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "ids are counted up from 0 and never reach 2^53"
    )]
    let id = id as u64;
    if js_sys::Reflect::has(&data, &"walking".into()).unwrap_or(false) {
        let step = field("walking")
            .and_then(|step| step.as_string())
            .and_then(|step| serde_json::from_str::<PartStep>(&step).ok());
        if let Some(cache) =
            WORKERS.with(|w| w.borrow().get(&worker).and_then(|s| s.cache.upgrade()))
        {
            cache.walking(id, step);
        }
        return;
    }
    if let Some(percent) = field("percent").and_then(|percent| percent.as_f64()) {
        if let Some(cache) =
            WORKERS.with(|w| w.borrow().get(&worker).and_then(|s| s.cache.upgrade()))
        {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the worker posts whole percents"
            )]
            cache.reading(id, percent as u8);
            workspace_kit::background::wake();
        }
        return;
    }
    if let Some(part) = bytes("part") {
        WORKERS.with(|w| {
            if let Some(slot) = w.borrow().get(&worker) {
                slot.parts.borrow_mut().push_back((id, part));
            }
        });
        take_parts();
        return;
    }
    let Some(cache) = WORKERS.with(|w| w.borrow().get(&worker).and_then(|s| s.cache.upgrade()))
    else {
        return;
    };
    let failed = || {
        let failed = field("failed").and_then(|failed| failed.as_string());
        failed.unwrap_or_default()
    };
    if field("lines").is_some_and(|lines| lines.is_truthy()) {
        if let Some(reply) = bytes("reply") {
            cache.land_lines(id, &reply.to_vec());
        } else {
            log::error!("a view in the worker failed: {}", failed());
            restart(worker, &cache);
            cache.replica_died();
        }
        workspace_kit::background::wake();
        return;
    }
    // Past the parts of a build still waiting, since the worker is on the next request already.
    if let Some(reply) = bytes("reply") {
        cache.land(id, Some(&reply.to_vec()));
        workspace_kit::background::wake();
        return;
    }
    if field("answered").is_some_and(|answered| answered.is_truthy()) {
        cache.answered(id);
        return;
    }
    log::error!("a build or a read in the worker failed: {}", failed());
    restart(worker, &cache);
    cache.land(id, None);
    workspace_kit::background::wake();
}

/// Stores `read`, what the worker read from the imported file `id`, for the next session, and
/// keeps it for the worker that may replace this one.
fn keep_read(worker: u64, id: project::AttachmentId, read: Vec<u8>) {
    let root = storage::layout::projects_root();
    storage::layout::store_read(&root, id, &read);
    let cache = WORKERS.with(|w| w.borrow().get(&worker).and_then(|s| s.cache.upgrade()));
    if let Some(cache) = cache {
        cache.keep_read(id, read);
    }
}

/// How long the page takes in parts in one frame, in milliseconds. The last one may end later.
const TAKE: f64 = 8.0;

/// Takes in the parts waiting as far as this frame has time for them, the rest from the next one on.
/// A hidden page draws none, so it takes them all.
fn take_parts() {
    let hidden = web_sys::window()
        .and_then(|window| window.document())
        .is_some_and(|document| document.hidden());
    while hidden || TAKING.get().unwrap_or_default() < TAKE {
        let next = WORKERS.with(|workers| {
            workers.borrow().values().find_map(|slot| {
                let (id, part) = slot.parts.borrow_mut().pop_front()?;
                Some((slot.cache.upgrade()?, id, part))
            })
        });
        let Some((cache, id, part)) = next else {
            break;
        };
        let start = js_sys::Date::now();
        cache.land(id, Some(&part.to_vec()));
        workspace_kit::background::wake();
        let took = js_sys::Date::now() - start;
        if TAKING.get().is_none() {
            after_frame(|| {
                TAKING.set(None);
                take_parts();
            });
        }
        TAKING.set(Some(TAKING.get().unwrap_or_default() + took));
    }
}

/// How long a page that draws no frames, such as one in a hidden tab, waits for one, in milliseconds.
const NO_FRAME: i32 = 100;

/// Runs `then` once, at the next frame of the page or after [`NO_FRAME`].
fn after_frame(then: fn()) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let ran = Rc::new(Cell::new(false));
    let run = || {
        let ran = Rc::clone(&ran);
        Closure::once_into_js(move || {
            if !ran.replace(true) {
                then();
            }
        })
        .unchecked_into::<js_sys::Function>()
    };
    let frame = window.request_animation_frame(&run());
    let timer = window.set_timeout_with_callback_and_timeout_and_arguments_0(&run(), NO_FRAME);
    if let Err(e) = frame.and(timer) {
        log::error!("waiting for the next frame failed: {e:?}");
    }
}

/// Replaces a worker that died, such as out of memory, failing what it served, else builds on the
/// page when it never started.
fn died(worker: u64) {
    let slot = WORKERS.with(|w| {
        w.borrow()
            .get(&worker)
            .map(|slot| (slot.ready.get(), slot.cache.upgrade()))
    });
    let Some((true, Some(cache))) = slot else {
        log::error!("the build worker stopped, models build on the page from now on");
        abandon(worker);
        return;
    };
    log::error!("the build worker died, starting a new one");
    restart(worker, &cache);
    cache.replica_died();
    workspace_kit::background::wake();
}

fn restart(worker: u64, cache: &Arc<ModelCache>) {
    let Some(slot) = start(worker, Arc::downgrade(cache)) else {
        return;
    };
    if let Some(old) = WORKERS.with(|w| w.borrow_mut().insert(worker, slot)) {
        drop_later(old);
    }
}

/// Stops `worker` and builds its cache's models on the page instead.
fn abandon(worker: u64) {
    let Some(slot) = WORKERS.with(|w| w.borrow_mut().remove(&worker)) else {
        return;
    };
    if let Some(cache) = slot.cache.upgrade() {
        cache.abandon_remote();
    }
    drop_later(slot);
    note_not_started();
}

/// Stops the worker of `slot`, dropping its handlers once the one running returned.
fn drop_later(slot: Slot) {
    slot.worker.terminate();
    wasm_bindgen_futures::spawn_local(async move { drop(slot) });
}

#[derive(Debug)]
struct WorkerRemote {
    worker: u64,
    cache: Weak<ModelCache>,
}

impl WorkerRemote {
    /// Posts `bytes` to the worker as `field` of request `id`, starting it first when it doesn't run.
    fn post(&self, id: u64, field: &str, bytes: &[u8]) {
        WORKERS.with(|workers| {
            let mut workers = workers.borrow_mut();
            let slot = match workers.entry(self.worker) {
                Entry::Occupied(slot) => slot.into_mut(),
                Entry::Vacant(vacant) => {
                    let Some(slot) = start(self.worker, Weak::clone(&self.cache)) else {
                        // The cache sends while it holds its own locks, so it gives up on the worker afterwards.
                        let cache = Weak::clone(&self.cache);
                        wasm_bindgen_futures::spawn_local(async move {
                            if let Some(cache) = cache.upgrade() {
                                cache.abandon_remote();
                            }
                            note_not_started();
                        });
                        return;
                    };
                    vacant.insert(slot)
                }
            };
            let bytes = js_sys::Uint8Array::from(bytes);
            let message = js_sys::Object::new();
            let sent = js_sys::Reflect::set(&message, &"id".into(), &number(id))
                .and_then(|_| js_sys::Reflect::set(&message, &field.into(), &bytes))
                .and_then(|_| {
                    slot.worker
                        .post_message_with_transfer(&message, &js_sys::Array::of1(&bytes.buffer()))
                });
            if let Err(e) = sent {
                log::error!("sending a request to the worker failed: {e:?}");
            }
        });
    }

    /// Posts `id` alone to the worker as `field`, when it runs.
    fn tell(&self, field: &str, id: u64) {
        WORKERS.with(|workers| {
            let workers = workers.borrow();
            let Some(slot) = workers.get(&self.worker) else {
                return;
            };
            let message = js_sys::Object::new();
            let sent = js_sys::Reflect::set(&message, &field.into(), &number(id))
                .and_then(|_| slot.worker.post_message(&message));
            if let Err(e) = sent {
                log::error!("telling the worker to {field} a request failed: {e:?}");
            }
        });
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "ids are counted up from 0 and never reach 2^53"
)]
fn number(id: u64) -> JsValue {
    JsValue::from_f64(id as f64)
}

impl Remote for WorkerRemote {
    fn send(&self, id: u64, request: Vec<u8>) {
        self.post(id, "request", &request);
    }

    fn read(&self, id: u64, file: &[u8], to_store: bool) {
        self.post(id, if to_store { "new_file" } else { "file" }, file);
    }

    fn drop_read(&self, id: u64) {
        self.tell("drop", id);
    }

    fn draw(&self, id: u64, request: Vec<u8>) {
        self.post(id, "lines", &request);
    }

    fn forget(&self, id: u64) {
        self.tell("forget", id);
    }

    fn compare(&self, id: u64, request: Vec<u8>) {
        self.post(id, "compare", &request);
    }

    fn restart(&self) {
        if let Some(cache) = self.cache.upgrade() {
            restart(self.worker, &cache);
        }
    }

    fn first_away(&self) -> bool {
        true
    }
}

impl Drop for WorkerRemote {
    fn drop(&mut self) {
        if let Some(slot) = WORKERS.with(|w| w.borrow_mut().remove(&self.worker)) {
            slot.worker.terminate();
        }
    }
}

/// A worker doing a single job, the file of an export or an Interference check, ended with this.
struct OwnWorker {
    worker: web_sys::Worker,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_error: Closure<dyn FnMut(web_sys::Event)>,
}

impl Drop for OwnWorker {
    fn drop(&mut self) {
        self.worker.terminate();
    }
}

/// What waits for the file of an export.
struct Export {
    landed: Box<dyn FnOnce(Result<js_sys::Uint8Array, ExportError>)>,
    /// Kept until the worker started, for the page to run when it does not.
    request: Option<Vec<u8>>,
}

impl Export {
    /// Runs the export on the page while its worker has not started, else says that it crashed.
    fn give_up(self, reason: &str) {
        let file = self.request.map_or_else(
            || {
                log::error!("the worker of an export died: {reason}");
                Err(ExportError::Crashed)
            },
            |request| {
                log::error!("no worker for the export, the page runs it: {reason}");
                note_not_started();
                workspace_kit::export::remote::serve(&request).map(|file| file.as_slice().into())
            },
        );
        (self.landed)(file);
    }
}

/// Has exports and Interference checks run in workers from now on.
pub fn take_jobs() {
    // The same ones when set before.
    let _ = workspace_kit::export::AWAY.set(export);
    let _ = workspace_kit::analysis::AWAY.set(check);
}

/// Runs the export `request` in a worker of its own, which ends with what this returns, or on the
/// page when none starts.
pub fn export(
    request: Vec<u8>,
    landed: Box<dyn FnOnce(Result<js_sys::Uint8Array, ExportError>)>,
) -> Option<Box<dyn std::any::Any>> {
    let message = js_sys::Object::new();
    let bytes = js_sys::Uint8Array::from(request.as_slice());
    let waiting = Rc::new(RefCell::new(Some(Export {
        landed,
        request: Some(request),
    })));
    let on_message = {
        let waiting = Rc::clone(&waiting);
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            export_reply(&waiting, &event.data());
        })
    };
    let on_error = {
        let waiting = Rc::clone(&waiting);
        Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            let export = waiting.borrow_mut().take();
            if let Some(export) = export {
                export.give_up("it raised an error");
            }
        })
    };
    let worker = launch(&on_message, &on_error);
    let sent = worker.as_ref().is_some_and(|worker| {
        js_sys::Reflect::set(&message, &"exports".into(), &JsValue::TRUE)
            .and_then(|_| js_sys::Reflect::set(&message, &"request".into(), &bytes))
            .and_then(|_| {
                worker.post_message_with_transfer(&message, &js_sys::Array::of1(&bytes.buffer()))
            })
            .is_ok()
    });
    let exporter = worker.map(|worker| OwnWorker {
        worker,
        _on_message: on_message,
        _on_error: on_error,
    });
    if !sent {
        let export = waiting.borrow_mut().take();
        if let Some(export) = export {
            export.give_up("it took no request");
        }
        return None;
    }
    Some(Box::new(exporter))
}

/// Takes the message `data` of the worker of the export `waiting`.
fn export_reply(waiting: &RefCell<Option<Export>>, data: &JsValue) {
    let field = |name: &str| js_sys::Reflect::get(data, &name.into()).ok();
    if field("ready").is_some_and(|ready| ready.is_truthy()) {
        if let Some(export) = &mut *waiting.borrow_mut() {
            export.request = None;
        }
        return;
    }
    let Some(export) = waiting.borrow_mut().take() else {
        return;
    };
    let text = |name| field(name).and_then(|value| value.as_string());
    if let Some(file) = field("reply").and_then(|r| r.dyn_into::<js_sys::Uint8Array>().ok()) {
        (export.landed)(Ok(file));
    } else if let Some(failed) = text("startFailed") {
        export.give_up(&failed);
    } else {
        let failed = text("failed").unwrap_or_default();
        // An error of `serve_export` reads "Error: …", any other is a crash.
        match failed.strip_prefix("Error: ") {
            Some(said) => (export.landed)(Err(ExportError::Remote(said.into()))),
            None => export.give_up(&failed),
        }
    }
}

/// Makes the file of the export `request`, in the export's worker.
///
/// # Errors
/// Returns what the dialog says when the export fails.
#[wasm_bindgen]
pub fn serve_export(request: &[u8]) -> Result<Vec<u8>, JsError> {
    workspace_kit::export::remote::serve(request).map_err(|e| JsError::new(&e.to_string()))
}

/// Compares the pairs of `request` in a worker of its own, which ends with what this returns,
/// `None` when none starts.
pub fn check(request: Vec<u8>, answered: Box<dyn FnMut(Answer)>) -> Option<Box<dyn std::any::Any>> {
    let checker = start_check(&request, answered);
    if checker.is_none() {
        note_not_started();
    }
    Some(Box::new(checker?))
}

fn start_check(request: &[u8], mut answered: Box<dyn FnMut(Answer)>) -> Option<OwnWorker> {
    // Whether the worker started this program, after which its failures are those of a pair.
    let mut ready = false;
    let take = Rc::new(RefCell::new(move |data: &JsValue| {
        let field = |name: &str| js_sys::Reflect::get(data, &name.into()).ok();
        if field("ready").is_some_and(|ready| ready.is_truthy()) {
            ready = true;
        } else if let Some(reply) =
            field("compared").and_then(|r| r.dyn_into::<js_sys::Uint8Array>().ok())
        {
            answered(Answer::Compared(reply.to_vec()));
        } else if field("reply").is_none_or(|reply| reply.is_undefined()) {
            log::error!("the worker of an interference check failed: {data:?}");
            answered(if ready {
                Answer::BrokeDown
            } else {
                note_not_started();
                Answer::NeverStarted
            });
        }
    }));
    let on_message = {
        let take = Rc::clone(&take);
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            take.borrow_mut()(&event.data());
        })
    };
    let on_error = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
        take.borrow_mut()(&event);
    });
    let worker = launch(&on_message, &on_error)?;
    let checker = OwnWorker {
        worker,
        _on_message: on_message,
        _on_error: on_error,
    };
    let request = js_sys::Uint8Array::from(request);
    let message = js_sys::Object::new();
    js_sys::Reflect::set(&message, &"check".into(), &JsValue::TRUE).ok()?;
    js_sys::Reflect::set(&message, &"request".into(), &request).ok()?;
    checker
        .worker
        .post_message_with_transfer(&message, &js_sys::Array::of1(&request.buffer()))
        .ok()?;
    Some(checker)
}

/// Compares the pairs of `request` in the worker, posting the reply of each to the page. Returns
/// nothing, as bytes like [`serve_build`] does.
///
/// # Errors
/// Returns the reason when the request is not one the page's check sends.
#[wasm_bindgen]
pub fn serve_check(request: &[u8]) -> Result<Vec<u8>, JsError> {
    interference::serve(request, |reply| {
        let reply = js_sys::Uint8Array::from(reply.as_slice());
        let message = js_sys::Object::new();
        let posted = js_sys::Reflect::set(&message, &"compared".into(), &reply).and_then(|_| {
            js_sys::global()
                .unchecked_into::<web_sys::DedicatedWorkerGlobalScope>()
                .post_message_with_transfer(&message, &js_sys::Array::of1(&reply.buffer()))
        });
        if let Err(e) = posted {
            log::error!("handing back a compared pair failed: {e:?}");
        }
    })
    .map_err(|e| JsError::new(&e.to_string()))?;
    Ok(Vec::new())
}

/// Works out the lines the page asks for as request `id`, in the worker, and returns the reply the
/// page lands, empty once the page forgot them. Awaits what `pause` returns every few
/// milliseconds, so other requests get their turn.
///
/// # Errors
/// Returns the reason when the request is not one the page's model cache sends.
#[wasm_bindgen]
pub async fn serve_lines(
    id: f64,
    request: Vec<u8>,
    pause: js_sys::Function,
) -> Result<Vec<u8>, JsError> {
    SERVING.set(id);
    let task = with_replica(|replica, reg| replica.lines(&request, reg))
        .map_err(|e| JsError::new(&e.to_string()))?;
    DRAWING.with_borrow_mut(|drawing| drawing.push(id));
    let lines = task
        .run(async || {
            if let Ok(paused) = pause.call0(&JsValue::NULL) {
                let _ = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::from(paused)).await;
            }
            DRAWING.with_borrow(|drawing| drawing.contains(&id))
        })
        .await;
    forget_lines(id);
    Ok(LinesTask::reply(lines.as_ref()))
}

/// Stops working on the lines asked for as request `id`, in the worker.
#[wasm_bindgen]
pub fn forget_lines(id: f64) {
    DRAWING.with_borrow_mut(|drawing| drawing.retain(|one| one.to_bits() != id.to_bits()));
}

/// The replica this worker serves and the modules it reads projects with.
fn with_replica<T>(serve: impl FnOnce(&mut Replica, &project::ModuleRegistry) -> T) -> T {
    REPLICA.with(|replica| {
        let mut replica = replica.borrow_mut();
        let (replica, reg) = replica.get_or_insert_with(|| {
            // The page replaces a worker that ends, but only the user can stop a build that hangs.
            wasm_libc::end_without_memory();
            (
                Replica::new(modules::kinds()).reporting(report),
                modules::registry(),
            )
        });
        serve(replica, reg)
    })
}

/// Builds what the page asks for as request `id`, in the worker, and posts the parts the page lands.
///
/// # Errors
/// Returns the reason when the request is not one the page's model cache sends.
#[wasm_bindgen]
pub fn serve_build(id: f64, request: &[u8]) -> Result<(), JsError> {
    SERVING.set(id);
    with_replica(|replica, reg| replica.serve(request, reg, &mut post_part))
        .map_err(|e| JsError::new(&e.to_string()))
}

/// Posts one part of the build the worker serves.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the replica hands its replies over"
)]
fn post_part(part: Vec<u8>) {
    let part = js_sys::Uint8Array::from(part.as_slice());
    let buffer = js_sys::Array::of1(&part.buffer());
    post_moving("part", &part, &buffer);
}

/// Compares an imported body with a file as request `id`, in the worker, and returns the reply the page lands.
///
/// # Errors
/// Returns the reason when the request is not one the page's model cache sends.
#[wasm_bindgen]
pub fn serve_compare(id: f64, request: &[u8]) -> Result<Vec<u8>, JsError> {
    SERVING.set(id);
    with_replica(|replica, reg| replica.compare(request, reg, report_percent))
        .map_err(|e| JsError::new(&e.to_string()))
}

/// Posts how much of the file it reads the worker read.
fn report_percent(percent: u8) {
    post("percent", &f64::from(percent).into());
}

/// Reads `file` as request `id`, in the worker, and returns the reply the page lands.
#[wasm_bindgen]
#[must_use]
pub fn serve_read(id: f64, file: Vec<u8>, to_store: bool) -> Vec<u8> {
    SERVING.set(id);
    with_replica(|replica, _| replica.read(file, to_store, report_percent))
}

/// Posts what the worker read from the large files of its project, each once.
#[wasm_bindgen]
pub fn post_reads() {
    for (id, read) in with_replica(|replica, _| replica.unkept_reads()) {
        let read = match read.to_bytes() {
            Ok(read) => js_sys::Uint8Array::from(read.as_slice()),
            Err(e) => {
                log::warn!("{e}");
                continue;
            }
        };
        let message = js_sys::Object::new();
        let posted = js_sys::Reflect::set(&message, &"of".into(), &id.to_string().into())
            .and_then(|_| js_sys::Reflect::set(&message, &"read".into(), &read))
            .and_then(|_| {
                js_sys::global()
                    .unchecked_into::<web_sys::DedicatedWorkerGlobalScope>()
                    .post_message_with_transfer(&message, &js_sys::Array::of1(&read.buffer()))
            });
        if let Err(e) = posted {
            log::error!("posting what was read from a file failed: {e:?}");
        }
    }
}

/// Posts the step the worker walks to the page, `None` once the walk ended.
fn report(step: Option<PartStep>) {
    let step = step.map_or(JsValue::NULL, |step| {
        serde_json::to_string(&step)
            .expect("a step and its hash serialize to JSON")
            .into()
    });
    post("walking", &step);
}

/// Posts `value` to the page as `field` of the request the worker serves.
fn post(field: &str, value: &JsValue) {
    post_moving(field, value, &js_sys::Array::new());
}

/// Like [`post`], moving `buffers` to the page instead of copying them.
fn post_moving(field: &str, value: &JsValue, buffers: &js_sys::Array) {
    let message = js_sys::Object::new();
    let posted = js_sys::Reflect::set(&message, &"id".into(), &SERVING.get().into())
        .and_then(|_| js_sys::Reflect::set(&message, &field.into(), value))
        .and_then(|_| {
            js_sys::global()
                .unchecked_into::<web_sys::DedicatedWorkerGlobalScope>()
                .post_message_with_transfer(&message, buffers)
        });
    if let Err(e) = posted {
        log::error!("posting the {field} of a request failed: {e:?}");
    }
}
