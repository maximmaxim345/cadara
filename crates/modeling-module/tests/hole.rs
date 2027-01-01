// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Drill, Hole, HoleKind, HoleTip};
use modeling_module::operation::hole_size::HoleStandard;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::thread::Thread;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::topo::name::NameTag;
use module::DataSection;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::add;

const SKETCH: u128 = 100;
const EXTRUDE: u128 = 200;
const HOLE: u128 = 500;

fn box_model() -> PersistentData {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(10 + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(20 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(10 + i),
                        end: Uuid::from_u128(10 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    };
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::Blind { depth: 0.5 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

fn hole_step(kind: HoleKind, extent: ExtrudeExtent) -> ModelingOperation {
    ModelingOperation::Hole(Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![Point2D::new(0.5, 0.5)],
        kind,
        extent,
        points: None,
        references: Vec::new(),
        drill: None,
        ..Hole::default()
    })
}

#[test]
fn simple_through_hole_removes_cylinder_volume() {
    let mut pd = box_model();
    add(
        &mut pd,
        HOLE,
        hole_step(
            HoleKind::Simple { diameter: 0.2 },
            ExtrudeExtent::ThroughAll,
        ),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = PI.mul_add(-(0.1 * 0.1 * 0.5), 0.5);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-3,
        "mass: {}",
        built.shape.volume()
    );
    // The drilled wall is semantically named.
    assert!(built
        .shape
        .faces()
        .filter_map(|f| built
            .names
            .name_of(&occara::shape::Shape::from_face(&f))
            .cloned())
        .any(|n| matches!(n.tag, NameTag::HoleWall { .. })));
}

#[test]
fn blind_hole_stops_at_depth() {
    let mut pd = box_model();
    add(
        &mut pd,
        HOLE,
        hole_step(
            HoleKind::Simple { diameter: 0.2 },
            ExtrudeExtent::Blind { depth: 0.3 },
        ),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = PI.mul_add(-(0.1 * 0.1 * 0.3), 0.5);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-3,
        "mass: {}",
        built.shape.volume()
    );
}

#[test]
fn counterbore_removes_both_bores() {
    let mut pd = box_model();
    add(
        &mut pd,
        HOLE,
        hole_step(
            HoleKind::Counterbore {
                diameter: 0.1,
                bore_diameter: 0.2,
                bore_depth: 0.1,
            },
            ExtrudeExtent::ThroughAll,
        ),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let through = PI * 0.05 * 0.05 * 0.5;
    let bore_extra = PI * (0.1 * 0.1 - 0.05 * 0.05) * 0.1;
    let expected = 0.5 - through - bore_extra;
    assert!(
        (built.shape.volume() - expected).abs() < 1e-3,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

#[test]
fn countersink_removes_cone_volume() {
    let mut pd = box_model();
    add(
        &mut pd,
        HOLE,
        hole_step(
            HoleKind::Countersink {
                diameter: 0.1,
                sink_diameter: 0.2,
                angle: std::f64::consts::FRAC_PI_2,
            },
            ExtrudeExtent::ThroughAll,
        ),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // The 90 degree recess widens from radius 0.05 to 0.1 over the first 0.05.
    let bore = PI * 0.05 * 0.05 * 0.45;
    let recess = PI * 0.05 * (0.1 * 0.1 + 0.1 * 0.05 + 0.05 * 0.05) / 3.0;
    let expected = 0.5 - bore - recess;
    let volume = built.shape.volume();
    assert!((volume - expected).abs() < 1e-6, "{volume} vs {expected}");
    assert!(
        built.shape.edges().any(|edge| {
            edge.circle_radius().is_some_and(|r| (r - 0.1).abs() < 1e-6)
                && edge
                    .circle_axis()
                    .is_some_and(|axis| axis.location().z().abs() < 1e-6)
        }),
        "the wide mouth is on the sketch plane"
    );
}

#[test]
fn hole_follows_upstream_plane_edit() {
    let mut pd = box_model();
    add(
        &mut pd,
        HOLE,
        hole_step(
            HoleKind::Simple { diameter: 0.2 },
            ExtrudeExtent::ThroughAll,
        ),
    );
    // Growing the box: a through hole still passes through everything.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(EXTRUDE),
        change: ModelingChange::Extrude(
            modeling_module::operation::extrude::ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                depth: 1.0,
            }),
        ),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = PI.mul_add(-(0.1 * 0.1), 1.0);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-3,
        "mass: {}",
        built.shape.volume()
    );
}

#[test]
fn hole_on_dead_face_plane_reports_error() {
    let mut pd = box_model();
    let hole = Hole {
        plane: SketchPlane::Face {
            reference: Box::new(modeling_module::topo::name::TopoRef {
                name: modeling_module::topo::name::TopoName {
                    step: Uuid::from_u128(999),
                    kind: modeling_module::topo::name::SubshapeKind::Face,
                    tag: NameTag::FilletFace,
                    parents: vec![],
                },
                selector: modeling_module::topo::name::RefSelector::Single,
                fingerprint: modeling_module::topo::name::Fingerprint {
                    centroid: [99.0, 99.0, 99.0],
                    size: 1.0,
                    geometry: modeling_module::topo::name::GeometryKey::Unknown,
                },
                adjacency: vec![],
            }),
            frame_hint: modeling_module::operation::sketch::PlaneFrame::new(
                [0.0; 3],
                [1.0, 0.0, 0.0],
            ),
        },
        centers: vec![Point2D::new(0.5, 0.5)],
        kind: HoleKind::Simple { diameter: 0.2 },
        extent: ExtrudeExtent::ThroughAll,
        points: None,
        references: Vec::new(),
        drill: None,
        ..Hole::default()
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let built = pd.build();
    assert!(
        built.errors.iter().any(|e| e.step == Uuid::from_u128(HOLE)),
        "{:?}",
        built.errors
    );
}

#[test]
fn counterbore_and_countersink_start_from_the_hole_not_from_each_other() {
    let plain = Hole::new(2.0);
    let mut bored = plain.clone();
    bored.kind = HoleKind::Counterbore {
        diameter: 2.0,
        bore_diameter: 7.0,
        bore_depth: 1.0,
    };
    assert_eq!(bored.countersink(), plain.countersink());
    let mut sunk = plain.clone();
    sunk.kind = HoleKind::Countersink {
        diameter: 2.0,
        sink_diameter: 7.0,
        angle: Hole::SINK_ANGLE,
    };
    assert_eq!(sunk.counterbore(), plain.counterbore());
}

#[test]
fn a_hole_too_wide_or_too_narrow_for_its_thread_warns_and_is_still_drilled() {
    let warnings = |diameter| {
        let ModelingOperation::Hole(hole) =
            hole_step(HoleKind::Simple { diameter }, ExtrudeExtent::ThroughAll)
        else {
            unreachable!("`hole_step` makes a hole");
        };
        let mut pd = box_model();
        let thread = Thread {
            standard: HoleStandard::IsoMetric,
            designation: "M0.2".into(),
            diameter: 0.2,
            pitch: 0.05,
        };
        add(
            &mut pd,
            HOLE,
            ModelingOperation::Hole(Hole {
                thread: Some(Box::new(thread)),
                drill: Some(Drill {
                    tip: HoleTip::Flat,
                    flipped: true,
                    oriented: true,
                    both_ways: false,
                }),
                ..hole
            }),
        );
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.shape.volume() < 0.5 - 1e-3);
        let messages = built.warnings.iter().map(|w| w.message.clone());
        messages.collect::<Vec<_>>()
    };
    assert_eq!(
        warnings(0.2),
        ["The hole is too wide for its M0.2 x 0.05 thread. Enter a smaller diameter or turn Threaded off."]
    );
    assert!(warnings(0.15).is_empty());
    // The crests of the thread are 0.1459 apart.
    assert!(warnings(0.146).is_empty());
    assert_eq!(
        warnings(0.145),
        ["The hole is too narrow for its M0.2 x 0.05 thread. Enter a larger diameter or turn Threaded off."]
    );
}
