//! Random histories on three peers in random delivery orders, with duplicates and drops.
//! A failure prints its seed. `HISTORY_SEED=<n>` runs one seed, `HISTORY_SEEDS=<n>` the first n.
//! The counts of the hard cases print with `--no-capture`, and the default run checks that each
//! is drawn in a share of the seeds.

use crate::between::{after_packet, items_of, union, Checks};
use crate::prototype::entry::{Cut, Key};
use crate::prototype::log::Log;
use crate::prototype::peer::Review;
use crate::prototype::{send, sync_all, Choice, Entry, Op, Payload, Peer, Value, MAIN};
use crate::support::{assert_converged, three_peers, Rng, DEPTH, E1, PART};
use std::collections::BTreeMap;
use wasm_bindgen_test::wasm_bindgen_test;

const BRANCHES: [&str; 4] = [MAIN, "b1", "b2", "b3"];
const VALUES: [i64; 3] = [5, 8, 12];

type Counts = BTreeMap<&'static str, usize>;

/// What a pin or a duplicate showed its writer: the entry, its branch, the data it wrote to and
/// the fields of the source the writer saw.
struct Shown {
    key: Key,
    branch: String,
    data: String,
    fields: BTreeMap<String, Value>,
}

struct SeedReport(u64);

impl Drop for SeedReport {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!(
                "failing seed {0}, run it alone with HISTORY_SEED={0}",
                self.0
            );
        }
    }
}

/// Delivers what `to` lacks of `from` in random packets. With `between`, every action of `to` is
/// checked after each packet against `rest`, everything the peers hold.
fn deliver(
    rng: &mut Rng,
    from: &Peer,
    to: &mut Peer,
    between: Option<(&[Entry], &mut Checks, &str)>,
    counts: &mut Counts,
) {
    let mut between = between;
    let mut missing = from.missing_in(to);
    rng.shuffle(&mut missing);
    missing.retain(|_| !rng.chance(20));
    let mut packets: Vec<Vec<Entry>> = vec![Vec::new()];
    for e in missing {
        if rng.chance(30) {
            packets.push(Vec::new());
        }
        if rng.chance(10) {
            packets.last_mut().expect("one packet").push(e.clone());
        }
        packets.last_mut().expect("one packet").push(e);
    }
    for (k, p) in packets.into_iter().enumerate() {
        let items = between.as_ref().map(|_| items_of(to));
        let before = to.log().len();
        let got = to.receive(&p);
        if let (Some((rest, checks, tag)), Some(items)) = (&mut between, items) {
            after_packet(to, &items, rest, &format!("{tag}.{k}"), checks);
        }
        assert_eq!(got.refused, 0);
        assert_eq!(
            to.log().len(),
            before + got.exposed,
            "receiving writes nothing"
        );
        if to.held_entries().any(|e| e.seen.is_none()) {
            *counts
                .entry("old entries waiting for their session")
                .or_default() += 1;
        }
    }
}

/// A user state change: the camera, or hiding or showing a part, which removes it from the set.
fn user_step(rng: &mut Rng, p: &mut Peer) {
    let part = ["p", "q"][rng.below(2)].to_string();
    let (data, field) = (E1.to_string(), "hidden parts".to_string());
    match rng.below(3) {
        #[allow(clippy::cast_possible_wrap)]
        0 => {
            p.user_state(E1, "camera", Value::Num(rng.below(100) as i64));
        }
        1 => {
            p.user_ops(vec![Op::Record {
                data,
                field,
                text: part,
            }]);
        }
        _ => {
            p.user_ops(vec![Op::Forget {
                data,
                field,
                text: part,
            }]);
        }
    }
}

/// One action of an old build: edits, Undo, Redo and user state on Main, a reopened project.
fn old_step(rng: &mut Rng, p: &mut Peer) {
    match rng.below(7) {
        0..=2 => {
            let field = if rng.chance(70) { DEPTH } else { "width" };
            p.set_num(E1, field, VALUES[rng.below(VALUES.len())]);
        }
        3 => {
            p.undo(Some(E1));
        }
        4 => {
            p.redo(Some(E1));
        }
        5 => {
            user_step(rng, p);
        }
        _ => p.reopen(),
    }
}

