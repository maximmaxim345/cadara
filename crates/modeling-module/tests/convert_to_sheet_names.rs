//! The names of what the Convert to sheet step makes, which later steps hold on to.

use modeling_module::operation::convert_to_sheet::ConvertToSheet;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::topo::name::{NameTag, ReliefWall, TopoRef};
use occara::shape::Shape;

mod common;
use common::hollow::{
    assert_sound, boxed, converted, edge_at, reference, shapes, with, DOWN, FRONT, RADIUS, UP,
};

/// The corners of the box around `face`.
fn place(face: &Shape) -> Vec<f64> {
    let (min, max) = face.bounding_box().expect("the face has a size");
    min.into_iter().chain(max).collect()
}

/// Checks that every face of `built` has the name it has in `other`.
#[track_caller]
fn assert_named_alike(built: &BuiltModel, other: &BuiltModel, what: &str) {
    assert_eq!(built.shape.faces().count(), other.shape.faces().count());
    for face in built.shape.faces() {
        let face = Shape::from_face(&face);
        let name = built.names.name_of(&face).expect("every face has a name");
        let at = place(&face);
        let is_there = other.names.resolve(name).iter().any(|same| {
            let mut apart = place(&same.shape).into_iter().zip(&at);
            apart.all(|(a, b)| (a - b).abs() < 1e-3)
        });
        assert!(is_there, "{what}: {name:?} is elsewhere");
    }
}

fn picked_in_order(
    pd: &PersistentData,
    convert: &ConvertToSheet,
    order: impl Fn(&mut Vec<TopoRef>),
) -> BuiltModel {
    let mut convert = convert.clone();
    order(&mut convert.bends);
    let built = with(pd.clone(), convert).build();
    assert_sound(&built);
    built
}

#[test]
fn the_order_of_the_picks_changes_no_name() {
    for (what, pd) in shapes() {
        let convert = converted(&pd, DOWN);
        let built = with(pd.clone(), convert.clone()).build();
        assert_sound(&built);
        for turn in 1..convert.bends.len() {
            let other = picked_in_order(&pd, &convert, |bends| bends.rotate_left(turn));
            assert_named_alike(&built, &other, what);
        }
        let other = picked_in_order(&pd, &convert, |bends| bends.reverse());
        assert_named_alike(&built, &other, what);
    }
}

/// Every flat side of every wall of `pd`.
fn sides(pd: &PersistentData) -> Vec<TopoRef> {
    let built = pd.build();
    let faces = built.shape.faces();
    let faces = faces.map(|face| reference(&built, &Shape::from_face(&face)));
    faces
        .filter(|face| built.hollow_sheet(face).is_some())
        .collect()
}

#[test]
fn the_face_that_stays_changes_no_name() {
    for (what, pd) in shapes() {
        if !["box", "lid", "wall leaning out", "slanted in plan"].contains(&what) {
            continue;
        }
        // From the front of a box the upright edges bend too, between two walls that both meet the floor.
        let outs: &[_] = if what == "box" {
            &[DOWN, FRONT]
        } else {
            &[DOWN]
        };
        for out in outs {
            let convert = converted(&pd, *out);
            let built = with(pd.clone(), convert.clone()).build();
            assert_sound(&built);
            let sides = sides(&pd);
            assert!(sides.len() >= 2 * (convert.bends.len() + 1), "{what}");
            for face in sides {
                let other = ConvertToSheet {
                    face: Some(face),
                    ..convert.clone()
                };
                let other = with(pd.clone(), other).build();
                assert_sound(&other);
                assert_named_alike(&built, &other, what);
            }
        }
    }
}

#[test]
fn both_lines_of_an_edge_name_its_bend_alike_in_any_order() {
    let pd = boxed(&[UP]);
    let hollow = pd.build();
    let mut convert = converted(&pd, DOWN);
    for lines in [
        [[50.0, 0.0, 0.0], [50.0, 2.0, 2.0]],
        [[0.0, 30.0, 0.0], [2.0, 30.0, 2.0]],
    ] {
        for line in lines.map(|at| edge_at(&hollow, at)) {
            if !convert.bends.contains(&line) {
                convert.bends.push(line);
            }
        }
    }
    assert_eq!(convert.bends.len(), 6);
    let built = with(pd.clone(), convert.clone()).build();
    assert_sound(&built);
    let other = picked_in_order(&pd, &convert, |bends| bends.reverse());
    assert_named_alike(&built, &other, "both lines");
}

#[test]
fn a_relief_between_bends_that_meet_wide_ends_as_deep_as_it_is_wide() {
    let (what, pd) = shapes().pop().expect("there are shapes");
    assert_eq!(what, "eight walls");
    let convert = converted(&pd, DOWN);
    assert_eq!(convert.bends.len(), 8);
    let built = with(pd, convert).build();
    assert_sound(&built);
    let backs = built.shape.faces().filter(|face| {
        let name = built.names.name_of(&Shape::from_face(face));
        let tag = &name.expect("every face has a name").tag;
        let wall = ReliefWall::Back;
        matches!(tag, NameTag::FlangeRelief { wall: own, .. } if *own == wall)
    });
    // One in the floor at each corner, and none reaches the middle.
    let ends: Vec<Vec<f64>> = backs.map(|face| place(&Shape::from_face(&face))).collect();
    assert_eq!(ends.len(), 8);
    let near = 96.568_542_494 / 2.0 - 3.0 * RADIUS - 20.0;
    for end in ends {
        let off = [0, 1].map(|axis| (f64::midpoint(end[axis], end[axis + 3]) - 48.284_271).abs());
        assert!(off[0].max(off[1]) > near, "{off:?}");
    }
}
