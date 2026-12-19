//! What a peer can do between two packets of a delivery (spec section 11): after every packet
//! the random histories deliver, each action a user can take on the receiving peer is taken on a
//! copy of it, the copy then receives everything the other peers hold, and what it wrote must
//! still converge and lose nothing.

use crate::prototype::entry::{DataId, Key};
use crate::prototype::log::{Data, State, WIDE_MODULES};
use crate::prototype::review::Item;
use crate::prototype::{Choice, Entry, Op, Payload, Peer, Value, MAIN};
use crate::support::{Rng, DEPTH, E1, PART};
use std::collections::BTreeMap;

/// How much the checks covered, with the generator they draw from, apart from the one of the
/// history so the history is the same with and without them.
pub struct Checks {
    pub rng: Rng,
    /// Peer states after a packet whose actions were checked.
    pub states: usize,
    /// Actions taken and checked.
    pub actions: usize,
    /// Choices refused as stale because a packet changed the item.
    pub stale: usize,
    /// Writes a later old write replaced without an item (open point 8).
    pub under_old_writes: usize,
    /// Writes to data that an Undo or a deletion removed by the end.
    pub on_gone_data: usize,
    /// Entries an import took from its source that it does not show, since the importing
    /// session undid the import that brought them into the source (1.3A).
    pub hidden_by_undone_imports: usize,
}

impl Checks {
    pub const fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            states: 0,
            actions: 0,
            stale: 0,
            under_old_writes: 0,
            on_gone_data: 0,
            hidden_by_undone_imports: 0,
        }
    }
}

/// What an action must still hold once everything has arrived.
enum Expect {
    /// The write stays effective on its branch, and shows or is an alternative of an item.
    Write {
        branch: String,
        key: Key,
        data: DataId,
        field: String,
        value: Value,
    },
    /// The child shows what its source showed when it was forked, and took its source's fork.
    Child {
        child: String,
        source: String,
        taken: Vec<Key>,
        shown: State,
    },
    /// Every entry the import took stays effective, unless its own session undid it later.
    Import {
        branch: String,
        took: Vec<Key>,
        hidden: usize,
    },
    /// The copy or the pin keeps the fields its writer saw.
    Kept {
        branch: String,
        data: DataId,
        fields: BTreeMap<String, Value>,
    },
    /// The data serving `purpose` for `owner` is the one at `id`, and the write in it holds.
    Fixed { id: DataId, write: Box<Self> },
    /// Nothing was written.
    Nothing,
}

const ACTIONS: usize = 12;

