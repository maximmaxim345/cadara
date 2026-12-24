//! Entries a faulty or hostile writer can send: no received input makes a peer panic, and two
//! peers receiving the same entries in different orders end the same (spec section 3,
//! example 35).

use crate::prototype::entry::Key;
use crate::prototype::{send, sync_all, Entry, Op, Payload, Peer, Value, MAIN};
use crate::support::{three_peers, Rng, DEPTH, E1, PART};
use std::collections::BTreeSet;
use wasm_bindgen_test::wasm_bindgen_test;

const BRANCHES: [&str; 3] = [MAIN, "detail", "nowhere"];

/// Keys a hostile list can name: held ones, keys inside the clock gaps of held sessions, keys of
/// sessions no one started and keys above every clock.
fn pool(peer: &Peer) -> Vec<Key> {
    let held: Vec<Key> = peer.entries().into_iter().map(|e| e.key).collect();
    let top = held.iter().map(|k| k.clock).max().unwrap_or(0);
    let sessions: BTreeSet<String> = held.iter().map(|k| k.session.clone()).collect();
    let mut out = held.clone();
    for s in &sessions {
        for clock in 0..=top {
            let k = Key::new(clock, s);
            if !held.contains(&k) {
                out.push(k);
            }
        }
    }
    out.extend([
        Key::new(1, "Z"),
        Key::new(top + 10, "A"),
        Key::new(top + 30, "Z"),
    ]);
    out
}

fn keys(rng: &mut Rng, pool: &[Key]) -> Vec<Key> {
    (0..rng.below(4))
        .map(|_| pool[rng.below(pool.len())].clone())
        .collect()
}

fn branch(rng: &mut Rng) -> String {
    BRANCHES[rng.below(BRANCHES.len())].to_string()
}

fn payload(rng: &mut Rng, pool: &[Key]) -> Payload {
    let set = Op::Set {
        data: E1.into(),
        field: DEPTH.into(),
        value: Value::Num(99),
    };
    match rng.below(13) {
        0 | 1 => Payload::Merge {
            from: branch(rng),
            into: branch(rng),
            taken: (!rng.chance(20)).then(|| keys(rng, pool)),
        },
        2 => Payload::Changes(vec![Op::Pin {
            pin: "pin".into(),
            source: E1.into(),
            branch: branch(rng),
            taken: keys(rng, pool),
        }]),
        3 => Payload::Changes(vec![Op::Duplicate {
            source: [PART, "nothing"][rng.below(2)].into(),
            branch: branch(rng),
            taken: keys(rng, pool),
            doc: "Copy".into(),
            path: "/Copy".into(),
            map: match rng.below(3) {
                0 => vec![(E1.into(), "e1@Copy".into())],
                1 => vec![("P/Part/render setup".into(), "e1@Copy".into())],
                _ => Vec::new(),
            },
        }]),
        4 => Payload::Changes(vec![Op::Resolve {
            data: E1.into(),
            field: DEPTH.into(),
            settles: keys(rng, pool),
            value: Value::Num(98),
        }]),
        5 => Payload::Changes(vec![set]),
        6 => Payload::Undo,
        7 => Payload::Redo,
        8 => Payload::NewSession {
            user: "H".into(),
            branch: branch(rng),
            root: [None, Some("P".into()), Some("Q".into())][rng.below(3)].clone(),
        },
        9 => Payload::UserState(vec![set]),
        10 => Payload::Changes(vec![[
            Op::DeleteData(E1.into()),
            Op::DeleteDocument(PART.into()),
        ][rng.below(2)]
        .clone()]),
        11 => Payload::Changes(vec![Op::EnsureData {
            id: [E1, "P/project/branch list", "P/Part/render setup"][rng.below(3)].into(),
            module: ["branches", "render", "modeling"][rng.below(3)].into(),
            owner: [None, Some(PART.to_string())][rng.below(2)].clone(),
            purpose: ["branch list", "render setup"][rng.below(2)].into(),
        }]),
        _ => Payload::Changes(vec![Op::Set {
            data: E1.into(),
            field: DEPTH.into(),
            value: Value::Expr(DEPTH.into()),
        }]),
    }
}

