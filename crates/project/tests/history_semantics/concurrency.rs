//! What counts as seen, and receiving entries: spec sections 2 and 3, examples 1 to
//! 6, 28 and 35.

use crate::prototype::review::Item;
use crate::prototype::{send, sync_all, Entry, Key, Op, Payload, Peer, Value, MAIN};
use crate::support::{
    assert_converged, depth_on_main, packetings, permutations, pick, three_peers, DEPTH, E1, PART,
};
use wasm_bindgen_test::wasm_bindgen_test;

fn item(writes: &[(&Key, i64)], current: i64) -> Item {
    Item {
        branch: MAIN.to_string(),
        data: E1.to_string(),
        field: DEPTH.to_string(),
        keys: writes.iter().map(|(k, _)| (*k).clone()).collect(),
        alternatives: writes
            .iter()
            .map(|(k, v)| ((*k).clone(), Value::Num(*v)))
            .collect(),
        current: Some(Value::Num(current)),
    }
}

fn pick_both(a: &Peer, b: &Peer, ka: &Key, kb: &Key) -> Vec<Entry> {
    vec![a.entry(ka), b.entry(kb)]
}

#[wasm_bindgen_test(unsupported = test)]
fn an_edit_made_after_seeing_another_wins_without_review_in_every_order() {
    let (mut a, mut b, mut c0) = three_peers();
    a.tick_to(10);
    send(&a, &mut b);
    send(&a, &mut c0);
    let k8 = a.set_num(E1, DEPTH, 8);
    b.receive(&pick(&a, std::slice::from_ref(&k8)));
    let k12 = b.set_num(E1, DEPTH, 12);
    assert_eq!(
        (k8.clone(), k12.clone()),
        (Key::new(10, "A"), Key::new(11, "B"))
    );

    for order in permutations(&pick_both(&a, &b, &k8, &k12)) {
        let mut c = c0.clone();
        for e in &order {
            c.receive(std::slice::from_ref(e));
        }
        assert_eq!(depth_on_main(&c), Some(12));
        assert!(c.items(MAIN).is_empty());
    }

    let mut c = c0;
    c.receive(&[b.entry(&k12)]);
    assert_eq!(c.held(), 1, "B's edit waits for the edit it saw");
    assert_eq!(depth_on_main(&c), Some(5));
    c.receive(&[a.entry(&k8)]);
    assert_eq!(depth_on_main(&c), Some(12));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn edits_made_without_seeing_each_other_take_the_higher_key_and_list_both() {
    let (mut a, mut b, mut c0) = three_peers();
    a.tick_to(10);
    b.tick_to(14);
    send(&a, &mut c0);
    send(&b, &mut c0);
    let k8 = a.set_num(E1, DEPTH, 8);
    let k12 = b.set_num(E1, DEPTH, 12);

    for order in permutations(&pick_both(&a, &b, &k8, &k12)) {
        let mut c = c0.clone();
        for e in &order {
            c.receive(std::slice::from_ref(e));
        }
        assert_eq!(depth_on_main(&c), Some(12));
        assert_eq!(c.items(MAIN), vec![item(&[(&k8, 8), (&k12, 12)], 12)]);
    }

    let mut c = c0;
    c.receive(&[b.entry(&k12)]);
    assert_eq!(c.held(), 0, "B's edit needs nothing of A");
    assert_eq!(depth_on_main(&c), Some(12));
    assert!(c.items(MAIN).is_empty());
    c.receive(&[a.entry(&k8)]);
    assert_eq!(c.items(MAIN), vec![item(&[(&k8, 8), (&k12, 12)], 12)]);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn swapped_keys_give_the_other_value_with_the_same_review() {
    let (mut a, mut b, mut c) = three_peers();
    a.tick_to(14);
    let k8 = a.set_num(E1, DEPTH, 8);
    b.tick_to(10);
    let k12 = b.set_num(E1, DEPTH, 12);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let s = assert_converged(&[&a, &b, &c]);
    assert_eq!(s.states[MAIN].number(E1, DEPTH), Some(8));
    assert_eq!(c.items(MAIN), vec![item(&[(&k12, 12), (&k8, 8)], 8)]);
}

#[wasm_bindgen_test(unsupported = test)]
fn equal_clocks_compare_by_session() {
    let (mut a, mut b, mut c) = three_peers();
    a.tick_to(10);
    b.tick_to(10);
    let k8 = a.set_num(E1, DEPTH, 8);
    let k12 = b.set_num(E1, DEPTH, 12);
    assert_eq!(k8.clock, k12.clock);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert_eq!(depth_on_main(&c), Some(12));
    assert_eq!(c.items(MAIN).len(), 1);
}

/// A's two edits and B's two, B's first made after seeing A's.
fn chained_work() -> (Peer, Peer, Peer, Vec<Entry>) {
    let (mut a, mut b, c) = three_peers();
    let a6 = a.set_num(E1, DEPTH, 6);
    let a8 = a.set_num(E1, DEPTH, 8);
    b.receive(&pick(&a, &[a6.clone(), a8.clone()]));
    let b12 = b.set_num(E1, DEPTH, 12);
    let b_width = b.set_num(E1, "width", 3);
    let all = pick(&a, &[a6, a8])
        .into_iter()
        .chain(pick(&b, &[b12, b_width]))
        .collect();
    (a, b, c, all)
}

#[wasm_bindgen_test(unsupported = test)]
fn packet_boundaries_and_their_order_do_not_change_the_result() {
    let (mut a, mut b, c0, all) = chained_work();
    let mut c = c0.clone();
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let want = assert_converged(&[&a, &b, &c]);
    assert_eq!(want.states[MAIN].number(E1, DEPTH), Some(12));

    for packets in packetings(&all) {
        for reversed in [false, true] {
            let mut c = c0.clone();
            let mut order = packets.clone();
            if reversed {
                order.reverse();
            }
            for p in &order {
                let got = c.receive(p);
                assert_eq!(got.refused, 0);
            }
            assert_eq!(c.snapshot(), want);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn duplicated_and_dropped_packets_converge_and_receiving_writes_nothing() {
    let (mut a, mut b, c0, all) = chained_work();
    let mut c = c0.clone();
    let before = c.log().len();

    c.receive(&all[2..]);
    c.receive(&all[2..]);
    let got = c.receive(&all[3..]);
    assert_eq!(got.duplicates, 1);
    assert_eq!(c.held(), 2, "B's entries wait for A's, which were dropped");
    c.receive(&all[..1]);
    assert_eq!(c.held(), 2);

    let reconnect = send(&a, &mut c);
    assert_eq!(reconnect.exposed, 3);
    assert_eq!(
        c.log().len(),
        before + all.len(),
        "receiving wrote no entry"
    );

    sync_all(&mut [&mut a, &mut b, &mut c]);
    let n = c.log().len();
    for p in [&a, &b] {
        assert_eq!(send(p, &mut c).exposed, 0, "a second exchange adds nothing");
    }
    assert_eq!(c.log().len(), n);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn other_content_at_a_known_key_is_refused() {
    let (mut a, _, mut c) = three_peers();
    let k8 = a.set_num(E1, DEPTH, 8);
    let mut forged = a.entry(&k8);
    forged.payload = Payload::Changes(vec![Op::Set {
        data: E1.to_string(),
        field: DEPTH.to_string(),
        value: Value::Num(9),
    }]);
    c.receive(&[a.entry(&k8)]);
    let got = c.receive(&[forged.clone()]);
    assert_eq!(got.refused, 1);
    assert_eq!(depth_on_main(&c), Some(8));

    let (mut a, _, mut c) = three_peers();
    let k8 = a.set_num(E1, DEPTH, 8);
    let got = c.receive(&[forged, a.entry(&k8)]);
    assert_eq!(
        (got.exposed, got.refused),
        (1, 1),
        "the first content held stays"
    );
}

fn set_depth(key: Key, seen: Vec<Key>, n: i64) -> Entry {
    Entry {
        key,
        scope: Some(E1.to_string()),
        seen: Some(seen),
        payload: Payload::Changes(vec![Op::Set {
            data: E1.to_string(),
            field: DEPTH.to_string(),
            value: Value::Num(n),
        }]),
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn an_entry_with_a_clock_not_above_its_history_is_refused_alone() {
    let (mut a, mut b, mut c) = three_peers();
    a.tick_to(10);
    send(&a, &mut c);
    let k8 = a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    let bad = set_depth(Key::new(9, "B"), vec![k8.clone()], 12);
    let after = set_depth(Key::new(10, "B"), vec![bad.key.clone()], 13);
    for order in [
        vec![bad.clone(), after.clone()],
        vec![after.clone(), bad.clone()],
    ] {
        let mut c2 = c.clone();
        c2.receive(&[a.entry(&k8)]);
        let got = c2.receive(&order);
        assert_eq!(got.refused, 1);
        assert_eq!(c2.refused(), &[bad.key.clone()][..], "reported");
        assert_eq!(
            depth_on_main(&c2),
            Some(8),
            "an edit made after 8 mm cannot sort below it"
        );
        assert!(c2.items(MAIN).is_empty());
        assert_eq!(c2.held(), 1, "what names the refused entry waits aside");
    }
    let self_named = set_depth(Key::new(20, "B"), vec![Key::new(20, "B")], 14);
    assert_eq!(c.receive(&[self_named]).refused, 1);
}

#[wasm_bindgen_test(unsupported = test)]
fn entries_naming_each_other_are_refused_on_every_peer() {
    let (_, mut b, mut c) = three_peers();
    let x = set_depth(Key::new(50, "X"), vec![Key::new(51, "Y")], 8);
    let y = set_depth(Key::new(51, "Y"), vec![Key::new(50, "X")], 12);
    b.receive(&[x.clone(), y.clone()]);
    c.receive(&[y, x.clone()]);
    for p in [&b, &c] {
        assert_eq!(p.refused(), &[x.key.clone()][..]);
        assert_eq!(p.held(), 1);
        assert_eq!(depth_on_main(p), Some(5));
    }
    assert_eq!(b.snapshot(), c.snapshot());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_taken_outside_the_writers_history_is_refused() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork("detail");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let k8 = a.set_num(E1, DEPTH, 8);
    // B has not received 8 mm, so no merge, pin or copy of B can have taken it.
    let forged = |clock: u64, payload: Payload| Entry {
        key: Key::new(clock, "B"),
        scope: None,
        seen: Some(b.heads()),
        payload,
    };
    let merge = forged(
        b.clock(),
        Payload::Merge {
            from: "detail".into(),
            into: MAIN.into(),
            taken: Some(vec![k8.clone()]),
        },
    );
    let pin = forged(
        b.clock(),
        Payload::Changes(vec![Op::Pin {
            pin: "pin".into(),
            source: E1.into(),
            branch: "detail".into(),
            taken: vec![k8.clone()],
        }]),
    );
    let copy = forged(
        b.clock(),
        Payload::Changes(vec![Op::Duplicate {
            source: PART.into(),
            branch: "detail".into(),
            taken: vec![k8.clone()],
            doc: "Copy".into(),
            path: "/Copy".into(),
            map: [(E1.to_string(), "e1@Copy".to_string())].into(),
        }]),
    );
    for bad in [merge, pin, copy] {
        for with_k8 in [false, true] {
            let mut c2 = c.clone();
            if with_k8 {
                c2.receive(&[a.entry(&k8)]);
            }
            let got = c2.receive(std::slice::from_ref(&bad));
            assert_eq!(got.refused, 1, "{bad:?}");
            assert_eq!(c2.refused(), &[bad.key.clone()][..]);
            assert_eq!(depth_on_main(&c2), Some(5));
            assert_eq!(c2.state(MAIN).documents.len(), 1);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_refused_entry_is_kept_reported_once_and_not_sent_again() {
    let (mut a, _, mut c) = three_peers();
    a.tick_to(10);
    let k8 = a.set_num(E1, DEPTH, 8);
    send(&a, &mut c);
    let bad = set_depth(Key::new(k8.clock + 2, "W"), vec![k8.clone()], 12);
    for _ in 0..3 {
        c.receive(std::slice::from_ref(&bad));
    }
    assert_eq!(c.refused(), &[bad.key.clone()][..], "reported once");
    let other = set_depth(bad.key.clone(), vec![], 14);
    assert_eq!(
        c.receive(&[other]).refused,
        1,
        "a refused key is held: other content at it is refused too"
    );
    let at_k8 = set_depth(k8.clone(), vec![], 99);
    c.receive(std::slice::from_ref(&at_k8));
    c.receive(&[at_k8]);
    assert_eq!(
        c.refused(),
        &[bad.key.clone(), k8.clone()][..],
        "each refused key is reported once"
    );
    assert_eq!(depth_on_main(&c), Some(8));

    // A faulty writer exposes its bad entry and keeps writing on top of it.
    let mut w = a.copy_project("W");
    w.write_unchecked(bad.clone());
    let later = w.set_num(E1, DEPTH, 13);
    let mut d = Peer::new("D");
    sync_all(&mut [&mut w, &mut a, &mut d]);
    for p in [&a, &d] {
        assert_eq!(p.refused(), &[bad.key.clone()][..]);
        assert!(
            p.waiting().contains(&later),
            "W's later work waits, reported"
        );
        assert_eq!(depth_on_main(p), Some(8));
        assert!(w.missing_in(p).is_empty(), "nothing is offered again");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_branch_stored_on_disk_is_not_seen_until_merged() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork("tall");
    let k8 = a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    let k12 = b.set_num(E1, DEPTH, 12);
    assert!(b.log().history(&k12).contains(&k8), "B holds A's edit");
    b.merge("tall");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert_eq!(depth_on_main(&c), Some(12));
    assert_eq!(c.items(MAIN), vec![item(&[(&k8, 8), (&k12, 12)], 12)]);

    let (mut a, mut b, mut c) = three_peers();
    a.fork("tall");
    a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    b.merge("tall");
    b.set_num(E1, DEPTH, 12);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(depth_on_main(&c), Some(12));
    assert!(
        c.items(MAIN).is_empty(),
        "an edit after taking 8 into Main used it"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_taken_naming_a_key_in_a_gap_of_a_session_is_refused_in_either_order() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork("detail");
    let k8 = a.set_num(E1, DEPTH, 8);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    b.tick_to(k8.clock + 5);
    send(&b, &mut a);
    let k9 = a.set_num(E1, DEPTH, 9);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let gap = Key::new(k8.clock + 1, &k8.session);
    assert!(!c.log().contains(&gap));
    assert!(
        c.log().closure(std::slice::from_ref(&k9)).contains(&gap),
        "a position per session covers the gap"
    );
    let forged = |clock: u64, payload: Payload| Entry {
        key: Key::new(clock, "B"),
        scope: None,
        seen: Some(b.heads()),
        payload,
    };
    let taken = vec![gap.clone()];
    let bad = [
        forged(
            b.clock(),
            Payload::Merge {
                from: "detail".into(),
                into: MAIN.into(),
                taken: Some(taken.clone()),
            },
        ),
        forged(
            b.clock(),
            Payload::Changes(vec![Op::Pin {
                pin: "pin".into(),
                source: E1.into(),
                branch: "detail".into(),
                taken: taken.clone(),
            }]),
        ),
        forged(
            b.clock(),
            Payload::Changes(vec![Op::Duplicate {
                source: PART.into(),
                branch: "detail".into(),
                taken,
                doc: "Copy".into(),
                path: "/Copy".into(),
                map: vec![(E1.into(), "e1@Copy".into())],
            }]),
        ),
    ];
    // An entry a faulty writer puts into the gap later, naming 8 mm.
    let filler = set_depth(gap, vec![k8], 99);
    for bad in &bad {
        for filler_first in [false, true] {
            let mut c2 = c.clone();
            if filler_first {
                c2.receive(std::slice::from_ref(&filler));
            }
            let got = c2.receive(std::slice::from_ref(bad));
            assert_eq!(got.refused, 1, "{bad:?}");
            c2.receive(std::slice::from_ref(&filler));
            assert_eq!(c2.refused(), std::slice::from_ref(&bad.key));
            assert_eq!(depth_on_main(&c2), Some(5));
            assert_eq!(c2.state(MAIN).documents.len(), 1);
            c2.snapshot();
        }
    }
}
