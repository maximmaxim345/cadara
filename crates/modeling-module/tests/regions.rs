// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::SketchChange;
use modeling_module::operation::sketch::{
    compute_regions, Plane, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch::{PlaneFrame, SketchPlane};
use modeling_module::operation::{sketch_edit, ModelingChange, ModelingOperation};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::profile::build_profile;
use modeling_module::profile::RegionRef;
use modeling_module::session_data::Rollback;
use modeling_module::step_error::{ProfileError, ProfileFeature, WalkError};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{rect_sketch, saved_part_at};

fn pt(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

fn sketch_id() -> Uuid {
    Uuid::from_u128(2000)
}

fn overlapping_circles() -> Sketch {
    Sketch {
        points: vec![
            (Uuid::from_u128(1), pt(0.0, 0.0)),
            (Uuid::from_u128(2), pt(0.6, 0.0)),
        ],
        entities: vec![
            (
                Uuid::from_u128(11),
                SketchEntity::Circle {
                    center: Uuid::from_u128(1),
                    radius: 1.0,
                },
            ),
            (
                Uuid::from_u128(12),
                SketchEntity::Circle {
                    center: Uuid::from_u128(2),
                    radius: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    }
}

fn square_with_hole() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let mut sketch = Sketch {
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| (Uuid::from_u128(1 + i as u128), pt(*x, *y)))
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(11 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    };
    sketch.points.push((Uuid::from_u128(5), pt(0.5, 0.5)));
    sketch.entities.push((
        Uuid::from_u128(15),
        SketchEntity::Circle {
            center: Uuid::from_u128(5),
            radius: 0.25,
        },
    ));
    sketch
}

#[test]
fn overlapping_circles_expose_three_regions() {
    let sketch = overlapping_circles();
    let regions = compute_regions(sketch_id(), &sketch, &ResolvedFrame::world(Plane::XY)).unwrap();
    assert_eq!(regions.len(), 3);

    // Boundaries carry the exact profile fragment keys of each region.
    let profile = build_profile(sketch_id(), &sketch);
    for (computed, profiled) in regions.iter().zip(&profile.regions) {
        assert_eq!(computed.key, profiled.key);
        assert_eq!(
            computed.key.boundary.len(),
            2,
            "lens and crescents have two arcs"
        );
    }
}

#[test]
fn lone_points_leave_regions_and_their_keys_unchanged() {
    let keys = |sketch: &Sketch| {
        compute_regions(sketch_id(), sketch, &ResolvedFrame::world(Plane::XY))
            .unwrap()
            .into_iter()
            .map(|region| region.key)
            .collect::<Vec<_>>()
    };
    let plain = overlapping_circles();
    let mut dotted = plain.clone();
    let crossing = (0.3, 0.91_f64.sqrt());
    // Listed first, so it comes before the circles' own points wherever they meet.
    for (i, (x, y)) in [crossing, (0.3, 0.0), (-1.0, 0.0), (0.6, 0.0)]
        .into_iter()
        .enumerate()
    {
        dotted
            .points
            .insert(0, (Uuid::from_u128(100 + i as u128), pt(x, y)));
    }
    assert_eq!(dotted.lone_points().len(), 4);
    assert_eq!(keys(&dotted), keys(&plain));
}

#[test]
fn square_with_hole_boundaries_are_attributed() {
    let sketch = square_with_hole();
    let regions = compute_regions(sketch_id(), &sketch, &ResolvedFrame::world(Plane::XY)).unwrap();
    assert_eq!(regions.len(), 2);

    let circle = Uuid::from_u128(15);
    let ring = regions
        .iter()
        .find(|r| r.key.boundary.len() == 5)
        .expect("ring bounded by 4 lines and the circle");
    assert_eq!(
        ring.key
            .boundary
            .iter()
            .filter(|k| k.entity == circle)
            .count(),
        1
    );
    assert_eq!(
        ring.key
            .boundary
            .iter()
            .filter(|k| k.entity != circle)
            .count(),
        4
    );
    let disk = regions
        .iter()
        .find(|r| r.key.boundary.len() == 1)
        .expect("disk bounded by the circle only");
    assert_eq!(disk.key.boundary[0].entity, circle);
}

const SKETCH_STEP: u128 = 100;
const EXTRUDE_STEP: u128 = 200;
const DEPTH: f64 = 0.5;

fn add_step(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: "x".into(),
        operation,
        part_number: None,
    }));
}

/// Region reference for the region of `sketch` containing `probe`.
fn region_ref_at(sketch: &Sketch, probe: Point2D) -> RegionRef {
    let regions = compute_regions(
        Uuid::from_u128(SKETCH_STEP),
        sketch,
        &ResolvedFrame::world(Plane::XY),
    )
    .unwrap();
    let profile = modeling_module::profile::build_profile(Uuid::from_u128(SKETCH_STEP), sketch);
    let region = profile
        .region_containing(probe)
        .expect("a region contains the probe");
    let hit = regions
        .iter()
        .find(|r| r.key == region.key)
        .expect("computed regions cover the profile");
    RegionRef::new(hit.key.clone(), probe)
}

fn model_with_selected_region(sketch: Sketch, probe: Point2D) -> PersistentData {
    let reference = region_ref_at(&sketch, probe);
    let mut pd = PersistentData::default();
    add_step(&mut pd, SKETCH_STEP, ModelingOperation::Sketch(sketch));
    add_step(
        &mut pd,
        EXTRUDE_STEP,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH_STEP),
            extent: ExtrudeExtent::Blind { depth: DEPTH },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::Regions(vec![reference]),
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    pd
}

#[test]
fn extrude_lens_of_two_circles_only() {
    let pd = model_with_selected_region(overlapping_circles(), Point2D::new(0.3, 0.0));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);

    let lens_area = 2.0f64.mul_add(0.3f64.acos(), -(0.3 * (4.0f64 - 0.36).sqrt()));
    let mass = built.shape.volume();
    assert!(
        (mass - lens_area * DEPTH).abs() < 0.02 * lens_area * DEPTH,
        "lens solid mass: {mass}"
    );
    assert!(mass < PI * DEPTH, "smaller than either full cylinder");
}