/// Peers of a project an old build wrote: A, copies edited apart by old builds, and upgraded
/// peers that received part of A's old log.
fn old_start(rng: &mut Rng) -> Vec<Peer> {
    let mut a = Peer::new("A");
    a.legacy = true;
    a.create_part(PART, E1);
    a.set_num(E1, DEPTH, 5);
    let names = ["A", "B", "C"];
    let mut peers = vec![a];
    for _ in 0..4 + rng.below(8) {
        if peers.len() < 3 && rng.chance(20) {
            let copy = peers[rng.below(peers.len())].copy_project(names[peers.len()]);
            peers.push(copy);
            continue;
        }
        let i = rng.below(peers.len());
        old_step(rng, &mut peers[i]);
    }
    for p in &mut peers {
        assert!(p.upgrade().is_empty(), "an old build wrote it");
    }
    while peers.len() < 3 {
        let mut p = Peer::new(names[peers.len()]);
        let mut entries = peers[0].entries();
        rng.shuffle(&mut entries);
        entries.retain(|_| !rng.chance(30));
        p.receive(&entries);
        peers.push(p);
    }
    peers
}

/// Peers of a project whose log was still empty when it was copied: A created it, B is a copy of
/// the file, C joined before the first edit. Each writes its first entries before they meet,
/// some of them using the library and creating branches.
fn empty_start(rng: &mut Rng) -> Vec<Peer> {
    let a = Peer::new("A");
    let b = a.copy_project("B");
    let mut peers = vec![a, b, Peer::new("C")];
    peers[0].create_part(PART, E1);
    peers[0].set_num(E1, DEPTH, 5);
    for (i, p) in peers.iter_mut().enumerate() {
        if i > 0 && rng.chance(50) {
            p.create_part(&format!("{PART}{i}"), &format!("{E1}{i}"));
        }
        let part = if i == 0 {
            E1.to_string()
        } else {
            format!("{E1}{i}")
        };
        if rng.chance(60) && p.state(MAIN).data.contains_key(&part) {
            let (m, d) = [("Steel", 7850), ("PLA", 1240)][rng.below(2)];
            p.use_material(&part, m, d);
        }
        if rng.chance(60) {
            open(p, BRANCHES[1 + rng.below(BRANCHES.len() - 1)]);
        }
        if rng.chance(30) {
            let list = p.branch_list();
            p.user_state(&list, "open branch", Value::Text(p.branch().to_string()));
        }
    }
    peers
}

/// A copy of a project under the new id Q, made after its log recorded the root, with two guests
/// joining it: one writes before receiving anything, one after part of the copy's entries.
fn copy_with_guests(rng: &mut Rng) -> Vec<Peer> {
    let (mut a, _, _) = three_peers();
    if rng.chance(50) {
        a.use_material(E1, "Steel", 7850);
    }
    let host = a.as_new_project("Q", "Q");
    let mut early = Peer::join("G", &host);
    early.create_part("Plate", "eg");
    early.use_material("eg", "PLA", 1240);
    if rng.chance(50) {
        early.save_view("Plate", "top", Value::Num(1));
    }
    let mut late = Peer::join("H", &host);
    let mut entries = host.entries();
    rng.shuffle(&mut entries);
    entries.retain(|_| !rng.chance(30));
    late.receive(&entries);
    vec![host, early, late]
}

