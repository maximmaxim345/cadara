//! Builds the models of the web build in a Web Worker that runs a second
//! instance of this program, so walks never stall the page.
//!
//! The page posts its compiled module to the worker, which instantiates it,
//! then sends it build requests of the model cache and lands their replies.

use model_cache::{ModelCache, Remote, Replica};
use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use wasm_bindgen::prelude::{wasm_bindgen, Closure, JsError, JsValue};
use wasm_bindgen::JsCast;

/// The worker's script, `GLUE` standing for the URL of this program's JavaScript glue.
const SCRIPT: &str = r#"import init, { serve_build } from "GLUE";
let ready;
self.onmessage = (event) => {
  const { module, id, request } = event.data;
  if (module) {
    ready = init({ module_or_path: module }).catch((error) => {
      self.postMessage({ startFailed: String(error) });
      return new Promise(() => {});
    });
    return;
  }
  ready.then(() => serve_build(request)).then(
    (reply) => self.postMessage({ id, reply }, [reply.buffer]),
    (error) => self.postMessage({ id, failed: String(error) }),
  );
};
"#;

/// A worker serving one model cache, with its event handlers.
struct Slot {
    worker: web_sys::Worker,
    cache: Weak<ModelCache>,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_error: Closure<dyn FnMut(web_sys::Event)>,
}

thread_local! {
    /// The workers of the open projects, kept here since their handles never leave the page's thread.
    static WORKERS: RefCell<HashMap<u64, Slot>> = RefCell::new(HashMap::new());
    static SCRIPT_URL: Option<String> = script_url();
    static REPLICA: RefCell<Option<(Replica, project::ModuleRegistry)>> = const { RefCell::new(None) };
}

static NEXT_WORKER: AtomicU64 = AtomicU64::new(0);

/// A model cache building in a worker of its own, started on its first
/// request, `None` when the page names no glue for it.
pub fn model_cache() -> Option<Arc<ModelCache>> {
    SCRIPT_URL.with(Option::is_some).then(|| {
        let worker = NEXT_WORKER.fetch_add(1, Ordering::Relaxed);
        Arc::new_cyclic(|cache| {
            ModelCache::remote(Arc::new(WorkerRemote {
                worker,
                cache: Weak::clone(cache),
            }))
        })
    })
}

/// The URL of the worker's script, made from the glue URL the page sets as `cadaraGlue`.
fn script_url() -> Option<String> {
    let glue = js_sys::Reflect::get(&js_sys::global(), &"cadaraGlue".into())
        .ok()?
        .as_string()?;
    let script = SCRIPT.replace("GLUE", &glue);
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
    let url = SCRIPT_URL.with(Clone::clone)?;
    let options = web_sys::WorkerOptions::new();
    options.set_type(web_sys::WorkerType::Module);
    let handle = web_sys::Worker::new_with_options(&url, &options)
        .inspect_err(|e| log::error!("starting the build worker failed: {e:?}"))
        .ok()?;
    let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event| {
        reply(worker, &event);
    });
    handle.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    let on_error = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
        log::error!("the build worker stopped, models build on the page from now on");
        abandon(worker);
    });
    handle.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    let start = js_sys::Object::new();
    js_sys::Reflect::set(&start, &"module".into(), &wasm_bindgen::module()).ok()?;
    handle.post_message(&start).ok()?;
    Some(Slot {
        worker: handle,
        cache,
        _on_message: on_message,
        _on_error: on_error,
    })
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
    let Some(id) = field("id").and_then(|id| id.as_f64()) else {
        return;
    };
    let reply = field("reply")
        .and_then(|reply| reply.dyn_into::<js_sys::Uint8Array>().ok())
        .map(|reply| reply.to_vec());
    let Some(cache) = WORKERS.with(|w| w.borrow().get(&worker).and_then(|s| s.cache.upgrade()))
    else {
        return;
    };
    if reply.is_none() {
        let failed = field("failed").and_then(|failed| failed.as_string());
        log::error!(
            "a build in the worker failed: {}",
            failed.unwrap_or_default()
        );
        restart(worker, &cache);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "ids are counted up from 0 and never reach 2^53"
    )]
    cache.land(id as u64, reply.as_deref());
    crate::builds::wake();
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
    crate::builds::wake();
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

impl Remote for WorkerRemote {
    fn send(&self, id: u64, request: Vec<u8>) {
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
                            crate::builds::wake();
                        });
                        return;
                    };
                    vacant.insert(slot)
                }
            };
            let request = js_sys::Uint8Array::from(request.as_slice());
            let message = js_sys::Object::new();
            #[expect(
                clippy::cast_precision_loss,
                reason = "ids are counted up from 0 and never reach 2^53"
            )]
            let id = JsValue::from_f64(id as f64);
            let sent = js_sys::Reflect::set(&message, &"id".into(), &id)
                .and_then(|_| js_sys::Reflect::set(&message, &"request".into(), &request))
                .and_then(|_| {
                    slot.worker.post_message_with_transfer(
                        &message,
                        &js_sys::Array::of1(&request.buffer()),
                    )
                });
            if let Err(e) = sent {
                log::error!("sending a build to the worker failed: {e:?}");
            }
        });
    }

    fn restart(&self) {
        if let Some(cache) = self.cache.upgrade() {
            restart(self.worker, &cache);
        }
    }
}

impl Drop for WorkerRemote {
    fn drop(&mut self) {
        if let Some(slot) = WORKERS.with(|w| w.borrow_mut().remove(&self.worker)) {
            slot.worker.terminate();
        }
    }
}

/// Builds what the page asks for, in the worker, and returns the reply the page lands.
///
/// # Errors
/// Returns the reason when the request is not one the page's model cache sends.
#[wasm_bindgen]
pub fn serve_build(request: &[u8]) -> Result<Vec<u8>, JsError> {
    REPLICA.with(|replica| {
        let mut replica = replica.borrow_mut();
        let (replica, reg) = replica.get_or_insert_with(|| {
            (
                Replica::new(modeling_workspace::viewport::rich_mesh::mesh_with),
                crate::registry(),
            )
        });
        replica
            .serve(request, reg)
            .map_err(|e| JsError::new(&e.to_string()))
    })
}