/// Takes action `a` on `p` and returns what it must keep, or `None` when it does not apply.
fn act(rng: &mut Rng, p: &mut Peer, a: usize, before: &[Item], tag: &str) -> Option<Expect> {
    let shown = p.shown_branches();
    let other = |rng: &mut Rng, p: &Peer| -> Option<String> {
        let others: Vec<&String> = shown.iter().filter(|b| **b != p.branch()).collect();
        (!others.is_empty()).then(|| others[rng.below(others.len())].clone())
    };
    match a {
        // A write on the open branch, or on another branch it shows.
        0 | 1 => {
            if a == 1 {
                let b = other(rng, p)?;
                p.switch(&b);
            }
            let branch = p.branch().to_string();
            p.state(&branch).data.get(E1)?;
            let value = Value::Num(77);
            let key = p.set(E1, DEPTH, value.clone());
            Some(Expect::Write {
                branch,
                key,
                data: E1.to_string(),
                field: DEPTH.to_string(),
                value,
            })
        }
        // A child of the open branch, or of another branch it shows.
        2 | 3 => {
            if a == 3 {
                let b = other(rng, p)?;
                p.switch(&b);
            }
            let source = p.branch().to_string();
            let shown = (*p.state(&source)).clone();
            let child = format!("{tag} child");
            let key = p.fork(&child);
            let Payload::Merge {
                taken: Some(taken), ..
            } = p.entry(&key).payload
            else {
                unreachable!("a fork is an import with taken");
            };
            Some(Expect::Child {
                child,
                source,
                taken,
                shown,
            })
        }
        // An import of another branch it shows into the open branch.
        // What the import shows at once is checked, since an entry it takes through an import
        // its session undid on the open branch stays out (1.3A).
        4 => {
            let from = other(rng, p)?;
            let took = p.log().effective(&from, &p.log().full_cut()).to_vec();
            p.merge(&from);
            let branch = p.branch().to_string();
            let now = p.log().effective(&branch, &p.log().full_cut());
            let (took, hidden): (Vec<Key>, Vec<Key>) =
                took.into_iter().partition(|k| now.contains(k));
            Some(Expect::Import {
                branch,
                took,
                hidden: hidden.len(),
            })
        }
        // Keep in a review opened before the packet, or in one opened now.
        5 | 6 => {
            let item = if a == 5 {
                before.get(rng.below(before.len().max(1)))?.clone()
            } else {
                let now: Vec<Item> = shown.iter().flat_map(|b| p.items(b)).collect();
                now.get(rng.below(now.len().max(1)))?.clone()
            };
            if !p.shows(&item.branch) {
                return None;
            }
            p.switch(&item.branch);
            let current = p
                .state(&item.branch)
                .value(&item.data, &item.field)
                .cloned();
            let open = p.items(&item.branch).contains(&item);
            match p.choose(&item, Choice::Keep) {
                Ok(key) => {
                    assert!(open, "a choice applies only to an item as it shows now");
                    let Some(Op::Resolve { value, .. }) = (match &p.entry(&key).payload {
                        Payload::Changes(ops) => ops.first().cloned(),
                        _ => None,
                    }) else {
                        unreachable!("a choice is one resolve");
                    };
                    assert_eq!(Some(&value), current.as_ref(), "Keep writes what shows now");
                    Some(Expect::Write {
                        branch: item.branch,
                        key,
                        data: item.data,
                        field: item.field,
                        value,
                    })
                }
                Err(_) => {
                    assert!(!open, "a choice for an item as it shows now applies");
                    Some(Expect::Nothing)
                }
            }
        }
        // A duplicate of the part on the open branch.
        7 => {
            let branch = p.branch().to_string();
            let state = p.state(&branch);
            state.documents.get(PART)?;
            let fields = state.data.get(E1)?.fields.clone();
            let doc = format!("{tag} copy");
            p.duplicate(PART, &doc, "/Part (2)");
            Some(Expect::Kept {
                branch,
                data: format!("{E1}@{doc}"),
                fields,
            })
        }
        // A pin of the part on a branch it shows.
        8 => {
            let from = shown[rng.below(shown.len())].clone();
            let fields = p.state(&from).data.get(E1)?.fields.clone();
            let pin = format!("{tag} pin");
            p.pin(&pin, E1, &from);
            Some(Expect::Kept {
                branch: p.branch().to_string(),
                data: pin,
                fields,
            })
        }
        // A material on the part, creating the library on first use.
        9 => {
            let branch = p.branch().to_string();
            p.state(&branch).data.get(E1)?;
            let key = p.use_material(E1, "PLA", 1240);
            Some(Expect::Fixed {
                id: p.library(),
                write: Box::new(Expect::Write {
                    branch,
                    key,
                    data: E1.to_string(),
                    field: "material".to_string(),
                    value: Value::Text("PLA".to_string()),
                }),
            })
        }
        // A view saved on a document of the open branch, a copy too, creating its render setup
        // on first use.
        10 => {
            let branch = p.branch().to_string();
            let docs: Vec<String> = p.state(&branch).documents.keys().cloned().collect();
            let doc = docs.get(rng.below(docs.len().max(1)))?.clone();
            let value = Value::Num(3);
            let key = p.save_view(&doc, "top", value.clone());
            let id = p.render_setup(&doc);
            Some(Expect::Fixed {
                id: id.clone(),
                write: Box::new(Expect::Write {
                    branch,
                    key,
                    data: id,
                    field: "top".to_string(),
                    value,
                }),
            })
        }
        // A guest joining this peer, writing before anything arrives.
        _ => {
            let mut guest = Peer::join("J", p);
            guest.create_part("Joined", "ej");
            let key = guest.use_material("ej", "PLA", 1240);
            let id = guest.library();
            *p = guest;
            Some(Expect::Fixed {
                id,
                write: Box::new(Expect::Write {
                    branch: MAIN.to_string(),
                    key,
                    data: "ej".to_string(),
                    field: "material".to_string(),
                    value: Value::Text("PLA".to_string()),
                }),
            })
        }
    }
}

