//! JSON files that every window reads and changes, such as the library state.
//!
//! A window writes only what it changed itself, onto what the file holds by then, so windows with
//! different knowledge of one file keep the changes of each other.

use crate::fs::{store, Rewritten};
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub type Fields = Map<String, Value>;

/// A list of the file whose entries are kept one by one, latest first. Any other list counts as
/// one value.
#[derive(Debug, Clone, Copy)]
pub struct DatedList {
    /// The top-level field holding it.
    pub field: &'static str,
    /// The fields that tell its entries apart.
    pub id: &'static [&'static str],
    /// The field holding the time of an entry, whose later value wins.
    pub time: &'static str,
}

/// One change of this window: the file as the window knew it and as it made it.
struct Step {
    before: Fields,
    after: Fields,
}

thread_local! {
    /// The changes by file that may not have landed yet, which every write of it makes again.
    static UNSETTLED: RefCell<BTreeMap<PathBuf, Vec<Rc<Step>>>> = const { RefCell::new(BTreeMap::new()) };
}

/// Makes the change from `before`, as this window read the file at `path`, to `after` in what the
/// file holds now. A missing or unreadable file becomes `after`.
///
/// Where two windows changed the same value, the one that writes last wins, except that of an
/// entry of one of `lists` the later time does.
///
/// # Errors
/// Returns the [`io::Error`] of the failed read or write.
pub fn change(
    path: &Path,
    before: Fields,
    after: Fields,
    lists: &'static [DatedList],
) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        store().create_dir_all(dir)?;
    }
    let step = Rc::new(Step { before, after });
    write(path, Some(step), lists)
}

/// Has the store take in what other windows wrote to the file at `path`, `true` when reading it
/// gives that only once the store is no longer busy.
///
/// # Errors
/// Returns the [`io::Error`] of the failed read.
pub fn look(path: &Path, lists: &'static [DatedList]) -> io::Result<bool> {
    if !path.parent().is_some_and(|dir| store().exists(dir)) {
        return Ok(false);
    }
    write(path, None, lists)?;
    Ok(store().busy())
}

fn write(path: &Path, step: Option<Rc<Step>>, lists: &'static [DatedList]) -> io::Result<()> {
    let steps = UNSETTLED.with_borrow_mut(|unsettled| {
        if !store().unsettled(path) {
            unsettled.remove(path);
        }
        let steps = unsettled.entry(path.to_path_buf()).or_default();
        steps.extend(step);
        steps.clone()
    });
    store().rewrite(path, Box::new(move |stored| apply(&steps, stored, lists)))
}

/// The file with `steps` made in the versions `stored` of it, whose last one it replaces.
fn apply(steps: &[Rc<Step>], stored: &[Vec<u8>], lists: &[DatedList]) -> io::Result<Rewritten> {
    let versions: Vec<Option<Fields>> = stored
        .iter()
        .map(|bytes| serde_json::from_slice(bytes).ok())
        .collect();
    let Some(first) = steps.first() else {
        return Ok(Rewritten::Same);
    };
    let mut readable = versions.iter().flatten();
    let mut made = readable.next().unwrap_or(&first.before).clone();
    for version in readable {
        bring(&mut made, &first.before, version, lists);
    }
    for step in steps {
        bring(&mut made, &step.before, &step.after, lists);
    }
    if versions
        .last()
        .is_some_and(|last| last.as_ref() == Some(&made))
    {
        return Ok(Rewritten::Same);
    }
    Ok(Rewritten::Bytes(serde_json::to_vec_pretty(&made)?))
}

/// Makes the change from `before` to `after` in `into`.
fn bring(into: &mut Fields, before: &Fields, after: &Fields, lists: &[DatedList]) {
    let fields: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    for field in fields {
        let (old, new) = (before.get(field), after.get(field));
        if old == new {
            continue;
        }
        let Some(new) = new else {
            into.remove(field);
            continue;
        };
        let list = lists.iter().find(|list| list.field == field);
        match (into.get_mut(field), old, new, list) {
            (Some(Value::Object(into)), Some(Value::Object(old)), Value::Object(new), _) => {
                bring(into, old, new, &[]);
            }
            (Some(Value::Array(into)), Some(Value::Array(old)), Value::Array(new), Some(list)) => {
                list.bring(into, old, new);
            }
            _ => {
                into.insert(field.clone(), new.clone());
            }
        }
    }
}

impl DatedList {
    fn same(&self, one: &Value, other: &Value) -> bool {
        // A field an older build left out reads like null.
        self.id.iter().all(|id| one[*id] == other[*id])
    }

    fn time(&self, entry: &Value) -> u64 {
        entry[self.time].as_u64().unwrap_or(0)
    }

    /// Makes the change from `before` to `after` in `into`.
    fn bring(&self, into: &mut Vec<Value>, before: &[Value], after: &[Value]) {
        if into == before {
            *into = after.to_vec();
            return;
        }
        into.retain(|entry| {
            let known = before.iter().find(|old| self.same(old, entry));
            let dropped = !after.iter().any(|new| self.same(new, entry));
            !(dropped && known.is_some_and(|old| self.time(entry) <= self.time(old)))
        });
        for new in after.iter().rev().filter(|new| !before.contains(new)) {
            match into.iter().position(|entry| self.same(entry, new)) {
                Some(index) if self.time(&into[index]) > self.time(new) => {}
                Some(index) => {
                    into.remove(index);
                    into.insert(0, new.clone());
                }
                None => into.insert(0, new.clone()),
            }
        }
        into.sort_by_key(|entry| std::cmp::Reverse(self.time(entry)));
    }
}