/// Entries a faulty writer could send: a clock below its history, an entry naming it, and a
/// merge taking an entry outside its history. Every peer refuses or holds them alike.
fn forged(rng: &mut Rng, log: &Log, n: usize) -> Vec<Entry> {
    let Some(head) = log.entries().map(|e| e.key.clone()).max() else {
        return Vec::new();
    };
    let first = log.entries().next().expect("not empty").key.clone();
    let set = |key: Key, seen: Vec<Key>| Entry {
        key,
        scope: Some(E1.to_string()),
        seen: Some(seen),
        payload: Payload::Changes(vec![Op::Set {
            data: E1.to_string(),
            field: DEPTH.to_string(),
            value: Value::Num(99),
        }]),
    };
    let mut out = Vec::new();
    if head.clock > 0 {
        let below = set(
            Key::new(head.clock - 1, &format!("F{n}")),
            vec![head.clone()],
        );
        let on_top = set(
            Key::new(head.clock, &format!("G{n}")),
            vec![below.key.clone()],
        );
        out.extend([below, on_top]);
    }
    if head != first && rng.chance(70) {
        out.push(Entry {
            key: Key::new(first.clock + 1, &format!("T{n}")),
            scope: None,
            seen: Some(vec![first]),
            payload: Payload::Merge {
                from: BRANCHES[1].to_string(),
                into: MAIN.to_string(),
                taken: Some(vec![head]),
            },
        });
    }
    out
}

/// Opens `to` on `peer`, creating it from the open branch when the peer does not show it.
fn open(peer: &mut Peer, to: &str) {
    if to == peer.branch() {
        return;
    }
    if peer.shows(to) {
        peer.switch(to);
    } else {
        peer.fork(to);
    }
}

/// Three distinct indices below `n`.
fn three(rng: &mut Rng, n: usize) -> [usize; 3] {
    let mut all: Vec<usize> = (0..n).collect();
    rng.shuffle(&mut all);
    [all[0], all[1], all[2]]
}

/// The second generator: an edit imported by one route, undone at its source, and the Undo
/// brought by a nested route to the same branch (1.3A), between random actions.
fn undo_through_another_route(rng: &mut Rng, peers: &mut [Peer]) {
    let [p, q, r] = three(rng, peers.len());
    let [x, y, z] = three(rng, BRANCHES.len()).map(|i| BRANCHES[i]);
    open(&mut peers[p], x);
    peers[p].set_num(E1, DEPTH, VALUES[rng.below(VALUES.len())]);
    for to in [q, r] {
        let from = peers[p].clone();
        send(&from, &mut peers[to]);
    }
    open(&mut peers[q], y);
    peers[q].merge(x);
    peers[p].undo(Some(E1));
    let from = peers[p].clone();
    send(&from, &mut peers[r]);
    open(&mut peers[r], z);
    peers[r].merge(x);
    let from = peers[r].clone();
    send(&from, &mut peers[q]);
    open(&mut peers[q], y);
    peers[q].merge(z);
}

/// The second generator: two peers choosing for one item without seeing each other.
fn choices_made_apart(rng: &mut Rng, peers: &mut [Peer]) {
    let [p, q, _] = three(rng, peers.len());
    let branch = peers[p].branch().to_string();
    open(&mut peers[q], &branch);
    peers[p].set_num(E1, DEPTH, 8);
    peers[q].set_num(E1, DEPTH, 12);
    for (from, to) in [(p, q), (q, p)] {
        let sender = peers[from].clone();
        send(&sender, &mut peers[to]);
    }
    for (i, v) in [(p, 7), (q, 9)] {
        if let Some(item) = peers[i].items(&branch).first().cloned() {
            peers[i]
                .choose(&item, Choice::Value(Value::Num(v)))
                .expect("an item of the open branch as it shows now");
        }
    }
}

fn shown(peer: &Peer, branch: &str, key: Key, data: String) -> Option<Shown> {
    let fields = peer.state(branch).data.get(E1)?.fields.clone();
    Some(Shown {
        key,
        branch: branch.to_string(),
        data,
        fields,
    })
}

