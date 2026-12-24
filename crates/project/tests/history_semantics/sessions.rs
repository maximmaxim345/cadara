//! Sessions: a branch's session resumed after a switch, and two starts of one session: spec
//! sections 1, 3 and 7, examples 31 and 32.

use crate::prototype::{sync_all, Entry, Key, Op, Payload, Peer, Value, MAIN};
use crate::support::{
    assert_converged, depth, depth_on_main, packetings, permutations, three_peers, DEPTH, E1,
};
use wasm_bindgen_test::wasm_bindgen_test;

const TALL: &str = "tall";
const TOP: &str = "top";

fn top(peer: &Peer, branch: &str) -> Option<i64> {
    peer.num(branch, E1, TOP)
}

/// The session starts `peer` holds of each session, as (session, branch).
fn starts(peer: &Peer) -> Vec<(String, String)> {
    peer.entries()
        .into_iter()
        .filter_map(|e| match e.payload {
            Payload::NewSession { branch, .. } => Some((e.key.session, branch)),
            _ => None,
        })
        .collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn switching_back_resumes_the_branch_session_with_its_undo_and_redo() {
    let (mut a, mut b, mut c) = three_peers();
    let main_session = a.session().cloned().expect("A has a session on Main");
    a.set_num(E1, DEPTH, 720);
    a.fork(TALL);
    let k_top = a.set_num(E1, TOP, 48);
    let tall_session = a.session().cloned().expect("A has a session on Tall");
    assert_ne!(tall_session, main_session);
    a.switch(MAIN);
    assert_eq!(a.session(), Some(&main_session), "switching back resumes");

    let undo = a.undo(Some(E1));
    assert_eq!(undo.session, main_session);
    assert!(undo.clock > k_top.clock, "clocks keep rising");
    assert!(
        a.log().history(&undo).contains(&k_top),
        "the resumed session saw what was written on Tall while it was parked"
    );
    assert_eq!(depth_on_main(&a), Some(5), "Undo takes back 720 mm");
    assert_eq!(top(&a, TALL), Some(48), "and leaves Tall's top");
    a.redo(Some(E1));
    assert_eq!(depth_on_main(&a), Some(720));

    a.switch(TALL);
    a.undo(Some(E1));
    assert_eq!(top(&a, TALL), None, "on Tall, Undo reaches only the top");
    assert_eq!(depth(&a, TALL), Some(720), "Tall keeps what it forked");
    assert_eq!(
        starts(&a)
            .iter()
            .filter(|(s, _)| *s == main_session)
            .count(),
        1,
        "a resumed session writes no second start"
    );
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert!(c.conflicts().is_empty());
    assert_eq!(depth_on_main(&c), Some(720));
}

#[wasm_bindgen_test(unsupported = test)]
fn edits_on_another_branch_leave_the_redo_of_this_one() {
    let (mut a, mut b, mut c) = three_peers();
    a.set_num(E1, DEPTH, 720);
    a.undo(Some(E1));
    a.fork(TALL);
    a.set_num(E1, DEPTH, 900);
    a.set_num(E1, TOP, 48);
    a.switch(MAIN);
    a.redo(Some(E1));
    assert_eq!(
        depth_on_main(&a),
        Some(720),
        "Main's Redo survives the visit"
    );
    assert_eq!(depth(&a, TALL), Some(900));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_merge_made_before_a_switch_stays_in_the_resumed_session() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork(TALL);
    a.set_num(E1, TOP, 48);
    a.switch(MAIN);
    a.merge(TALL);
    assert_eq!(top(&a, MAIN), Some(48));
    a.switch(TALL);
    a.set_num(E1, TOP, 50);
    a.switch(MAIN);
    a.undo(None);
    assert_eq!(
        top(&a, MAIN),
        None,
        "Undo in the project scope reaches the merge"
    );
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn closing_the_project_ends_every_session() {
    let (mut a, mut b, mut c) = three_peers();
    let before = a.session().cloned();
    a.set_num(E1, DEPTH, 720);
    a.reopen();
    a.undo(Some(E1));
    assert_ne!(
        a.session().cloned(),
        before,
        "the reopened project starts a session"
    );
    assert_eq!(
        depth_on_main(&a),
        Some(720),
        "Undo has nothing to take back"
    );
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn what_arrived_while_a_session_was_parked_is_seen_when_it_resumes() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork(TALL);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    b.tick_to(20);
    let k12 = b.set_num(E1, DEPTH, 12);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    a.switch(MAIN);
    let k8 = a.set_num(E1, DEPTH, 8);
    assert!(a.log().history(&k8).contains(&k12));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(depth_on_main(&c), Some(8));
    assert!(c.items(MAIN).is_empty(), "A saw 12 mm before writing 8 mm");
}

/// A writes on Main, then on Tall in another session, then on Main again in its resumed session,
/// with an Undo there. Every order and every packet split of A's entries place them the same.
#[wasm_bindgen_test(unsupported = test)]
fn one_peer_s_parked_and_resumed_sessions_land_the_same_in_every_delivery_order() {
    let (mut a, _, c0) = three_peers();
    let base = a.heads();
    a.set_num(E1, DEPTH, 8);
    a.fork(TALL);
    a.set_num(E1, TOP, 48);
    a.switch(MAIN);
    a.set_num(E1, DEPTH, 12);
    a.undo(Some(E1));
    let written: Vec<Entry> = a
        .entries()
        .into_iter()
        .filter(|e| !a.log().closure(&base).contains(&e.key))
        .collect();
    assert_eq!(written.len(), 7, "the fork writes the branch list line too");
    let want = {
        let mut c = c0.clone();
        c.receive(&written);
        assert_eq!(depth_on_main(&c), Some(8));
        assert_eq!(depth(&c, TALL), Some(8));
        assert_eq!(top(&c, TALL), Some(48));
        assert_eq!(top(&c, MAIN), None);
        assert!(c.conflicts().is_empty());
        c.snapshot()
    };
    for order in &permutations(&written) {
        let mut c = c0.clone();
        for e in order {
            c.receive(std::slice::from_ref(e));
        }
        assert_eq!(c.snapshot(), want, "{order:?}");
    }
    for packets in packetings(&written) {
        for reversed in [false, true] {
            let mut c = c0.clone();
            let mut packets = packets.clone();
            if reversed {
                packets.reverse();
            }
            for p in &packets {
                c.receive(p);
            }
            assert_eq!(c.snapshot(), want);
        }
    }
}

/// Entries of a faulty writer that started session S twice, on Main at (20,S) and on Tall at
/// (22,S) once two more edits had reached it, neither start naming the other, with an edit of S
/// at (23,S) after the second.
fn two_starts() -> (Peer, Vec<Entry>) {
    let (mut a, _, _) = three_peers();
    a.fork(TALL);
    a.switch(MAIN);
    let start = |a: &Peer, branch: &str| Entry {
        key: Key::new(a.clock(), "S"),
        scope: None,
        seen: Some(a.heads()),
        payload: Payload::NewSession {
            user: "S".into(),
            branch: branch.into(),
            root: None,
        },
    };
    a.tick_to(20);
    let on_main = start(&a, MAIN);
    a.tick_to(22);
    let on_tall = start(&a, TALL);
    let edit = Entry {
        key: Key::new(23, "S"),
        scope: Some(E1.into()),
        seen: Some(vec![Key::new(22, "S")]),
        payload: Payload::Changes(vec![Op::Set {
            data: E1.into(),
            field: DEPTH.into(),
            value: Value::Num(9),
        }]),
    };
    let mut c = Peer::new("C");
    c.receive(&a.entries());
    (c, vec![on_main, on_tall, edit])
}

#[wasm_bindgen_test(unsupported = test)]
fn two_starts_of_one_session_declare_it_by_the_lower_key_in_every_order() {
    let (c0, entries) = two_starts();
    let mut first = None;
    for order in permutations(&entries) {
        for packets in packetings(&order) {
            let mut c = c0.clone();
            for p in &packets {
                c.receive(p);
            }
            assert_eq!(c.log().branch_of("S").map(String::as_str), Some(MAIN));
            assert_eq!(depth_on_main(&c), Some(9), "the edit lands on Main");
            assert_eq!(depth(&c, TALL), Some(5), "and not on Tall");
            assert_eq!(c.conflicts(), vec![Key::new(22, "S")], "reported once");
            let s = c.snapshot();
            assert_eq!(first.get_or_insert_with(|| s.clone()), &s, "{packets:?}");
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_restart_of_a_session_that_saw_its_first_start_declares_nothing() {
    let (mut c, entries) = two_starts();
    c.receive(&entries[..1]);
    let restart = Entry {
        key: Key::new(21, "S"),
        scope: None,
        seen: Some(vec![Key::new(20, "S")]),
        payload: Payload::NewSession {
            user: "S".into(),
            branch: TALL.into(),
            root: None,
        },
    };
    c.receive(&[restart]);
    assert_eq!(c.log().branch_of("S").map(String::as_str), Some(MAIN));
    assert_eq!(c.conflicts(), vec![Key::new(21, "S")]);
}
