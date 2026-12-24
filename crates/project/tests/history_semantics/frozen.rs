//! Frozen history, Undo inside a merge and routes: spec sections 4, 5 and 7, examples 7 to
//! 17 and 33.

use crate::prototype::{send, sync_all, Entry, Key, Op, Payload, Peer, MAIN};
use crate::support::{assert_converged, depth, depth_on_main, three_peers, DEPTH, E1};
use wasm_bindgen_test::wasm_bindgen_test;

const DETAIL: &str = "detail";
const REVIEW: &str = "review";
const WIDTH: &str = "width";
const OTHER: &str = "other";
const X: &str = "x";

/// A on Detail, forked from Main, every peer holding the fork.
fn with_detail() -> (Peer, Peer, Peer) {
    let (mut a, mut b, mut c) = three_peers();
    a.fork(DETAIL);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    (a, b, c)
}

fn width(peer: &Peer, branch: &str) -> Option<i64> {
    peer.num(branch, E1, WIDTH)
}

#[wasm_bindgen_test(unsupported = test)]
fn a_late_lower_key_stays_out_of_an_accepted_merge_a_fork_and_a_pin() {
    let (mut a, mut b, mut c) = with_detail();
    c.switch(DETAIL);
    c.open_session();
    c.tick_to(12);
    let late = c.set_num(E1, WIDTH, 30);

    a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    b.tick_to(20);
    let merge = b.merge(DETAIL);
    assert!(late.clock < merge.clock);
    b.pin("pin", E1, DETAIL);
    b.fork("variant");
    b.switch(MAIN);
    assert_eq!(depth_on_main(&b), Some(8));

    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert_eq!(width(&b, DETAIL), Some(30));
    assert_eq!(
        width(&b, MAIN),
        None,
        "the accepted merge did not take C's edit"
    );
    assert_eq!(width(&b, "variant"), None);
    assert_eq!(b.num(MAIN, "pin", WIDTH), None);
    assert_eq!(b.num(MAIN, "pin", DEPTH), Some(8));
    let unmerged: Vec<_> = b
        .log()
        .effective(DETAIL, &b.log().full_cut())
        .iter()
        .filter(|k| !b.log().effective(MAIN, &b.log().full_cut()).contains(k))
        .filter(|k| !matches!(b.entry(k).payload, Payload::UserState(_)))
        .cloned()
        .collect();
    assert_eq!(unmerged, vec![late], "C's edit shows as not yet merged");

    b.merge(DETAIL);
    assert_eq!(
        width(&b, MAIN),
        Some(30),
        "the next accepted merge takes it"
    );
    assert_eq!(
        b.num(MAIN, "pin", WIDTH),
        None,
        "a pin waits for its own update"
    );
    b.pin("pin", E1, DETAIL);
    assert_eq!(b.num(MAIN, "pin", WIDTH), Some(30));
    assert_eq!(width(&b, "variant"), None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_source_undo_after_a_merge_changes_the_source_alone_until_taken() {
    let (mut a, mut b, mut c) = with_detail();
    a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    b.merge(DETAIL);
    b.pin("pin", E1, DETAIL);
    a.undo(Some(E1));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(depth(&c, DETAIL), Some(5));
    assert_eq!(depth_on_main(&c), Some(8), "Main keeps what it took");
    assert_eq!(c.num(MAIN, "pin", DEPTH), Some(8));

    b.merge(DETAIL);
    assert_eq!(
        depth_on_main(&b),
        Some(5),
        "taking the source again takes its Undo"
    );
    b.undo(None);
    assert_eq!(
        depth_on_main(&b),
        Some(8),
        "undoing the update restores the previous import"
    );
    assert_eq!(b.num(MAIN, "pin", DEPTH), Some(8));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn undoing_a_merge_removes_the_import_and_redo_restores_its_inputs() {
    let (mut a, mut b, mut c) = with_detail();
    a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    b.merge(DETAIL);
    b.undo(None);
    assert_eq!(depth_on_main(&b), Some(5));
    a.set_num(E1, DEPTH, 9);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    b.redo(None);
    assert_eq!(
        depth_on_main(&b),
        Some(8),
        "Redo takes the reviewed 8, not the later 9"
    );
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn accepting_an_old_review_takes_only_the_reviewed_inputs() {
    let (mut a, mut b, mut c) = with_detail();
    a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    let review = b.review(DETAIL);
    a.set_num(E1, DEPTH, 9);
    send(&a, &mut b);
    b.accept(&review);
    assert_eq!(depth_on_main(&b), Some(8));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert_eq!(depth(&c, DETAIL), Some(9));
}

/// Detail sets 8 mm, C imports Detail into Review, B imports Review into Main.
fn nested() -> (Peer, Peer, Peer) {
    let (mut a, mut b, mut c) = with_detail();
    a.set_num(E1, DEPTH, 8);
    send(&a, &mut c);
    c.fork(REVIEW);
    c.merge(DETAIL);
    send(&c, &mut b);
    b.merge(REVIEW);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    (a, b, c)
}

#[wasm_bindgen_test(unsupported = test)]
fn a_nested_merge_undone_on_its_branch_reaches_main_on_refresh() {
    let (mut a, mut b, mut c) = nested();
    assert_eq!(depth_on_main(&b), Some(8));
    c.undo(None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(depth(&b, REVIEW), Some(5));
    assert_eq!(
        depth_on_main(&b),
        Some(8),
        "Main keeps what it took from Review"
    );

    b.merge(REVIEW);
    assert_eq!(depth_on_main(&b), Some(5), "Review was the only route");
    b.undo(None);
    assert_eq!(depth_on_main(&b), Some(8));
    b.redo(None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert_eq!(depth_on_main(&c), Some(5));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_direct_import_survives_withdrawing_a_nested_route() {
    let (mut a, mut b, mut c) = nested();
    b.merge(DETAIL);
    c.undo(None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    b.merge(REVIEW);
    assert_eq!(depth_on_main(&b), Some(8), "Main also took Detail itself");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn one_edit_taken_twice_follows_the_furthest_position_of_its_session() {
    let (mut a, mut b, mut c) = nested();
    b.merge(DETAIL);
    assert_eq!(depth_on_main(&b), Some(8));
    a.undo(Some(E1));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(depth(&b, DETAIL), Some(5));
    assert_eq!(depth_on_main(&b), Some(8));

    b.merge(DETAIL);
    assert_eq!(
        depth_on_main(&b),
        Some(5),
        "the imported Undo counts though Review carries 8"
    );
    assert_eq!(depth(&b, REVIEW), Some(8));
    b.undo(None);
    assert_eq!(depth_on_main(&b), Some(8));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn an_additive_edit_taken_by_two_routes_applies_once() {
    let (mut a, mut b, mut c) = with_detail();
    a.add(E1, "count", 3);
    send(&a, &mut b);
    send(&a, &mut c);
    b.merge(DETAIL);
    c.fork(REVIEW);
    c.merge(DETAIL);
    send(&c, &mut b);
    b.merge(REVIEW);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(b.num(MAIN, E1, "count"), Some(3));
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_fork_merged_back_cannot_revive_an_undo_on_its_parent() {
    let (mut a, mut b, mut c) = three_peers();
    b.set_num(E1, DEPTH, 8);
    b.add(E1, "count", 1);
    send(&b, &mut a);
    a.fork("tall");
    a.set_num(E1, WIDTH, 2);
    b.undo(Some(E1));
    b.undo(Some(E1));
    send(&a, &mut b);
    b.merge("tall");
    assert_eq!(
        depth_on_main(&b),
        Some(5),
        "the fork's older copy of Main does not bring 8 back"
    );
    assert_eq!(b.num(MAIN, E1, "count"), None);
    assert_eq!(width(&b, MAIN), Some(2));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn concurrent_imports_of_one_source_converge_in_either_order() {
    let (mut a, mut b, mut c) = with_detail();
    a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    b.merge(DETAIL);
    a.undo(Some(E1));
    send(&a, &mut c);
    c.merge(DETAIL);

    for reversed in [false, true] {
        let (mut a2, mut b2, mut c2) = (a.clone(), b.clone(), c.clone());
        if reversed {
            send(&c2, &mut b2);
            send(&b2, &mut c2);
        } else {
            send(&b2, &mut c2);
            send(&c2, &mut b2);
        }
        assert_eq!(
            depth_on_main(&b2),
            Some(5),
            "the furthest import holds the Undo"
        );
        assert_eq!(depth_on_main(&c2), Some(5));
        sync_all(&mut [&mut a2, &mut b2, &mut c2]);
        assert_converged(&[&a2, &b2, &c2]);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn an_import_written_without_the_earlier_one_does_not_replace_it() {
    let (mut a, mut b, mut c) = with_detail();
    let k8 = a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    b.merge(DETAIL);
    c.tick_to(b.clock() + 5);
    let later = c.merge(DETAIL);
    assert!(
        !c.log().contains(&k8),
        "C imported Detail before 8 reached it"
    );
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert!(later > k8);
    assert_eq!(depth_on_main(&c), Some(8), "B's import still counts");
    assert_converged(&[&a, &b, &c]);

    c.merge(DETAIL);
    a.undo(Some(E1));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    c.merge(DETAIL);
    assert_eq!(
        depth_on_main(&c),
        Some(5),
        "a refresh after both covers them"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_late_entry_moves_history_rows_but_not_a_pin() {
    let (mut a, mut b, mut c) = three_peers();
    c.tick_to(12);
    let late = c.set_num(E1, WIDTH, 30);
    b.tick_to(14);
    let row = b.set_num(E1, DEPTH, 8);
    b.pin("pin", E1, MAIN);
    let before = b.state_at(MAIN, &b.log().row_cut(&row));
    assert_eq!(before.number(E1, WIDTH), None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert!(late < row);
    let after = b.state_at(MAIN, &b.log().row_cut(&row));
    assert_eq!(
        after.number(E1, WIDTH),
        Some(30),
        "browsing shows the late earlier entry"
    );
    assert_eq!(
        b.num(MAIN, "pin", WIDTH),
        None,
        "a pin keeps the prefixes it fixed"
    );
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_withdrawn_nested_import_counts_when_it_arrives_by_another_route() {
    let (mut a, mut b, mut c) = nested();
    c.undo(None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(depth(&b, REVIEW), Some(5));
    assert_eq!(depth_on_main(&b), Some(8));
    a.switch(MAIN);
    a.fork(OTHER);
    a.merge(REVIEW);
    assert_eq!(depth(&a, OTHER), Some(5));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    b.merge(OTHER);
    assert_eq!(
        depth_on_main(&b),
        Some(5),
        "Main includes Review's session up to its Undo, through Other (1.3A)"
    );
    b.undo(None);
    assert_eq!(depth_on_main(&b), Some(8));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn redoing_an_import_follows_the_furthest_position_a_later_refresh_took() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork(X);
    a.set_num(E1, DEPTH, 8);
    send(&a, &mut c);
    c.fork(DETAIL);
    c.merge(X);
    assert_eq!(depth(&c, DETAIL), Some(8));
    send(&c, &mut b);
    b.merge(DETAIL);
    assert_eq!(depth_on_main(&b), Some(8));
    b.undo(None);
    c.undo(None);
    assert_eq!(
        depth(&c, DETAIL),
        Some(5),
        "Detail withdrew its import of X"
    );
    sync_all(&mut [&mut a, &mut b, &mut c]);
    c.switch(MAIN);
    c.merge(DETAIL);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    b.redo(None);
    assert_eq!(
        depth_on_main(&b),
        Some(5),
        "B's import is back, and Detail's session counts at the refresh's position"
    );
    c.undo(None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        depth_on_main(&b),
        Some(8),
        "without the refresh, B's import brings back what it took"
    );
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn an_import_from_a_review_opened_before_an_earlier_import_does_not_drop_it() {
    let (mut a, mut b, mut c) = with_detail();
    a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    b.merge(DETAIL);
    let review = c.review(DETAIL);
    send(&b, &mut c);
    let later = c.accept(&review);
    assert!(c.log().history(&later).contains(&b.heads()[0]));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        depth_on_main(&c),
        Some(8),
        "an import only adds: C's older review does not undo B's import"
    );
    assert_converged(&[&a, &b, &c]);
}

/// Entries of a faulty writer W that read `from` at a history holding Detail's session start
/// but not its fork: a child forked from it, a pin and a duplicate.
fn taken_before_the_fork(start: &Key, from: &str) -> Vec<Entry> {
    let at = |clock: u64, session: &str, seen: Vec<Key>, payload: Payload| Entry {
        key: Key::new(clock, session),
        scope: None,
        seen: Some(seen),
        payload,
    };
    let c = start.clock + 1;
    let child = at(
        c,
        "W",
        vec![start.clone()],
        Payload::NewSession {
            user: "W".into(),
            branch: "child".into(),
            root: None,
        },
    );
    let fork = at(
        c + 1,
        "W",
        vec![child.key.clone()],
        Payload::Merge {
            from: from.into(),
            into: "child".into(),
            taken: Some(vec![start.clone()]),
        },
    );
    let pin = at(
        c,
        "X",
        vec![start.clone()],
        Payload::Changes(vec![Op::Pin {
            pin: "pin".into(),
            source: E1.into(),
            branch: from.into(),
            taken: vec![start.clone()],
        }]),
    );
    let copy = at(
        c,
        "Y",
        vec![start.clone()],
        Payload::Changes(vec![Op::Duplicate {
            source: "Part".into(),
            branch: from.into(),
            taken: vec![start.clone()],
            doc: "Copy".into(),
            path: "/Copy".into(),
            map: vec![(E1.into(), "e1@Copy".into())],
        }]),
    );
    vec![child, fork, pin, copy]
}

#[wasm_bindgen_test(unsupported = test)]
fn a_branch_shows_once_its_fork_arrives() {
    let (mut a, _, c0) = three_peers();
    let fork = a.fork(DETAIL);
    let start = Key::new(fork.clock - 1, &fork.session);
    assert!(matches!(
        a.entry(&start).payload,
        Payload::NewSession { .. }
    ));
    let mut c = c0.clone();
    c.receive(&[a.entry(&start)]);
    assert!(
        c.log().branches().contains(DETAIL),
        "C holds Detail's session"
    );
    assert!(!c.shows(DETAIL), "but does not show Detail before its fork");
    assert_eq!(c.shown_branches(), vec![MAIN.to_string()]);
    c.receive(&[a.entry(&fork)]);
    assert!(c.shows(DETAIL));
    assert_eq!(depth(&c, DETAIL), Some(5), "Detail shows Main as forked");
    c.switch(DETAIL);
    c.fork("child");
    assert_eq!(
        depth(&c, "child"),
        Some(5),
        "a child of Detail holds its parts"
    );

    // A faulty writer reading Detail before its fork is refused by every peer, in either order,
    // also when an import into Detail sits below Detail's start in its session, which a
    // position per session covers but the history the faulty writer took does not reach.
    let bad = taken_before_the_fork(&start, DETAIL);
    let below = Entry {
        key: Key::new(0, &start.session),
        scope: None,
        seen: Some(Vec::new()),
        payload: Payload::Merge {
            from: MAIN.into(),
            into: DETAIL.into(),
            taken: Some(Vec::new()),
        },
    };
    for (with_fork, with_below) in [(false, false), (true, false), (false, true)] {
        let mut d = c0.clone();
        d.receive(&[a.entry(&start)]);
        if with_fork {
            d.receive(&[a.entry(&fork)]);
        }
        if with_below {
            d.receive(std::slice::from_ref(&below));
            assert!(d.log().contains(&below.key));
        }
        let got = d.receive(&bad);
        assert_eq!(got.refused, 3, "the child's fork, the pin and the copy");
        if !with_fork {
            d.receive(&[a.entry(&fork)]);
        }
        assert!(d.state("child").data.is_empty());
        assert_eq!(d.state(MAIN).documents.len(), 1, "no copy");
        assert!(!d.state(MAIN).data.contains_key("pin"));
    }
}