#[allow(clippy::too_many_lines)]
fn step(
    rng: &mut Rng,
    peers: &mut [Peer],
    reviews: &mut [Option<Review>],
    shown_list: &mut Vec<Shown>,
    between: &mut Option<Checks>,
    counts: &mut Counts,
    n: usize,
) {
    let i = rng.below(peers.len());
    let action = rng.below(24);
    if peers[i].log().len() == 0 && action < 22 {
        return;
    }
    let field = if rng.chance(70) { DEPTH } else { "width" };
    let branch = peers[i].branch().to_string();
    match action {
        0..=4 => {
            let value = if rng.chance(15) {
                Value::Expr("w".into())
            } else {
                Value::Num(VALUES[rng.below(VALUES.len())])
            };
            peers[i].set(E1, field, value);
        }
        5 => {
            peers[i].add(E1, "count", 1);
        }
        6 => {
            peers[i].undo(Some(E1));
        }
        7 => {
            peers[i].undo(None);
        }
        8 => {
            let scope = if rng.chance(50) { Some(E1) } else { None };
            peers[i].redo(scope);
        }
        9 => open(&mut peers[i], BRANCHES[rng.below(BRANCHES.len())]),
        10..=12 => {
            let shown = peers[i].shown_branches();
            let from = shown[rng.below(shown.len())].as_str();
            if from != branch {
                let review = match reviews[i].take() {
                    Some(r) if r.from == from && rng.chance(50) => r,
                    _ => peers[i].review(from),
                };
                peers[i].accept(&review);
            }
        }
        13 => {
            let shown = peers[i].shown_branches();
            reviews[i] = Some(peers[i].review(&shown[rng.below(shown.len())]));
        }
        14 | 15 => {
            let items: Vec<_> = peers[i]
                .shown_branches()
                .into_iter()
                .flat_map(|b| {
                    peers[i]
                        .items(&b)
                        .into_iter()
                        .map(move |it| (b.clone(), it))
                })
                .collect();
            if !items.is_empty() {
                let (b, item) = items[rng.below(items.len())].clone();
                if b != branch {
                    peers[i].switch(&b);
                }
                let choice = match rng.below(3) {
                    0 if item.current.is_some() => Choice::Keep,
                    1 => Choice::Value(Value::Num(7)),
                    _ => Choice::Take(
                        item.alternatives[rng.below(item.alternatives.len())]
                            .0
                            .clone(),
                    ),
                };
                peers[i]
                    .choose(&item, choice)
                    .expect("an item of the open branch as it shows now");
            }
        }
        16 => match rng.below(4) {
            0 | 1 => peers[i].reopen(),
            2 => {
                let (m, d) = [("Steel", 7850), ("PLA", 1240)][rng.below(2)];
                if peers[i].state(&branch).data.contains_key(E1) {
                    peers[i].use_material(E1, m, d);
                }
            }
            _ => {
                let docs: Vec<String> = peers[i].state(&branch).documents.keys().cloned().collect();
                if !docs.is_empty() {
                    let doc = docs[rng.below(docs.len())].clone();
                    peers[i].save_view(&doc, ["top", "front"][rng.below(2)], Value::Num(n as i64));
                }
            }
        },
        17 => {
            if peers[i].state(&branch).documents.contains_key(PART) {
                let doc = format!("copy{n}");
                let before = shown(&peers[i], &branch, Key::new(0, ""), format!("{E1}@{doc}"));
                let key = peers[i].duplicate(PART, &doc, "/Part (2)");
                shown_list.extend(before.map(|s| Shown { key, ..s }));
            }
        }
        18 => {
            let branches = peers[i].shown_branches();
            let from = branches[rng.below(branches.len())].as_str();
            let pin = format!("pin{n}");
            let before = shown(&peers[i], from, Key::new(0, ""), pin.clone());
            let key = peers[i].pin(&pin, E1, from);
            shown_list.extend(before.map(|s| Shown {
                key,
                branch: branch.clone(),
                ..s
            }));
        }
        19 => {
            user_step(rng, &mut peers[i]);
        }
        20 if peers.iter().all(|p| p.log().len() > 0) => undo_through_another_route(rng, peers),
        21 if peers.iter().all(|p| p.log().len() > 0) => choices_made_apart(rng, peers),
        20 | 21 => {}
        _ => {
            let j = (i + 1 + rng.below(peers.len() - 1)) % peers.len();
            let from = peers[i].clone();
            let rest = if between.is_some() {
                union(peers)
            } else {
                Vec::new()
            };
            let tag = format!("{n}");
            let checks = between.as_mut().map(|c| (&rest[..], c, &tag[..]));
            deliver(rng, &from, &mut peers[j], checks, counts);
        }
    }
}

