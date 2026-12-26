//! Steps reaching two bodies that overlap each other.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::{add, rect_sketch, saved_before_joining};
use modeling_module::body::BodyId;
use modeling_module::operation::coil::{Coil, CoilSection, CoilSize};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::topo::name::TopoName;
use occara::shape::Shape;
use std::collections::BTreeSet;
use uuid::Uuid;

const TOOL: u128 = 5;

fn plane(z: f64) -> SketchPlane {
    SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: z,
    }
}

/// A box from `min` to `max` on the plane at height `z`, extruded `depth` with `mode`, as steps `base` and `base + 1`.
fn block(
    pd: &mut PersistentData,
    base: u128,
    (z, min, max): (f64, (f64, f64), (f64, f64)),
    depth: f64,
    mode: ExtrudeMode,
) {
    add(
        pd,
        base,
        ModelingOperation::Sketch(rect_sketch(plane(z), base * 100, min, max)),
    );
    add(
        pd,
        base + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(base),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(mode),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
}

/// Body A from (0, 0) to (2, 2), 2 tall, and body B from (1, 1) to (3, 3), 3 tall, sharing 2 mm3, made with `mode`.
fn two_bodies(mode: ExtrudeMode) -> PersistentData {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, (0.0, 0.0), (2.0, 2.0)), 2.0, mode);
    block(&mut pd, 3, (0.0, (1.0, 1.0), (3.0, 3.0)), 3.0, mode);
    pd
}

fn built_with(
    mut pd: PersistentData,
    tool: (f64, (f64, f64), (f64, f64)),
    depth: f64,
    mode: ExtrudeMode,
) -> BuiltModel {
    block(&mut pd, TOOL, tool, depth, mode);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    built
}

fn volumes(built: &BuiltModel) -> Vec<f64> {
    built.shape.solids().iter().map(Shape::volume).collect()
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-6 * expected.max(1.0),
        "{actual} vs {expected}"
    );
}

#[test]
fn an_add_reaching_two_overlapping_bodies_fuses_them_with_it() {
    let built = built_with(
        two_bodies(ExtrudeMode::NewBody),
        (2.0, (0.5, 0.5), (2.5, 2.5)),
        1.0,
        ExtrudeMode::Add,
    );
    assert_eq!(volumes(&built).len(), 1);
    assert_close(built.shape.volume(), 18.0 + 4.0 - 2.25);
}

#[test]
fn an_add_touching_one_of_two_overlapping_bodies_on_a_face_keeps_what_it_adds() {
    // The tool overlaps A and meets B only on B's side face.
    let built = built_with(
        two_bodies(ExtrudeMode::NewBody),
        (0.0, (1.9, 0.5), (2.1, 1.0)),
        1.0,
        ExtrudeMode::Add,
    );
    assert_eq!(volumes(&built).len(), 1);
    assert_close(built.shape.volume(), 18.0 + 0.05);
}

#[test]
fn a_subtract_through_two_overlapping_bodies_cuts_each() {
    let built = built_with(
        two_bodies(ExtrudeMode::NewBody),
        (0.0, (1.5, 1.5), (2.5, 2.5)),
        3.0,
        ExtrudeMode::Subtract,
    );
    let mut cut = volumes(&built);
    cut.sort_by(f64::total_cmp);
    assert_eq!(cut.len(), 2);
    assert_close(cut[0], 8.0 - 0.5);
    assert_close(cut[1], 12.0 - 3.0);
}

#[test]
fn a_tool_across_bodies_overlapping_by_a_sliver_combines_as_with_any_overlap() {
    let sliver = 5e-7;
    let bodies = || {
        let mut pd = PersistentData::default();
        block(
            &mut pd,
            1,
            (0.0, (0.0, 0.0), (2.0, 2.0)),
            2.0,
            ExtrudeMode::NewBody,
        );
        block(
            &mut pd,
            3,
            (0.0, (2.0 - sliver, 0.0), (4.0, 2.0)),
            2.0,
            ExtrudeMode::NewBody,
        );
        pd
    };
    let tool = (2.0, (1.0, 0.5), (3.0, 1.5));
    let joined = built_with(bodies(), tool, 1.0, ExtrudeMode::Add);
    assert_eq!(volumes(&joined).len(), 1);
    assert!(joined.warnings.is_empty(), "{:?}", joined.warnings);
    assert_close(joined.shape.volume(), 18.0);
    let cut = built_with(bodies(), tool, -1.0, ExtrudeMode::Subtract);
    let mut cut = volumes(&cut);
    cut.sort_by(f64::total_cmp);
    assert_eq!(cut.len(), 2);
    assert_close(cut[0], 8.0 - 1.0);
    assert_close(cut[1], 8.0 + sliver * 4.0 - 1.0 - sliver);
}

