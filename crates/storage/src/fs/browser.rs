//! Storage in the browser: a [`MemoryFs`] loaded from `IndexedDB` at startup
//! and written back to it on every change. Blobs live in a separate store
//! that is only read on request.

// JS values are bound to the browser thread, so its futures never need `Send`.
#![allow(clippy::future_not_send)]

use super::{
    Change, Changed, Entry, GuardedWriteError, MemoryFs, Node, Revision, Rewrite, Rewritten,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{IdbDatabase, IdbRequest, IdbTransactionMode};
use web_time::{Duration, Instant};

const DATABASE: &str = "cadara";
const STORE: &str = "files";
const BLOBS: &str = "blobs";
const FIRST_RETRY_WAIT: Duration = Duration::from_millis(250);
const MAX_RETRY_WAIT: Duration = Duration::from_secs(5);

struct State {
    /// Names the tab, so what it asked storage for reports to it.
    tab: u32,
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
    /// Guarded writes by path, one in flight at a time.
    guarded: BTreeMap<PathBuf, GuardedPath>,
    /// Files guarded writes found replaced, not taken yet.
    changed: Vec<Changed>,
    /// Files [`create_file`] is storing, or failed to with the error not told yet.
    creating: BTreeMap<PathBuf, Option<String>>,
    /// Files written through [`rewrite`].
    rewrites: BTreeMap<PathBuf, Rewriting>,
}

/// A file whose content is made from what storage holds.
struct Rewriting {
    /// The last call's, which any later write of the file uses.
    rewrite: Rc<dyn Fn(&[Vec<u8>]) -> io::Result<Rewritten>>,
    /// What this tab last stored.
    put: Option<Vec<u8>>,
    /// What other tabs had stored where this one wrote over it, not taken in yet.
    missed: Vec<Option<Vec<u8>>>,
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
    fn new(tab: u32) -> Self {
        Self {
            tab,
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
            rewrites: BTreeMap::new(),
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::new(0));
}

/// Runs `f` on the state of `tab`, whose request storage answered.
fn in_tab<R>(tab: u32, f: impl FnOnce(&mut State) -> R) -> R {
    #[cfg(debug_assertions)]
    if STATE.with_borrow(|state| state.tab != tab) {
        return PARKED.with_borrow_mut(|parked| {
            f(parked
                .get_mut(&tab)
                .expect("a tab is current or parked for as long as the page lives"))
        });
    }
    STATE.with_borrow_mut(f)
}

#[cfg(debug_assertions)]
thread_local! {
    /// The states of the tabs that are not current.
    static PARKED: RefCell<BTreeMap<u32, State>> = const { RefCell::new(BTreeMap::new()) };
}

/// The storage of another tab, which a test swaps in to act as two tabs in one page.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub struct OtherTab(u32);

#[cfg(debug_assertions)]
impl OtherTab {
    /// A tab that has not loaded storage yet.
    #[must_use]
    pub fn new() -> Self {
        PARKED.with_borrow_mut(|parked| {
            // Every tab but the current one is parked.
            let tab = u32::try_from(parked.len()).expect("a test opens few tabs") + 1;
            parked.insert(tab, State::new(tab));
            Self(tab)
        })
    }
}

#[cfg(debug_assertions)]
impl Default for OtherTab {
    fn default() -> Self {
        Self::new()
    }
}

/// Makes `other` the tab storage calls act for, keeping the current one in its place. Writes in
/// flight still report to the tab that issued them.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn swap_tab(other: &mut OtherTab) {
    let next = PARKED
        .with_borrow_mut(|parked| parked.remove(&other.0))
        .expect("a tab that is not current is parked");
    let last = STATE.replace(next);
    other.0 = last.tab;
    PARKED.with_borrow_mut(|parked| parked.insert(last.tab, last));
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

async fn open(tab: u32) -> Result<(IdbDatabase, MemoryFs), JsValue> {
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
        in_tab(tab, |state| {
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
    let tab = STATE.with_borrow(|state| state.tab);
    let opened = open(tab).await;
    in_tab(tab, |state| match opened {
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
    when_over(state, &transaction, move |state, error| match error {
        Some(error) => failed(state, paths, &error.message, retry),
        None if retry => retry_succeeded(state),
        None => {}
    });
}

fn failed(state: &mut State, paths: Vec<PathBuf>, error: &str, retry: bool) {
    log::error!("writing to browser storage failed: {error}");
    if retry {
        state.retries_in_flight -= 1;
    }
    // Thumbnails render again from their documents, so a lost write needs no retry.
    let thumbnails = crate::layout::thumbnails_dir(&crate::layout::projects_root());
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
        let fs = &state.fs;
        state
            .rewrites
            .retain(|path, _| path.parent().is_none_or(|dir| fs.exists(dir)));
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
                if state.rewrites.contains_key(&path) {
                    settle(state, path, true);
                } else {
                    let change = current_change(&state.fs, path);
                    persist(state, &[change], true);
                }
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
    when_over(state, &transaction, move |state, error| {
        if let Some(error) = error {
            blob_failed(state, path, value, &error.message, retry);
            return;
        }
        state.unstored_blobs.remove(&path);
        if state.unstored_blobs.is_empty() && !state.held.is_empty() {
            let (rewritten, held): (BTreeSet<_>, BTreeSet<_>) = std::mem::take(&mut state.held)
                .into_iter()
                .partition(|path| state.rewrites.contains_key(path));
            let changes: Vec<Change> = held
                .into_iter()
                .map(|path| current_change(&state.fs, path))
                .collect();
            persist(state, &changes, false);
            for path in rewritten {
                settle(state, path, false);
            }
        }
        if state.unstored_blobs.is_empty() {
            start_waiting_guarded(state);
        }
        if retry {
            retry_succeeded(state);
        }
    });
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

/// Starts reading the blob at `path`, which a later [`take_blobs`] returns.
fn request_blob(path: &Path) {
    let path = path.to_path_buf();
    let tab = STATE.with_borrow(|state| state.tab);
    wasm_bindgen_futures::spawn_local(async move {
        let read = read_blob(&path).await;
        in_tab(tab, |state| state.arrived.push((path, read)));
    });
}

/// The blobs read since the last call.
#[must_use]
fn take_blobs() -> Vec<(PathBuf, io::Result<Vec<u8>>)> {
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
            .issue(state, &db)
            .map_err(|e| io::Error::other(describe(&e)))?;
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
    fn issue(self, state: &mut State, db: &IdbDatabase) -> Result<(), JsValue> {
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
        when_over(state, &transaction, move |state, error| {
            if let Some(error) = error {
                let error = Some(error.message);
                state.creating.insert(create.path.clone(), error);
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

/// The bytes of the file a request read, `None` when there is none.
fn file_of(stored: &IdbRequest) -> Result<Option<Vec<u8>>, JsValue> {
    Ok(match decode(&stored.result()?) {
        Some(Node::File { bytes, .. }) => Some(bytes),
        _ => None,
    })
}

/// Makes the mirror hold `bytes` at `path`, no file for `None`.
fn mirror(state: &mut State, path: &Path, bytes: Option<&[u8]>) -> io::Result<()> {
    match bytes {
        Some(bytes) => state.fs.write(path, bytes, crate::layout::now_secs())?,
        None if state.fs.exists(path) => state.fs.remove_file(path)?,
        None => Vec::new(),
    };
    Ok(())
}

/// Replaces the file at `path` with what `rewrite` makes of it.
///
/// It is made from the mirror and committed at once, since a page that goes away would drop a
/// transaction that first waits for a read. The transaction also reads what it replaces, and
/// when that is not what the mirror held, another tab had written and [`settle`] takes that in.
/// A file that stays the same is only looked at.
///
/// # Errors
/// Returns the error of `rewrite` or an [`io::Error`] when browser storage is unavailable.
fn rewrite(path: &Path, rewrite: Rewrite) -> io::Result<()> {
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable"));
        }
        let held = state.fs.read(path).ok();
        let made = rewrite(held.as_slice())?;
        let same = made == Rewritten::Same;
        let bytes = match made {
            Rewritten::Same => held.clone(),
            Rewritten::Bytes(bytes) => Some(bytes),
            Rewritten::Removed => None,
        };
        mirror(state, path, bytes.as_deref())?;
        let rewriting = Rewriting {
            rewrite: rewrite.into(),
            put: bytes,
            missed: Vec::new(),
        };
        let earlier = state.rewrites.insert(path.to_path_buf(), rewriting);
        if let (Some(earlier), Some(rewriting)) = (earlier, state.rewrites.get_mut(path)) {
            rewriting.missed = earlier.missed;
        }
        if !state.unstored_blobs.is_empty() {
            state.held.insert(path.to_path_buf());
        } else if same {
            settle(state, path.to_path_buf(), false);
        } else {
            put_rewritten(state, path.to_path_buf(), held);
        }
        Ok(())
    })
}

/// Stores the file at `path` as the mirror holds it, where storage should hold `expected`.
fn put_rewritten(state: &mut State, path: PathBuf, expected: Option<Vec<u8>>) {
    let Some(db) = state.db.clone() else {
        return;
    };
    let change = current_change(&state.fs, path.clone());
    let issued = (|| {
        let transaction = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
        let files = transaction.object_store(STORE)?;
        let stored = files.get(&key(&path))?;
        match &change {
            Change::Put(path, node) => files.put_with_key(&encode(node)?, &key(path))?,
            Change::Delete(path) => files.delete(&key(path))?,
        };
        // Without it a page that goes away drops the transaction before its automatic commit.
        #[allow(deprecated)]
        let _ = transaction.commit();
        Ok::<_, JsValue>((transaction, stored))
    })();
    let (transaction, stored) = match issued {
        Ok(issued) => issued,
        Err(e) => {
            failed(state, vec![path], &describe(&e), false);
            return;
        }
    };
    when_over(state, &transaction, move |state, error| {
        if let Some(error) = error {
            failed(state, vec![path], &error.message, false);
            return;
        }
        let found = file_of(&stored).ok().flatten();
        if found == expected {
            return;
        }
        if let Some(rewriting) = state.rewrites.get_mut(&path) {
            rewriting.missed.push(found);
            settle(state, path, false);
        }
    });
}

/// Makes the file at `path` again from what storage holds and what this tab wrote over, reading
/// and writing in one transaction, and mirrors it.
fn settle(state: &mut State, path: PathBuf, retry: bool) {
    let Some(db) = state.db.clone() else {
        return;
    };
    if retry {
        state.retries_in_flight += 1;
    }
    let tab = state.tab;
    let issued = (|| {
        let transaction = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
        let files = transaction.object_store(STORE)?;
        let stored = files.get(&key(&path))?;
        let (reading, aborting, settling) = (stored.clone(), transaction.clone(), path.clone());
        let read = wasm_bindgen::closure::Closure::once_into_js(move || {
            let settled = in_tab(tab, |state| settle_from(state, &files, &settling, &reading));
            if let Err(e) = settled {
                log::error!("joining what another tab stored failed: {}", describe(&e));
                let _ = aborting.abort();
            }
        });
        stored.set_onsuccess(Some(read.unchecked_ref()));
        Ok::<_, JsValue>(transaction)
    })();
    let transaction = match issued {
        Ok(transaction) => transaction,
        Err(e) => {
            failed(state, vec![path], &describe(&e), retry);
            return;
        }
    };
    when_over(state, &transaction, move |state, error| match error {
        Some(error) => {
            // The mirror may hold what was taken in and did not land.
            let held = state.fs.read(&path).ok();
            if let Some(rewriting) = state.rewrites.get_mut(&path) {
                rewriting.missed.push(held);
            }
            failed(state, vec![path], &error.message, retry);
        }
        None if retry => retry_succeeded(state),
        None => {}
    });
}

/// Writes the file at `path` as [`Rewriting::rewrite`] makes it now that `stored` was read.
fn settle_from(
    state: &mut State,
    files: &web_sys::IdbObjectStore,
    path: &Path,
    stored: &IdbRequest,
) -> Result<(), JsValue> {
    let found = file_of(stored)?;
    let Some(rewriting) = state.rewrites.get_mut(path) else {
        return Ok(());
    };
    let mut versions = std::mem::take(&mut rewriting.missed);
    // What this tab stored itself may hold drafts another tab ended before.
    if versions.is_empty() || found != rewriting.put {
        versions.push(found.clone());
    }
    let versions: Vec<Vec<u8>> = versions.into_iter().flatten().collect();
    let made = (rewriting.rewrite)(&versions).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let bytes = match made {
        Rewritten::Same => versions.last().cloned(),
        Rewritten::Bytes(bytes) => Some(bytes),
        Rewritten::Removed => None,
    };
    rewriting.put.clone_from(&bytes);
    mirror(state, path, bytes.as_deref()).map_err(|e| JsValue::from_str(&e.to_string()))?;
    if bytes == found {
        return Ok(());
    }
    match current_change(&state.fs, path.to_path_buf()) {
        Change::Put(path, node) => files.put_with_key(&encode(&node)?, &key(&path))?,
        Change::Delete(path) => files.delete(&key(&path))?,
    };
    Ok(())
}

/// Why a transaction failed.
struct Failure {
    /// Adding a record that exists failed it.
    refused: bool,
    message: String,
}

impl Failure {
    /// From the errors of the requests that failed and the one of the transaction.
    ///
    /// Browsers name the cause on either and an `AbortError` on the other: Firefox on the request,
    /// the specification on the transaction once it was told to commit.
    fn of(requests: &[web_sys::DomException], transaction: Option<&web_sys::DomException>) -> Self {
        let errors = || requests.iter().chain(transaction);
        Self {
            refused: errors().any(|e| e.name() == "ConstraintError"),
            message: errors()
                .find(|e| e.name() != "AbortError")
                .or_else(|| errors().next())
                .map_or_else(|| "The write was aborted.".into(), |e| e.message()),
        }
    }
}

/// Whether a write that ended with these errors met what another tab had stored.
#[cfg(debug_assertions)]
#[doc(hidden)]
#[must_use]
pub fn refused(
    requests: &[web_sys::DomException],
    transaction: Option<&web_sys::DomException>,
) -> bool {
    Failure::of(requests, transaction).refused
}

/// Counts `transaction` as in flight and runs `then` once it is over, with why it failed.
///
/// Firefox completes a transaction whose request failed after its commit, unless that was the last
/// one, so a failed request fails it.
fn when_over(
    state: &mut State,
    transaction: &web_sys::IdbTransaction,
    then: impl FnOnce(&mut State, Option<Failure>) + 'static,
) {
    state.writes_in_flight += 1;
    let tab = state.tab;
    let errors = Rc::new(RefCell::new(Vec::new()));
    let noting = errors.clone();
    let failing = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::Event)>::new(
        move |event: web_sys::Event| {
            let request = event
                .target()
                .and_then(|target| target.dyn_into::<IdbRequest>().ok());
            if let Some(error) = request.and_then(|request| request.error().ok().flatten()) {
                noting.borrow_mut().push(error);
            }
        },
    );
    transaction.set_onerror(Some(failing.as_ref().unchecked_ref()));
    let watched = transaction.clone();
    let done = wasm_bindgen::closure::Closure::once_into_js(move |event: web_sys::Event| {
        drop(failing);
        let errors = errors.take();
        let failed = !errors.is_empty() || event.type_() != "complete";
        let error = failed.then(|| Failure::of(&errors, watched.error().as_ref()));
        in_tab(tab, |state| {
            state.writes_in_flight -= 1;
            then(state, error);
        });
    });
    transaction.set_oncomplete(Some(done.unchecked_ref()));
    transaction.set_onabort(Some(done.unchecked_ref()));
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
/// Each write ends with adding a marker naming the content it replaced, and adding a marker that
/// exists aborts the transaction, so of two tabs replacing the same content only the first succeeds.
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
        let stores = js_sys::Array::of2(&STORE.into(), &BLOBS.into());
        let transaction =
            db.transaction_with_str_sequence_and_mode(&stores, IdbTransactionMode::Readwrite)?;
        let files = transaction.object_store(STORE)?;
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
        // Last, since Firefox stores a transaction whose earlier request failed after its commit.
        if let Some(base) = write.base {
            transaction
                .object_store(BLOBS)?
                .add_with_key(&JsValue::TRUE, &marker(&path, base))?;
        }
        // Without it a page that goes away drops the transaction before its automatic commit.
        #[allow(deprecated)]
        let _ = transaction.commit();
        Ok::<_, JsValue>(transaction)
    })();
    let transaction = match issued {
        Ok(transaction) => transaction,
        Err(e) => {
            guarded_failed(state, &path, write, &describe(&e));
            return;
        }
    };
    when_over(state, &transaction, move |state, error| {
        if let Some(guard) = state.guarded.get_mut(&path) {
            guard.in_flight = false;
        }
        match error {
            None => start_guarded(state, path),
            Some(e) if e.refused => replaced(state, path, write),
            Some(e) => guarded_failed(state, &path, write, &e.message),
        }
    });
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
    let tab = state.tab;
    wasm_bindgen_futures::spawn_local(async move {
        let stored = read_stored(tab, &path).await;
        in_tab(tab, |state| {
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
async fn read_stored(tab: u32, path: &Path) -> io::Result<Vec<u8>> {
    let db = in_tab(tab, |state| state.db.clone())
        .ok_or_else(|| io::Error::other("Browser storage is unavailable"))?;
    let request = db
        .transaction_with_str(STORE)
        .and_then(|transaction| transaction.object_store(STORE)?.get(&key(path)))
        .map_err(|e| io::Error::other(describe(&e)))?;
    let record = finish(&request)
        .await
        .map_err(|e| io::Error::other(describe(&e)))?;
    match decode(&record) {
        Some(Node::File { bytes, .. }) => Ok(bytes),
        _ => Err(io::ErrorKind::NotFound.into()),
    }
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

    fn rewrite(&self, path: &Path, rewrite: Rewrite) -> io::Result<()> {
        self::rewrite(path, rewrite)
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

    fn write_blob(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_blob(path, bytes)
    }

    fn request_blob(&self, path: &Path) {
        request_blob(path);
    }

    fn take_blobs(&self) -> Vec<(PathBuf, io::Result<Vec<u8>>)> {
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