#[test]
fn extrude_ring_cuts_hole() {
    let pd = model_with_selected_region(square_with_hole(), Point2D::new(0.1, 0.1));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);

    let ring_area = PI.mul_add(-(0.25 * 0.25), 1.0);
    let mass = built.shape.volume();
    assert!(
        (mass - ring_area * DEPTH).abs() < 0.02 * ring_area * DEPTH,
        "ring solid mass: {mass}"
    );
}

#[test]
fn extrude_plate_cuts_rectangular_hole() {
    let mut sketch = square_with_hole();
    sketch.entities.retain(|(id, _)| *id != Uuid::from_u128(15));
    let corners = [(0.25, 0.25), (0.75, 0.25), (0.75, 0.5), (0.25, 0.5)];
    sketch.points.extend(
        corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| (Uuid::from_u128(21 + i as u128), pt(*x, *y))),
    );
    sketch.entities.extend((0..4u128).map(|i| {
        (
            Uuid::from_u128(31 + i),
            SketchEntity::Line {
                start: Uuid::from_u128(21 + i),
                end: Uuid::from_u128(21 + (i + 1) % 4),
            },
        )
    }));
    let pd = model_with_selected_region(sketch, Point2D::new(0.1, 0.1));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);

    let plate_area = 1.0 - 0.5 * 0.25;
    let mass = built.shape.volume();
    assert!(
        (mass - plate_area * DEPTH).abs() < 1e-6,
        "plate solid mass: {mass}"
    );
}

#[test]
fn region_reference_survives_resize() {
    let mut pd = model_with_selected_region(overlapping_circles(), Point2D::new(0.3, 0.0));
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH_STEP),
        change: ModelingChange::Sketch(SketchChange::SetCircleRadius {
            id: Uuid::from_u128(11),
            radius: 1.2,
        }),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mass = built.shape.volume();
    assert!(mass > 0.0);
    // Still roughly a lens, far below the smaller cylinder's volume.
    assert!(mass < PI * DEPTH, "mass after resize: {mass}");
}

#[test]
fn dead_region_reports_error() {
    let mut pd = model_with_selected_region(overlapping_circles(), Point2D::new(0.3, 0.0));
    // Move the circles far apart (and away from the probe): no overlap left.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH_STEP),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(1),
            pos: Point2D::new(-5.0, 0.0),
        }),
    });
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH_STEP),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(2),
            pos: Point2D::new(5.0, 0.0),
        }),
    });
    let built = pd.build();
    assert_eq!(built.errors.len(), 1, "{:?}", built.errors);
    assert_eq!(built.errors[0].step, Uuid::from_u128(EXTRUDE_STEP));
    assert_eq!(
        built.errors[0].error,
        WalkError::Profile(ProfileError::MissingRegion(ProfileFeature::Extrude))
    );
}

#[test]
fn region_reference_survives_added_intersection() {
    let mut pd = model_with_selected_region(square_with_hole(), Point2D::new(0.5, 0.05));
    // A line crossing the square splits its boundary fragments, shifting
    // fragment ordinals on the affected entities.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH_STEP),
        change: ModelingChange::Sketch(SketchChange::AddPoint {
            id: Uuid::from_u128(6),
            point: pt(-0.5, 0.1),
        }),
    });
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH_STEP),
        change: ModelingChange::Sketch(SketchChange::AddPoint {
            id: Uuid::from_u128(7),
            point: pt(1.5, 0.1),
        }),
    });
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH_STEP),
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: Uuid::from_u128(16),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(6),
                end: Uuid::from_u128(7),
            },
        }),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // Both pieces of the split ring stay picked, the hole stays out.
    let ring = (1.0 - std::f64::consts::PI * 0.25 * 0.25) * DEPTH;
    let mass = built.shape.volume();
    assert!((mass - ring).abs() < 1e-6, "ring mass: {mass} vs {ring}");
}

/// An outer 10 x 10 rectangle around an inner 4 x 4 one, with the inner one extruded.
fn inner_block() -> PersistentData {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 1, (0.0, 0.0), (10.0, 10.0));
    let inner = rect_sketch(SketchPlane::World(Plane::XY), 101, (3.0, 3.0), (7.0, 7.0));
    sketch.points.extend(inner.points);
    sketch.entities.extend(inner.entities);
    model_with_selected_region(sketch, Point2D::new(4.5, 4.0))
}

fn draw_line(pd: &mut PersistentData, id: u128, from: (f64, f64), to: (f64, f64)) {
    for (point, at) in [(id, from), (id + 1, to)] {
        edit_sketch(
            pd,
            SketchChange::AddPoint {
                id: Uuid::from_u128(point),
                point: pt(at.0, at.1),
            },
        );
    }
    edit_sketch(
        pd,
        SketchChange::AddEntity {
            id: Uuid::from_u128(id + 2),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(id),
                end: Uuid::from_u128(id + 1),
            },
        },
    );
}

fn found_again(built: &BuiltModel) -> bool {
    built
        .warnings
        .iter()
        .any(|w| w.step == Uuid::from_u128(EXTRUDE_STEP) && w.message.contains("region changed"))
}

fn lost(built: &BuiltModel) -> bool {
    built.errors.iter().any(|e| {
        e.step == Uuid::from_u128(EXTRUDE_STEP)
            && e.error == WalkError::Profile(ProfileError::MissingRegion(ProfileFeature::Extrude))
    })
}

/// `pd` with its Extrude's pick as a project saved before `RegionRef::must_keep_half` holds it.
fn saved_before(pd: &PersistentData) -> PersistentData {
    let mut pd = pd.clone();
    let step = Uuid::from_u128(EXTRUDE_STEP);
    let picks = pd.steps().iter().find_map(|s| match &s.operation {
        ModelingOperation::Extrude(e) if s.id == step => Some(e.regions.clone()),
        _ => None,
    });
    let Some(RegionSelection::Regions(mut list)) = picks else {
        panic!("the Extrude picks regions");
    };
    for pick in &mut list {
        pick.must_keep_half = false;
    }
    pd.apply(ModelingTransaction::Edit {
        step_id: step,
        change: ModelingChange::Extrude(ExtrudeChange::SetRegions(RegionSelection::Regions(list))),
    });
    pd
}

