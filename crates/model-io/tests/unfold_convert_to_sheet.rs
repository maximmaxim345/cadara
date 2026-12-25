//! Hollow bodies the Convert to sheet step made into sheets, laid flat.
#![cfg(not(target_arch = "wasm32"))]

use model_io::flat::unfold::{Refused, Unfolded};
use modeling_module::operation::convert_to_sheet::ConvertToSheet;
use modeling_module::operation::sketch::Plane;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::topo::name::TopoRef;
use occara::shape::Shape;

#[path = "../../modeling-module/tests/common/hollow.rs"]
mod hollow;
use hollow::{
    assert_sound, boxed, converted, inward, propose, reference, shapes, sheet, tub, with, DOWN,
    FRONT, REFLEX, UP,
};

const K: f64 = 0.44;

#[track_caller]
fn assert_flat(built: &BuiltModel, bends: usize, what: &str) {
    assert_sound(built);
    let unfolded = Unfolded::of(&built.shape, None, K).expect("the part lies flat");
    assert!(unfolded.doubts.is_empty(), "{what}: {:?}", unfolded.doubts);
    assert_eq!(unfolded.bends.len(), bends, "{what}");
}

#[test]
fn every_shape_lies_flat_with_its_bends() {
    for (name, pd) in shapes() {
        let bends = converted(&pd, DOWN).bends.len();
        assert!(bends > 0, "{name}");
        assert_flat(&sheet(pd, DOWN).build(), bends, name);
    }
}

/// Every edge where two walls of `pd` meet, by the line on its outside.
fn wall_edges(built: &BuiltModel, face: &TopoRef) -> Vec<TopoRef> {
    let sheet = built.hollow_sheet(face).expect("it is hollow");
    let mut found = Vec::new();
    for edge in built.shape.edges() {
        let edge = reference(built, &Shape::from_edge(&edge));
        let (alone, missed) = sheet.settled(&[], std::slice::from_ref(&edge));
        // The other line of an edge found already takes it out again.
        let known = found.iter().any(|known: &TopoRef| {
            let both = [known.clone(), edge.clone()];
            sheet
                .settled(std::slice::from_ref(known), &both)
                .0
                .is_empty()
        });
        if !missed && !known {
            found.extend(alone);
        }
    }
    found
}

/// Bends every choice of edges of `pd` that holds its `walls` together, and counts them.
fn every_choice(pd: &PersistentData, edges: usize, walls: u32) -> usize {
    choices(pd, &converted(pd, DOWN), edges, walls, 1)
}

/// Bends each `nth` choice of edges of `pd` that holds its `walls` together with the sizes of `convert`, and
/// counts them all.
fn choices(
    pd: &PersistentData,
    convert: &ConvertToSheet,
    edges: usize,
    walls: u32,
    nth: usize,
) -> usize {
    let built = pd.build();
    let face = convert.face.as_ref().expect("it has a face");
    let all = wall_edges(&built, face);
    assert_eq!(all.len(), edges);
    let sheet = built.hollow_sheet(face).expect("it is hollow");
    let mut count = 0;
    for choice in (0u32..1 << edges).filter(|choice| choice.count_ones() == walls - 1) {
        let bends: Vec<TopoRef> = (0..edges)
            .filter(|edge| choice >> edge & 1 == 1)
            .map(|edge| all[edge].clone())
            .collect();
        // An edge that closes a ring takes the place of another.
        if sheet.settled(&[], &bends).0.len() < bends.len() {
            continue;
        }
        count += 1;
        if count % nth != 0 {
            continue;
        }
        let convert = ConvertToSheet {
            bends,
            ..convert.clone()
        };
        let what = format!("choice {choice:b}");
        assert_flat(
            &with(pd.clone(), convert).build(),
            walls as usize - 1,
            &what,
        );
    }
    count
}

#[test]
fn every_choice_of_edges_of_a_box_lies_flat() {
    assert_eq!(every_choice(&boxed(&[UP]), 8, 5), 45);
}

#[test]
fn every_choice_of_edges_of_a_box_with_a_lid_lies_flat() {
    assert_eq!(every_choice(&boxed(&[FRONT]), 8, 5), 45);
}

#[test]
fn every_choice_of_edges_with_a_leaning_wall_lies_flat() {
    let (_, leaning) = shapes().swap_remove(5);
    assert_eq!(every_choice(&leaning, 8, 5), 45);
}

