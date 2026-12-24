//! Storage in the browser: a [`MemoryFs`] loaded from `IndexedDB` at startup
//! and written back to it on every change. Blobs live in a separate store
//! that is only read on request.

// JS values are bound to the browser thread, so its futures never need `Send`.
#![allow(clippy::future_not_send)]

use super::{Blob, Change, Changed, Entry, GuardedWriteError, MemoryFs, Node, Revision};
use crate::unused::{id_at, is_old, is_saved, names, SweepError, Swept, FRESH, KEPT_UNUSED};
use project::AttachmentId;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{IdbDatabase, IdbRequest, IdbTransactionMode};
use web_time::{Duration, Instant};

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
    arrived: Vec<Blob>,
    retries_in_flight: usize,
    writes_in_flight: usize,
    next_retry: Option<Instant>,
    retry_wait: Duration,
    /// Guarded writes by path, one in flight at a time.
    guarded: BTreeMap<PathBuf, GuardedPath>,
    /// Files guarded writes found replaced, not taken yet.
    changed: Vec<Changed>,
    /// Paths a guarded write found no file at.
    missing: BTreeSet<PathBuf>,
    /// Files [`create_file`] is storing, or failed to with the error not told yet.
    creating: BTreeMap<PathBuf, Option<String>>,
}

/// The guarded writes of one path.
#[derive(Default)]
struct GuardedPath {
    in_flight: bool,
    /// The write waiting for the one in flight, which stores what the mirror holds when it starts.
    next: Option<GuardedWrite>,
    /// Another tab replaced the content the writes expected: later writes wait for one that
    /// expects what that tab stored.
    refused: Option<Refused>,
}

/// What a path holds that another tab replaced first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Refused {
    /// Storage is being read.
    Reading,
    /// The content the other tab stored.
    Stored(Revision),
}

/// What a guarded write checks and keeps besides storing the path as the mirror holds it.
#[derive(Clone)]
struct GuardedWrite {
    /// The content the write replaces, `None` to replace whatever is stored.
    base: Option<Revision>,
    /// Where the content it replaces is kept first, and those bytes.
    backup: Option<(PathBuf, Vec<u8>)>,
}

impl GuardedWrite {
    /// This write, waiting behind `earlier`, which has not reached storage.
    fn after(self, earlier: Option<Self>) -> Self {
        let Some(earlier) = earlier else {
            return self;
        };
        Self {
            base: earlier.base,
            backup: earlier.backup.or(self.backup),
        }
    }
}

impl State {
    fn new() -> Self {
        Self {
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
            guarded: BTreeMap::new(),
            changed: Vec::new(),
            creating: BTreeMap::new(),
            missing: BTreeSet::new(),
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::new());
}

/// The storage of another tab, which a test swaps in to act as two tabs in one page.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub struct OtherTab(State);

#[cfg(debug_assertions)]
impl OtherTab {
    /// A tab that has not loaded storage yet.
    #[must_use]
    pub fn new() -> Self {
        Self(State::new())
    }
}

#[cfg(debug_assertions)]
impl Default for OtherTab {
    fn default() -> Self {
        Self::new()
    }
}

/// Closes the connection to `IndexedDB` of the current tab, so every later write fails, as a
/// full or revoked storage makes it.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn close_storage() {
    STATE.with_borrow(|state| {
        if let Some(db) = &state.db {
            db.close();
        }
    });
}

/// Makes `other` the tab storage calls act for, keeping the current one in its place.
///
/// Swap only while no write is in flight: a write lands in the tab current when it finishes.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn swap_tab(other: &mut OtherTab) {
    STATE.with_borrow_mut(|state| std::mem::swap(state, &mut other.0));
}