/// The furthest position at which `session` reaches `branch` in the whole log of `p`.
fn furthest(p: &Peer, branch: &str, session: &str) -> Option<u64> {
    let full = p.log().full_cut();
    p.log()
        .routes(branch, &full)
        .get(session)
        .and_then(|rs| rs.iter().map(|r| r.pos).max())
}

/// The entry with the highest key among the effective entries of `branch` that write `field`.
fn last_writer(p: &Peer, branch: &str, data: &str, field: &str) -> Option<Entry> {
    let full = p.log().full_cut();
    p.log()
        .effective(branch, &full)
        .iter()
        .rev()
        .map(|k| p.entry(k))
        .find(|e| match &e.payload {
            Payload::Changes(ops) => ops.iter().any(|op| match op {
                Op::Set {
                    data: d, field: f, ..
                }
                | Op::Resolve {
                    data: d, field: f, ..
                } => d == data && f == field,
                _ => false,
            }),
            _ => false,
        })
}

fn check(p: &Peer, expect: Expect, checks: &mut Checks) {
    let full = p.log().full_cut();
    match expect {
        Expect::Write {
            branch,
            key,
            data,
            field,
            value,
        } => {
            assert!(
                p.log().effective(&branch, &full).contains(&key),
                "a write between packets stays effective"
            );
            if !p.state(&branch).data.contains_key(&data) {
                // Undone or deleted since: competing writes to it open no item (open point 9).
                checks.on_gone_data += 1;
            } else if p.state(&branch).value(&data, &field) != Some(&value) {
                let listed = p
                    .items(&branch)
                    .iter()
                    .any(|i| i.data == data && i.field == field && i.keys.contains(&key));
                if !listed {
                    let last = last_writer(p, &branch, &data, &field).expect("a write shows");
                    assert!(
                        last.seen.is_none() && last.key > key,
                        "the write {key:?} is neither shown nor an alternative of an item"
                    );
                    checks.under_old_writes += 1;
                }
            }
        }
        Expect::Child {
            child,
            source,
            taken,
            shown,
        } => {
            assert!(
                p.log().created(&source, &p.log().closure(&taken)),
                "{child} took {source} with its fork"
            );
            let now = p.state(&child);
            assert_eq!(
                now.documents, shown.documents,
                "{child} shows {source} as forked"
            );
            assert_eq!(
                own(&now.data),
                own(&shown.data),
                "{child} shows {source} as forked"
            );
        }
        Expect::Import {
            branch,
            took,
            hidden,
        } => {
            checks.hidden_by_undone_imports += hidden;
            let effective = p.log().effective(&branch, &full);
            for k in took {
                let undone = matches!(p.entry(&k).payload, Payload::Changes(_))
                    && furthest(p, &branch, &k.session)
                        .is_some_and(|pos| !p.log().walk(&k.session, pos).contains(&k.clock));
                assert!(
                    effective.contains(&k) || undone,
                    "{k:?}, taken by an import into {branch}, is lost"
                );
            }
        }
        Expect::Kept {
            branch,
            data,
            fields,
        } => {
            assert_eq!(
                p.state(&branch).data.get(&data).map(|d| &d.fields),
                Some(&fields),
                "{data} keeps what its writer saw"
            );
        }
        Expect::Fixed { id, write } => {
            for branch in p.shown_branches() {
                let state = p.state(&branch);
                if let Some(d) = state.data.get(&id) {
                    let purpose = d.purpose.as_deref();
                    let serving: Vec<&DataId> = state
                        .data
                        .iter()
                        .filter(|(_, e)| e.purpose.as_deref() == purpose && e.owner == d.owner)
                        .map(|(k, _)| k)
                        .collect();
                    assert_eq!(
                        serving,
                        vec![&id],
                        "one data serves {purpose:?} on {branch}"
                    );
                }
            }
            check(p, *write, checks);
        }
        Expect::Nothing => {}
    }
}

