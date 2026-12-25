mod common;

use assembly_module::interference::{compare, Check, Kept, Overlap};
use common::{source_cube, source_rod, source_tube};
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::coil::{Coil, CoilSection, CoilSize};
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use nalgebra::Isometry3;
use occara::geom::Point;
use occara::shape::{Compound, Edge, Shape, Wire};
use std::sync::Arc;
use uuid::Uuid;

fn placed(id: u128, source: &Arc<BuiltModel>, [x, y, z]: [f64; 3]) -> Occurrence {
    Occurrence {
        id: Uuid::from_u128(id),
        data: common::data_id(),
        source: Arc::clone(source),
        drawn: None,
        placement: Isometry3::translation(x, y, z),
        grounded: false,
        shown: true,
        copy: None,
        document: None,
    }
}

fn volume(overlap: &Overlap) -> f64 {
    match overlap {
        Overlap::Interference { volume, .. } => *volume,
        other => panic!("expected an interference, got {other:?}"),
    }
}

fn assert_volume(overlap: &Overlap, expected: f64) {
    let actual = volume(overlap);
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

#[test]
fn overlapping_cubes_share_the_volume_of_their_overlap() {
    let cube = source_cube();
    let overlap = compare(&placed(1, &cube, [0.0; 3]), &placed(2, &cube, [0.5; 3]));

    assert_volume(&overlap, 0.125);
}

#[test]
fn touching_cubes_are_in_contact() {
    let cube = source_cube();
    let overlap = compare(
        &placed(1, &cube, [0.0; 3]),
        &placed(2, &cube, [1.0, 0.3, 0.0]),
    );

    assert!(matches!(overlap, Overlap::Contact), "{overlap:?}");
}

#[test]
fn pin_seated_in_a_hole_of_its_size_is_in_contact() {
    let tube = source_tube();
    let pin = source_rod(0.2, 4.0);
    let overlap = compare(
        &placed(1, &tube, [0.0; 3]),
        &placed(2, &pin, [0.0, 0.0, -1.0]),
    );

    assert!(matches!(overlap, Overlap::Contact), "{overlap:?}");
}

#[test]
fn pin_a_tenth_of_a_millimeter_too_wide_interferes() {
    let tube = source_tube();
    let pin = source_rod(0.25, 4.0);
    let overlap = compare(
        &placed(1, &tube, [0.0; 3]),
        &placed(2, &pin, [0.0, 0.0, -1.0]),
    );

    assert_volume(
        &overlap,
        std::f64::consts::PI * (0.25f64.powi(2) - 0.2f64.powi(2)) * 2.0,
    );
}

#[test]
fn a_spring_shares_all_of_its_wire_with_the_blocks_above_and_below_a_height() {
    let mut spring = PersistentData::default();
    let coil = Coil {
        axis: Some(Axis::world(WorldAxis::Z)),
        diameter: 40.0,
        revolutions: 3.0,
        size: CoilSize::Pitch { pitch: 6.0 },
        section: CoilSection::Circle,
        section_size: 1.5,
        mode: ExtrudeMode::NewBody,
        profile: None,
    };
    common::add(&mut spring, 1, ModelingOperation::Coil(coil));
    let spring = Arc::new(spring.build());
    let block = source_rod(50.0, 100.0);
    let shared = |z: f64| {
        volume(&compare(
            &placed(1, &spring, [0.0; 3]),
            &placed(2, &block, [0.0, 0.0, z]),
        ))
    };
    let (sum, wire) = (shared(2.0) + shared(-98.0), spring.shape.volume());
    assert!((sum - wire).abs() < 1e-6 * wire, "{sum} != {wire}");
}

#[test]
fn part_placed_twice_on_itself_shares_all_of_its_volume() {
    let cube = source_cube();
    let overlap = compare(&placed(1, &cube, [0.0; 3]), &placed(2, &cube, [0.0; 3]));

    assert_volume(&overlap, 1.0);
}

#[test]
fn part_inside_another_without_touching_its_faces_interferes() {
    let cube = source_cube();
    let rod = source_rod(0.1, 0.5);
    let overlap = compare(
        &placed(1, &cube, [0.0; 3]),
        &placed(2, &rod, [0.0, 0.0, 0.25]),
    );

    assert_volume(&overlap, std::f64::consts::PI * 0.01 * 0.5);
}

#[test]
fn open_face_crossing_a_solid_touches_it() {
    let cube = source_cube();
    let corners =
        [(-1.0, -1.0), (2.0, -1.0), (2.0, 2.0), (-1.0, 2.0)].map(|(x, y)| Point::new(x, y, 0.5));
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let face = Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap();
    let sheet = Arc::new(BuiltModel {
        shape: Shape::from_face(&face),
        ..(*cube).clone()
    });
    let overlap = compare(&placed(1, &sheet, [0.0; 3]), &placed(2, &cube, [0.0; 3]));

    assert!(matches!(overlap, Overlap::Contact), "{overlap:?}");
}

#[test]
fn space_the_solids_of_one_part_share_counts_once() {
    let cube = source_cube();
    let shifted = placed(9, &cube, [0.5, 0.0, 0.0]).placed_shape().unwrap();
    let two_cubes = Arc::new(BuiltModel {
        shape: Compound::builder().add(&cube.shape).add(&shifted).build(),
        ..(*cube).clone()
    });
    let overlap = compare(
        &placed(1, &two_cubes, [0.0; 3]),
        &placed(2, &cube, [0.25, 0.0, 0.0]),
    );

    assert_volume(&overlap, 1.0);
}

#[test]
fn parts_far_apart_are_never_compared() {
    let cube = source_cube();
    let check = Check::new(
        vec![
            placed(1, &cube, [0.0; 3]),
            placed(2, &cube, [5.0, 0.0, 0.0]),
        ],
        None,
        &mut Kept::default(),
    );

    assert_eq!(check.progress(), (0, 0));
    assert!(check.done());
}

#[test]
fn check_against_one_part_holds_only_its_pairs() {
    let cube = source_cube();
    let parts = vec![
        placed(1, &cube, [0.0; 3]),
        placed(2, &cube, [0.5, 0.0, 0.0]),
        placed(3, &cube, [0.25, 0.0, 0.0]),
    ];
    let check = Check::new(parts, Some(Uuid::from_u128(2)), &mut Kept::default());

    let pairs: Vec<[Uuid; 2]> = check.pairs().into_iter().map(|p| p.parts).collect();
    assert_eq!(pairs.len(), 2);
    assert!(pairs.iter().all(|p| p.contains(&Uuid::from_u128(2))));
}

#[test]
fn check_after_one_part_moved_compares_only_the_pairs_with_it() {
    let cube = source_cube();
    let mut kept = Kept::default();
    let first = Check::new(
        vec![
            placed(1, &cube, [0.0; 3]),
            placed(2, &cube, [0.5, 0.0, 0.0]),
            placed(3, &cube, [0.75, 0.0, 0.0]),
        ],
        None,
        &mut kept,
    );
    first.run();
    first.keep(&mut kept);

    let second = Check::new(
        vec![
            placed(1, &cube, [0.0; 3]),
            placed(2, &cube, [0.5, 0.0, 0.0]),
            placed(3, &cube, [0.75, 0.5, 0.0]),
        ],
        None,
        &mut kept,
    );
    second.run();

    assert_eq!(first.compared(), 3);
    assert_eq!(second.compared(), 2);
    assert_eq!(second.progress(), (3, 3));
}

#[test]
fn check_after_a_part_was_hidden_and_shown_again_compares_nothing() {
    let cube = source_cube();
    let parts = vec![
        placed(1, &cube, [0.0; 3]),
        placed(2, &cube, [0.5, 0.0, 0.0]),
        placed(3, &cube, [0.75, 0.0, 0.0]),
    ];
    let mut kept = Kept::default();
    for shown in [parts.clone(), vec![parts[0].clone(), parts[2].clone()]] {
        let check = Check::new(shown, None, &mut kept);
        check.run();
        check.keep(&mut kept);
    }

    let again = Check::new(parts, None, &mut kept);

    assert_eq!(again.compared(), 0);
    assert!(again.done());
}
