mod common;

use assembly_module::interference::{Check, Kept, Overlap, Piece};
use common::source_cube;
use modeling_module::occurrence::Occurrence;
use nalgebra::Isometry3;
use std::sync::Arc;
use uuid::Uuid;

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn interference_types_are_send_and_sync() {
    assert_send_sync::<Check>();
    assert_send_sync::<Kept>();
    assert_send_sync::<Overlap>();
}

#[test]
fn check_runs_on_another_thread_while_this_one_reads_it() {
    let cube = source_cube();
    let parts = [0.0, 0.5, 1.0, 1.5]
        .into_iter()
        .enumerate()
        .map(|(i, x)| {
            Piece::from(&Occurrence {
                id: Uuid::from_u128(i as u128),
                source: Arc::clone(&cube),
                placement: Isometry3::translation(x, 0.0, 0.0),
                grounded: false,
                shown: true,
            })
        })
        .collect();
    let check = Arc::new(Check::new(parts, None, 0.0, &mut Kept::default()));
    let runner = {
        let check = Arc::clone(&check);
        std::thread::spawn(move || check.run())
    };
    while !runner.is_finished() {
        let _ = check.pairs();
    }
    runner.join().unwrap();

    assert!(check.done());
    assert_eq!(check.compared(), 5);
}