#[test]
fn a_subtract_across_bodies_overlapping_along_a_thin_edge_cuts_each() {
    let d = 2e-5;
    let mut pd = PersistentData::default();
    block(
        &mut pd,
        1,
        (0.0, (0.0, 0.0), (2.0, 2.0)),
        2.0,
        ExtrudeMode::NewBody,
    );
    block(
        &mut pd,
        3,
        (0.0, (2.0 - d, 2.0 - d), (4.0, 4.0)),
        2.0,
        ExtrudeMode::NewBody,
    );
    let built = built_with(
        pd,
        (2.0, (1.0, 1.0), (3.0, 3.0)),
        -0.5,
        ExtrudeMode::Subtract,
    );
    let mut cut = volumes(&built);
    cut.sort_by(f64::total_cmp);
    assert_eq!(cut.len(), 2);
    assert_close(cut[0], 8.0 - 0.5);
    assert_close(cut[1], 2.0 * (2.0 + d).powi(2) - 0.5 * (1.0 + d).powi(2));
}

#[test]
fn a_hole_through_two_overlapping_bodies_drills_each() {
    let mut pd = two_bodies(ExtrudeMode::NewBody);
    add(
        &mut pd,
        TOOL,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(1.5, 1.5)],
            kind: HoleKind::Simple { diameter: 0.4 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    let mut drilled = volumes(&built);
    drilled.sort_by(f64::total_cmp);
    let bore = std::f64::consts::PI * 0.2 * 0.2;
    assert_close(drilled[0], bore.mul_add(-2.0, 8.0));
    assert_close(drilled[1], bore.mul_add(-3.0, 12.0));
}

/// A circle coil of `mode` about the Z axis, 4 across, whose turns run through both bodies.
fn coil(pd: &mut PersistentData, mode: ExtrudeMode) -> BuiltModel {
    add(
        pd,
        TOOL,
        ModelingOperation::Coil(Coil {
            axis: Some(Axis::world(WorldAxis::Z)),
            diameter: 4.0,
            revolutions: 2.0,
            size: CoilSize::Pitch { pitch: 0.8 },
            section: CoilSection::Circle,
            section_size: 0.4,
            mode,
            profile: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{mode:?}: {:?}", built.errors);
    assert!(built.shape.is_valid());
    built
}

#[test]
fn a_coil_through_two_overlapping_bodies_combines_as_with_each_alone() {
    let added = coil(&mut two_bodies(ExtrudeMode::NewBody), ExtrudeMode::Add);
    let united = coil(&mut two_bodies(ExtrudeMode::Add), ExtrudeMode::Add);
    assert_eq!(volumes(&added).len(), 1);
    assert_close(added.shape.volume(), united.shape.volume());

    let cut = coil(&mut two_bodies(ExtrudeMode::NewBody), ExtrudeMode::Subtract);
    let alone = |min, max, depth| {
        let mut pd = PersistentData::default();
        block(&mut pd, 1, (0.0, min, max), depth, ExtrudeMode::Add);
        coil(&mut pd, ExtrudeMode::Subtract).shape.volume()
    };
    let each = alone((0.0, 0.0), (2.0, 2.0), 2.0) + alone((1.0, 1.0), (3.0, 3.0), 3.0);
    assert_eq!(volumes(&cut).len(), 2);
    assert_close(cut.shape.volume(), each);
}

#[test]
fn a_pattern_of_a_feature_reaching_two_overlapping_bodies_copies_what_it_changed() {
    let source = || PatternSource::Features(vec![Uuid::from_u128(TOOL + 1)]);
    let mirror = || Pattern::Mirror {
        source: source(),
        plane: SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::YZ)),
            distance: 1.5,
        },
    };
    let linear = Pattern::Linear {
        source: source(),
        direction: Axis::world(WorldAxis::X),
        count: 2,
        spacing: 0.6,
        second: None,
    };
    for (tool, mode, pattern, expected) in [
        (
            (0.0, (1.2, 1.2), (1.6, 1.6)),
            ExtrudeMode::Subtract,
            linear,
            vec![7.52, 11.04],
        ),
        (
            (0.0, (1.05, 1.2), (1.25, 1.6)),
            ExtrudeMode::Subtract,
            mirror(),
            vec![7.68, 11.52],
        ),
        (
            (2.0, (1.05, 0.2), (1.25, 1.6)),
            ExtrudeMode::Add,
            mirror(),
            vec![18.6],
        ),
    ] {
        let mut pd = two_bodies(ExtrudeMode::NewBody);
        let depth = if mode == ExtrudeMode::Add { 1.5 } else { 3.0 };
        block(&mut pd, TOOL, tool, depth, mode);
        add(&mut pd, TOOL + 2, ModelingOperation::Pattern(pattern));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{tool:?}: {:?}", built.errors);
        assert!(built.shape.is_valid());
        let mut made = volumes(&built);
        made.sort_by(f64::total_cmp);
        assert_eq!(made.len(), expected.len(), "{tool:?}: {made:?}");
        for (made, expected) in made.into_iter().zip(expected) {
            assert_close(made, expected);
        }
    }
}

/// Two blocks touching on a face, `saved`, built before and after a tool of `mode` on top reaching both.
fn touching(
    mode: ExtrudeMode,
    saved: fn(&PersistentData) -> PersistentData,
) -> (BuiltModel, BuiltModel) {
    let mut pd = PersistentData::default();
    block(
        &mut pd,
        1,
        (0.0, (0.0, 0.0), (2.0, 2.0)),
        2.0,
        ExtrudeMode::NewBody,
    );
    block(
        &mut pd,
        3,
        (0.0, (2.0, 0.0), (4.0, 2.0)),
        2.0,
        ExtrudeMode::NewBody,
    );
    let before = pd.build();
    let depth = if mode == ExtrudeMode::Add { 1.0 } else { -1.0 };
    block(&mut pd, TOOL, (2.0, (1.0, 0.5), (3.0, 1.5)), depth, mode);
    let after = saved(&pd).build();
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert!(after.shape.is_valid());
    (before, after)
}

fn named(built: &BuiltModel) -> BTreeSet<TopoName> {
    let faces = built.shape.faces().map(|face| Shape::from_face(&face));
    let edges = built.shape.edges().map(|edge| Shape::from_edge(&edge));
    faces
        .chain(edges)
        .filter_map(|shape| built.names.name_of(&shape).cloned())
        .collect()
}

fn ids(built: &BuiltModel) -> Vec<BodyId> {
    built.bodies.iter().map(|body| body.id.clone()).collect()
}

#[test]
fn a_tool_reaching_two_touching_bodies_keeps_every_name_they_had() {
    for mode in [ExtrudeMode::Add, ExtrudeMode::Subtract] {
        let (before, after) = touching(mode, saved_before_joining);
        let kept = named(&after);
        let lost: Vec<_> = named(&before).difference(&kept).cloned().collect();
        assert!(lost.is_empty(), "{mode:?} lost {lost:?}");
    }
}

#[test]
fn a_new_add_to_two_touching_bodies_loses_only_the_names_of_their_wall() {
    let mut pd = PersistentData::default();
    let new = ExtrudeMode::NewBody;
    block(&mut pd, 1, (0.0, (0.0, 0.0), (2.0, 2.0)), 2.0, new);
    // Smaller all around, so no face of it lies flush with one of the first.
    block(&mut pd, 3, (0.25, (2.0, 0.25), (4.0, 1.75)), 1.5, new);
    let before = pd.build();
    let tool = (1.0, (1.0, 0.5), (3.0, 1.5));
    let after = built_with(pd, tool, 2.0, ExtrudeMode::Add);
    let second = &before.shape.solids()[1];
    let (wall, faces): (Vec<Shape>, Vec<Shape>) = second
        .faces()
        .map(|face| Shape::from_face(&face))
        .partition(|face| face.bounding_box().is_some_and(|(_, max)| max[0] < 2.1));
    let kept = named(&after);
    let is_kept = |face: &Shape| kept.contains(before.names.name_of(face).expect("it has a name"));
    assert_eq!(wall.len(), 1);
    assert!(!is_kept(&wall[0]));
    assert!(faces.iter().all(is_kept));
    let first = before.shape.solids()[0].faces();
    assert!(first
        .map(|face| Shape::from_face(&face))
        .all(|face| is_kept(&face)));
}

#[test]
fn a_cut_names_the_seam_of_two_touching_bodies_alike_when_two_others_overlap() {
    let seam_names = |other: f64| {
        let mut pd = PersistentData::default();
        for (base, min, max) in [
            (1, 0.0, 2.0),
            (3, 2.0, 4.0),
            (7, 6.0, 8.0),
            (9, other, other + 2.0),
        ] {
            block(
                &mut pd,
                base,
                (0.0, (min, 0.0), (max, 2.0)),
                2.0,
                ExtrudeMode::NewBody,
            );
        }
        let built = built_with(
            pd,
            (2.0, (1.0, 0.5), (10.0, 1.5)),
            -1.0,
            ExtrudeMode::Subtract,
        );
        built
            .shape
            .edges()
            .map(|edge| Shape::from_edge(&edge))
            .filter(|edge| {
                edge.bounding_box().is_some_and(|(min, max)| {
                    (min[0] - 2.0).abs() < 1e-6 && (max[0] - 2.0).abs() < 1e-6
                })
            })
            .map(|edge| built.names.name_of(&edge).cloned())
            .collect::<BTreeSet<_>>()
    };
    let apart = seam_names(8.5);
    assert!(!apart.is_empty());
    assert_eq!(seam_names(7.0), apart);
}

#[test]
fn a_tool_reaching_two_touching_bodies_keeps_their_ids() {
    for saved in [PersistentData::clone, saved_before_joining] {
        let (before, joined) = touching(ExtrudeMode::Add, saved);
        assert_eq!(ids(&joined), ids(&before)[..1]);
        let (before, cut) = touching(ExtrudeMode::Subtract, saved);
        assert_eq!(ids(&cut), ids(&before));
    }
}

#[test]
fn an_add_among_overlapping_bodies_warns_only_when_it_adds_nothing() {
    let warnings = |bodies, tool, depth| {
        built_with(bodies, tool, depth, ExtrudeMode::Add)
            .warnings
            .into_iter()
            .filter(|w| w.step == Uuid::from_u128(TOOL + 1))
            .map(|w| w.message)
            .collect::<Vec<_>>()
    };
    let two = || two_bodies(ExtrudeMode::NewBody);
    assert!(warnings(two(), (2.0, (0.5, 0.5), (2.5, 2.5)), 1.0).is_empty());
    assert!(warnings(two(), (0.0, (1.9, 0.5), (2.1, 1.0)), 1.0).is_empty());
    let mut nested = PersistentData::default();
    block(
        &mut nested,
        1,
        (0.0, (0.0, 0.0), (4.0, 4.0)),
        4.0,
        ExtrudeMode::NewBody,
    );
    block(
        &mut nested,
        3,
        (1.0, (1.0, 1.0), (2.0, 2.0)),
        1.0,
        ExtrudeMode::NewBody,
    );
    for (bodies, tool) in [
        (two(), (0.5, (1.2, 1.2), (1.8, 1.8))),
        (two(), (0.5, (0.2, 0.2), (0.6, 0.6))),
        (two(), (0.5, (2.3, 2.3), (2.7, 2.7))),
        (nested, (3.0, (3.0, 3.0), (3.5, 3.5))),
    ] {
        let inside = warnings(bodies, tool, 0.5);
        assert!(
            inside.iter().any(|w| w.starts_with("This adds nothing.")),
            "{tool:?}: {inside:?}"
        );
    }
}
