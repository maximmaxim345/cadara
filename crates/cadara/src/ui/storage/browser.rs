//! Storage in the browser: a [`MemoryFs`] loaded from `IndexedDB` at startup
//! and written back to it on every change. Blobs live in a separate store
//! that is only read on request.

// JS values are bound to the browser thread, so its futures never need `Send`.
#![allow(clippy::future_not_send)]

use super::{Change, Entry, MemoryFs, Node};
use iced::time::{Duration, Instant};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{IdbDatabase, IdbRequest, IdbTransactionMode};

const DATABASE: &str = "cadara";
const STORE: &str = "files";
const BLOBS: &str = "blobs";
const FIRST_RETRY_WAIT: Duration = Duration::from_millis(250);
const MAX_RETRY_WAIT: Duration = Duration::from_secs(5);

struct State {
    fs: MemoryFs,
    db: Option<IdbDatabase>,
    /// Message for the file error banner not shown yet.
    failure: Option<String>,
    /// Retried writes all went through since the last poll.
    recovered: bool,
    /// Paths whose last write failed, written again once `next_retry` passes.
    retry: BTreeSet<PathBuf>,
    /// Blobs whose last write failed, with the value to write again.
    blob_retry: Vec<(PathBuf, JsValue)>,
    /// Blobs not stored yet, in flight or failed.
    unstored_blobs: BTreeSet<PathBuf>,
    /// Paths written while blobs were unstored, so a project file never lands before its blobs.
    held: BTreeSet<PathBuf>,
    /// Blobs read since the last [`take_blobs`].
    arrived: Vec<(PathBuf, io::Result<Vec<u8>>)>,
    retries_in_flight: usize,
    writes_in_flight: usize,
    next_retry: Option<Instant>,
    retry_wait: Duration,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        fs: MemoryFs::default(),
        db: None,
        failure: None,
        recovered: false,
        retry: BTreeSet::new(),
        blob_retry: Vec::new(),
        unstored_blobs: BTreeSet::new(),
        held: BTreeSet::new(),
        arrived: Vec::new(),
        retries_in_flight: 0,
        writes_in_flight: 0,
        next_retry: None,
        retry_wait: FIRST_RETRY_WAIT,
    });
}

fn describe(error: &JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

fn key(path: &Path) -> JsValue {
    JsValue::from_str(&path.to_string_lossy())
}

fn encode(node: &Node) -> Result<JsValue, JsValue> {
    let record = js_sys::Object::new();
    match node {
        Node::File { bytes, modified } => {
            js_sys::Reflect::set(
                &record,
                &"bytes".into(),
                &js_sys::Uint8Array::from(&bytes[..]),
            )?;
            #[allow(clippy::cast_precision_loss)]
            js_sys::Reflect::set(&record, &"modified".into(), &(*modified as f64).into())?;
        }
        Node::Dir => {
            js_sys::Reflect::set(&record, &"dir".into(), &true.into())?;
        }
    }
    Ok(record.into())
}

fn decode(record: &JsValue) -> Option<Node> {
    if js_sys::Reflect::get(record, &"dir".into())
        .ok()?
        .is_truthy()
    {
        return Some(Node::Dir);
    }
    let bytes = js_sys::Reflect::get(record, &"bytes".into())
        .ok()?
        .dyn_into::<js_sys::Uint8Array>()
        .ok()?
        .to_vec();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let modified = js_sys::Reflect::get(record, &"modified".into())
        .ok()?
        .as_f64()
        .unwrap_or(0.0) as u64;
    Some(Node::File { bytes, modified })
}

/// Waits for `request` to succeed and returns its result.
async fn finish(request: &IdbRequest) -> Result<JsValue, JsValue> {
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        request.set_onsuccess(Some(&resolve));
        request.set_onerror(Some(&reject));
    });
    wasm_bindgen_futures::JsFuture::from(promise).await?;
    request.result()
}