fn active_at(log: &Log, cut: &Cut, key: &Key) -> bool {
    cut.contains(key)
        && log
            .walk(&key.session, cut.0[&key.session])
            .contains(&key.clock)
}

/// The hard cases the final log holds.
fn count(log: &Log, counts: &mut Counts) {
    let full = log.full_cut();
    let resolve_of = |e: &Entry| match &e.payload {
        Payload::Changes(ops) => ops.iter().find_map(|op| match op {
            Op::Resolve { data, field, .. } => Some((data.clone(), field.clone())),
            _ => None,
        }),
        _ => None,
    };
    let resolves: Vec<(&Entry, (String, String))> = log
        .entries()
        .filter_map(|e| resolve_of(e).map(|t| (e, t)))
        .collect();
    for e in log.entries() {
        let mut add = |name| *counts.entry(name).or_default() += 1;
        match &e.payload {
            Payload::Merge {
                from,
                taken: Some(taken),
                ..
            } if e.scope.is_none() => {
                add("imports");
                let cut = log.closure(taken);
                let nested = log.entries().any(|n| {
                    matches!(&n.payload, Payload::Merge { into, .. } if into == from)
                        && n.scope.is_none()
                        && active_at(log, &cut, &n.key)
                });
                if nested {
                    add("imports taking a nested import");
                }
            }
            Payload::UserState(_) => add("user state entries"),
            _ => {}
        }
        if e.seen.is_none() {
            add("old entries");
        }
    }
    for (i, (a, ta)) in resolves.iter().enumerate() {
        *counts.entry("choices").or_default() += 1;
        for (b, tb) in &resolves[i + 1..] {
            if ta == tb
                && !log.history(&a.key).contains(&b.key)
                && !log.history(&b.key).contains(&a.key)
            {
                *counts.entry("choices made apart").or_default() += 1;
            }
        }
    }
    for b in log.branches() {
        *counts.entry("open items at the end").or_default() += log.items(&b, &full).len();
        for (s, rs) in log.routes(&b, &full).iter() {
            let low = rs.iter().map(|r| r.pos).min().expect("a route");
            let high = rs.iter().map(|r| r.pos).max().expect("a route");
            let early: Vec<u64> = log.walk(s, low).iter().copied().collect();
            let late: Vec<u64> = log.walk(s, high).range(..=low).copied().collect();
            if early != late {
                *counts
                    .entry("routes of one session disagreeing (1.3A)")
                    .or_default() += 1;
            }
        }
    }
}