#[test]
fn a_picked_inner_rectangle_stays_the_block_when_a_line_crosses_it() {
    let lines = [
        ((5.5, -1.0), (5.5, 11.0)),
        ((5.5, 2.0), (5.5, 8.0)),
        ((3.0, 7.0), (7.0, 3.0)),
    ];
    for (from, to) in lines {
        let mut pd = inner_block();
        draw_line(&mut pd, 500, from, to);
        for pd in [saved_before(&pd), pd] {
            let built = pd.build();
            let mass = built.shape.volume();
            assert!(
                (mass - 16.0 * DEPTH).abs() < 1e-6,
                "the inner block, not the frame, after a line from {from:?} to {to:?}: {mass}"
            );
            assert!(found_again(&built), "{:?}", built.warnings);
        }
    }
}

const CROSS: [((f64, f64), (f64, f64)); 2] = [((5.0, 3.0), (5.0, 7.0)), ((3.0, 5.0), (7.0, 5.0))];

/// The inner rectangle of `inner_block` without the outer one, picked.
fn lone_block() -> PersistentData {
    model_with_selected_region(
        rect_sketch(SketchPlane::World(Plane::XY), 101, (3.0, 3.0), (7.0, 7.0)),
        Point2D::new(4.5, 4.0),
    )
}

#[test]
fn a_picked_rectangle_cut_in_four_keeps_all_pieces() {
    let past_the_corners = [((5.0, 2.0), (5.0, 8.0)), ((2.0, 5.0), (8.0, 5.0))];
    for lines in [CROSS, past_the_corners] {
        let mut lone = lone_block();
        let mut framed = inner_block();
        for (id, (from, to)) in [500, 510].into_iter().zip(lines) {
            draw_line(&mut lone, id, from, to);
            draw_line(&mut framed, id, from, to);
        }
        let on_main = saved_before(&lone).build();
        assert!(on_main.errors.is_empty() && found_again(&on_main));
        assert_eq!(names(&lone.build()), names(&on_main));
        for pd in [lone, framed] {
            let built = pd.build();
            assert!(built.errors.is_empty(), "{:?}", built.errors);
            assert!(found_again(&built), "{:?}", built.warnings);
            let volume = built.shape.volume();
            assert!((volume - 16.0 * DEPTH).abs() < 1e-6, "{volume}");
        }
    }
}

/// `lone_block` picked with `count` lines ending on its walls from outside, which are deleted, and then cut in four.
fn cut_in_four_after_losing_starts(count: usize) -> BuiltModel {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 101, (3.0, 3.0), (7.0, 7.0));
    let touching = [
        ((4.0, 3.0), (4.0, 1.0)),
        ((7.0, 4.0), (9.0, 4.0)),
        ((6.0, 7.0), (6.0, 9.0)),
        ((3.0, 6.0), (1.0, 6.0)),
        ((6.0, 3.0), (6.0, 1.0)),
    ];
    let ids: Vec<u128> = (0..count as u128).map(|i| 600 + 10 * i).collect();
    for (id, (from, to)) in ids.iter().zip(touching) {
        push_line(&mut sketch, *id, from, to);
    }
    let mut pd = model_with_selected_region(sketch, Point2D::new(4.5, 4.0));
    for id in ids {
        edit_sketch(
            &mut pd,
            SketchChange::DeleteEntity {
                id: Uuid::from_u128(id + 2),
            },
        );
    }
    for (id, (from, to)) in [500, 510].into_iter().zip(CROSS) {
        draw_line(&mut pd, id, from, to);
    }
    pd.build()
}

#[test]
fn pieces_keeping_less_than_half_together_are_lost() {
    let half = cut_in_four_after_losing_starts(4);
    assert!(half.errors.is_empty(), "{:?}", half.errors);
    assert!((half.shape.volume() - 16.0 * DEPTH).abs() < 1e-6);
    let less = cut_in_four_after_losing_starts(5);
    assert!(lost(&less), "{:?}", less.errors);
}

#[test]
fn a_picked_rectangle_moved_away_and_cut_in_four_is_found_where_it_went() {
    let mut pd = inner_block();
    // Both lines cut the frame in four too, around all four walls of the rectangle.
    draw_line(&mut pd, 500, (7.5, -1.0), (7.5, 11.0));
    draw_line(&mut pd, 510, (-1.0, 7.5), (11.0, 7.5));
    for corner in 0..4u128 {
        let (x, y) = [(6.0, 6.0), (9.0, 6.0), (9.0, 9.0), (6.0, 9.0)][corner as usize];
        edit_sketch(
            &mut pd,
            SketchChange::MovePoint {
                id: Uuid::from_u128(101 + corner),
                pos: Point2D::new(x, y),
            },
        );
    }
    let saved = saved_before(&pd).build();
    assert!(saved.shape.volume() > 9.0 * DEPTH + 1.0);
    let built = pd.build();
    assert!(found_again(&built), "{:?}", built.errors);
    assert!((built.shape.volume() - 9.0 * DEPTH).abs() < 1e-6);
}

#[test]
fn a_picked_circle_or_washer_cut_across_keeps_both_halves() {
    let mut washer = lone_circle();
    washer.entities.push((
        Uuid::from_u128(12),
        SketchEntity::Circle {
            center: Uuid::from_u128(1),
            radius: 0.5,
        },
    ));
    let whole = std::f64::consts::PI * DEPTH;
    let mut on_a_plate = lone_circle();
    let plate = rect_sketch(SketchPlane::World(Plane::XY), 101, (-2.0, -2.0), (2.0, 2.0));
    on_a_plate.points.extend(plate.points);
    on_a_plate.entities.extend(plate.entities);
    for (sketch, volume) in [
        (lone_circle(), whole),
        (washer, 0.75 * whole),
        (on_a_plate, whole),
    ] {
        for y in [0.1, -0.7] {
            let mut pd = model_with_selected_region(sketch.clone(), Point2D::new(0.6, 0.5));
            draw_line(&mut pd, 500, (-3.0, y), (3.0, y));
            for pd in [saved_before(&pd), pd] {
                let built = pd.build();
                assert!(built.errors.is_empty(), "{:?}", built.errors);
                assert!(found_again(&built), "{:?}", built.warnings);
                let found = built.shape.volume();
                assert!((found - volume).abs() < 1e-6, "{found} vs {volume}");
            }
        }
    }
}