async fn open() -> Result<(IdbDatabase, MemoryFs), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    if let Ok(promise) = window.navigator().storage().persist() {
        // Handles a refusal without waiting for the answer.
        drop(wasm_bindgen_futures::JsFuture::from(promise));
    }
    let factory = window.indexed_db()?.ok_or("IndexedDB is unavailable")?;
    let request = factory.open_with_u32(DATABASE, 2)?;
    let upgrading = request.clone();
    let upgrade = wasm_bindgen::closure::Closure::once_into_js(move || {
        if let Some(db) = upgrading
            .result()
            .ok()
            .and_then(|r| r.dyn_into::<IdbDatabase>().ok())
        {
            for store in [STORE, BLOBS] {
                if !db.object_store_names().contains(store) {
                    let _ = db.create_object_store(store);
                }
            }
        }
    });
    request.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
    let notice = std::rc::Rc::new(RefCell::new(None::<web_sys::Element>));
    let showing = notice.clone();
    // The app starts only after the open, so the page shows the notice itself.
    let blocked = wasm_bindgen::closure::Closure::once_into_js(move || {
        let document = web_sys::window().and_then(|w| w.document());
        *showing.borrow_mut() = document.and_then(|document| {
            let paragraph = document.create_element("p").ok()?;
            paragraph.set_text_content(Some(
                "Close other CADara tabs so browser storage can be upgraded.",
            ));
            document.body()?.append_child(&paragraph).ok()?;
            Some(paragraph)
        });
    });
    request.set_onblocked(Some(blocked.unchecked_ref()));
    let opened = finish(&request).await;
    if let Some(notice) = notice.take() {
        notice.remove();
    }
    let db: IdbDatabase = opened?.dyn_into()?;
    let closing = db.clone();
    let close = wasm_bindgen::closure::Closure::once_into_js(move || {
        closing.close();
        STATE.with_borrow_mut(|state| {
            state.db = None;
            state.failure = Some(
                "Browser storage was upgraded in another tab. Reload this tab to keep saving."
                    .into(),
            );
        });
    });
    db.set_onversionchange(Some(close.unchecked_ref()));
    let store = db
        .transaction_with_str_and_mode(STORE, IdbTransactionMode::Readonly)?
        .object_store(STORE)?;
    let (keys, values) = (store.get_all_keys()?, store.get_all()?);
    let keys: js_sys::Array = finish(&keys).await?.dyn_into()?;
    let values: js_sys::Array = finish(&values).await?.dyn_into()?;
    let records = keys
        .iter()
        .zip(values.iter())
        .filter_map(|(key, value)| Some((PathBuf::from(key.as_string()?), decode(&value)?)));
    Ok((db, MemoryFs::from_records(records)))
}

/// Loads the stored files, noting a failure for the banner when browser storage is unavailable.
pub async fn load() {
    let opened = open().await;
    STATE.with_borrow_mut(|state| match opened {
        Ok((db, fs)) => {
            state.db = Some(db);
            state.fs = fs;
        }
        Err(e) => {
            log::error!("opening browser storage failed: {}", describe(&e));
            state.failure = Some(format!(
                "Browser storage is unavailable, so projects can't be saved. {}",
                describe(&e)
            ));
        }
    });
}

/// Writes `changes` to `IndexedDB` in one transaction, retrying their paths when it fails.
fn persist(state: &mut State, changes: &[Change], retry: bool) {
    let Some(db) = &state.db else {
        return;
    };
    if !state.unstored_blobs.is_empty() {
        state
            .held
            .extend(changes.iter().map(|c| c.path().to_path_buf()));
        return;
    }
    let issued = (|| {
        let transaction = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
        let store = transaction.object_store(STORE)?;
        for change in changes {
            match change {
                Change::Put(path, node) => store.put_with_key(&encode(node)?, &key(path))?,
                Change::Delete(path) => store.delete(&key(path))?,
            };
        }
        // Without it a page that goes away drops the transaction before its automatic commit.
        #[allow(deprecated)]
        let _ = transaction.commit();
        Ok::<_, JsValue>(transaction)
    })();
    let paths: Vec<PathBuf> = changes.iter().map(|c| c.path().to_path_buf()).collect();
    if retry {
        state.retries_in_flight += 1;
    }
    let transaction = match issued {
        Ok(transaction) => transaction,
        Err(e) => {
            failed(state, paths, &describe(&e), retry);
            return;
        }
    };
    state.writes_in_flight += 1;
    let watched = transaction.clone();
    let done = wasm_bindgen::closure::Closure::once_into_js(move |event: web_sys::Event| {
        let error = (event.type_() != "complete").then(|| {
            watched
                .error()
                .map_or_else(|| "The write was aborted.".into(), |e| e.message())
        });
        STATE.with_borrow_mut(|state| {
            state.writes_in_flight -= 1;
            match error {
                Some(error) => failed(state, paths, &error, retry),
                None if retry => retry_succeeded(state),
                None => {}
            }
        });
    });
    transaction.set_oncomplete(Some(done.unchecked_ref()));
    transaction.set_onabort(Some(done.unchecked_ref()));
}

