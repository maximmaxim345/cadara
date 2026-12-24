//! Steps of an exploded view that space their parts evenly.

use assembly_module::explosion::{Along, ExplodeStep};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::VIEW_DEFLECTION;
use std::sync::Arc;

mod common;
use common::exploded::{assembly_with, id, placed, shown, shown_apart, step, X, Y, Z};
use common::{data_id, source_cube, source_rod, Fixed};

/// Three cubes over a grounded one with a gap, moved by a step that may space them evenly.
fn spread(evenly: bool, along: Along, distance: f64) -> Vec<[f64; 3]> {
    let cube = data_id();
    let parts = vec![
        placed(1, cube, [0.0; 3], true),
        placed(2, cube, [0.0, 0.0, 5.0], false),
        placed(3, cube, [0.0, 0.0, 2.0], false),
        placed(4, cube, [4.0, 0.0, 2.0], false),
    ];
    let even = ExplodeStep {
        evenly,
        ..step(1, &[2, 3, 4], along, distance)
    };
    let built = shown_apart(
        assembly_with(parts),
        &Fixed::of(&[(cube, source_cube())]),
        vec![even],
    );
    assert!(built.is_apart(id(2)) && !built.is_apart(id(1)));
    shown(&built).into_iter().map(|(_, at)| at).collect()
}

#[test]
fn an_even_step_moves_the_farthest_part_the_most() {
    let still = [0.0; 3];
    assert_eq!(
        spread(false, Z, 10.0),
        [still, [0.0, 0.0, 15.0], [0.0, 0.0, 12.0], [4.0, 0.0, 12.0]]
    );
    // Parts 3 and 4 lie at one height, so they move together.
    assert_eq!(
        spread(true, Z, 10.0),
        [still, [0.0, 0.0, 25.0], [0.0, 0.0, 12.0], [4.0, 0.0, 12.0]]
    );
    // The other way the lower ones are the farthest.
    assert_eq!(
        spread(true, Z, -10.0),
        [
            still,
            [0.0, 0.0, -5.0],
            [0.0, 0.0, -18.0],
            [4.0, 0.0, -18.0]
        ]
    );
    // Across the line all lie at one height.
    assert_eq!(
        spread(true, Y, 10.0),
        [still, [0.0, 10.0, 5.0], [0.0, 10.0, 2.0], [4.0, 10.0, 2.0]]
    );
}

/// A post of `diameter` with the triangles the app gives a part before it places it.
fn post(diameter: f64) -> Arc<BuiltModel> {
    let post = source_rod(diameter / 2.0, 20.0);
    post.shape.triangulate(VIEW_DEFLECTION).unwrap();
    post
}

/// How far an even step along X moves a post of 8 mm and `other` beside it, both around one X.
/// `turn` turns the other about its own axis.
fn beside(other: Arc<BuiltModel>, turn: f64) -> [f64; 2] {
    let (first, second) = (data_id(), data_id());
    let mut turned = placed(2, second, [0.0, 30.0, 0.0], false);
    // The axis of a post lies at (0.5, 0.5) of its part.
    if turn == 180.0 {
        turned.placement.translation = [1.0, 31.0, 0.0];
        turned.placement.rotation_deg = [0.0, 0.0, turn];
    }
    let before = turned.placement.translation[0];
    let even = ExplodeStep {
        evenly: true,
        ..step(1, &[1, 2], X, 10.0)
    };
    let built = shown_apart(
        assembly_with(vec![placed(1, first, [0.0; 3], false), turned]),
        &Fixed::of(&[(first, post(8.0)), (second, other)]),
        vec![even],
    );
    let [(_, first), (_, second)] = shown(&built)[..] else {
        panic!("two parts are placed");
    };
    [first[0], second[0] - before]
}

#[test]
fn round_parts_beside_each_other_move_alike() {
    // The triangles of a round part put the middle of its box off its axis.
    let (min, max) = post(8.0).enclosing_box().unwrap();
    let off = (min[0] + max[0]) / 2.0 - 0.5;
    assert!(off.abs() > 1e-3, "off by {off}");

    for (other, turn) in [(post(10.0), 0.0), (post(8.0), 180.0)] {
        let [first, second] = beside(other, turn);
        assert!((first - 10.0).abs() < 1e-9, "{first}");
        assert!((second - 10.0).abs() < 1e-9, "{second}");
    }
}

#[test]
fn an_even_step_reads_as_this_version_saves_it() {
    let saved = r#"{"id":"00000000-0000-0000-0000-0000000000c9","instances":["00000000-0000-0000-0000-000000000002"],"along":{"of":null,"direction":[0.0,0.0,1.0]},"distance":10.0,"evenly":true}"#;
    let even = ExplodeStep {
        evenly: true,
        ..step(1, &[2], Z, 10.0)
    };
    assert_eq!(serde_json::from_str::<ExplodeStep>(saved).unwrap(), even);
    assert_eq!(serde_json::to_string(&even).unwrap(), saved);
}

#[test]
fn a_step_saved_before_even_ones_reads_as_it_was() {
    let before = step(1, &[2], Z, 10.0);
    let json = serde_json::to_string(&before).unwrap();
    assert!(!json.contains("evenly"), "{json}");
    assert_eq!(serde_json::from_str::<ExplodeStep>(&json).unwrap(), before);
}
