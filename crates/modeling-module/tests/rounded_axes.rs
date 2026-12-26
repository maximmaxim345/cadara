//! Steps turning about a circle that was rounded or chamfered after they were made.

use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::coil::{Coil, CoilSection, CoilSize};
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::datum_axis::DatumAxis;
use modeling_module::operation::datum_point::DatumPoint;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::TAU;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const HUB: u128 = 2;
const ROUND: u128 = 5;
const PROFILE: u128 = 7;
const STEP: u128 = 6;

/// A round pillar of `radius` around (`x`, 0), sketched in step `id` and extruded in the next.
fn pillar(pd: &mut PersistentData, id: u128, x: f64, radius: f64) {
    let center = Uuid::from_u128(id * 10);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(x, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(id * 10 + 1),
            SketchEntity::Circle { center, radius },
        )],
        ..Sketch::default()
    };
    add(pd, id, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(id),
        extent: ExtrudeExtent::Blind { depth: 20.0 },
        picked_mode: Some(ExtrudeMode::NewBody),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    };
    add(pd, id + 1, ModelingOperation::Extrude(extrude));
}

/// The top rim of the pillar at the origin as a pick stores it, without its place when `saved`.
fn rim(built: &BuiltModel, saved: bool) -> TopoRef {
    let on_top = |s: &Shape| {
        let axis = s.as_edge().and_then(|e| e.circle_axis());
        axis.is_some_and(|axis| {
            let at = axis.location();
            at.x().abs() < 1e-6 && (at.z() - 20.0).abs() < 1e-6
        })
    };
    let mut edges = built.shape.edges().map(|e| Shape::from_edge(&e));
    let rim = edges.find(on_top).expect("the hub has a top rim");
    let around = built.names.neighbors(&built.shape);
    let reference = around.reference(&rim).expect("the rim has a name");
    if saved {
        reference
    } else {
        around.placed(reference, &rim)
    }
}

/// A hub and a smaller pillar beside it, with the axis of the hub's top rim.
fn hub(saved: bool) -> (PersistentData, Axis) {
    let mut pd = PersistentData::default();
    pillar(&mut pd, HUB - 1, 0.0, 5.0);
    pillar(&mut pd, 3, 15.0, 2.0);
    let axis = Axis {
        reference: AxisRef::Edge(Box::new(rim(&pd.build(), saved))),
        flip: false,
        oriented: true,
    };
    (pd, axis)
}

/// Every step that turns about an edge, turning about `axis`, and the datums on its line and center.
fn turning(axis: &Axis) -> [ModelingOperation; 6] {
    let datum = |kind| {
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XZ),
            kind,
            ..DatumPlane::default()
        })
    };
    [
        ModelingOperation::Pattern(Pattern::Circular {
            source: PatternSource::Features(vec![Uuid::from_u128(3), Uuid::from_u128(4)]),
            axis: axis.clone(),
            count: 4,
            angle: TAU,
        }),
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(PROFILE),
            axis: Some(axis.clone()),
            angle: 2.0,
            mode: ExtrudeMode::NewBody,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::default(),
        }),
        ModelingOperation::Coil(Coil {
            axis: Some(axis.clone()),
            diameter: 60.0,
            revolutions: 2.0,
            size: CoilSize::Pitch { pitch: 5.0 },
            section: CoilSection::Circle,
            section_size: 2.0,
            mode: ExtrudeMode::NewBody,
            profile: None,
        }),
        datum(DatumKind::Angle {
            axis: Some(axis.clone()),
            angle: 0.5,
        }),
        datum(DatumKind::Axis(DatumAxis::Line {
            line: Some(axis.clone()),
            along: None,
        })),
        datum(DatumKind::Point(DatumPoint::At {
            point: Some(PointRef::CircleCenter(Box::new(edge_of(axis).clone()))),
        })),
    ]
}

/// The hub with the step `operation` turning about its rim.
fn turned(saved: bool, operation: impl Fn(&Axis) -> ModelingOperation) -> (PersistentData, Axis) {
    let (mut pd, axis) = hub(saved);
    let profile = rect_sketch(SketchPlane::World(Plane::XZ), 700, (40.0, 2.0), (43.0, 6.0));
    add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
    add(&mut pd, STEP, operation(&axis));
    (pd, axis)
}

