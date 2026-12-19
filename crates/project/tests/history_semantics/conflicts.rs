//! Competing inputs and the review: spec section 6, examples 18 to 22, 29 and
//! 34.

use crate::prototype::review::Item;
use crate::prototype::{sync_all, Choice, Key, Op, Peer, Stale, Value, MAIN};
use crate::support::{assert_converged, depth_on_main, three_peers, DEPTH, E1, PART};
use wasm_bindgen_test::wasm_bindgen_test;

/// A sets 8 mm and B 12 mm without seeing each other, every peer holding both.
fn competing() -> (Peer, Peer, Peer, Key, Key) {
    let (mut a, mut b, mut c) = three_peers();
    a.tick_to(10);
    let k8 = a.set_num(E1, DEPTH, 8);
    b.tick_to(14);
    let k12 = b.set_num(E1, DEPTH, 12);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    (a, b, c, k8, k12)
}

fn only_item(peer: &Peer) -> Item {
    let items = peer.items(MAIN);
    assert_eq!(items.len(), 1, "{items:?}");
    items[0].clone()
}

#[wasm_bindgen_test(unsupported = test)]
fn identical_concurrent_inputs_stay_in_history_without_review() {
    let (mut a, mut b, mut c) = three_peers();
    let ka = a.set_num(E1, DEPTH, 8);
    let kb = b.set_num(E1, DEPTH, 8);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert!(c.items(MAIN).is_empty());
    let effective = c.log().effective(MAIN, &c.log().full_cut());
    assert!(
        effective.contains(&ka) && effective.contains(&kb),
        "both entries stay"
    );

    a.undo(Some(E1));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(depth_on_main(&c), Some(8), "B still supplies 8 mm");
    assert!(c.items(MAIN).is_empty());
}

#[wasm_bindgen_test(unsupported = test)]
fn an_expression_and_a_literal_of_equal_value_still_compete() {
    let (mut a, mut b, mut c) = three_peers();
    a.set_num(E1, "w", 8);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    a.set(E1, DEPTH, Value::Expr("w".to_string()));
    b.set_num(E1, DEPTH, 8);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(depth_on_main(&c), Some(8));
    assert_eq!(only_item(&c).alternatives.len(), 2);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_later_ordinary_edit_does_not_close_the_review() {
    let (mut a, mut b, mut c, k8, k12) = competing();
    c.set_num(E1, DEPTH, 10);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert_eq!(depth_on_main(&a), Some(10));
    let item = only_item(&a);
    assert_eq!(
        item.alternatives,
        vec![(k8, Value::Num(8)), (k12, Value::Num(12))]
    );
    assert_eq!(item.current, Some(Value::Num(10)));
}

#[wasm_bindgen_test(unsupported = test)]
fn keeping_the_current_value_is_an_explicit_choice_that_undoes() {
    let (mut a, mut b, mut c, _, _) = competing();
    let item = only_item(&c);
    c.choose(&item, Choice::Keep).expect("the item is open");
    assert_eq!(depth_on_main(&c), Some(12));
    assert!(c.items(MAIN).is_empty());
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);

    c.undo(Some(E1));
    assert_eq!(
        c.items(MAIN),
        vec![item],
        "undoing the choice reopens the item"
    );
    c.redo(Some(E1));
    assert!(c.items(MAIN).is_empty());
}

#[wasm_bindgen_test(unsupported = test)]
fn choosing_the_other_value_changes_it_in_one_undoable_unit() {
    let (mut a, mut b, mut c, k8, _) = competing();
    let item = only_item(&b);
    b.choose(&item, Choice::Take(k8)).expect("the item is open");
    assert_eq!(depth_on_main(&b), Some(8));
    assert!(b.items(MAIN).is_empty());
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);

    b.undo(Some(E1));
    assert_eq!(depth_on_main(&b), Some(12));
    assert_eq!(b.items(MAIN), vec![item]);
}

#[wasm_bindgen_test(unsupported = test)]
fn choosing_a_new_value_settles_the_item() {
    let (_, mut b, _, _, _) = competing();
    let item = only_item(&b);
    b.choose(&item, Choice::Value(Value::Num(9)))
        .expect("the item is open");
    assert_eq!(depth_on_main(&b), Some(9));
    assert!(b.items(MAIN).is_empty());
}

#[wasm_bindgen_test(unsupported = test)]
fn an_older_choice_does_not_dismiss_a_write_it_had_not_seen() {
    let (mut a, mut b, c0) = three_peers();
    a.set_num(E1, DEPTH, 8);
    b.set_num(E1, DEPTH, 12);
    let mut c = c0;
    c.tick_to(30);
    let k15 = c.set_num(E1, DEPTH, 15);
    sync_all(&mut [&mut a, &mut b]);
    let item = only_item(&a);
    let choice = a.choose(&item, Choice::Keep).expect("the item is open");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    let open = only_item(&a);
    assert_eq!(open.keys, vec![choice, k15]);
    assert_eq!(open.current, Some(Value::Num(15)));
}

#[wasm_bindgen_test(unsupported = test)]
fn two_choices_of_different_values_compete() {
    let (mut a, mut b, mut c, k8, k12) = competing();
    let item = only_item(&a);
    let ca = a
        .choose(&item, Choice::Take(k8.clone()))
        .expect("the item is open");
    let cb = b
        .choose(&item, Choice::Take(k12.clone()))
        .expect("the item is open");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert_eq!(only_item(&c).keys, vec![ca, cb]);

    let (mut a, mut b, mut c, k8, _) = competing();
    let item = only_item(&a);
    a.choose(&item, Choice::Take(k8.clone()))
        .expect("the item is open");
    b.choose(&item, Choice::Take(k8)).expect("the item is open");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert!(c.items(MAIN).is_empty(), "two equal choices agree");
}

