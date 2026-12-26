//! Looks at the models of a merge for what fails or was repaired in the result alone.

use crate::findings::{builds_alike, of_both, of_model, Finding, Key, Told};
use crate::states::{object_name, States};
use crate::Item;
use model_cache::ModelCache;
use project::{DataId, ModuleRegistry, ProjectView};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use web_time::Instant;

/// How long one call goes on with models that are built already.
const TURN: Duration = Duration::from_millis(8);

/// How far the check of the models got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub checked: usize,
    pub total: usize,
}

/// What the model of one data told.
#[derive(Debug)]
struct Checked {
    items: Vec<Item>,
    built: bool,
}

/// The check of the models of a merge, one after the other.
#[derive(Debug, Default)]
pub struct Check {
    waiting: Vec<DataId>,
    total: usize,
    /// What the result tells of a data whose branches still build.
    half: HashMap<DataId, Vec<Finding>>,
    /// What was found last, also of data that waits to be checked again.
    checked: BTreeMap<DataId, Checked>,
    /// What the open branch and the source tell without the merge.
    known: [HashMap<DataId, HashSet<Key>>; 2],
}

impl Check {
    /// Checks the models of `states`, those left out that build as on `last`, the result before.
    pub fn start(&mut self, states: &States, last: Option<&ProjectView>) {
        let data = of_both(states);
        self.checked.retain(|id, _| data.contains(id));
        let still = |id: &DataId| {
            !self.waiting.contains(id)
                && self.checked.contains_key(id)
                && last.is_some_and(|last| builds_alike(states.result, last, *id))
        };
        self.waiting = data.into_iter().filter(|id| !still(id)).collect();
        self.total = self.waiting.len();
        self.half.clear();
    }

    /// Forgets what the open branch told, once it changed.
    pub fn forget_open_branch(&mut self) {
        self.known[0].clear();
    }

    pub fn progress(&self) -> Option<Progress> {
        (!self.waiting.is_empty()).then(|| Progress {
            checked: self.total - self.waiting.len(),
            total: self.total,
        })
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.checked.values().flat_map(|checked| &checked.items)
    }

    /// The data of which a state that has to be known did not build.
    pub fn unbuilt(&self) -> impl Iterator<Item = DataId> + '_ {
        let unbuilt = self.checked.iter().filter(|(_, checked)| !checked.built);
        unbuilt.map(|(id, _)| *id)
    }

    /// Goes on with what `cache` built, `first` before the others. `true` once it is done.
    pub fn go_on(
        &mut self,
        states: &States,
        reg: &ModuleRegistry,
        cache: &Arc<ModelCache>,
        first: Option<DataId>,
    ) -> bool {
        let until = Instant::now() + TURN;
        while !self.waiting.is_empty() {
            let at = self.waiting.iter().position(|id| Some(*id) == first);
            let at = at.unwrap_or(0);
            let id = self.waiting[at];
            let Some(checked) = self.look(states, reg, cache, id) else {
                return false;
            };
            self.checked.insert(id, checked);
            self.waiting.remove(at);
            if Instant::now() >= until {
                break;
            }
        }
        self.waiting.is_empty()
    }

    /// What `data` tells in the result alone, `None` while a model of it builds.
    fn look(
        &mut self,
        states: &States,
        reg: &ModuleRegistry,
        cache: &Arc<ModelCache>,
        data: DataId,
    ) -> Option<Checked> {
        let mut found = match self.half.remove(&data) {
            Some(found) => found,
            None => match of_model(cache, states.result, data) {
                Told::Findings(found) => found,
                Told::Building => return None,
                Told::Unbuilt => {
                    return Some(Checked {
                        items: Vec::new(),
                        built: false,
                    })
                }
            },
        };
        let mut built = true;
        for (view, known) in [states.before, states.source].iter().zip(&mut self.known) {
            if found.is_empty() {
                break;
            }
            let known = match known.entry(data) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(place) => {
                    let told = match of_model(cache, view, data) {
                        Told::Findings(told) => told,
                        Told::Building => {
                            self.half.insert(data, found);
                            return None;
                        }
                        // What it finds here may be there too.
                        Told::Unbuilt => {
                            built = false;
                            continue;
                        }
                    };
                    place.insert(told.iter().map(Finding::key).collect())
                }
            };
            found.retain(|found| !known.contains(&found.key()));
        }
        built |= found.is_empty();
        if !built {
            found.clear();
        }
        let items = found.into_iter().map(|found| Item {
            data: Some(data),
            name: object_name(&states.views(), reg, data, &found.object),
            object: Some(found.object),
            about: found.about,
            text: found.text,
        });
        Some(Checked {
            items: items.collect(),
            built,
        })
    }
}