pub(super) fn describe(error: &JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

pub(super) fn key(path: &Path) -> JsValue {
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
pub(super) async fn finish(request: &IdbRequest) -> Result<JsValue, JsValue> {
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
async fn load() {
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
    // Thumbnails render again from their documents and cards from their logs, so a lost write
    // needs no retry.
    let root = crate::layout::projects_root();
    let (thumbnails, card_key) = (
        crate::layout::thumbnails_dir(&root),
        crate::layout::card_key_path(&root),
    );
    let paths: Vec<PathBuf> = paths
        .into_iter()
        .filter(|path| {
            !path.starts_with(&thumbnails)
                && *path != card_key
                && path.file_name() != Some(crate::layout::CARD_CACHE.as_ref())
        })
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
fn busy() -> bool {
    STATE.with_borrow(|state| {
        state.writes_in_flight > 0
            || state.next_retry.is_some()
            || state.failure.is_some()
            || state.recovered
    })
}

/// Writes failed paths again when due, then reports new failures or a recovery.
#[must_use]
fn poll_writes() -> Option<Result<(), String>> {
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
            start_waiting_guarded(state);
        }
        if let Some(failure) = state.failure.take() {
            return Some(Err(failure));
        }
        std::mem::take(&mut state.recovered).then_some(Ok(()))
    })
}

/// # Errors
/// Returns [`io::ErrorKind::NotFound`] when `path` is no stored file.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    STATE.with_borrow(|state| state.fs.read(path))
}

/// Replaces the file in one `IndexedDB` transaction, so it is never torn.
///
/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::write`].
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let now = crate::layout::now_secs();
    change(|fs| fs.write(path, bytes, now))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::rename`].
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    change(|fs| fs.rename(from, to))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::remove_file`].
fn remove_file(path: &Path) -> io::Result<()> {
    change(|fs| fs.remove_file(path))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::remove_dir_all`].