#[test]
fn a_drawn_circle_an_edge_beside_it_cuts_is_kept_until_it_is_deleted() {
    // Picked in the sketch as drawn, before the edges projected into it cut the circle.
    let mut pd = model_with_selected_region(lone_circle(), Point2D::new(0.5, 0.5));
    let corners = [(-3.0, 0.1), (3.0, 0.1), (3.0, 4.0), (-3.0, 4.0)];
    for i in 0..4 {
        let (from, to) = (corners[i], corners[(i + 1) % 4]);
        draw_line(&mut pd, 500 + 10 * i as u128, from, to);
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((built.shape.volume() - std::f64::consts::PI * DEPTH).abs() < 1e-6);
    edit_sketch(
        &mut pd,
        SketchChange::DeleteEntity {
            id: Uuid::from_u128(11),
        },
    );
    let saved = saved_before(&pd).build();
    assert!((saved.shape.volume() - 6.0 * 3.9 * DEPTH).abs() < 1e-6);
    let built = pd.build();
    assert!(lost(&built), "{:?}", built.warnings);
    assert_eq!(built.shape.solids().len(), 0);
}

#[test]
fn a_circle_cut_across_that_left_the_picked_point_is_found_where_it_went() {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 101, (-2.0, -2.0), (2.0, 2.0));
    sketch.points.push((Uuid::from_u128(1), pt(-0.5, -0.5)));
    sketch.entities.push((
        Uuid::from_u128(11),
        SketchEntity::Circle {
            center: Uuid::from_u128(1),
            radius: 1.0,
        },
    ));
    // Once over the plate's edge, once all on the plate, which a line through the circle cuts in two.
    for to in [(-2.0, -1.8), (-0.9, -0.9)] {
        let mut pd = model_with_selected_region(sketch.clone(), Point2D::new(0.3, 0.0));
        draw_line(&mut pd, 500, (-3.0, -0.9), (3.0, -0.9));
        edit_sketch(
            &mut pd,
            SketchChange::MovePoint {
                id: Uuid::from_u128(1),
                pos: Point2D::new(to.0, to.1),
            },
        );
        let saved = saved_before(&pd).build();
        assert!(saved.errors.is_empty() && found_again(&saved));
        let built = pd.build();
        assert!(found_again(&built), "{to:?}: {:?}", built.errors);
        let found = built.shape.volume();
        assert!((found - PI * DEPTH).abs() < 1e-6, "{to:?}: {found}");
    }
}

#[test]
fn a_line_touching_a_picked_region_keeps_it_without_a_warning() {
    let lens = 2.0f64.mul_add(0.3f64.acos(), -(0.3 * (4.0f64 - 0.36).sqrt()));
    let cases = [
        (
            model_with_selected_region(overlapping_circles(), Point2D::new(-0.7, 0.0)),
            ((-1.0, -1.0), (-1.0, 1.0)),
            (PI - lens) * DEPTH,
        ),
        (inner_block(), ((5.5, 0.0), (5.5, 3.0)), 16.0 * DEPTH),
        (
            model_with_selected_region(lone_circle(), Point2D::new(0.0, 0.0)),
            ((-1.0, -1.0), (-1.0, 1.0)),
            PI * DEPTH,
        ),
        (
            model_with_selected_region(square_with_hole(), Point2D::new(0.1, 0.1)),
            ((0.25, 0.4), (0.25, 0.6)),
            PI.mul_add(-(0.25 * 0.25), 1.0) * DEPTH,
        ),
        // Drawn from where the circles cross, with an id below theirs.
        (
            model_with_selected_region(overlapping_circles(), Point2D::new(-0.7, 0.0)),
            ((0.3, 0.91f64.sqrt()), (0.3, 2.0)),
            (PI - lens) * DEPTH,
        ),
    ];
    for (mut pd, (from, to), volume) in cases {
        let before = pd.build().shape.volume();
        draw_line(&mut pd, 6, from, to);
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(
            (before - volume).abs() < 0.02 * volume,
            "the picked region: {before}"
        );
        assert!(
            (built.shape.volume() - before).abs() < 1e-9,
            "{}",
            built.shape.volume()
        );
        assert!(
            !found_again(&built),
            "a line from {from:?} to {to:?}: {:?}",
            built.warnings
        );
    }
}

fn lone_circle() -> Sketch {
    let mut sketch = overlapping_circles();
    sketch.entities.truncate(1);
    sketch.points.truncate(1);
    sketch
}

/// Adds points `id` and `id + 1` and the line `id + 2` between them.
fn push_line(sketch: &mut Sketch, id: u128, from: (f64, f64), to: (f64, f64)) {
    sketch
        .points
        .push((Uuid::from_u128(id), pt(from.0, from.1)));
    sketch
        .points
        .push((Uuid::from_u128(id + 1), pt(to.0, to.1)));
    sketch.entities.push((
        Uuid::from_u128(id + 2),
        SketchEntity::Line {
            start: Uuid::from_u128(id),
            end: Uuid::from_u128(id + 1),
        },
    ));
}

#[test]
fn a_picked_circle_kept_whole_builds_without_a_warning() {
    // Picked while a line touches the circle.
    let mut touched = lone_circle();
    push_line(&mut touched, 6, (-1.0, -1.0), (-1.0, 1.0));
    let delete_line: fn(&mut PersistentData) = |pd| {
        edit_sketch(
            pd,
            SketchChange::DeleteEntity {
                id: Uuid::from_u128(8),
            },
        )
    };
    let two_tangents: fn(&mut PersistentData) = |pd| {
        draw_line(pd, 6, (-1.0, -1.0), (-1.0, 1.0));
        draw_line(pd, 20, (1.0, -1.0), (1.0, 1.0));
    };
    let chord_in_hole: fn(&mut PersistentData) = |pd| draw_line(pd, 6, (0.25, 0.5), (0.75, 0.5));
    let cases = [
        (
            model_with_selected_region(touched, Point2D::new(0.0, 0.0)),
            delete_line,
            PI * DEPTH,
        ),
        (
            model_with_selected_region(lone_circle(), Point2D::new(0.0, 0.0)),
            two_tangents,
            PI * DEPTH,
        ),
        (
            model_with_selected_region(square_with_hole(), Point2D::new(0.1, 0.1)),
            chord_in_hole,
            PI.mul_add(-(0.25 * 0.25), 1.0) * DEPTH,
        ),
    ];
    for (i, (mut pd, edit, volume)) in cases.into_iter().enumerate() {
        let before = pd.build().shape.volume();
        edit(&mut pd);
        let built = pd.build();
        assert!(built.errors.is_empty(), "case {i}: {:?}", built.errors);
        assert!(
            (before - volume).abs() < 0.02 * volume,
            "case {i}, the picked region: {before}"
        );
        assert!(
            (built.shape.volume() - before).abs() < 1e-9,
            "case {i}: {}",
            built.shape.volume()
        );
        assert!(!found_again(&built), "case {i}: {:?}", built.warnings);
    }
}