fn failed(state: &mut State, paths: Vec<PathBuf>, error: &str, retry: bool) {
    log::error!("writing to browser storage failed: {error}");
    if retry {
        state.retries_in_flight -= 1;
    }
    // Thumbnails render again from their documents, so a lost write needs no retry.
    let thumbnails = crate::ui::library::thumbnails_dir(&crate::ui::library::projects_root());
    let paths: Vec<PathBuf> = paths
        .into_iter()
        .filter(|path| !path.starts_with(&thumbnails))
        .collect();
    if paths.is_empty() {
        return;
    }
    state.retry.extend(paths);
    schedule_retry(state, error, retry);
}

fn retry_succeeded(state: &mut State) {
    state.retries_in_flight -= 1;
    if state.retries_in_flight == 0 && state.retry.is_empty() && state.blob_retry.is_empty() {
        state.recovered = true;
        state.retry_wait = FIRST_RETRY_WAIT;
    }
}

fn schedule_retry(state: &mut State, error: &str, retry: bool) {
    state.recovered = false;
    state.failure = Some(format!(
        "Saving to browser storage failed, retrying. {error}"
    ));
    if state.next_retry.is_none() {
        if retry {
            state.retry_wait = (state.retry_wait * 2).min(MAX_RETRY_WAIT);
        }
        state.next_retry = Some(Instant::now() + state.retry_wait);
    }
}

/// The write that brings `path` in storage to its state in `fs`.
fn current_change(fs: &MemoryFs, path: PathBuf) -> Change {
    match fs.node(&path).cloned() {
        Some(node) => Change::Put(path, node),
        None => Change::Delete(path),
    }
}

fn change(apply: impl FnOnce(&mut MemoryFs) -> io::Result<Vec<Change>>) -> io::Result<()> {
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable"));
        }
        let changes = apply(&mut state.fs)?;
        persist(state, &changes, false);
        Ok(())
    })
}

/// Writes are in flight or due again, or their outcome waits for [`poll_writes`].
#[must_use]
pub fn busy() -> bool {
    STATE.with_borrow(|state| {
        state.writes_in_flight > 0
            || state.next_retry.is_some()
            || state.failure.is_some()
            || state.recovered
    })
}

/// Writes failed paths again when due, then reports new failures or a recovery.
#[must_use]
pub fn poll_writes() -> Option<Result<(), String>> {
    STATE.with_borrow_mut(|state| {
        if state.next_retry.is_some_and(|at| Instant::now() >= at) {
            state.next_retry = None;
            for path in std::mem::take(&mut state.retry) {
                let change = current_change(&state.fs, path);
                persist(state, &[change], true);
            }
            for (path, value) in std::mem::take(&mut state.blob_retry) {
                put_blob(state, path, value, true);
            }
        }
        if let Some(failure) = state.failure.take() {
            return Some(Err(failure));
        }
        std::mem::take(&mut state.recovered).then_some(Ok(()))
    })
}

/// # Errors
/// Returns [`io::ErrorKind::NotFound`] when `path` is no stored file.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    STATE.with_borrow(|state| state.fs.read(path))
}

/// Replaces the file in one `IndexedDB` transaction, so it is never torn.
///
/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::write`].
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let now = crate::ui::library::now_secs();
    change(|fs| fs.write(path, bytes, now))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::rename`].
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    change(|fs| fs.rename(from, to))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::remove_file`].
pub fn remove_file(path: &Path) -> io::Result<()> {
    change(|fs| fs.remove_file(path))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::remove_dir_all`].