fn remove_dir_all(path: &Path) -> io::Result<()> {
    change(|fs| fs.remove_dir_all(path))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::create_dir_all`].
fn create_dir_all(path: &Path) -> io::Result<()> {
    change(|fs| fs.create_dir_all(path))
}

/// # Errors
/// Returns [`io::ErrorKind::AlreadyExists`] when `path` exists, else the [`io::Error`] of [`MemoryFs::create_dir_all`].
fn create_dir(path: &Path) -> io::Result<()> {
    if exists(path) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    create_dir_all(path)
}

#[must_use]
fn exists(path: &Path) -> bool {
    STATE.with_borrow(|state| state.fs.exists(path))
}

/// # Errors
/// Returns [`io::ErrorKind::NotFound`] when `dir` is no stored folder.
fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    STATE.with_borrow(|state| state.fs.list(dir))
}

/// A transaction writing files and blobs together.
fn write_both(db: &IdbDatabase) -> Result<web_sys::IdbTransaction, JsValue> {
    let stores = js_sys::Array::of2(&STORE.into(), &BLOBS.into());
    db.transaction_with_str_sequence_and_mode(&stores, IdbTransactionMode::Readwrite)
}

/// Notes in `transaction` the time `now` in an empty file at `path`, since a blob holds no date.
fn put_date(transaction: &web_sys::IdbTransaction, path: &Path, now: u64) -> Result<(), JsValue> {
    let date = Node::File {
        bytes: Vec::new(),
        modified: now,
    };
    transaction
        .object_store(STORE)?
        .put_with_key(&encode(&date)?, &key(path))?;
    Ok(())
}

/// Writes `value` as the blob at `path` and when that was, as an empty file at the same path, in
/// one transaction, retrying it when that fails.
fn put_blob(state: &mut State, path: PathBuf, value: JsValue, retry: bool) {
    let Some(db) = &state.db else {
        return;
    };
    let issued = (|| {
        let transaction = write_both(db)?;
        transaction
            .object_store(BLOBS)?
            .put_with_key(&value, &key(&path))?;
        put_date(&transaction, &path, crate::layout::now_secs())?;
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
            if state.unstored_blobs.is_empty() {
                start_waiting_guarded(state);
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
fn write_blob(path: &Path, bytes: &[u8]) -> io::Result<()> {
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
async fn read_blob(path: &Path) -> io::Result<Vec<u8>> {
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

/// Starts reading the blobs at `path` and `beside`, which a later [`take_blobs`] returns.
fn request_blob(path: &Path, beside: &Path) {
    let (path, beside) = (path.to_path_buf(), beside.to_path_buf());
    wasm_bindgen_futures::spawn_local(async move {
        let blob = Blob {
            read: read_blob(&path).await,
            beside: super::browser_cache::read(&beside).await,
            path,
        };
        STATE.with_borrow_mut(|state| state.arrived.push(blob));
    });
}

/// The blobs read since the last call.
#[must_use]
fn take_blobs() -> Vec<Blob> {
    STATE.with_borrow_mut(|state| std::mem::take(&mut state.arrived))
}

/// Stores `bytes` at `path` unless storage holds a file there, reading and writing in one
/// `IndexedDB` transaction, which the browser runs apart from those of other tabs.
///
/// `None` until the transaction is over. The mirror then holds what storage does, which the
/// next call gives.
///
/// # Errors
/// Returns an [`io::Error`] when browser storage is unavailable, or that of the last call.
fn create_file(
    path: &Path,
    bytes: &[u8],
    unusable: Option<(&[u8], &Path)>,
) -> io::Result<Option<Vec<u8>>> {
    match STATE.with_borrow_mut(|state| state.creating.remove(path)) {
        Some(Some(error)) => return Err(io::Error::other(error)),
        Some(None) => {
            STATE.with_borrow_mut(|state| state.creating.insert(path.to_path_buf(), None));
            return Ok(None);
        }
        None => {}
    }
    if let Ok(held) = read(path) {
        if unusable.is_none_or(|(bad, _)| bad != held) {
            return Ok(Some(held));
        }
    }
    if let Some(dir) = path.parent() {
        create_dir_all(dir)?;
    }
    let create = Create {
        path: path.to_path_buf(),
        bytes: bytes.to_vec(),
        unusable: unusable.map(|(bad, kept)| (bad.to_vec(), kept.to_path_buf())),
    };
    STATE.with_borrow_mut(|state| {
        let db = state.db.clone();
        let db = db.ok_or_else(|| io::Error::other("Browser storage is unavailable"))?;
        create
            .issue(&db)
            .map_err(|e| io::Error::other(describe(&e)))?;
        state.writes_in_flight += 1;
        state.creating.insert(path.to_path_buf(), None);
        Ok(None)
    })
}

/// A file [`create_file`] stores.
struct Create {
    path: PathBuf,
    bytes: Vec<u8>,
    unusable: Option<(Vec<u8>, PathBuf)>,
}

impl Create {
    fn issue(self, db: &IdbDatabase) -> Result<(), JsValue> {
        let transaction = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
        let files = transaction.object_store(STORE)?;
        let stored = files.get(&key(&self.path))?;
        let create = std::rc::Rc::new(self);
        // The files to mirror once the transaction is over.
        let written = std::rc::Rc::new(RefCell::new(Vec::new()));
        let (reading, creating, writing) = (stored.clone(), create.clone(), written.clone());
        let aborting = transaction.clone();
        let read = wasm_bindgen::closure::Closure::once_into_js(move || {
            match creating.write(&files, &reading) {
                Ok(files) => *writing.borrow_mut() = files,
                Err(e) => {
                    log::error!(
                        "creating a file in browser storage failed: {}",
                        describe(&e)
                    );
                    let _ = aborting.abort();
                }
            }
        });
        stored.set_onsuccess(Some(read.unchecked_ref()));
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
                    state.creating.insert(create.path.clone(), Some(error));
                    return;
                }
                state.creating.remove(&create.path);
                let now = crate::layout::now_secs();
                for (path, bytes) in written.take() {
                    if let Err(e) = state.fs.write(&path, &bytes, now) {
                        log::error!("mirroring a created file failed: {e}");
                    }
                }
            });
        });
        transaction.set_oncomplete(Some(done.unchecked_ref()));
        transaction.set_onabort(Some(done.unchecked_ref()));
        Ok(())
    }

    /// Writes the file unless `stored` read one, and gives the files storage then holds.
    fn write(
        &self,
        files: &web_sys::IdbObjectStore,
        stored: &IdbRequest,
    ) -> Result<Vec<(PathBuf, Vec<u8>)>, JsValue> {
        let mut writes = vec![(self.path.clone(), self.bytes.clone())];
        if let Some(Node::File { bytes: stored, .. }) = decode(&stored.result()?) {
            match &self.unusable {
                Some((bad, kept)) if *bad == stored => writes.push((kept.clone(), stored)),
                _ => return Ok(vec![(self.path.clone(), stored)]),
            }
        }
        for (path, bytes) in &writes {
            let node = Node::File {
                bytes: bytes.clone(),
                modified: crate::layout::now_secs(),
            };
            files.put_with_key(&encode(&node)?, &key(path))?;
        }
        Ok(writes)
    }
}

/// The key in the blob store whose presence says that `path` holding `base` was replaced.
fn marker(path: &Path, base: Revision) -> JsValue {
    JsValue::from_str(&format!(
        "replaced {} {}",
        path.to_string_lossy(),
        base.hex()
    ))
}

/// Replaces the file at `path` with `bytes` when storage still holds `base` there.
///
/// It first keeps what storage holds at `backup`, all in one `IndexedDB` transaction committed
/// at once. A file another tab replaced stays as it is and is reported by a later
/// [`take_changed`].
///
/// Each write adds a marker naming the content it replaced, and adding a marker that exists
/// aborts the transaction, so of two tabs replacing the same content only the first succeeds.
///
/// `false` while the writes of `path` are held back, since another tab replaced the log and
/// this one has not taken it in yet, else `true`, since the write only learns later whether
/// storage still held `base`.
///
/// # Errors
/// Returns [`GuardedWriteError`] when browser storage is unavailable or the mirror refuses the write.
fn write_guarded(
    path: &Path,
    bytes: &[u8],
    base: Option<Revision>,
    backup: Option<&Path>,
) -> Result<bool, GuardedWriteError> {
    let now = crate::layout::now_secs();
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable").into());
        }
        let guard = state.guarded.entry(path.to_path_buf()).or_default();
        match guard.refused {
            // Stored when storage is read: the mirror holds what to write again over a stale
            // marker, or what the other tab stored once it is read.
            Some(Refused::Reading) => {
                state.fs.write(path, bytes, now)?;
                return Ok(false);
            }
            // Stored once the window takes in what the other tab saved and writes again. The
            // mirror keeps what that tab stored, which a copy before an upgrade reads.
            Some(Refused::Stored(stored)) if base != Some(stored) => return Ok(false),
            Some(Refused::Stored(_)) => guard.refused = None,
            None => {}
        }
        let kept = match (backup, state.fs.read(path)) {
            (Some(backup), Ok(old)) => {
                let made = backup
                    .parent()
                    .map_or(Ok(Vec::new()), |dir| state.fs.create_dir_all(dir))
                    .and_then(|_| state.fs.write(backup, &old, now));
                made.map_err(GuardedWriteError::Backup)?;
                Some((backup.to_path_buf(), old))
            }
            _ => None,
        };
        state.fs.write(path, bytes, now)?;
        let guard = state.guarded.entry(path.to_path_buf()).or_default();
        let write = GuardedWrite { base, backup: kept };
        guard.next = Some(write.after(guard.next.take()));
        if !guard.in_flight && state.unstored_blobs.is_empty() {
            start_guarded(state, path.to_path_buf());
        }
        Ok(true)
    })
}

/// The files guarded writes found replaced since the last call.
#[must_use]
fn take_changed() -> Vec<Changed> {
    STATE.with_borrow_mut(|state| std::mem::take(&mut state.changed))
}

/// Starts every guarded write that waits for nothing.
fn start_waiting_guarded(state: &mut State) {
    let waiting: Vec<PathBuf> = state
        .guarded
        .iter()
        .filter(|(_, guard)| !guard.in_flight && guard.next.is_some())
        .map(|(path, _)| path.clone())
        .collect();
    for path in waiting {
        start_guarded(state, path);
    }
}

/// Issues the waiting guarded write of `path`, storing what the mirror holds there.
fn start_guarded(state: &mut State, path: PathBuf) {
    let Some(db) = state.db.clone() else {
        return;
    };
    let Some(guard) = state.guarded.get_mut(&path) else {
        return;
    };
    let Some(write) = guard.next.take() else {
        return;
    };
    guard.in_flight = true;
    let now = crate::layout::now_secs();
    let node = state.fs.node(&path).cloned();
    let issued = (|| {
        let transaction = write_both(&db)?;
        let files = transaction.object_store(STORE)?;
        let mut stored = None;
        if let Some(base) = write.base {
            transaction
                .object_store(BLOBS)?
                .add_with_key(&JsValue::TRUE, &marker(&path, base))?;
            stored = Some(files.count_with_key(&key(&path))?);
        }
        if let Some((backup, old)) = &write.backup {
            if let Some(dir) = backup.parent() {
                files.put_with_key(&encode(&Node::Dir)?, &key(dir))?;
            }
            let kept = Node::File {
                bytes: old.clone(),
                modified: now,
            };
            files.put_with_key(&encode(&kept)?, &key(backup))?;
        }
        if let Some(node) = &node {
            files.put_with_key(&encode(node)?, &key(&path))?;
        }
        // Without it a page that goes away drops the transaction before its automatic commit.
        #[allow(deprecated)]
        let _ = transaction.commit();
        Ok::<_, JsValue>((transaction, stored))
    })();
    let (transaction, stored) = match issued {
        Ok(issued) => issued,
        Err(e) => {
            guarded_failed(state, &path, write, &describe(&e));
            return;
        }
    };
    state.writes_in_flight += 1;
    let watched = transaction.clone();
    let done = wasm_bindgen::closure::Closure::once_into_js(move |event: web_sys::Event| {
        let error = (event.type_() != "complete").then(|| watched.error());
        STATE.with_borrow_mut(|state| {
            state.writes_in_flight -= 1;
            if let Some(guard) = state.guarded.get_mut(&path) {
                guard.in_flight = false;
            }
            match error {
                None => {
                    let files = stored.and_then(|count| count.result().ok()?.as_f64());
                    if files == Some(0.0) {
                        state.missing.insert(path.clone());
                    }
                    start_guarded(state, path);
                }
                Some(Some(e)) if e.name() == "ConstraintError" => replaced(state, path, write),
                Some(e) => {
                    let message =
                        e.map_or_else(|| "The write was aborted.".into(), |e| e.message());
                    guarded_failed(state, &path, write, &message);
                }
            }
        });
    });
    transaction.set_oncomplete(Some(done.unchecked_ref()));
    transaction.set_onabort(Some(done.unchecked_ref()));
}

/// Keeps `write` of `path`, which failed without reaching storage, for the next retry.
fn guarded_failed(state: &mut State, path: &Path, write: GuardedWrite, error: &str) {
    log::error!("writing to browser storage failed: {error}");
    let guard = state.guarded.entry(path.to_path_buf()).or_default();
    guard.in_flight = false;
    guard.next = Some(match guard.next.take() {
        Some(next) => next.after(Some(write)),
        None => write,
    });
    schedule_retry(state, error, false);
}

/// Reads what storage holds at `path`, where the marker of `write` existed. A tab replaced it
/// first, so the writes of `path` are dropped and what it stored is reported, unless storage
/// still holds the content `write` replaces: then the marker is stale (the same content came
/// back, as when a project is deleted and the same file imported again), so it is removed and
/// the write issued again.
fn replaced(state: &mut State, path: PathBuf, write: GuardedWrite) {
    state.guarded.entry(path.clone()).or_default().refused = Some(Refused::Reading);
    // The write is not over until storage was read.
    state.writes_in_flight += 1;
    wasm_bindgen_futures::spawn_local(async move {
        let stored = read_stored(&path).await;
        STATE.with_borrow_mut(|state| {
            state.writes_in_flight -= 1;
            match stored {
                Ok(stored) if write.base == Some(Revision::of(&stored)) => {
                    retry_stale(state, path, write);
                }
                Ok(stored) => {
                    let guard = state.guarded.entry(path.clone()).or_default();
                    guard.next = None;
                    guard.refused = Some(Refused::Stored(Revision::of(&stored)));
                    if let Some((backup, _)) = &write.backup {
                        let _ = state.fs.remove_file(backup);
                    }
                    let now = crate::layout::now_secs();
                    if let Err(e) = state.fs.write(&path, &stored, now) {
                        log::error!("mirroring what another tab stored failed: {e}");
                    }
                    state.changed.push(Changed { path, stored });
                }
                // Issued again on the next retry, which meets the marker and reads again.
                Err(e) => {
                    state.guarded.entry(path.clone()).or_default().refused = None;
                    guarded_failed(
                        state,
                        &path,
                        write,
                        &format!(
                            "Another tab saved this project, and reading what it saved failed. {e}"
                        ),
                    );
                }
            }
        });
    });
}

/// Removes the stale marker `write` met at `path` and issues it again, after the removal.
fn retry_stale(state: &mut State, path: PathBuf, write: GuardedWrite) {
    let Some(base) = write.base else {
        return;
    };
    let removed = state.db.as_ref().map(|db| {
        let transaction = db.transaction_with_str_and_mode(BLOBS, IdbTransactionMode::Readwrite)?;
        transaction
            .object_store(BLOBS)?
            .delete(&marker(&path, base))?;
        #[allow(deprecated)]
        let _ = transaction.commit();
        Ok::<_, JsValue>(())
    });
    if let Some(Err(e)) = removed {
        log::error!("removing a stale marker failed: {}", describe(&e));
    }
    // Issued after the removal, which IndexedDB runs first since their stores overlap.
    let guard = state.guarded.entry(path.clone()).or_default();
    guard.refused = None;
    guard.next = Some(match guard.next.take() {
        Some(next) => next.after(Some(write)),
        None => write,
    });
    if !guard.in_flight && state.unstored_blobs.is_empty() {
        start_guarded(state, path);
    }
}

/// Reads the file at `path` from `IndexedDB`, past the mirror.
async fn read_stored(path: &Path) -> io::Result<Vec<u8>> {
    let request = STATE
        .with_borrow(|state| {
            let db = state.db.as_ref().ok_or("Browser storage is unavailable")?;
            db.transaction_with_str(STORE)?
                .object_store(STORE)?
                .get(&key(path))
        })
        .map_err(|e| io::Error::other(describe(&e)))?;
    let record = finish(&request)
        .await
        .map_err(|e| io::Error::other(describe(&e)))?;
    match decode(&record) {
        Some(Node::File { bytes, .. }) => Ok(bytes),
        _ => Err(io::ErrorKind::NotFound.into()),
    }
}

/// Whether an attachment under `root` was stored more than a day before `now`, or at an unknown
/// time, without reading a saved file.
async fn any_old_attachment(root: &Path, now: u64) -> Result<bool, JsValue> {
    let dir = crate::layout::attachments_dir(root);
    let read = |store: &str| {
        STATE.with_borrow(|state| {
            let db = state.db.as_ref().ok_or("Browser storage is unavailable")?;
            // The keys of everything in `dir`, since `0` follows `/`.
            let dir = dir.to_string_lossy();
            let inside = web_sys::IdbKeyRange::bound_with_lower_open(
                &format!("{dir}/").into(),
                &format!("{dir}0").into(),
                true,
            )?;
            let store = db.transaction_with_str(store)?.object_store(store)?;
            Ok::<_, JsValue>((store, inside))
        })
    };
    let (blobs, inside) = read(BLOBS)?;
    let blobs = finish(&blobs.count_with_key(&inside)?).await?;
    if blobs.as_f64() == Some(0.0) {
        return Ok(false);
    }
    let (files, inside) = read(STORE)?;
    let dates: js_sys::Array = finish(&files.get_all_with_key(&inside)?)
        .await?
        .dyn_into()?;
    let fresh = dates
        .iter()
        .filter(|record| match decode(record) {
            Some(Node::File { modified, .. }) => !is_old(modified, FRESH, now),
            _ => false,
        })
        .count();
    Ok(blobs.as_f64() != u32::try_from(fresh).ok().map(f64::from))
}

/// Notes which attachments under `root` no saved file names and deletes those first found unused
/// 30 days before `now`. One stored by a build that noted no date gets one instead.
///
/// It reads storage itself, past the mirror, in the transaction that deletes, so what another tab
/// saved counts and nothing lands between. Without an attachment older than a day it reads no
/// saved file.
///
/// # Errors
/// Returns [`SweepError`] when a saved file can't be read, as one of a newer version, or when
/// storage fails, and changes nothing then.
pub async fn sweep_unused(root: &Path, now: u64) -> Result<Swept, SweepError> {
    let failed = |e: JsValue| io::Error::other(describe(&e));
    if !any_old_attachment(root, now).await.map_err(failed)? {
        return Ok(Swept::default());
    }
    let transaction = STATE
        .with_borrow(|state| {
            let db = state.db.as_ref().ok_or("Browser storage is unavailable")?;
            write_both(db)
        })
        .map_err(failed)?;
    let (paths, records, blobs) = (|| {
        let files = transaction.object_store(STORE)?;
        let blobs = transaction.object_store(BLOBS)?.get_all_keys()?;
        // Asked for last, so the others have their result when these have theirs.
        Ok::<_, JsValue>((files.get_all_keys()?, files.get_all()?, blobs))
    })()
    .map_err(failed)?;
    let outcome = std::rc::Rc::new(RefCell::new(None));
    let decided = outcome.clone();
    let reads = crate::layout::reads_dir(root);
    let (root, deciding) = (root.to_path_buf(), transaction.clone());
    let last = records.clone();
    // The deletions are asked for inside this callback, while the transaction is still open.
    let decide = wasm_bindgen::closure::Closure::once_into_js(move || {
        let result = sweep_read(&deciding, &root, now, [&paths, &records, &blobs]);
        if result.is_err() {
            let _ = deciding.abort();
        }
        *decided.borrow_mut() = Some(result);
    });
    last.set_onsuccess(Some(decide.unchecked_ref()));
    let ended = js_sys::Promise::new(&mut |resolve, _| {
        transaction.set_oncomplete(Some(&resolve));
        transaction.set_onabort(Some(&resolve));
    });
    let _ = wasm_bindgen_futures::JsFuture::from(ended).await;
    let decided = outcome.borrow_mut().take();
    let (swept, files) = match (decided, transaction.error()) {
        (Some(result), None) => result?,
        (Some(Err(e)), _) => return Err(e),
        (_, error) => {
            let error = error.map_or_else(|| "The sweep was aborted.".into(), |e| e.message());
            return Err(io::Error::other(error).into());
        }
    };
    if let Err(e) = super::browser_cache::sweep(&reads, &files).await {
        log::warn!("sweeping the cache failed: {}", describe(&e));
    }
    Ok(swept)
}

/// Asks `transaction` to note or delete the unused attachments among what `requests` read: the
/// paths and records of the files, and the keys of the blobs. Returns the attachments left too.
fn sweep_read(
    transaction: &web_sys::IdbTransaction,
    root: &Path,
    now: u64,
    requests: [&IdbRequest; 3],
) -> Result<(Swept, HashSet<AttachmentId>), SweepError> {
    let failed = |e: JsValue| io::Error::other(describe(&e));
    let read = |request: &IdbRequest| -> io::Result<js_sys::Array> {
        let result = request.result().map_err(failed)?;
        result.dyn_into().map_err(failed)
    };
    let [paths, records, blobs] = requests;
    let mut dates: BTreeMap<PathBuf, u64> = BTreeMap::new();
    let mut named = std::collections::HashSet::new();
    for (path, record) in read(paths)?.iter().zip(read(records)?.iter()) {
        let path = PathBuf::from(path.as_string().unwrap_or_default());
        match decode(&record) {
            Some(Node::File { bytes, .. }) if is_saved(&path) => {
                named.extend(names(&path, &bytes)?);
            }
            Some(Node::File { modified, .. }) => {
                dates.insert(path, modified);
            }
            Some(Node::Dir) => {}
            None => {
                return Err(SweepError::Unreadable {
                    path,
                    source: io::ErrorKind::InvalidData.into(),
                })
            }
        }
    }
    let delete = |store: &str, path: &Path| -> io::Result<()> {
        let store = transaction.object_store(store).map_err(failed)?;
        store.delete(&key(path)).map(drop).map_err(failed)
    };
    let stored = crate::layout::attachments_dir(root);
    let aside = crate::layout::unused_dir(root);
    let mut swept = Swept::default();
    let blobs: Vec<PathBuf> = read(blobs)?
        .iter()
        .filter_map(|key| Some(PathBuf::from(key.as_string()?)))
        .collect();
    let mut files: HashSet<AttachmentId> = blobs
        .iter()
        .filter(|path| path.parent() == Some(&stored))
        .filter_map(|path| id_at(path))
        .collect();
    // Other keys mark the logs tabs replaced.
    for path in &blobs {
        let Some(id) = id_at(path).filter(|_| path.parent() == Some(&stored)) else {
            continue;
        };
        let note = aside.join(id.to_string());
        let found_unused = dates.get(&note).copied();
        let Some(date) = dates.get(path).copied() else {
            put_date(transaction, path, now).map_err(failed)?;
            continue;
        };
        if named.contains(&id) {
            if found_unused.is_some() {
                delete(STORE, &note)?;
                swept.taken_back += 1;
            }
            continue;
        }
        match found_unused {
            // One stored again since then waits anew.
            Some(since) if since >= date => {
                if is_old(since, KEPT_UNUSED, now) {
                    delete(BLOBS, path)?;
                    delete(STORE, path)?;
                    delete(STORE, &note)?;
                    files.remove(&id);
                    swept.deleted += 1;
                }
            }
            _ if is_old(date, FRESH, now) => {
                put_date(transaction, &note, now).map_err(failed)?;
                swept.set_aside += 1;
            }
            _ => {}
        }
    }
    Ok((swept, files))
}

/// The files of the projects root in the browser's `IndexedDB`, read through a mirror in memory
/// that [`load`] fills. Writes land later and report through [`poll_writes`] and
/// [`take_changed`].
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserStore;

impl super::Store for BrowserStore {
    fn load(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + '_>> {
        Box::pin(load())
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        read(path)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_atomic(path, bytes)
    }

    fn create_file(
        &self,
        path: &Path,
        bytes: &[u8],
        unusable: Option<(&[u8], &Path)>,
    ) -> io::Result<Option<Vec<u8>>> {
        create_file(path, bytes, unusable)
    }

    fn write_guarded(
        &self,
        path: &Path,
        bytes: &[u8],
        base: Option<Revision>,
        backup: Option<&Path>,
    ) -> Result<bool, GuardedWriteError> {
        write_guarded(path, bytes, base, backup)
    }

    fn take_changed(&self) -> Vec<Changed> {
        take_changed()
    }

    fn exists(&self, path: &Path) -> bool {
        exists(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        list(dir)
    }

    fn found_missing(&self, path: &Path) -> bool {
        STATE.with_borrow(|state| state.missing.contains(path))
    }

    fn forget_missing(&self, path: &Path) {
        STATE.with_borrow_mut(|state| state.missing.remove(path));
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        create_dir(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        create_dir_all(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        remove_file(path)
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        remove_dir_all(path)
    }

    fn discard_dir(&self, path: &Path) -> io::Result<()> {
        remove_dir_all(path)
    }

    fn touch(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, &read(path)?)
    }

    fn write_blob(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_blob(path, bytes)
    }

    fn write_cached(&self, path: &Path, bytes: &[u8]) {
        super::browser_cache::write(path, bytes);
    }

    fn request_blob(&self, path: &Path, beside: &Path) {
        request_blob(path, beside);
    }

    fn take_blobs(&self) -> Vec<Blob> {
        take_blobs()
    }

    fn read_blob<'a>(
        &'a self,
        path: &'a Path,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = io::Result<Vec<u8>>> + 'a>> {
        Box::pin(read_blob(path))
    }

    fn poll_writes(&self) -> Option<Result<(), String>> {
        poll_writes()
    }

    fn busy(&self) -> bool {
        busy()
    }
}