/// A small radius beside a wide gap and the other way round, as `pd` with corners that are not square has walls
/// that end at different heights then.
fn at_any_size(pd: &PersistentData, edges: usize, walls: u32, count: usize, nth: usize) {
    for (bend_radius, gap, relief) in [(0.2, 1.9, 1.0), (4.0, 0.1, 3.0), (1.0, 1.0, 0.5)] {
        let convert = ConvertToSheet {
            bend_radius,
            gap,
            relief,
            ..converted(pd, DOWN)
        };
        assert_eq!(choices(pd, &convert, edges, walls, nth), count);
    }
}

#[test]
fn two_leaning_walls_lie_flat_at_any_size() {
    let corners = [(0.0, 0.0), (100.0, 0.0), (110.0, 40.0), (-8.0, 40.0)];
    at_any_size(&tub(Plane::XZ, &corners, 60.0), 8, 5, 45, 4);
}

#[test]
fn a_tub_with_five_walls_lies_flat_at_any_size() {
    let (_, five) = shapes().swap_remove(8);
    at_any_size(&five, 10, 6, 121, 10);
}

#[test]
fn a_small_bend_far_from_the_origin_is_round() {
    // A box of 60 x 40 mm turned by 37 degrees.
    let (sin, cos) = (0.6, 0.8);
    let corners = [(0.0, 0.0), (60.0, 0.0), (60.0, 40.0), (0.0, 40.0)];
    let turned = corners.map(|(x, y): (f64, f64)| {
        let across = x.mul_add(cos, -y * sin);
        (across + 1963.7, x.mul_add(sin, y * cos) - 1741.3)
    });
    let pd = tub(Plane::XY, &turned, 30.0);
    let convert = ConvertToSheet {
        bend_radius: 0.03,
        ..converted(&pd, DOWN)
    };
    assert_flat(&with(pd, convert).build(), 4, "far away");
}

#[test]
fn what_is_proposed_at_inward_corners_lies_flat_at_any_size() {
    for (name, pd) in inward() {
        let built = pd.build();
        for (bend_radius, gap) in [(2.0, 0.5), (0.2, 1.5), (5.0, 0.05)] {
            let mut convert = ConvertToSheet {
                bend_radius,
                gap,
                ..converted(&pd, DOWN)
            };
            propose(&built, &mut convert);
            let made = with(pd.clone(), convert).build();
            assert_sound(&made);
            let unfolded = Unfolded::of(&made.shape, None, K);
            let unfolded = unfolded.unwrap_or_else(|error| panic!("{name}: {}", error.why));
            assert!(unfolded.doubts.is_empty(), "{name}: {:?}", unfolded.doubts);
        }
    }
}

/// Bends each `nth` choice of the edges of `pd` and checks that the step warns just where Flat pattern refuses.
fn warned(pd: &PersistentData, walls: u32, nth: usize) -> [usize; 2] {
    let convert = converted(pd, DOWN);
    let built = pd.build();
    let face = convert.face.as_ref().expect("it has a face");
    let all = wall_edges(&built, face);
    let sheet = built.hollow_sheet(face).expect("it is hollow");
    let choices = (0u32..1 << all.len()).filter(|choice| choice.count_ones() == walls - 1);
    let choices = choices.map(|choice| {
        let bends = (0..all.len()).filter(|edge| choice >> edge & 1 == 1);
        bends.map(|edge| all[edge].clone()).collect::<Vec<_>>()
    });
    let whole = choices.filter(|bends| sheet.settled(&[], bends).0.len() == bends.len());
    let mut found = [0; 2];
    for bends in whole.step_by(nth) {
        let convert = ConvertToSheet {
            bends,
            ..convert.clone()
        };
        let made = with(pd.clone(), convert).build();
        assert!(made.errors.is_empty(), "{}", made.errors[0]);
        let overlaps = match Unfolded::of(&made.shape, None, K) {
            Ok(_) => false,
            Err(error) => {
                assert_eq!(error.why, Refused::Overlap);
                true
            }
        };
        assert_eq!(made.warnings.len(), usize::from(overlaps));
        found[usize::from(overlaps)] += 1;
    }
    found
}

#[test]
fn a_choice_of_edges_warns_just_where_two_walls_would_share_a_spot() {
    let found = warned(&tub(Plane::XY, &REFLEX, 40.0), 7, 9);
    assert!(found[0] > 5 && found[1] > 5, "{found:?}");
}