/// The branch list of `p` names only branches `p` shows, since a branch's line names its fork
/// in `seen`.
fn listed_branches_show(p: &Peer) {
    if let Some(list) = p.state(MAIN).data.get(&p.branch_list()) {
        for branch in list.fields.keys() {
            assert!(p.shows(branch), "the list names {branch} before its fork");
        }
    }
}

/// Every branch `p` shows holds at most one data per purpose and owner.
fn one_per_purpose(p: &Peer) {
    for branch in p.shown_branches() {
        let state = p.state(&branch);
        let mut seen = std::collections::BTreeSet::new();
        for d in state.data.values() {
            if let Some(purpose) = &d.purpose {
                assert!(
                    seen.insert((purpose.clone(), d.owner.clone())),
                    "two data serve {purpose} for {:?} on {branch}",
                    d.owner
                );
            }
        }
    }
}

/// Receives `entries` in a random order, in random packets.
fn receive_shuffled(rng: &mut Rng, p: &mut Peer, entries: &[Entry]) {
    let mut all = entries.to_vec();
    rng.shuffle(&mut all);
    for chunk in all.chunks(1 + rng.below(6)) {
        p.receive(chunk);
    }
}

/// Checks every action on `t`, which has just received a packet. `before` holds the review
/// items `t` showed before the packet, `rest` everything the other peers hold.
pub fn after_packet(t: &Peer, before: &[Item], rest: &[Entry], tag: &str, checks: &mut Checks) {
    let mut rng = Rng::new(checks.rng.next());
    let rng = &mut rng;
    checks.states += 1;
    listed_branches_show(t);
    for a in 0..ACTIONS {
        let mut p = t.clone();
        let Some(expect) = act(rng, &mut p, a, before, &format!("{tag}.{a}")) else {
            continue;
        };
        checks.actions += 1;
        if matches!(expect, Expect::Nothing) {
            checks.stale += 1;
        }
        let written = p.missing_in(t);
        receive_shuffled(rng, &mut p, rest);
        assert_eq!(p.held(), 0, "everything arrived");
        let mut fresh = Peer::new("X");
        let mut all = rest.to_vec();
        all.extend(written);
        receive_shuffled(rng, &mut fresh, &all);
        assert_eq!(fresh.snapshot(), p.snapshot(), "what was written converges");
        one_per_purpose(&p);
        check(&p, expect, checks);
    }
}

/// The review items `t` shows on its shown branches.
pub fn items_of(t: &Peer) -> Vec<Item> {
    t.shown_branches().iter().flat_map(|b| t.items(b)).collect()
}

/// Every entry any of `peers` exposed, one per key.
pub fn union(peers: &[Peer]) -> Vec<Entry> {
    let mut all: BTreeMap<Key, Entry> = BTreeMap::new();
    for p in peers {
        for e in p.entries() {
            all.entry(e.key.clone()).or_insert(e);
        }
    }
    all.into_values().collect()
}

/// The data of a branch apart from project wide data, which every branch shows alike.
fn own(data: &BTreeMap<DataId, Data>) -> BTreeMap<&DataId, &Data> {
    data.iter()
        .filter(|(_, d)| !WIDE_MODULES.contains(&d.module.as_str()))
        .collect()
}
