use module::tool::{Batches, Write, Writes};

#[test]
fn writes_keep_the_order_they_were_made_in() {
    let mut writes: Writes<u8, char> = Writes::new();
    writes.session('a');
    writes.persistent(1);
    let mut later = Writes::new();
    later.session('b');
    writes.then(later);

    let order: Vec<Write<u8, char>> = writes.into_iter().collect();
    assert_eq!(
        order,
        [
            Write::Session('a'),
            Write::Persistent(1),
            Write::Session('b')
        ]
    );
}

#[test]
fn edits_of_one_batch_share_an_undo_step_and_others_start_one() {
    let mut batches = Batches::default();
    assert!(batches.starts(Some(1)), "the first edit starts a step");
    assert!(!batches.starts(Some(1)), "the same batch continues it");
    assert!(batches.starts(Some(2)), "another batch starts one");
    assert!(batches.starts(None), "an edit outside any batch starts one");
    assert!(batches.starts(None), "and so does the next one");
    batches.starts(Some(3));
    batches.end();
    assert!(batches.starts(Some(3)), "an ended batch does not continue");
}
