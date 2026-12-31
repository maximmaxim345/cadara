//! Browser connection settings. An older tab can still write the previous format.
//! Clean it on each load and check it again on Save, apart from all project writes.

use super::{decode, encode, in_tab, key, Node, Revision, STATE, STORE};
use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{IdbDatabase, IdbTransactionMode};

/// Only a missing key can select the defaults. An undecodable record stays
/// out of the mirror, but a user can replace precisely the one they saw.
#[derive(PartialEq, Eq)]
pub(super) enum Record {
    Missing,
    Stored(Node),
    Damaged(Revision),
}

impl Record {
    fn read(records: &js_sys::Array) -> Result<Self, JsValue> {
        if records.length() == 0 {
            return Ok(Self::Missing);
        }
        let record = records.get(0);
        if let Some(node) = decode(&record) {
            return Ok(Self::Stored(node));
        }
        // A file without bytes still has a flat record of metadata. Keep only
        // its fingerprint. Refuse values JSON would silently omit or flatten.
        let object = record.dyn_ref::<js_sys::Object>().ok_or(JsValue::NULL)?;
        if js_sys::Object::get_prototype_of(object)
            != js_sys::Object::get_prototype_of(&js_sys::Object::new())
            || js_sys::Object::values(object).iter().any(|v| {
                !(v.is_null()
                    || v.is_string()
                    || v.as_bool().is_some()
                    || v.as_f64()
                        .is_some_and(|n| n.is_finite() && n.to_bits() != (-0.0_f64).to_bits()))
            })
        {
            return Err(JsValue::NULL);
        }
        let json = String::from(js_sys::JSON::stringify(&record)?);
        Ok(Self::Damaged(Revision::of(json.as_bytes())))
    }
}

struct Save {
    expected: Record,
    /// None for reentering a password. Check the settings without rewriting them.
    replacement: Option<Vec<u8>>,
}

/// Stores browser connection settings only if this tab still has the current file.
/// Returns false if another tab changed it. Pass None to check without replacing it.
///
/// # Errors
/// Returns an error if the settings could not be checked, cleaned or stored.
pub async fn save_connection(path: &Path, replacement: Option<Vec<u8>>) -> io::Result<bool> {
    let (tab, db, expected) = STATE.with_borrow(|state| {
        let expected = match &state.unreadable_connection {
            Some(unread) if unread.path == path => {
                // A failed transaction gave us no identity. Only a reload can
                // establish one. A check alone must never unblock a damaged file.
                let revision = unread.revision.ok_or(io::ErrorKind::InvalidData)?;
                if replacement.is_none() {
                    return Err(io::ErrorKind::InvalidData);
                }
                Record::Damaged(revision)
            }
            _ => state
                .fs
                .node(path)
                .cloned()
                .map_or(Record::Missing, Record::Stored),
        };
        Ok((state.tab, state.db.clone(), expected))
    })?;
    let db = db.ok_or(io::ErrorKind::NotConnected)?;
    let save = Save {
        expected,
        replacement,
    };
    let (file, accepted) = update(&db, path, Some(save))
        .await
        .map_err(|_| io::ErrorKind::Other)?;
    if accepted {
        if let Record::Stored(file) = file {
            in_tab(tab, |state| {
                state.fs.put(path.to_owned(), file);
                state.unreadable_connection = None;
            });
        }
    }
    Ok(accepted)
}

pub(super) async fn load(db: &IdbDatabase, path: &Path) -> Result<Record, JsValue> {
    update(db, path, None).await.map(|(file, _)| file)
}

async fn update(
    db: &IdbDatabase,
    path: &Path,
    save: Option<Save>,
) -> Result<(Record, bool), JsValue> {
    let transaction = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
    let files = transaction.object_store(STORE)?;
    let path = key(path);
    let stored = files.get_all_with_key(&path)?;
    let outcome = Rc::new(RefCell::new(None));
    let decided = outcome.clone();
    let reading = stored.clone();
    let aborting = transaction.clone();
    // Issue the put from onsuccess while the transaction is active. Wait for commit
    // before installing the result, even if the request itself succeeded.
    let read = wasm_bindgen::closure::Closure::once_into_js(move || {
        let change = || {
            let mut file = Record::read(&reading.result()?.dyn_into()?)?;
            let mut write = false;
            let accepted = save.as_ref().is_none_or(|s| s.expected == file);
            if let Some(bytes) = save.filter(|_| accepted).and_then(|s| s.replacement) {
                file = Record::Stored(Node::File {
                    bytes,
                    modified: crate::layout::now_secs(),
                });
                write = true;
            } else if let Record::Stored(Node::File { bytes, .. }) = &mut file {
                if let Some(clean) = without_relay_password(bytes) {
                    *bytes = clean;
                    write = true;
                }
            }
            if let Record::Stored(node) = &file {
                if write {
                    files.put_with_key(&encode(node)?, &path)?;
                }
            }
            Ok::<_, JsValue>((file, accepted))
        };
        match change() {
            Ok(result) => *decided.borrow_mut() = Some(result),
            Err(_) => {
                let _ = aborting.abort();
            }
        }
    });
    stored.set_onsuccess(Some(read.unchecked_ref()));
    let ended = js_sys::Promise::new(&mut |resolve, reject| {
        transaction.set_oncomplete(Some(&resolve));
        transaction.set_onabort(Some(&reject));
    });
    wasm_bindgen_futures::JsFuture::from(ended).await?;
    outcome.take().ok_or(JsValue::NULL)
}

/// Preserve missing vs disabled signaling. A malformed relay must never turn into
/// a passwordless relay. Scrub embedded credentials even without a password field.
fn without_relay_password(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut file: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    if file.get("version")? != 1 {
        return None;
    }
    let relay = file.get_mut("relay")?.as_object_mut()?;
    let embedded = relay
        .get("address")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|s| s.contains('@'));
    let password = relay.remove("password");
    if embedded {
        relay.insert("address".into(), "".into());
        relay.insert("password_required".into(), true.into());
    } else {
        let password = password?;
        let required = match password.as_str() {
            Some(password) if !relay.contains_key("password_required") => {
                (!password.is_empty()).into()
            }
            _ => serde_json::Value::Null,
        };
        relay.insert("password_required".into(), required);
    }
    Some(serde_json::to_vec(&file).expect("a JSON value serializes"))
}
