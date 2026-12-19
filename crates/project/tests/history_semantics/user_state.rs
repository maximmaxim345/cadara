//! User state: per user, outside undo, routed like the entries of its session, and an old
//! build's as the start of every viewer's own. Spec section 8, example 30.

use crate::prototype::entry::LOCAL;
use crate::prototype::{send, sync_all, Op, Peer, Value, MAIN};
use crate::support::{assert_converged, depth_on_main, three_peers, DEPTH, E1, PART};
use wasm_bindgen_test::wasm_bindgen_test;

const CAMERA: &str = "camera";
const DETAIL: &str = "detail";

fn camera(n: i64) -> Value {
    Value::Num(n)
}

#[wasm_bindgen_test(unsupported = test)]
fn user_state_takes_no_undo_slot_clears_no_redo_and_never_competes() {
    let (mut a, mut b, mut c) = three_peers();
    let deeper = || {
        vec![Op::Set {
            data: E1.into(),
            field: DEPTH.into(),
            value: Value::Num(8),
        }]
    };
    a.change(None, deeper());
    a.user_state(E1, CAMERA, camera(1));
    a.undo(None);
    assert_eq!(
        depth_on_main(&a),
        Some(5),
        "the Undo passes over the camera"
    );
    assert_eq!(a.user_value(MAIN, "A", E1, CAMERA), Some(camera(1)));
    a.user_state(E1, CAMERA, camera(2));
    a.redo(None);
    assert_eq!(depth_on_main(&a), Some(8), "the camera cleared no redo");
    assert_eq!(a.user_value(MAIN, "A", E1, CAMERA), Some(camera(2)));

    a.user_state(E1, CAMERA, camera(3));
    b.user_state(E1, CAMERA, camera(4));
    c.user_state(E1, CAMERA, camera(5));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert_eq!(c.user_value(MAIN, "A", E1, CAMERA), Some(camera(3)));
    assert_eq!(c.user_value(MAIN, "B", E1, CAMERA), Some(camera(4)));
    assert!(c.items(MAIN).is_empty(), "user state never competes");
}

#[wasm_bindgen_test(unsupported = test)]
fn an_import_brings_the_user_state_its_history_took() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork(DETAIL);
    a.user_state(E1, CAMERA, camera(3));
    send(&a, &mut b);
    b.merge(DETAIL);
    assert_eq!(b.user_value(MAIN, "A", E1, CAMERA), Some(camera(3)));
    a.user_state(E1, CAMERA, camera(4));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        b.user_value(MAIN, "A", E1, CAMERA),
        Some(camera(3)),
        "A's later camera stays on Detail until imported"
    );
    assert_eq!(b.user_value(DETAIL, "A", E1, CAMERA), Some(camera(4)));
    b.merge(DETAIL);
    assert_eq!(b.user_value(MAIN, "A", E1, CAMERA), Some(camera(4)));
    b.undo(None);
    b.undo(None);
    assert_eq!(
        b.user_value(MAIN, "A", E1, CAMERA),
        None,
        "undoing the imports takes it away again"
    );
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
}

const HIDDEN: &str = "hidden parts";

fn hide(part: &str) -> Op {
    Op::Record {
        data: E1.into(),
        field: HIDDEN.into(),
        text: part.into(),
    }
}

fn hidden(p: &Peer, viewer: &str) -> Option<Value> {
    p.user_value(MAIN, viewer, E1, HIDDEN)
}

fn text(t: &str) -> Option<Value> {
    Some(Value::Text(t.into()))
}

/// An old build saved a camera, a hidden part `p`, a step shown against its default and a
/// section, then the install got its user id A with the upgrade. B is another user.
fn upgraded() -> (Peer, Peer) {
    let mut a = Peer::new("A");
    a.legacy = true;
    a.create_part(PART, E1);
    a.user_state(E1, CAMERA, camera(1));
    a.user_ops(vec![
        hide("p"),
        Op::Set {
            data: E1.into(),
            field: "step s1".into(),
            value: Value::Text("shown".into()),
        },
        Op::Record {
            data: E1.into(),
            field: "sections".into(),
            text: "x".into(),
        },
    ]);
    assert_eq!(a.user_value(MAIN, LOCAL, E1, CAMERA), Some(camera(1)));
    assert!(a.upgrade().is_empty(), "an old build wrote it");
    let mut b = Peer::new("B");
    sync_all(&mut [&mut a, &mut b]);
    (a, b)
}

#[wasm_bindgen_test(unsupported = test)]
fn user_state_an_old_build_wrote_is_a_baseline_for_every_viewer() {
    let (mut a, mut b) = upgraded();
    for viewer in ["A", "B"] {
        assert_eq!(b.user_value(MAIN, viewer, E1, CAMERA), Some(camera(1)));
        assert_eq!(hidden(&b, viewer), text("p"));
        assert_eq!(b.user_value(MAIN, viewer, E1, "step s1"), text("shown"));
        assert_eq!(b.user_value(MAIN, viewer, E1, "sections"), text("x"));
    }
    a.user_state(E1, CAMERA, camera(2));
    sync_all(&mut [&mut a, &mut b]);
    assert_eq!(
        b.user_value(MAIN, "A", E1, CAMERA),
        Some(camera(2)),
        "own on top"
    );
    assert_eq!(b.user_value(MAIN, "B", E1, CAMERA), Some(camera(1)));
    assert_eq!(
        b.user_value(MAIN, LOCAL, E1, CAMERA),
        Some(camera(1)),
        "and every peer holds every user's state"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_first_new_hide_keeps_the_parts_an_old_build_hid() {
    let (mut a, mut b) = upgraded();
    a.user_ops(vec![hide("q")]);
    sync_all(&mut [&mut a, &mut b]);
    assert_eq!(hidden(&b, "A"), text("p\nq"), "A hid one more part");
    assert_eq!(hidden(&b, "B"), text("p"));
}

#[wasm_bindgen_test(unsupported = test)]
fn what_an_old_build_hid_or_set_can_be_undone_by_each_user() {
    let (mut a, mut b) = upgraded();
    a.user_ops(vec![
        Op::Forget {
            data: E1.into(),
            field: HIDDEN.into(),
            text: "p".into(),
        },
        Op::Unset {
            data: E1.into(),
            field: "step s1".into(),
        },
        Op::Forget {
            data: E1.into(),
            field: "sections".into(),
            text: "x".into(),
        },
    ]);
    sync_all(&mut [&mut a, &mut b]);
    assert_eq!(hidden(&b, "A"), None, "A shows the part again");
    assert_eq!(
        b.user_value(MAIN, "A", E1, "step s1"),
        None,
        "back to the default"
    );
    assert_eq!(
        b.user_value(MAIN, "A", E1, "sections"),
        None,
        "the section is gone"
    );
    assert_eq!(hidden(&b, "B"), text("p"), "for A only");
    assert_eq!(b.user_value(MAIN, "B", E1, "step s1"), text("shown"));
    assert_eq!(b.user_value(MAIN, "B", E1, "sections"), text("x"));
}