#[test]
fn a_picked_circle_that_no_longer_bounds_it_whole_warns() {
    // The crescent becomes a ring around the shrunk circle.
    let mut crescent = model_with_selected_region(overlapping_circles(), Point2D::new(-0.7, 0.0));
    edit_sketch(
        &mut crescent,
        SketchChange::SetCircleRadius {
            id: Uuid::from_u128(12),
            radius: 0.3,
        },
    );
    // The hole of the ring becomes a notch in its edge.
    let mut ring = model_with_selected_region(square_with_hole(), Point2D::new(0.1, 0.1));
    edit_sketch(
        &mut ring,
        SketchChange::MovePoint {
            id: Uuid::from_u128(5),
            pos: Point2D::new(0.5, 0.1),
        },
    );
    // The hole of the ring becomes a construction circle.
    let mut no_hole = model_with_selected_region(square_with_hole(), Point2D::new(0.1, 0.1));
    edit_sketch(
        &mut no_hole,
        SketchChange::SetConstruction {
            id: Uuid::from_u128(15),
            construction: true,
        },
    );
    // Lines from where the circles cross, with ids below theirs, name the pieces starting there.
    let crossing = 0.91f64.sqrt();
    let mut one_line = overlapping_circles();
    push_line(&mut one_line, 3, (0.3, crossing), (0.3, 2.0));
    let mut two_lines = one_line.clone();
    push_line(&mut two_lines, 6, (0.3, -crossing), (0.3, -2.0));
    let shrunk = |sketch: Sketch, probe: Point2D| {
        let mut pd = model_with_selected_region(sketch, probe);
        edit_sketch(
            &mut pd,
            SketchChange::SetCircleRadius {
                id: Uuid::from_u128(12),
                radius: 0.3,
            },
        );
        pd
    };
    let crescent_one_line = shrunk(one_line, Point2D::new(-0.7, 0.0));
    let crescent_two_lines = shrunk(two_lines.clone(), Point2D::new(-0.7, 0.0));
    let lens = shrunk(two_lines, Point2D::new(0.3, 0.0));
    // A line from a corner of the notch, below the square's ids, names the circle piece starting there.
    let mut notched = square();
    notched.points.push((Uuid::from_u128(41), pt(0.5, 0.0)));
    notched.entities.push((
        Uuid::from_u128(40),
        SketchEntity::Circle {
            center: Uuid::from_u128(41),
            radius: 0.25,
        },
    ));
    push_line(&mut notched, 6, (0.75, 0.0), (0.75, -1.0));
    let mut through_hole = model_with_selected_region(notched, Point2D::new(0.1, 0.9));
    edit_sketch(
        &mut through_hole,
        SketchChange::MovePoint {
            id: Uuid::from_u128(41),
            pos: Point2D::new(0.5, 0.5),
        },
    );
    let cases = [
        crescent,
        ring,
        no_hole,
        crescent_one_line,
        crescent_two_lines,
        lens,
        through_hole,
    ];
    for (i, pd) in cases.iter().enumerate() {
        let built = saved_before(pd).build();
        assert!(
            built.errors.is_empty(),
            "saved case {i}: {:?}",
            built.errors
        );
        assert!(found_again(&built), "saved case {i}: {:?}", built.warnings);
        // Of the two pieces of the crescent the ring keeps none.
        let built = pd.build();
        assert_eq!(lost(&built), i == 0, "case {i}: {:?}", built.errors);
        assert_eq!(
            found_again(&built),
            i != 0,
            "case {i}: {:?}",
            built.warnings
        );
    }
}

#[test]
fn a_pattern_of_a_step_whose_pick_is_lost_fails_too() {
    let mut pd = model_with_selected_region(overlapping_circles(), Point2D::new(-0.7, 0.0));
    let pattern = Uuid::from_u128(900);
    add_step(
        &mut pd,
        900,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(EXTRUDE_STEP)]),
            direction: Axis::world(WorldAxis::Y),
            count: 3,
            spacing: 5.0,
        }),
    );
    let whole = pd.build();
    assert!(whole.errors.is_empty(), "{:?}", whole.errors);
    assert_eq!(whole.shape.solids().len(), 3);
    edit_sketch(
        &mut pd,
        SketchChange::SetCircleRadius {
            id: Uuid::from_u128(12),
            radius: 0.3,
        },
    );
    let saved = saved_before(&pd).build();
    assert!(saved.errors.is_empty(), "{:?}", saved.errors);
    assert_eq!(saved.shape.solids().len(), 3);
    let built = pd.build();
    let failed: Vec<Uuid> = built.errors.iter().map(|e| e.step).collect();
    assert_eq!(failed, [Uuid::from_u128(EXTRUDE_STEP), pattern]);
    assert_eq!(built.shape.solids().len(), 0);
}

#[test]
fn the_flag_of_a_new_pick_is_stored_and_a_saved_pick_reads_without_it() {
    let new = region_ref_at(&lone_circle(), Point2D::new(0.0, 0.0));
    let stored = serde_json::to_value(&new).unwrap();
    assert_eq!(stored["must_keep_half"], true);
    let mut older = stored.clone();
    older.as_object_mut().unwrap().remove("must_keep_half");
    let saved: RegionRef = serde_json::from_value(older.clone()).unwrap();
    assert!(!saved.must_keep_half);
    assert_eq!(serde_json::to_value(&saved).unwrap(), older);
}