fn run(seed: u64, counts: &mut Counts, between: &mut Option<Checks>) {
    let _report = SeedReport(seed);
    crate::prototype::mirror::reset();
    let mut rng = Rng::new(seed);
    let start = rng.below(10);
    let mut peers = if start < 4 {
        old_start(&mut rng)
    } else if start < 7 {
        *counts.entry("empty logs copied").or_default() += 1;
        empty_start(&mut rng)
    } else if start < 9 {
        let (a, b, c) = three_peers();
        vec![a, b, c]
    } else {
        *counts
            .entry("copies under a new id with guests")
            .or_default() += 1;
        copy_with_guests(&mut rng)
    };
    let mut reviews = vec![None, None, None];
    let mut shown_list = Vec::new();
    for n in 0..60 {
        step(
            &mut rng,
            &mut peers,
            &mut reviews,
            &mut shown_list,
            between,
            counts,
            n,
        );
    }

    let [a, b, c] = &mut peers[..] else {
        unreachable!("three peers");
    };
    sync_all(&mut [a, b, c]);
    assert_converged(&[a, b, c]);
    let bad = if rng.chance(50) {
        forged(&mut rng, a.log(), 0)
    } else {
        Vec::new()
    };
    if !bad.is_empty() {
        *counts.entry("forged entries").or_default() += bad.len();
        for p in [&mut *a, &mut *b, &mut *c] {
            let mut f = bad.clone();
            rng.shuffle(&mut f);
            p.receive(&f);
            p.receive(&f);
        }
        sync_all(&mut [a, b, c]);
        let refused: Vec<Vec<Key>> = [&*a, &*b, &*c]
            .iter()
            .map(|p| {
                let mut r = p.refused().to_vec();
                r.sort();
                r
            })
            .collect();
        assert!(refused.iter().all(|r| *r == refused[0]), "{refused:?}");
        assert!(
            refused[0]
                .iter()
                .all(|k| refused[0].iter().filter(|x| *x == k).count() == 1),
            "each refusal reported once"
        );
    }
    let want = a.snapshot();
    assert_eq!(b.snapshot(), want);
    assert_eq!(c.snapshot(), want);
    for p in [&*a, &*b] {
        let n = c.log().len();
        assert_eq!(
            c.receive(&p.entries()).exposed,
            0,
            "a second exchange adds nothing"
        );
        assert_eq!(c.log().len(), n);
    }

    let mut fresh = Peer::new("D");
    let mut all = a.entries();
    all.extend(bad);
    rng.shuffle(&mut all);
    for chunk in all.chunks(1 + rng.below(7)) {
        fresh.receive(chunk);
    }
    assert_eq!(
        fresh.snapshot(),
        want,
        "a peer receiving everything in another order"
    );

    let log = a.log();
    let full = log.full_cut();
    for s in &shown_list {
        if log.effective(&s.branch, &full).contains(&s.key) {
            assert_eq!(
                a.state(&s.branch).data.get(&s.data).map(|d| &d.fields),
                Some(&s.fields),
                "{} shows its source as its writer saw it when writing {:?}",
                s.data,
                s.key
            );
            *counts.entry("pins and copies checked").or_default() += 1;
        }
    }
    let keys: Vec<Key> = a.entries().into_iter().map(|e| e.key).collect();
    for _ in 0..5 {
        let row = log.row_cut(&keys[rng.below(keys.len())]);
        for e in log.entries().filter(|e| row.contains(&e.key)) {
            for (hs, &hp) in &log.history(&e.key).0 {
                assert!(
                    row.0.get(hs).is_some_and(|&rp| hp <= rp),
                    "a history row holds what its entries had seen"
                );
            }
        }
    }
    one_root(a, counts);
    count(log, counts);
}

/// Every branch shows one library and one branch list, which names every branch a session was
/// opened on.
fn one_root(p: &Peer, counts: &mut Counts) {
    let list = p.branch_list();
    let mut on = std::collections::BTreeSet::new();
    for e in p.log().entries() {
        if let Payload::NewSession { branch, .. } = &e.payload {
            if branch != MAIN {
                on.insert(branch.clone());
            }
        }
    }
    for b in p.shown_branches() {
        let state = p.state(&b);
        for (purpose, module) in [
            ("material library", "materials"),
            ("branch list", "branches"),
        ] {
            let n = state
                .data
                .values()
                .filter(|d| d.purpose.as_deref() == Some(purpose) || d.module == module)
                .count();
            assert!(n <= 1, "{n} data serving {purpose} on {b}");
        }
        for doc in state.documents.keys() {
            let setups: Vec<&String> = state
                .data
                .iter()
                .filter(|(_, d)| {
                    d.purpose.as_deref() == Some("render setup") && d.owner.as_ref() == Some(doc)
                })
                .map(|(id, _)| id)
                .collect();
            assert!(setups.len() <= 1, "{setups:?} serve {doc} on {b}");
            if !setups.is_empty() {
                assert_eq!(setups, vec![&p.render_setup(doc)], "{doc} on {b}");
                *counts.entry("render setups checked").or_default() += 1;
            }
        }
        if !on.is_empty() {
            let named: std::collections::BTreeSet<String> =
                state.data[&list].fields.keys().cloned().collect();
            assert!(on.is_subset(&named), "{on:?} not all in {named:?} on {b}");
        }
    }
    if !on.is_empty() {
        *counts.entry("branches checked in the list").or_default() += 1;
    }
    let roots = p
        .log()
        .entries()
        .filter(|e| matches!(e.payload, Payload::NewSession { root: Some(_), .. }))
        .count();
    if roots > 1 {
        *counts.entry("roots recorded apart").or_default() += 1;
    }
}