pub fn remove_dir_all(path: &Path) -> io::Result<()> {
    change(|fs| fs.remove_dir_all(path))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::create_dir_all`].
pub fn create_dir_all(path: &Path) -> io::Result<()> {
    change(|fs| fs.create_dir_all(path))
}

/// # Errors
/// Returns [`io::ErrorKind::AlreadyExists`] when `path` exists, else the [`io::Error`] of [`MemoryFs::create_dir_all`].
pub fn create_dir(path: &Path) -> io::Result<()> {
    if exists(path) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    create_dir_all(path)
}

#[must_use]
pub fn exists(path: &Path) -> bool {
    STATE.with_borrow(|state| state.fs.exists(path))
}

/// # Errors
/// Returns [`io::ErrorKind::NotFound`] when `dir` is no stored folder.
pub fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    STATE.with_borrow(|state| state.fs.list(dir))
}

/// Writes `value` as the blob at `path` in its own transaction, retrying it when that fails.
fn put_blob(state: &mut State, path: PathBuf, value: JsValue, retry: bool) {
    let Some(db) = &state.db else {
        return;
    };
    let issued = (|| {
        let transaction = db.transaction_with_str_and_mode(BLOBS, IdbTransactionMode::Readwrite)?;
        transaction
            .object_store(BLOBS)?
            .put_with_key(&value, &key(&path))?;
        Ok::<_, JsValue>(transaction)
    })();
    state.unstored_blobs.insert(path.clone());
    if retry {
        state.retries_in_flight += 1;
    }
    let transaction = match issued {
        Ok(transaction) => transaction,
        Err(e) => {
            blob_failed(state, path, value, &describe(&e), retry);
            return;
        }
    };
    state.writes_in_flight += 1;
    let watched = transaction.clone();
    let done = wasm_bindgen::closure::Closure::once_into_js(move |event: web_sys::Event| {
        let error = (event.type_() != "complete").then(|| {
            watched
                .error()
                .map_or_else(|| "The write was aborted.".into(), |e| e.message())
        });
        STATE.with_borrow_mut(|state| {
            state.writes_in_flight -= 1;
            if let Some(error) = error {
                blob_failed(state, path, value, &error, retry);
                return;
            }
            state.unstored_blobs.remove(&path);
            if state.unstored_blobs.is_empty() && !state.held.is_empty() {
                let held = std::mem::take(&mut state.held);
                let changes: Vec<Change> = held
                    .into_iter()
                    .map(|path| current_change(&state.fs, path))
                    .collect();
                persist(state, &changes, false);
            }
            if retry {
                retry_succeeded(state);
            }
        });
    });
    transaction.set_oncomplete(Some(done.unchecked_ref()));
    transaction.set_onabort(Some(done.unchecked_ref()));
}

fn blob_failed(state: &mut State, path: PathBuf, value: JsValue, error: &str, retry: bool) {
    log::error!("writing a blob to browser storage failed: {error}");
    if retry {
        state.retries_in_flight -= 1;
    }
    state.blob_retry.push((path, value));
    schedule_retry(state, error, retry);
}

/// Stores a blob that never changes once written, outside the in-memory mirror.
/// Later file writes reach `IndexedDB` only once the blob is stored.
///
/// # Errors
/// Returns an [`io::Error`] when browser storage is unavailable.
pub fn write_blob(path: &Path, bytes: &[u8]) -> io::Result<()> {
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable"));
        }
        put_blob(
            state,
            path.to_path_buf(),
            js_sys::Uint8Array::from(bytes).into(),
            false,
        );
        Ok(())
    })
}

/// Reads the blob at `path`.
///
/// # Errors
/// Returns [`io::ErrorKind::NotFound`] when no blob is stored at `path`, or the error of the read.
pub async fn read_blob(path: &Path) -> io::Result<Vec<u8>> {
    let request = STATE
        .with_borrow(|state| {
            let db = state.db.as_ref().ok_or("Browser storage is unavailable")?;
            db.transaction_with_str(BLOBS)?
                .object_store(BLOBS)?
                .get(&key(path))
        })
        .map_err(|e| io::Error::other(describe(&e)))?;
    let value = finish(&request).await.map_err(|_| {
        let error = request.error().ok().flatten();
        io::Error::other(error.map_or_else(|| "The read failed.".into(), |e| e.message()))
    })?;
    value
        .dyn_into::<js_sys::Uint8Array>()
        .map(|bytes| bytes.to_vec())
        .map_err(|_| io::ErrorKind::NotFound.into())
}

/// Starts reading the blob at `path`, which a later [`take_blobs`] returns.
pub fn request_blob(path: &Path) {
    let path = path.to_path_buf();
    wasm_bindgen_futures::spawn_local(async move {
        let read = read_blob(&path).await;
        STATE.with_borrow_mut(|state| state.arrived.push((path, read)));
    });
}

/// The blobs read since the last call.
#[must_use]
pub fn take_blobs() -> Vec<(PathBuf, io::Result<Vec<u8>>)> {
    STATE.with_borrow_mut(|state| std::mem::take(&mut state.arrived))
}