#[test]
fn a_bite_grown_over_the_picked_region_warns() {
    let mut sketch = square_with_hole();
    sketch.points[4].1 = pt(0.5, -0.2);
    sketch.entities[4].1 = SketchEntity::Circle {
        center: Uuid::from_u128(5),
        radius: 0.4,
    };
    let mut pd = model_with_selected_region(sketch, Point2D::new(0.1, 0.5));
    edit_sketch(
        &mut pd,
        SketchChange::MovePoint {
            id: Uuid::from_u128(5),
            pos: Point2D::new(0.5, 0.5),
        },
    );
    edit_sketch(
        &mut pd,
        SketchChange::SetCircleRadius {
            id: Uuid::from_u128(15),
            radius: 0.55,
        },
    );
    assert!(found_again(&pd.build()));
}

/// A reference to the built face or edge whose centroid lies at `at`.
fn reference_at(built: &BuiltModel, at: [f64; 3], edge: bool) -> TopoRef {
    let subs: Vec<Shape> = if edge {
        built.shape.edges().map(|e| Shape::from_edge(&e)).collect()
    } else {
        built.shape.faces().map(|f| Shape::from_face(&f)).collect()
    };
    let sub = subs
        .into_iter()
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the model has a subshape there");
    TopoRef {
        name: built
            .names
            .name_of(&sub)
            .expect("every subshape is named")
            .clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&sub),
        adjacency: vec![],
    }
}

/// The names of every face and edge of the built model, sorted.
fn names(built: &BuiltModel) -> Vec<String> {
    let mut names: Vec<String> = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .map(|s| format!("{:?}", built.names.name_of(&s)))
        .collect();
    names.sort();
    names
}

#[test]
fn a_region_kept_as_found_again_names_what_later_steps_pick_as_before() {
    let mut pd = inner_block();
    let block = pd.build();
    let cap = reference_at(&block, [5.0, 5.0, DEPTH], false);
    let side = reference_at(&block, [7.0, 5.0, DEPTH / 2.0], false);
    let edge = reference_at(&block, [3.0, 3.0, DEPTH / 2.0], true);
    let on_cap = rect_sketch(
        SketchPlane::Face {
            reference: Box::new(cap),
            frame_hint: PlaneFrame::new([0.0, 0.0, DEPTH], [1.0, 0.0, 0.0]),
        },
        201,
        (4.0, 4.0),
        (6.0, 6.0),
    );
    add_step(&mut pd, 300, ModelingOperation::Sketch(on_cap));
    let extrude = |sketch: u128, faces: Vec<TopoRef>| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: if faces.is_empty() {
                RegionSelection::All
            } else {
                RegionSelection::Regions(vec![])
            },
            faces,
            faces_oriented: true,
            ends_on_plane: true,
        })
    };
    add_step(&mut pd, 400, extrude(300, vec![]));
    add_step(&mut pd, 500, extrude(0, vec![side]));
    add_step(
        &mut pd,
        600,
        ModelingOperation::Fillet(Fillet {
            radius: 0.5,
            target: FilletTarget::Edges(vec![edge]),
        }),
    );
    draw_line(&mut pd, 700, (5.5, 2.0), (5.5, 8.0));

    let split = pd.build();
    assert!(found_again(&split), "{:?}", split.warnings);
    assert!(split.errors.is_empty(), "{:?}", split.errors);
    let accept = split
        .warnings
        .iter()
        .find_map(|w| w.accept.clone())
        .expect("the pick can be kept");
    pd.apply(accept);
    let kept = pd.build();
    assert!(kept.errors.is_empty(), "{:?}", kept.errors);
    assert!(kept.warnings.is_empty(), "{:?}", kept.warnings);
    assert_eq!(names(&kept), names(&split));
    assert!((kept.shape.volume() - split.shape.volume()).abs() < 1e-9);

    let reopened: PersistentData =
        serde_json::from_str(&serde_json::to_string(&pd).unwrap()).unwrap();
    let rebuilt = reopened.build();
    assert!(rebuilt.warnings.is_empty(), "{:?}", rebuilt.warnings);
    assert_eq!(names(&rebuilt), names(&split));

    draw_line(&mut pd, 800, (4.0, 2.0), (4.0, 8.0));
    assert!(found_again(&pd.build()));
}

/// The unit square of `square_with_hole` without the circle.
fn square() -> Sketch {
    let mut sketch = square_with_hole();
    sketch.entities.retain(|(id, _)| *id != Uuid::from_u128(15));
    sketch.points.retain(|(id, _)| *id != Uuid::from_u128(5));
    sketch
}

fn edit_sketch(pd: &mut PersistentData, change: SketchChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH_STEP),
        change: ModelingChange::Sketch(change),
    });
}

#[test]
fn a_circle_drawn_inside_a_picked_region_keeps_it_whole() {
    let mut pd = model_with_selected_region(square(), Point2D::new(0.5, 0.05));
    edit_sketch(
        &mut pd,
        SketchChange::AddPoint {
            id: Uuid::from_u128(6),
            point: pt(0.5, 0.5),
        },
    );
    edit_sketch(
        &mut pd,
        SketchChange::AddEntity {
            id: Uuid::from_u128(16),
            entity: SketchEntity::Circle {
                center: Uuid::from_u128(6),
                radius: 0.25,
            },
        },
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mass = built.shape.volume();
    assert!(
        (mass - DEPTH).abs() < 1e-6,
        "no hole until re-picked: {mass}"
    );
}

#[test]
fn both_pieces_of_a_split_region_stay_after_the_line_moves() {
    let mut pd = model_with_selected_region(square(), Point2D::new(0.5, 0.05));
    for (id, point) in [(6, pt(-0.5, 0.1)), (7, pt(1.5, 0.1))] {
        edit_sketch(
            &mut pd,
            SketchChange::AddPoint {
                id: Uuid::from_u128(id),
                point,
            },
        );
    }
    edit_sketch(
        &mut pd,
        SketchChange::AddEntity {
            id: Uuid::from_u128(16),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(6),
                end: Uuid::from_u128(7),
            },
        },
    );
    assert!(
        (pd.build().shape.volume() - DEPTH).abs() < 1e-6,
        "both pieces"
    );
    // Move the line past the old probe, as a dimension change would.
    for (id, pos) in [(6, Point2D::new(-0.5, 0.7)), (7, Point2D::new(1.5, 0.7))] {
        edit_sketch(
            &mut pd,
            SketchChange::MovePoint {
                id: Uuid::from_u128(id),
                pos,
            },
        );
    }
    let moved = pd.build();
    assert!(moved.errors.is_empty(), "{:?}", moved.errors);
    assert!(
        (moved.shape.volume() - DEPTH).abs() < 1e-6,
        "both pieces after the move"
    );
}

