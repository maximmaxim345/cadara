use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use occara::geom::{Point, Vector};
use occara::shape::{Compound, Edge, Shape, Stop, Wire};

/// A 1 mm cube with its lowest corner at `x`, `y` and `z`.
fn cube(x: f64, y: f64, z: f64) -> Shape {
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
        .map(|[along_x, along_y]| Point::new(x + along_x, y + along_y, z));
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 1.0))
        .unwrap()
}

/// `side` by `side` cubes 2 mm apart at the height `z`.
fn cubes(side: u32, z: f64) -> Shape {
    let mut all = Compound::builder();
    for x in 0..side {
        for y in 0..side {
            all.add(&cube(2.0 * f64::from(x), 2.0 * f64::from(y), z));
        }
    }
    all.build()
}

#[test]
fn a_distance_that_nothing_stops_is_the_whole_one() {
    wasm_libc::init();
    let (low, high) = (cubes(2, 0.0), cubes(2, 5.0));
    let distance = low.distance_until(&high, &Stop::default());
    assert_eq!(distance, low.distance(&high));
    assert!((distance.unwrap().value - 4.0).abs() < 1e-9, "{distance:?}");
}

#[test]
fn a_stopped_distance_gives_nothing() {
    wasm_libc::init();
    let stop = Stop::default();
    stop.stop();
    assert_eq!(cubes(2, 0.0).distance_until(&cubes(2, 5.0), &stop), None);
}

#[test]
fn another_thread_stops_a_distance_that_runs() {
    wasm_libc::init();
    // Each top face lies equally far from each bottom face over it, which takes the kernel minutes.
    let (low, high) = (cubes(30, 0.0), cubes(30, 5.0));
    let stop = Arc::new(Stop::default());
    let query = thread::spawn({
        let stop = Arc::clone(&stop);
        move || low.distance_until(&high, &stop)
    });
    thread::sleep(Duration::from_millis(300));
    assert!(!query.is_finished(), "the query ends too early to stop it");
    let stopped = Instant::now();
    stop.stop();
    assert_eq!(query.join().unwrap(), None);
    assert!(
        stopped.elapsed() < Duration::from_secs(5),
        "{:?}",
        stopped.elapsed()
    );
}
