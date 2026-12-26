use std::{sync::Arc, thread};

use occara::{
    closed_loft::ClosedLoft,
    draft::FaceDraft,
    flat_sides::FlatSides,
    geom::{Direction, Point},
    pipe_shell::PipeShell,
    shape::{FaceVolumes, SameDomainUnion, Shape, ShapeOperation, ShapeState, Stop},
    step::{read_tree, ReadWatch, StepReadError, StepTree},
    tangent_loft::TangentLoft,
};

fn assert_send<T: Send>() {}

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn shape_history_types_are_send() {
    assert_send::<ShapeOperation>();
    assert_send::<SameDomainUnion>();
    assert_send::<FaceVolumes>();
    assert_send::<PipeShell>();
    assert_send::<ClosedLoft>();
    assert_send::<TangentLoft>();
    assert_send::<FlatSides>();
    assert_send::<FaceDraft>();
    assert_send::<ShapeState>();
}

#[test]
fn a_stop_is_shared_with_the_thread_it_stops() {
    const fn assert_shared<T: Send + Sync>() {}
    assert_shared::<Stop>();
}

#[test]
fn a_read_is_watched_and_stopped_from_other_threads() {
    assert_send_sync::<ReadWatch>();
    assert_send_sync::<StepTree>();
    let watch = Arc::new(ReadWatch::new());
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let watch = Arc::clone(&watch);
            thread::spawn(move || {
                watch.stop();
                watch.percent()
            })
        })
        .collect();
    let bytes = include_bytes!("data/bracket.step");
    let _ = read_tree(bytes, &watch);
    for thread in threads {
        assert!(thread.join().unwrap() <= 100);
    }
    assert_eq!(
        read_tree(bytes, &watch).unwrap_err(),
        StepReadError::Stopped
    );
}

#[test]
fn test_thread_safety() {
    wasm_libc::init();
    // This is a basic test for verifying that this library is probably thread safe.
    // Since all wrapper types function roughly in the same way, we will only test `Mesh` here.
    // This test passes while using valgrind.
    // It may still be possible that (form a type system) independent objects cause a race condition.
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let mesh = Shape::cylinder(&plane, 1.0, 1.0).unwrap().mesh().unwrap();

    let mesh = Arc::new(mesh);
    let handles: Vec<_> = (0..200)
        .map(|_| {
            let m = mesh.clone();
            thread::spawn(move || {
                let _ = m.vertices();
                let _ = m.indices();
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }

    thread::spawn(|| {
        // This tests the Send trait
        drop(mesh);
    })
    .join()
    .unwrap();
}