/// A 3 x 1 rectangle split by lines 15 at x 1 and 16 at x 2 into cells A, B and C.
fn three_cells() -> Sketch {
    let points = [
        (0.0, 0.0),
        (3.0, 0.0),
        (3.0, 1.0),
        (0.0, 1.0),
        (1.0, 0.0),
        (1.0, 1.0),
        (2.0, 0.0),
        (2.0, 1.0),
    ];
    let line = |start: u128, end: u128| SketchEntity::Line {
        start: Uuid::from_u128(start),
        end: Uuid::from_u128(end),
    };
    Sketch {
        points: points
            .iter()
            .enumerate()
            .map(|(i, (x, y))| (Uuid::from_u128(1 + i as u128), pt(*x, *y)))
            .collect(),
        entities: [
            (11, line(1, 2)),
            (12, line(2, 3)),
            (13, line(3, 4)),
            (14, line(4, 1)),
            (15, line(5, 6)),
            (16, line(7, 8)),
        ]
        .into_iter()
        .map(|(id, entity)| (Uuid::from_u128(id), entity))
        .collect(),
        ..Sketch::default()
    }
}

#[test]
fn a_removed_wall_merges_the_pick_with_that_neighbor_only() {
    let divider = Uuid::from_u128(15);
    let trim = sketch_edit::trim_changes(&three_cells(), divider, Point2D::new(1.0, 0.5), || {
        Uuid::new_v4()
    })
    .expect("the divider is trimmable");
    let removals = [
        vec![SketchChange::DeleteEntity { id: divider }],
        vec![SketchChange::SetConstruction {
            id: divider,
            construction: true,
        }],
        trim,
    ];
    for changes in removals {
        let mut pd = model_with_selected_region(three_cells(), Point2D::new(0.5, 0.5));
        for change in changes.clone() {
            edit_sketch(&mut pd, change);
        }
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let mass = built.shape.volume();
        assert!(
            (mass - 2.0 * DEPTH).abs() < 1e-6,
            "A and B only after {changes:?}: {mass}"
        );
    }
}

#[test]
fn a_ring_cut_once_keeps_its_hole() {
    let id = Uuid::from_u128;
    // A line from the inner circle out past the outer one cuts the ring once without splitting it.
    let sketch = Sketch {
        points: vec![
            (id(1), pt(0.0, 0.0)),
            (id(2), pt(1.0, 0.0)),
            (id(3), pt(3.0, 0.0)),
        ],
        entities: vec![
            (
                id(11),
                SketchEntity::Circle {
                    center: id(1),
                    radius: 1.0,
                },
            ),
            (
                id(12),
                SketchEntity::Circle {
                    center: id(1),
                    radius: 2.0,
                },
            ),
            (
                id(13),
                SketchEntity::Line {
                    start: id(2),
                    end: id(3),
                },
            ),
        ],
        ..Sketch::default()
    };
    let regions = compute_regions(sketch_id(), &sketch, &ResolvedFrame::world(Plane::XY))
        .expect("every region builds");
    let mut areas: Vec<f64> = regions
        .iter()
        .map(|r| r.face.area().expect("planar faces have an area"))
        .collect();
    areas.sort_by(f64::total_cmp);
    assert_eq!(areas.len(), 2);
    assert!((areas[0] - PI).abs() < 1e-3, "{areas:?}");
    assert!((areas[1] - 3.0 * PI).abs() < 1e-3, "{areas:?}");
}

fn add_line(pd: &mut PersistentData, from: (f64, f64), to: (f64, f64)) {
    for (id, (x, y)) in [(60, from), (61, to)] {
        edit_sketch(
            pd,
            SketchChange::AddPoint {
                id: Uuid::from_u128(id),
                point: pt(x, y),
            },
        );
    }
    edit_sketch(
        pd,
        SketchChange::AddEntity {
            id: Uuid::from_u128(62),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(60),
                end: Uuid::from_u128(61),
            },
        },
    );
}

#[test]
fn widening_then_splitting_a_picked_region_keeps_both_pieces() {
    let mut pd = model_with_selected_region(square(), Point2D::new(0.5, 0.5));
    for (id, pos) in [(2, Point2D::new(3.0, 0.0)), (3, Point2D::new(3.0, 1.0))] {
        edit_sketch(
            &mut pd,
            SketchChange::MovePoint {
                id: Uuid::from_u128(id),
                pos,
            },
        );
    }
    add_line(&mut pd, (2.0, -0.5), (2.0, 1.5));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mass = built.shape.volume();
    assert!((mass - 3.0 * DEPTH).abs() < 1e-6, "both pieces: {mass}");
}