/// `n` hostile entries, each at its own key: in sessions of their own, in held sessions at
/// clocks they do not hold, or in a session's gap.
fn hostile(rng: &mut Rng, peer: &Peer, n: usize) -> Vec<Entry> {
    let pool = pool(peer);
    let mut used: BTreeSet<Key> = pool.iter().take(peer.log().len()).cloned().collect();
    let mut out = Vec::new();
    while out.len() < n {
        let mut key = if rng.chance(50) {
            pool[rng.below(pool.len())].clone()
        } else {
            Key::new(rng.below(40) as u64, &format!("H{}", rng.below(4)))
        };
        let seen = (!rng.chance(15)).then(|| {
            let mut seen = keys(rng, &pool);
            seen.sort();
            seen.dedup();
            seen
        });
        // Most entries hold the clock their `seen` asks for, so the rules behind it are reached,
        // and some one that would use up the clocks of the project.
        if let Some(seen) = seen.as_ref().filter(|_| rng.chance(70)) {
            key.clock = seen.iter().map(|k| k.clock + 1).max().unwrap_or(0);
        } else if rng.chance(20) {
            key.clock = [1 << 32, (1 << 32) + 1, (1 << 53) - 1, 1 << 53, u64::MAX][rng.below(5)];
        }
        if !used.insert(key.clone()) {
            continue;
        }
        out.push(Entry {
            scope: [None, Some(E1.to_string())][rng.below(2)].clone(),
            seen,
            payload: payload(rng, &pool),
            key,
        });
    }
    out
}

/// Everything a peer derives, for every branch and history row, which must not panic.
fn read_all(p: &Peer) {
    for b in p.log().branches() {
        p.state(&b);
        p.items(&b);
    }
    for e in p.entries() {
        let row = p.log().row_cut(&e.key);
        for b in p.log().branches() {
            p.state_at(&b, &row);
        }
        p.log().history(&e.key);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn hostile_entries_never_panic_and_end_the_same_in_every_order() {
    for seed in 0..60 {
        crate::prototype::mirror::reset();
        let mut rng = Rng::new(seed);
        let (mut a, mut b, mut c) = three_peers();
        a.fork("detail");
        let k = a.set_num(E1, DEPTH, 8);
        b.tick_to(k.clock + 4);
        send(&b, &mut a);
        a.set_num(E1, DEPTH, 9);
        b.set_num(E1, "width", 3);
        sync_all(&mut [&mut a, &mut b, &mut c]);
        let bad = hostile(&mut rng, &c, 40);
        let mut ends = Vec::new();
        for _ in 0..3 {
            let mut p = c.clone();
            let mut order = bad.clone();
            rng.shuffle(&mut order);
            for chunk in order.chunks(1 + rng.below(5)) {
                p.receive(chunk);
                read_all(&p);
            }
            let mut refused = p.refused().to_vec();
            refused.sort();
            // Logs with hostile entries skip the mirror's checks, so the real ends are compared
            // here.
            let reg = crate::prototype::mirror::reg();
            let real: Vec<_> = p
                .log()
                .branches()
                .iter()
                .map(|b| {
                    let view = p
                        .real
                        .0
                        .create_view_at(&reg, crate::prototype::mirror::branch(b), u64::MAX)
                        .unwrap();
                    crate::prototype::mirror::shown_by_real(&view)
                })
                .collect();
            let mut real_refused = p.real.0.refused().to_vec();
            real_refused.sort();
            ends.push((
                (p.snapshot(), refused, p.conflicts(), p.waiting()),
                (real, real_refused, p.real.0.waiting().count()),
            ));
        }
        assert!(ends.iter().all(|e| *e == ends[0]), "seed {seed}");
    }
}
