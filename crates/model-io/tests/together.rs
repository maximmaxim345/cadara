#![cfg(not(target_arch = "wasm32"))]

use model_io::together::{bounds, overlapping, Bounds};

fn cube(at: [f64; 3], size: f64) -> Option<Bounds> {
    Some([at, at.map(|v| v + size)])
}

#[test]
fn boxes_that_overlap_through_others_are_one_group() {
    let boxes = [
        cube([0.0; 3], 10.0),
        cube([100.0, 0.0, 0.0], 10.0),
        cube([16.0, 0.0, 0.0], 10.0),
        None,
        cube([8.0, 0.0, 0.0], 10.0),
    ];
    assert_eq!(overlapping(&boxes), [vec![0, 2, 4], vec![1], vec![3]]);
}

#[test]
fn boxes_that_only_touch_or_share_two_directions_stay_apart() {
    let boxes = [
        cube([0.0; 3], 10.0),
        cube([0.0, 0.0, 10.0], 10.0),
        cube([0.0, 10.005 - 0.01, 0.0], 10.0),
        cube([5.0, 5.0, 30.0], 10.0),
    ];
    assert_eq!(overlapping(&boxes), [[0], [1], [2], [3]]);
}

#[test]
fn a_box_reaches_around_all_points() {
    let points = [[1.0, 5.0, -2.0], [3.0, 4.0, 0.0]];
    assert_eq!(bounds(points), Some([[1.0, 4.0, -2.0], [3.0, 5.0, 0.0]]));
    assert_eq!(bounds([]), None);
}
