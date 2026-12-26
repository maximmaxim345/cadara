mod common;

use assembly_module::build::BuiltAssembly;
use assembly_module::interference::{Check, Kept, Overlap, Piece};
use assembly_module::linkage::LinkageDrag;
use assembly_module::mechanism::{Ball, Mechanism};
use assembly_module::swing::BallTurn;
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
fn built_assemblies_and_linkages_are_send_and_sync() {
    assert_send_sync::<BuiltAssembly>();
    assert_send_sync::<LinkageDrag>();
    assert_send_sync::<Mechanism>();
    assert_send_sync::<Ball>();
    assert_send_sync::<BallTurn>();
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
                data: common::data_id(),
                source: Arc::clone(&cube),
                drawn: None,
                placement: Isometry3::translation(x, 0.0, 0.0),
                grounded: false,
                shown: true,
                file_color: None,
                copy: None,
                document: None,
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