#[test]
fn moving_a_split_region_keeps_both_halves() {
    let mut pd = model_with_selected_region(square(), Point2D::new(0.25, 0.5));
    add_line(&mut pd, (0.5, -0.5), (0.5, 1.5));
    let moves = [
        (1, 10.0, 0.0),
        (2, 11.0, 0.0),
        (3, 11.0, 1.0),
        (4, 10.0, 1.0),
        (60, 10.5, -0.5),
        (61, 10.5, 1.5),
    ];
    for (id, x, y) in moves {
        edit_sketch(
            &mut pd,
            SketchChange::MovePoint {
                id: Uuid::from_u128(id),
                pos: Point2D::new(x, y),
            },
        );
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mass = built.shape.volume();
    assert!((mass - DEPTH).abs() < 1e-6, "both halves: {mass}");
}

#[test]
fn deleting_a_hole_keeps_the_hole_nested_inside_it() {
    let mut sketch = square_with_hole();
    sketch.entities.push((
        Uuid::from_u128(17),
        SketchEntity::Circle {
            center: Uuid::from_u128(5),
            radius: 0.1,
        },
    ));
    let mut pd = model_with_selected_region(sketch, Point2D::new(0.1, 0.1));
    edit_sketch(
        &mut pd,
        SketchChange::DeleteEntity {
            id: Uuid::from_u128(15),
        },
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mass = built.shape.volume();
    assert!(
        (mass - (1.0 - PI * 0.01) * DEPTH).abs() < 1e-3,
        "the inner hole stays: {mass}"
    );
}

#[test]
fn internally_tangent_circles_build_the_crescent_without_the_disk() {
    let id = Uuid::from_u128;
    // R2 around the origin holds R1 around (0.6, 0.8), touching at (1.2, 1.6).
    let sketch = Sketch {
        points: vec![(id(1), pt(0.0, 0.0)), (id(2), pt(0.6, 0.8))],
        entities: vec![
            (
                id(11),
                SketchEntity::Circle {
                    center: id(1),
                    radius: 2.0,
                },
            ),
            (
                id(12),
                SketchEntity::Circle {
                    center: id(2),
                    radius: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    let regions = compute_regions(sketch_id(), &sketch, &ResolvedFrame::world(Plane::XY))
        .expect("every region builds");
    let mut areas: Vec<f64> = regions
        .iter()
        .map(|r| r.face.area().expect("planar faces have an area"))
        .collect();
    areas.sort_by(f64::total_cmp);
    assert_eq!(areas.len(), 2);
    assert!((areas[0] - PI).abs() < 1e-3, "{areas:?}");
    assert!((areas[1] - 3.0 * PI).abs() < 1e-3, "{areas:?}");
}

/// A closed polygon through `corners`, point ids from `base`, line ids from `base + 50`.
fn polygon(base: u128, corners: &[(f64, f64)]) -> Sketch {
    let count = corners.len() as u128;
    Sketch {
        points: corners
            .iter()
            .zip(base..)
            .map(|(&(x, y), id)| (Uuid::from_u128(id), pt(x, y)))
            .collect(),
        entities: (0..count)
            .map(|i| {
                (
                    Uuid::from_u128(base + 50 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(base + i),
                        end: Uuid::from_u128(base + (i + 1) % count),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    }
}

fn sketch_warnings(sketch: Sketch) -> Vec<String> {
    let mut pd = PersistentData::default();
    add_step(&mut pd, 1, ModelingOperation::Sketch(sketch));
    pd.build()
        .warnings
        .into_iter()
        .filter(|w| w.step == Uuid::from_u128(1))
        .map(|w| w.message)
        .collect()
}

#[test]
fn a_closed_profile_crossing_itself_warns_on_its_sketch() {
    // A stepped profile whose step grew past the side it starts from.
    let crossing = polygon(
        1,
        &[
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 2.0),
            (-1.0, 2.0),
            (-1.0, 5.0),
            (0.0, 5.0),
        ],
    );
    let warnings = sketch_warnings(crossing);
    assert!(
        warnings.iter().any(|w| w.contains("crosses itself")),
        "{warnings:?}"
    );
}

#[test]
fn profiles_crossing_each_other_do_not_warn() {
    let mut overlapping = polygon(1, &[(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]);
    let other = polygon(100, &[(1.0, 1.0), (3.0, 1.0), (3.0, 3.0), (1.0, 3.0)]);
    overlapping.points.extend(other.points);
    overlapping.entities.extend(other.entities);
    assert_eq!(sketch_warnings(overlapping), Vec::<String>::new());
}

#[test]
fn a_slot_joined_by_tangent_arcs_does_not_warn() {
    let id = Uuid::from_u128;
    let slot = Sketch {
        points: vec![
            (id(1), pt(0.0, 0.0)),
            (id(2), pt(4.0, 0.0)),
            (id(3), pt(4.0, 2.0)),
            (id(4), pt(0.0, 2.0)),
            (id(5), pt(4.0, 1.0)),
            (id(6), pt(0.0, 1.0)),
        ],
        entities: vec![
            (
                id(11),
                SketchEntity::Line {
                    start: id(1),
                    end: id(2),
                },
            ),
            (
                id(12),
                SketchEntity::Arc {
                    center: id(5),
                    start: id(2),
                    end: id(3),
                },
            ),
            (
                id(13),
                SketchEntity::Line {
                    start: id(3),
                    end: id(4),
                },
            ),
            (
                id(14),
                SketchEntity::Arc {
                    center: id(6),
                    start: id(4),
                    end: id(1),
                },
            ),
        ],
        ..Sketch::default()
    };
    assert_eq!(sketch_warnings(slot), Vec::<String>::new());
}

/// The Enclosure of `bench-tester-d.log` as it was after the change at Lamport time `as_of`, built up to step `name`.
fn bench_enclosure(as_of: u64, name: &str) -> (Uuid, BuiltModel) {
    let pd = saved_part_at(
        include_bytes!("data/bench-tester-d.log"),
        "Enclosure",
        as_of,
    );
    let step = pd
        .steps()
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("the enclosure has {name}"))
        .id;
    (step, pd.build_until(Rollback::After(step)))
}

#[test]
fn a_lip_region_whose_probe_a_longer_box_moved_stays_the_lip() {
    // L went from 90 to 100, so the lip outline crosses the projected rim and the lip's stored probe lies in the opening.
    let (lip, built) = bench_enclosure(35, "Extrude 2");
    assert_eq!(built.shape.solids().len(), 1, "{:?}", built.warnings);
    assert!(
        built
            .warnings
            .iter()
            .any(|w| w.step == lip && w.pick_again.is_some()),
        "the changed lip region still warns"
    );
}

#[test]
fn a_new_rib_drawn_on_a_projected_wall_edge_builds_its_pick_without_warning() {
    let (rib, built) = bench_enclosure(27, "Extrude 5");
    assert_eq!(
        built.warnings.iter().filter(|w| w.step == rib).count(),
        0,
        "{:?}",
        built.warnings
    );
    assert_eq!(built.errors, []);
}
