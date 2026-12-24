//! The compact Duplicate command: spec section 9, examples 23 and 24.

use crate::prototype::{send, sync_all, Op, Peer, Value, MAIN};
use crate::support::{assert_converged, depth_on_main, three_peers, DEPTH, E1, PART};
use wasm_bindgen_test::wasm_bindgen_test;

const COPY: &str = "Part2";
const E1_COPY: &str = "e1@Part2";

fn copy_depth(peer: &Peer) -> Option<i64> {
    peer.num(MAIN, E1_COPY, DEPTH)
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_stays_through_source_undo_a_late_lower_key_and_deletion() {
    let (mut a, mut b, mut c) = three_peers();
    let late = c.set_num(E1, "width", 30);
    a.set_num(E1, DEPTH, 8);
    let dup = a.duplicate(PART, COPY, "/Part (2)");
    assert!(late < dup);
    assert_eq!(copy_depth(&a), Some(8));
    let state = a.state(MAIN);
    assert_eq!(state.documents[COPY].primary, E1_COPY);
    assert_eq!(state.documents[COPY].path, "/Part (2)");

    a.undo(Some(E1));
    assert_eq!(depth_on_main(&a), Some(5));
    assert_eq!(copy_depth(&a), Some(8));
    send(&c, &mut a);
    assert_eq!(a.num(MAIN, E1, "width"), Some(30));
    assert_eq!(
        a.num(MAIN, E1_COPY, "width"),
        None,
        "the copy took the history it saw"
    );
    a.change(None, vec![Op::DeleteDocument(PART.into())]);
    assert!(!a.state(MAIN).documents.contains_key(PART));
    assert_eq!(copy_depth(&a), Some(8));

    sync_all(&mut [&mut a, &mut b, &mut c]);
    let s = assert_converged(&[&a, &b, &c]);
    let mut reopened = Peer::new("D");
    let mut all = a.entries();
    all.reverse();
    reopened.receive(&all);
    assert_eq!(reopened.snapshot(), s);
    assert_eq!(copy_depth(&reopened), Some(8));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_of_a_copy_reaches_an_earlier_revision_and_outlives_its_source() {
    let (mut a, mut b, mut c) = three_peers();
    b.set_num(E1, DEPTH, 8);
    b.duplicate(PART, COPY, "/Part (2)");
    b.set_num(E1_COPY, DEPTH, 9);
    send(&b, &mut a);
    a.duplicate(COPY, "Part3", "/Part (3)");
    b.set_num(E1_COPY, DEPTH, 10);
    b.undo(Some(E1_COPY));
    b.undo(Some(E1_COPY));
    b.undo(None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert!(
        !c.state(MAIN).documents.contains_key(COPY),
        "the first copy is undone"
    );
    assert_eq!(
        c.num(MAIN, "e1@Part2@Part3", DEPTH),
        Some(9),
        "its copy keeps what it took"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_received_twice_is_one_copy_and_two_peers_make_two() {
    let (mut a, mut b, mut c) = three_peers();
    let dup = a.duplicate(PART, COPY, "/Part (2)");
    c.receive(&[a.entry(&dup)]);
    c.receive(&[a.entry(&dup)]);
    b.duplicate(PART, "PartB", "/Part (2)");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let s = assert_converged(&[&a, &b, &c]);
    let mut copies: Vec<_> = s.states[MAIN]
        .documents
        .values()
        .map(|d| d.path.as_str())
        .filter(|path| path.starts_with("/Part ("))
        .collect();
    copies.sort_unstable();
    assert_eq!(
        copies,
        ["/Part (2)", "/Part (3)"],
        "both copies stay, the higher key with the next number"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn undo_and_redo_of_a_copy_keep_its_ids() {
    let (mut a, _, _) = three_peers();
    a.set_num(E1, DEPTH, 8);
    a.duplicate(PART, COPY, "/Part (2)");
    let before = a.state(MAIN);
    a.undo(None);
    assert!(!a.state(MAIN).documents.contains_key(COPY));
    assert!(!a.state(MAIN).data.contains_key(E1_COPY));
    a.redo(None);
    assert_eq!(a.state(MAIN), before);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_made_from_an_imported_source_keeps_it_after_the_imports_are_undone() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork("detail");
    a.set_num(E1, DEPTH, 8);
    send(&a, &mut b);
    b.merge("detail");
    send(&b, &mut c);
    c.duplicate(PART, COPY, "/Part (2)");
    a.undo(Some(E1));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    b.merge("detail");
    assert_eq!(depth_on_main(&b), Some(5));
    b.undo(None);
    b.undo(None);
    assert_eq!(depth_on_main(&b), Some(5), "no import left");
    assert_eq!(copy_depth(&b), Some(8));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let s = assert_converged(&[&a, &b, &c]);
    let mut reversed = Peer::new("D");
    let mut all = a.entries();
    all.reverse();
    reversed.receive(&all);
    assert_eq!(reversed.snapshot(), s);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_remaps_its_own_references_and_keeps_outside_ones() {
    let (mut a, _, _) = three_peers();
    a.change(
        None,
        vec![
            Op::CreateData {
                id: "sk1".into(),
                module: "modeling".into(),
                owner: Some(PART.into()),
            },
            Op::CreateData {
                id: "outside".into(),
                module: "modeling".into(),
                owner: None,
            },
        ],
    );
    a.set(E1, "profile", Value::Ref("sk1".into()));
    a.set(E1, "datum", Value::Ref("outside".into()));
    a.duplicate(PART, COPY, "/Part (2)");
    let state = a.state(MAIN);
    assert_eq!(
        state.value(E1_COPY, "profile"),
        Some(&Value::Ref("sk1@Part2".into()))
    );
    assert_eq!(
        state.value(E1_COPY, "datum"),
        Some(&Value::Ref("outside".into()))
    );
    assert_eq!(state.data["sk1@Part2"].owner.as_deref(), Some(COPY));
    assert_eq!(
        state.documents[COPY].data,
        vec![E1_COPY.to_string(), "sk1@Part2".into()]
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn an_incomplete_copy_creates_nothing() {
    let (mut a, _, _) = three_peers();
    let taken = a.heads();
    a.change(
        None,
        vec![Op::Duplicate {
            source: PART.into(),
            branch: MAIN.into(),
            taken,
            doc: COPY.into(),
            path: "/Part (2)".into(),
            map: Vec::new(),
        }],
    );
    let state = a.state(MAIN);
    assert!(!state.documents.contains_key(COPY));
    assert_eq!(state.reports.len(), 1);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_waits_for_the_history_it_took() {
    let (mut a, _, mut c) = three_peers();
    let k8 = a.set_num(E1, DEPTH, 8);
    let dup = a.duplicate(PART, COPY, "/Part (2)");
    c.receive(&[a.entry(&dup)]);
    assert_eq!(c.held(), 1);
    assert!(!c.state(MAIN).documents.contains_key(COPY));
    c.receive(&[a.entry(&k8)]);
    assert_eq!(copy_depth(&c), Some(8));
}
