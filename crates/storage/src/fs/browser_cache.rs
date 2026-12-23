//! What the app can make anew, in a database of its own: no transaction of the projects waits for
//! one here, and a failed write is lost.

use super::browser::{describe, finish, key};
use crate::unused::id_at;
use project::AttachmentId;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{IdbDatabase, IdbTransaction, IdbTransactionMode};

const DATABASE: &str = "cadara-cache";
const STORE: &str = "reads";
/// How long a project waits for what was kept of its files, in milliseconds.
const PATIENCE: i32 = 2000;

async fn open() -> Result<IdbDatabase, JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let factory = window.indexed_db()?.ok_or("IndexedDB is unavailable")?;
    let request = factory.open_with_u32(DATABASE, 1)?;
    let upgrading = request.clone();
    let upgrade = wasm_bindgen::closure::Closure::once_into_js(move || {
        let db = upgrading.result().map(JsCast::dyn_into::<IdbDatabase>);
        if let Ok(Ok(db)) = db {
            let _ = db.create_object_store(STORE);
        }
    });
    request.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
    Ok(finish(&request).await?.dyn_into()?)
}

/// Waits until `transaction` is over.
async fn ended(transaction: &IdbTransaction) -> Result<(), JsValue> {
    let ended = js_sys::Promise::new(&mut |resolve, _| {
        transaction.set_oncomplete(Some(&resolve));
        transaction.set_onabort(Some(&resolve));
    });
    wasm_bindgen_futures::JsFuture::from(ended).await?;
    transaction.error().map_or(Ok(()), |e| Err(e.into()))
}

/// Writes `bytes` at `path` once, later.
pub(super) fn write(path: &Path, bytes: &[u8]) {
    let (path, value) = (key(path), js_sys::Uint8Array::from(bytes));
    wasm_bindgen_futures::spawn_local(async move {
        let written = async {
            let db = open().await?;
            let transaction =
                db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
            transaction
                .object_store(STORE)?
                .put_with_key(&value, &path)?;
            let written = ended(&transaction).await;
            db.close();
            written
        };
        if let Err(e) = written.await {
            log::warn!("writing to the cache failed: {}", describe(&e));
        }
    });
}

/// The bytes at `path`, `None` when there are none, they can't be read or that takes too long.
pub(super) async fn read(path: &Path) -> Option<Vec<u8>> {
    let path = key(path);
    let read = wasm_bindgen_futures::future_to_promise(async move {
        let db = open().await?;
        let request = db
            .transaction_with_str(STORE)?
            .object_store(STORE)?
            .get(&path)?;
        let value = finish(&request).await;
        db.close();
        value
    });
    let late = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            let _ =
                window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, PATIENCE);
        }
    });
    let first = js_sys::Promise::race(&js_sys::Array::of2(&read, &late));
    let value = wasm_bindgen_futures::JsFuture::from(first).await;
    let value = value.inspect_err(|e| log::warn!("reading the cache failed: {}", describe(e)));
    let bytes = value.ok()?.dyn_into::<js_sys::Uint8Array>().ok()?;
    Some(bytes.to_vec())
}

/// Deletes what lies in `dir` for attachments that are not among `files`.
pub(super) async fn sweep(dir: &Path, files: &HashSet<AttachmentId>) -> Result<(), JsValue> {
    let db = open().await?;
    let transaction = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
    let store = transaction.object_store(STORE)?;
    let keys: js_sys::Array = finish(&store.get_all_keys()?).await?.dyn_into()?;
    for path in keys
        .iter()
        .filter_map(|key| Some(PathBuf::from(key.as_string()?)))
    {
        let gone = |id| !files.contains(&id);
        if path.parent() == Some(dir) && id_at(&path).is_some_and(gone) {
            store.delete(&key(&path))?;
        }
    }
    let swept = ended(&transaction).await;
    db.close();
    swept
}
