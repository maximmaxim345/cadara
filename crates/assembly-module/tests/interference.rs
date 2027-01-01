mod common;

use assembly_module::interference::{compare, serve, Check, Gap, Kept, Overlap, Piece, PieceId};
use common::{cube, source_cube, source_rod, source_tube};
use modeling_module::body::PartId;
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::coil::{Coil, CoilSection, CoilSize};
use modeling_module::operation::extrude::{ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{Plane, SketchEntity, SketchPlane};
use modeling_module::operation::thread_step::{ThreadLength, ThreadStep};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use nalgebra::Isometry3;
use occara::geom::Point;
use occara::shape::{Compound, Edge, Shape, SurfaceType, Wire};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

fn occurrence(id: u128, source: &Arc<BuiltModel>, [x, y, z]: [f64; 3]) -> Occurrence {
    Occurrence {
        id: Uuid::from_u128(id),
        data: common::data_id(),
        source: Arc::clone(source),
        drawn: None,
        placement: Isometry3::translation(x, y, z),
        grounded: false,
        shown: true,
        file_color: None,
        copy: None,
        document: None,
    }
}

fn placed(id: u128, source: &Arc<BuiltModel>, at: [f64; 3]) -> Piece {
    Piece::from(&occurrence(id, source, at))
}

fn instance(id: u128) -> PieceId {
    PieceId::Instance(Uuid::from_u128(id))
}

fn gap(overlap: &Overlap) -> Gap {
    match overlap {
        Overlap::Clear(gap) => *gap,
        other => panic!("expected a gap, got {other:?}"),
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

    assert!(matches!(overlap, Overlap::Contact(_)), "{overlap:?}");
}

#[test]
fn pin_seated_in_a_hole_of_its_size_is_in_contact() {
    let tube = source_tube();
    let pin = source_rod(0.2, 4.0);
    let overlap = compare(
        &placed(1, &tube, [0.0; 3]),
        &placed(2, &pin, [0.0, 0.0, -1.0]),
    );

    assert!(matches!(overlap, Overlap::Contact(_)), "{overlap:?}");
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

    assert!(matches!(overlap, Overlap::Contact(_)), "{overlap:?}");
}

#[test]
fn space_the_solids_of_one_part_share_counts_once() {
    let cube = source_cube();
    let shifted = occurrence(9, &cube, [0.5, 0.0, 0.0])
        .placed_shape()
        .unwrap();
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
        0.0,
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
    let check = Check::new(parts, Some(&instance(2)), 0.0, &mut Kept::default());

    let pairs: Vec<[PieceId; 2]> = check.pairs().into_iter().map(|p| p.parts).collect();
    assert_eq!(pairs.len(), 2);
    assert!(pairs.iter().all(|p| p.contains(&instance(2))));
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
        0.0,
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
        0.0,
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
        let check = Check::new(shown, None, 0.0, &mut kept);
        check.run();
        check.keep(&mut kept);
    }

    let again = Check::new(parts, None, 0.0, &mut kept);

    assert_eq!(again.compared(), 0);
    assert!(again.done());
}

#[test]
fn parts_apart_have_the_gap_between_their_closest_points() {
    let cube = source_cube();
    let overlap = compare(
        &placed(1, &cube, [0.0; 3]),
        &placed(2, &cube, [1.15, 0.0, 0.0]),
    );

    let gap = gap(&overlap);
    assert!((gap.distance - 0.15).abs() < 1e-9, "{gap:?}");
    let [on_first, on_second] = gap.ends;
    assert!((on_first[0] - 1.0).abs() < 1e-9, "{gap:?}");
    assert!((on_second[0] - 1.15).abs() < 1e-9, "{gap:?}");
}

#[test]
fn pin_in_a_wider_hole_has_the_gap_around_it() {
    let overlap = compare(
        &placed(1, &source_tube(), [0.0; 3]),
        &placed(2, &source_rod(0.15, 4.0), [0.0, 0.0, -1.0]),
    );

    let gap = gap(&overlap);
    assert!((gap.distance - 0.05).abs() < 1e-9, "{gap:?}");
}

#[test]
fn pairs_apart_are_compared_within_the_reach_of_the_check_only() {
    let cube = source_cube();
    let parts = vec![
        placed(1, &cube, [0.0; 3]),
        placed(2, &cube, [1.1, 0.0, 0.0]),
        placed(3, &cube, [2.4, 0.0, 0.0]),
    ];
    let mut kept = Kept::default();
    let near = Check::new(parts.clone(), None, 0.2, &mut kept);
    near.run();
    near.keep(&mut kept);
    let wider = Check::new(parts, None, 0.5, &mut kept);
    wider.run();

    assert_eq!(near.progress(), (1, 1));
    assert_eq!(wider.progress(), (2, 2));
    assert_eq!(wider.compared(), 1);
}

#[test]
fn bodies_of_a_part_are_checked_without_the_hidden_ones() {
    let mut source = PersistentData::default();
    for (x, step) in [(0.0, 1), (1.1, 3), (2.2, 5)] {
        cube(&mut source, x, step);
    }
    let part = Arc::new(source.build());
    let hidden = BTreeSet::from([PartId::Body(part.bodies[2].id.clone())]);

    let shown = Piece::shown(&part, &hidden);

    let ids: Vec<_> = shown.iter().map(|piece| piece.id.clone()).collect();
    assert_eq!(
        ids,
        [0, 1].map(|i: usize| PieceId::Body(part.bodies[i].id.clone()))
    );
    let check = Check::new(shown, None, 0.2, &mut Kept::default());
    check.run();
    let pairs = check.pairs();
    let gap = gap(pairs[0].overlap.as_ref().unwrap());
    assert!((gap.distance - 0.1).abs() < 1e-9, "{gap:?}");
}

/// Serves `check` as a worker would, landing what it replies.
fn serve_check(check: &Check) {
    let request = check.request().unwrap();
    serve(&request, |reply| check.land(Some(&reply))).unwrap();
}

#[test]
fn served_check_finds_what_this_thread_finds() {
    let cube = source_cube();
    let sheet = Arc::new(BuiltModel {
        shape: Shape::from_face(&cube.shape.faces().next().unwrap()),
        ..(*cube).clone()
    });
    let parts = vec![
        placed(1, &cube, [0.0; 3]),
        placed(2, &cube, [0.5, 0.0, 0.0]),
        placed(3, &cube, [-1.0, 0.0, 0.0]),
        placed(4, &source_rod(0.1, 0.5), [2.0, 0.5, 0.0]),
        placed(5, &sheet, [0.0, 0.0, 3.0]),
    ];
    let own = Check::new(parts.clone(), None, 5.0, &mut Kept::default());
    own.run();
    let served = Check::new(parts, None, 5.0, &mut Kept::default());
    serve_check(&served);

    assert!(served.done());
    assert_eq!(served.progress(), (10, 10));
    for (own, served) in own.pairs().iter().zip(served.pairs()) {
        match (own.overlap.as_ref().unwrap(), served.overlap.unwrap()) {
            (Overlap::Clear(own), Overlap::Clear(served)) => assert_eq!(*own, served),
            (Overlap::Contact(own), Overlap::Contact(served)) => assert_eq!(*own, served),
            (
                Overlap::Interference { volume, solid },
                Overlap::Interference {
                    volume: served,
                    solid: served_solid,
                },
            ) => {
                assert_eq!(*volume, served);
                assert_eq!(
                    solid.bounding_box().unwrap(),
                    served_solid.bounding_box().unwrap()
                );
            }
            (own, served) => panic!("{own:?} was served as {served:?}"),
        }
    }
}

#[test]
fn pair_a_worker_broke_down_on_is_compared_again_by_the_next_check() {
    let cube = source_cube();
    let parts = vec![
        placed(1, &cube, [0.0; 3]),
        placed(2, &cube, [0.5, 0.0, 0.0]),
        placed(3, &cube, [0.75, 0.0, 0.0]),
    ];
    let mut kept = Kept::default();
    let check = Check::new(parts.clone(), None, 0.0, &mut kept);
    check.land(None);
    serve_check(&check);

    let pairs = check.pairs();
    assert!(check.done() && check.broke_down());
    assert!(matches!(pairs[0].overlap, Some(Overlap::BrokeDown)));
    assert_volume(pairs[1].overlap.as_ref().unwrap(), 0.25);
    assert_volume(pairs[2].overlap.as_ref().unwrap(), 0.75);

    check.keep(&mut kept);
    let again = Check::new(parts, None, 0.0, &mut kept);
    assert_eq!(again.progress(), (2, 3));
    serve_check(&again);
    assert!(!again.broke_down());
    assert_volume(again.pairs()[0].overlap.as_ref().unwrap(), 0.5);
}

#[test]
fn released_results_stay_known_while_their_model_lives() {
    let cube = source_cube();
    let parts = vec![
        placed(1, &cube, [0.0; 3]),
        placed(2, &cube, [0.5, 0.0, 0.0]),
    ];
    let mut kept = Kept::default();
    let check = Check::new(parts.clone(), None, 0.0, &mut kept);
    check.run();
    check.keep(&mut kept);

    kept.release();

    assert!(Check::new(parts, None, 0.0, &mut kept).done());
}

#[test]
fn pair_that_lands_after_the_check_stopped_is_dropped() {
    let cube = source_cube();
    let parts = vec![
        placed(1, &cube, [0.0; 3]),
        placed(2, &cube, [0.5, 0.0, 0.0]),
    ];
    let check = Check::new(parts, None, 0.0, &mut Kept::default());
    let request = check.request().unwrap();
    check.stop();
    serve(&request, |reply| check.land(Some(&reply))).unwrap();

    assert_eq!(check.progress(), (0, 1));
}

/// Adds the solid of `outline`, given along X and away from it, turned around X.
fn turned(part: &mut PersistentData, id: u128, mode: ExtrudeMode, outline: &[(f64, f64)]) {
    let points = (id..).zip(outline).map(|(i, (x, y))| (i, *x, *y));
    let corners = (id..).take(outline.len());
    let lines = corners.clone().zip(corners.cycle().skip(1));
    let lines = (id + 20..).zip(lines).map(|(line, ends)| {
        let [start, end] = <[u128; 2]>::from(ends).map(Uuid::from_u128);
        (line, SketchEntity::Line { start, end })
    });
    let mut sketch = common::sketch(points.collect(), lines.collect());
    sketch.plane = SketchPlane::World(Plane::XZ);
    common::add(part, id + 50, ModelingOperation::Sketch(sketch));
    let turn = Revolve {
        sketch_id: Uuid::from_u128(id + 50),
        axis: Some(Axis::world(WorldAxis::X)),
        angle: std::f64::consts::TAU,
        mode,
        owns_faces: false,
        regions: RegionSelection::All,
        extent: RevolveExtent::OneSide,
    };
    common::add(part, id + 51, ModelingOperation::Revolve(turn));
}

/// Cuts an M12 x 3 thread into the round face around X of `radius`.
fn threaded(part: &mut PersistentData, radius: f64, play: f64, length: ThreadLength) {
    let before = part.build();
    let is_wall = |surface| matches!(surface, Some(SurfaceType::Cylinder { radius: r, .. }) if (r - radius).abs() < 1e-6);
    let wall = before.shape.faces().find(|f| is_wall(f.surface_type()));
    let wall = common::reference(&before, &Shape::from_face(&wall.unwrap()));
    let thread = ThreadStep {
        faces: vec![wall],
        diameter: 12.0,
        pitch: 3.0,
        length,
        play,
        ..ThreadStep::default()
    };
    common::add(part, 40, ModelingOperation::Thread(thread));
}

/// The cap's thread ends half a millimeter before its wider bore, so the screw cuts into that ring at
/// every angle. The kernel finds no shared solid at some of them.
#[test]
fn threads_that_cut_into_each_other_are_never_a_contact() {
    let built = |part: &PersistentData| {
        let built = part.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        Arc::new(built)
    };
    let mut screw = PersistentData::default();
    let outline = [
        (-245.0, 0.0),
        (-245.0, 12.0),
        (-261.0, 13.0),
        (-261.0, 6.0),
        (-285.0, 6.0),
        (-285.0, 0.0),
    ];
    turned(&mut screw, 100, ExtrudeMode::NewBody, &outline);
    threaded(&mut screw, 6.0, 0.1, ThreadLength::WholeFace);
    let mut cap = PersistentData::default();
    let outline = [(-266.0, 0.0), (-266.0, 13.0), (-296.0, 13.0), (-296.0, 0.0)];
    turned(&mut cap, 100, ExtrudeMode::NewBody, &outline);
    let core = [(-265.0, 0.0), (-265.0, 5.2), (-291.0, 5.2), (-291.0, 0.0)];
    turned(&mut cap, 200, ExtrudeMode::Subtract, &core);
    threaded(&mut cap, 5.2, 0.25, ThreadLength::Distance { length: 12.0 });
    let bore = [(-278.5, 0.0), (-278.5, 6.3), (-291.0, 6.3), (-291.0, 0.0)];
    turned(&mut cap, 300, ExtrudeMode::Subtract, &bore);
    let (screw, cap) = (built(&screw), built(&cap));
    let at = |degrees: f64| {
        let mut cap = occurrence(2, &cap, [0.0; 3]);
        cap.placement = Isometry3::rotation(nalgebra::Vector3::x() * degrees.to_radians());
        compare(&placed(1, &screw, [0.0; 3]), &Piece::from(&cap))
    };

    let shared = volume(&at(180.0));
    assert!((50.0..65.0).contains(&shared), "{shared}");
    for lost in [40.0, 80.0] {
        let found = at(lost);
        assert!(
            matches!(found, Overlap::Failed | Overlap::Interference { .. }),
            "{found:?}"
        );
    }
}