/// `pd` with the hub's top rim rounded by `operation` before the last step.
fn rounded(mut pd: PersistentData, operation: ModelingOperation) -> BuiltModel {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(ROUND),
        before: Some(Uuid::from_u128(STEP)),
        name: "Round".into(),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    pd.build()
}

fn breaks(rim: &TopoRef) -> [ModelingOperation; 2] {
    [
        ModelingOperation::Fillet(Fillet {
            radius: 2.0,
            target: FilletTarget::Edges(vec![rim.clone()]),
            end: None,
            more_sets: Vec::new(),
        }),
        ModelingOperation::Chamfer(Chamfer {
            distance: 2.0,
            target: ChamferTarget::Edges(vec![rim.clone()]),
            uneven: None,
        }),
    ]
}

fn messages(built: &BuiltModel) -> Vec<&str> {
    let warnings = built.warnings.iter();
    warnings.map(|w| w.message.as_str()).collect()
}

fn edge_of(axis: &Axis) -> &TopoRef {
    let AxisRef::Edge(rim) = &axis.reference else {
        unreachable!("it turns about an edge")
    };
    rim
}

/// The middle of the boxes of the bodies `built` has after the pillars, and its datums.
fn made(built: &BuiltModel) -> Vec<[f64; 3]> {
    let solids = built.shape.solids();
    let others = solids.iter().filter(|s| {
        let (min, max) = s.bounding_box().expect("a solid has a box");
        // The hub alone changes with its rim.
        (min[0] + max[0]).abs() > 1e-3 || max[0] > 6.0
    });
    let boxes = others.flat_map(|s| {
        let (min, max) = s.bounding_box().expect("a solid has a box");
        [min, max]
    });
    let planes = built.datum_frames.iter().flat_map(|(_, frame)| {
        let (at, normal) = (frame.origin, frame.normal);
        [[at.x, at.y, at.z], [normal.x, normal.y, normal.z]]
    });
    let axes = built.datum_axes.iter();
    let axes = axes.flat_map(|(_, line)| [line.origin.into(), line.direction.into()]);
    let points = built.datum_points.iter().map(|(_, at)| (*at).into());
    boxes.chain(planes).chain(axes).chain(points).collect()
}

#[test]
fn a_step_turning_about_a_rim_stays_when_the_rim_is_rounded() {
    for step in 0..6 {
        let (pd, axis) = turned(false, |axis| turning(axis)[step].clone());
        let was = pd.build();
        assert!(was.errors.is_empty(), "{:?}", was.errors);
        let line = was.axis_line(&axis).expect("the rim is there");
        let rim = edge_of(&axis);
        for operation in breaks(rim) {
            let now = rounded(pd.clone(), operation);
            assert!(now.errors.is_empty(), "{step}: {:?}", now.errors);
            assert_eq!(messages(&now), messages(&was));
            assert!(now.names.resolve_all(rim).is_empty());
            let (at, along) = now.axis_line(&axis).expect("it follows the rim");
            let (before, after) = (made(&was), made(&now));
            assert_eq!(before.len(), after.len());
            let pairs = before.iter().chain([&line.0, &line.1]).flatten();
            for (a, b) in pairs.zip(after.iter().chain([&at, &along]).flatten()) {
                assert!((a - b).abs() < 1e-6, "{step}: {before:?} is not {after:?}");
            }
        }
    }
}

#[test]
fn a_saved_axis_and_a_fillet_on_a_rim_never_follow_its_rounding() {
    let (pd, axis) = turned(true, |axis| turning(axis)[0].clone());
    let saved = edge_of(&axis);
    for operation in breaks(saved) {
        let now = rounded(pd.clone(), operation);
        assert!(now.names.rounded_rim(saved).is_none());
    }

    let (mut twice, axis) = hub(false);
    let [fillet, chamfer] = breaks(edge_of(&axis));
    add(&mut twice, ROUND, fillet);
    add(&mut twice, STEP, chamfer);
    let now = twice.build();
    let failed: Vec<Uuid> = now.errors.iter().map(|e| e.step).collect();
    assert_eq!(failed, [Uuid::from_u128(STEP)]);
}