#[wasm_bindgen_test(unsupported = test)]
fn undoing_one_side_drops_the_item_and_redo_brings_it_back() {
    let (mut a, mut b, mut c, _, _) = competing();
    a.undo(Some(E1));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert!(c.items(MAIN).is_empty());
    a.redo(Some(E1));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(c.items(MAIN).len(), 1);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn one_line_of_edits_offers_only_its_latest_value() {
    let (mut a, mut b, mut c) = three_peers();
    a.set_num(E1, DEPTH, 6);
    let k8 = a.set_num(E1, DEPTH, 8);
    let k12 = b.set_num(E1, DEPTH, 12);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let mut want = vec![k8, k12];
    want.sort();
    assert_eq!(only_item(&c).keys, want, "A's 6 mm is not an alternative");
}

#[wasm_bindgen_test(unsupported = test)]
fn competing_writes_to_deleted_data_open_no_item() {
    let (mut a, mut b, mut c, _, _) = competing();
    c.change(None, vec![Op::DeleteDocument(PART.into())]);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert!(c.items(MAIN).is_empty(), "no item without a value to keep");
    c.undo(None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_eq!(c.items(MAIN).len(), 1, "the data and its item come back");
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_choice_settles_a_pair_only_when_it_names_both_writes() {
    let (mut a, mut b, mut c) = three_peers();
    a.tick_to(10);
    let k6 = a.set_num(E1, DEPTH, 6);
    a.set_num(E1, DEPTH, 8);
    b.tick_to(14);
    let k12 = b.set_num(E1, DEPTH, 12);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    c.choose(&only_item(&c), Choice::Keep)
        .expect("the item is open");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert!(c.items(MAIN).is_empty());

    a.undo(Some(E1));
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let item = only_item(&c);
    assert_eq!(
        item.keys,
        vec![k6, k12],
        "A's line now offers 6 mm, which the choice did not name"
    );
    assert_eq!(item.current, Some(Value::Num(12)));
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn two_writes_of_one_session_compete_when_one_was_undone_while_the_other_was_written() {
    let (mut a, _, _) = three_peers();
    let k8 = a.set_num(E1, DEPTH, 8);
    a.undo(Some(E1));
    let k12 = a.change(
        None,
        vec![Op::Set {
            data: E1.into(),
            field: DEPTH.into(),
            value: Value::Num(12),
        }],
    );
    a.redo(Some(E1));
    assert_eq!(depth_on_main(&a), Some(12));
    assert_eq!(only_item(&a).keys, vec![k8, k12]);
}

#[wasm_bindgen_test(unsupported = test)]
fn three_writes_list_each_alternative_also_equal_values() {
    let (mut a, mut b, mut c) = three_peers();
    let ka = a.set_num(E1, DEPTH, 8);
    let kb = b.set_num(E1, DEPTH, 12);
    let kc = c.set_num(E1, DEPTH, 8);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let item = only_item(&c);
    let mut want = vec![
        (ka, Value::Num(8)),
        (kb, Value::Num(12)),
        (kc, Value::Num(8)),
    ];
    want.sort();
    assert_eq!(item.alternatives, want);
    assert_converged(&[&a, &b, &c]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_choice_outlives_withdrawing_the_import_it_settled() {
    let (mut a, mut b, mut c) = three_peers();
    a.fork("detail");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    a.set_num(E1, DEPTH, 8);
    b.set_num(E1, DEPTH, 12);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    b.merge("detail");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    let item = c.items(MAIN)[0].clone();
    let eight = item
        .alternatives
        .iter()
        .find(|(_, v)| *v == Value::Num(8))
        .expect("8 mm is offered")
        .0
        .clone();
    c.choose(&item, Choice::Take(eight))
        .expect("the item is open");
    sync_all(&mut [&mut a, &mut b, &mut c]);
    b.undo(None);
    sync_all(&mut [&mut a, &mut b, &mut c]);
    assert_converged(&[&a, &b, &c]);
    assert_eq!(
        depth_on_main(&c),
        Some(8),
        "the choice is a write of 8 mm on Main and stays"
    );
    assert!(
        c.items(MAIN).is_empty(),
        "with A's 8 mm gone no pair is left"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_choice_for_an_item_changed_since_the_review_showed_it_is_stale() {
    let (mut a, mut b, c0, _, _) = competing();
    let item = only_item(&c0);

    // A later ordinary edit arrives while C's review is open: Keep would overwrite it.
    let mut c = c0.clone();
    let k10 = a.set_num(E1, DEPTH, 10);
    c.receive(&[a.entry(&k10)]);
    let n = c.log().len();
    assert_eq!(c.choose(&item, Choice::Keep), Err(Stale));
    assert_eq!(c.log().len(), n, "a stale choice writes nothing");
    assert_eq!(depth_on_main(&c), Some(10), "the newer value stays");
    let now = only_item(&c);
    assert_eq!(now.current, Some(Value::Num(10)));
    assert_eq!(now.keys, item.keys);
    c.choose(&now, Choice::Keep)
        .expect("the item as it shows now");
    assert_eq!(depth_on_main(&c), Some(10));

    // One side undone: the competing writes changed, the item is gone.
    let mut c = c0.clone();
    let undo = b.undo(Some(E1));
    c.receive(&[b.entry(&undo)]);
    assert_eq!(
        c.choose(&item, Choice::Take(item.keys[1].clone())),
        Err(Stale)
    );
    assert_eq!(depth_on_main(&c), Some(8));

    // The open branch changed.
    let mut c = c0;
    c.fork("detail");
    assert_eq!(c.choose(&item, Choice::Value(Value::Num(9))), Err(Stale));
    assert_eq!(depth_on_main(&c), Some(12));
}