fn run_seeds(default: u64, between: bool) {
    let seeds: Vec<u64> = match std::env::var("HISTORY_SEED") {
        Ok(s) => vec![s.parse().expect("HISTORY_SEED is a number")],
        Err(_) => {
            let n =
                std::env::var("HISTORY_SEEDS").map_or(default, |s| s.parse().expect("a number"));
            (0..n).collect()
        }
    };
    let mut totals = Counts::new();
    let mut seeds_with = Counts::new();
    let mut checked = Checks::new(0);
    for &seed in &seeds {
        let mut counts = Counts::new();
        let mut checks = between.then(|| Checks::new(seed));
        run(seed, &mut counts, &mut checks);
        if let Some(c) = checks {
            checked.states += c.states;
            checked.actions += c.actions;
            checked.stale += c.stale;
            checked.under_old_writes += c.under_old_writes;
            checked.on_gone_data += c.on_gone_data;
            checked.hidden_by_undone_imports += c.hidden_by_undone_imports;
        }
        for (k, v) in counts {
            *totals.entry(k).or_default() += v;
            *seeds_with.entry(k).or_default() += usize::from(v > 0);
        }
    }
    println!("{} seeds:", seeds.len());
    if between {
        println!(
            "  between packets: {} peer states, {} actions, {} stale choices, {} writes under \
             old writes, {} writes to data gone at the end, {} taken entries an undone import \
             hides",
            checked.states,
            checked.actions,
            checked.stale,
            checked.under_old_writes,
            checked.on_gone_data,
            checked.hidden_by_undone_imports
        );
    }
    for (k, v) in &totals {
        println!("  {k}: {v} in {} seeds", seeds_with[k]);
    }
    if seeds.len() >= 100 {
        let floors = [
            ("imports", 90),
            ("imports taking a nested import", 30),
            ("routes of one session disagreeing (1.3A)", 30),
            ("choices", 40),
            ("choices made apart", 10),
            ("old entries", 30),
            ("old entries waiting for their session", 10),
            ("user state entries", 60),
            ("pins and copies checked", 60),
            ("empty logs copied", 20),
            ("forged entries", 30),
            ("roots recorded apart", 20),
            ("branches checked in the list", 60),
            ("render setups checked", 30),
            ("copies under a new id with guests", 8),
        ];
        for (k, percent) in floors {
            let got = seeds_with.get(k).copied().unwrap_or(0) * 100 / seeds.len();
            assert!(
                got >= percent,
                "{k} drawn in {got} % of the seeds, below {percent} %"
            );
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn random_histories_converge_in_every_delivery_order() {
    run_seeds(200, false);
}

/// After every packet of the random deliveries, every action of the receiving peer converges
/// and loses nothing once the rest arrives.
#[wasm_bindgen_test(unsupported = test)]
fn every_action_between_packets_converges_and_loses_nothing() {
    crate::prototype::mirror::check_every(16);
    run_seeds(60, true);
}

/// The same on 1000 seeds, run by `cargo make verify-all`.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "slow, run by verify-all"]
fn random_histories_converge_on_a_thousand_seeds() {
    run_seeds(1000, false);
}
