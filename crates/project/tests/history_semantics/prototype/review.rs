//! Competing inputs and the review items every peer derives from the log alone.

use super::entry::{Branch, Cut, DataId, Key, Op, Payload, Value};
use super::log::Log;
use std::collections::BTreeMap;

/// One write to a field: a `Set` or the value of a `Resolve`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    pub key: Key,
    pub value: Value,
    /// The competing writes a `Resolve` settles.
    pub settles: Option<Vec<Key>>,
}

/// An open review item: one field with the competing writes no explicit choice settled.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Item {
    pub branch: Branch,
    pub data: DataId,
    pub field: String,
    /// The competing writes, in key order. With target and kind, they identify the item.
    pub keys: Vec<Key>,
    pub alternatives: Vec<(Key, Value)>,
    pub current: Option<Value>,
}

impl Log {
    /// Whether the writer of `later` used `earlier` as input: `earlier` was effective on the
    /// branch of `later` at the history its writer had.
    pub fn precedes(&self, earlier: &Key, later: &Key) -> bool {
        let Some(branch) = self.branch_of(&later.session) else {
            return false;
        };
        let history = self.history(later);
        history.contains(earlier)
            && self
                .effective(branch, &history)
                .binary_search(earlier)
                .is_ok()
    }

    /// The writes of each field among the effective entries of `branch` at `cut`, leaving out
    /// entries written before the seen field. Within one entry the last write of a field counts.
    pub fn writes(&self, branch: &str, cut: &Cut) -> BTreeMap<(DataId, String), Vec<Write>> {
        let mut out: BTreeMap<(DataId, String), Vec<Write>> = BTreeMap::new();
        for key in self.effective(branch, cut).iter() {
            let entry = self.get(key).expect("effective entries are exposed");
            if entry.seen.is_none() {
                continue;
            }
            let Payload::Changes(ops) = &entry.payload else {
                continue;
            };
            let mut last: BTreeMap<(DataId, String), Write> = BTreeMap::new();
            for op in ops {
                match op {
                    Op::Set { data, field, value } => {
                        last.insert(
                            (data.clone(), field.clone()),
                            Write {
                                key: key.clone(),
                                value: value.clone(),
                                settles: None,
                            },
                        );
                    }
                    Op::Resolve {
                        data,
                        field,
                        settles,
                        value,
                    } => {
                        last.insert(
                            (data.clone(), field.clone()),
                            Write {
                                key: key.clone(),
                                value: value.clone(),
                                settles: Some(settles.clone()),
                            },
                        );
                    }
                    _ => {}
                }
            }
            for (target, w) in last {
                out.entry(target).or_default().push(w);
            }
        }
        out
    }

    /// The open review items of `branch` at `cut`, sorted. Data that no longer exists and
    /// project wide data get none.
    pub fn items(&self, branch: &str, cut: &Cut) -> Vec<Item> {
        let state = self.state(branch, cut);
        let wide = self.wide_ids(cut);
        let mut items = Vec::new();
        for ((data, field), writes) in self.writes(branch, cut) {
            if !state.data.contains_key(&data) || wide.contains(&data) {
                continue;
            }
            let n = writes.len();
            let before = |i: usize, j: usize| self.precedes(&writes[i].key, &writes[j].key);
            let apart = |i: usize, j: usize| i != j && !before(i, j) && !before(j, i);
            // The newest write of each line of edits that competes with `i`.
            let rivals = |i: usize| -> Vec<usize> {
                let conc: Vec<usize> = (0..n).filter(|&j| apart(i, j)).collect();
                conc.iter()
                    .copied()
                    .filter(|&j| !conc.iter().any(|&k| k != j && before(j, k)))
                    .collect()
            };
            let rivals: Vec<Vec<usize>> = (0..n).map(rivals).collect();
            let mut keys: Vec<Key> = Vec::new();
            for i in 0..n {
                for &j in &rivals[i] {
                    if j <= i || !rivals[j].contains(&i) || writes[i].value == writes[j].value {
                        continue;
                    }
                    let settled = writes.iter().any(|w| {
                        w.settles.as_ref().is_some_and(|s| {
                            s.contains(&writes[i].key) && s.contains(&writes[j].key)
                        })
                    });
                    if !settled {
                        keys.push(writes[i].key.clone());
                        keys.push(writes[j].key.clone());
                    }
                }
            }
            if keys.is_empty() {
                continue;
            }
            keys.sort();
            keys.dedup();
            let alternatives = keys
                .iter()
                .map(|k| {
                    let w = writes
                        .iter()
                        .find(|w| w.key == *k)
                        .expect("a key of a write");
                    (k.clone(), w.value.clone())
                })
                .collect();
            items.push(Item {
                branch: branch.to_string(),
                current: state.value(&data, &field).cloned(),
                data,
                field,
                keys,
                alternatives,
            });
        }
        items.sort();
        items
    }
}
