//! Models whose picked face a step inserted later splits into pieces.

use super::{add, rect_sketch};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::step_error::{StepWarning, WalkError};
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use occara::shape::{Shape, SurfaceType};
use uuid::Uuid;

pub const BOX: u128 = 1;
pub const CUT: u128 = 10;
pub const SECOND_CUT: u128 = 20;
/// The step that holds the pick.
pub const PICKING: u128 = 90;

pub fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

pub fn at(height: f64) -> SketchPlane {
    SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: height,
    }
}

pub fn extrude(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent,
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    })
}

/// The box of the test round, x -50 to 40, y -20 to 30 and 15 high.
pub fn block() -> PersistentData {
    let mut pd = PersistentData::default();
    let outline = rect_sketch(
        SketchPlane::World(Plane::XY),
        100,
        (-50.0, -20.0),
        (40.0, 30.0),
    );
    add(&mut pd, BOX, ModelingOperation::Sketch(outline));
    let extent = ExtrudeExtent::Blind { depth: 15.0 };
    add(&mut pd, BOX + 1, extrude(BOX, extent, ExtrudeMode::Add));
    pd
}

pub fn circle_sketch(plane: SketchPlane, base: u128, center: (f64, f64), radius: f64) -> Sketch {
    let point = SketchPoint {
        pos: Point2D::new(center.0, center.1),
        fixed: false,
    };
    let circle = SketchEntity::Circle {
        center: id(base),
        radius,
    };
    Sketch {
        points: vec![(id(base), point)],
        entities: vec![(id(base + 10), circle)],
        ..rect_sketch(plane, base, center, center)
    }
}

/// A round plate of radius 20 and 15 high.
pub fn disc() -> PersistentData {
    let mut pd = PersistentData::default();
    let circle = circle_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), 20.0);
    add(&mut pd, BOX, ModelingOperation::Sketch(circle));
    let extent = ExtrudeExtent::Blind { depth: 15.0 };
    add(&mut pd, BOX + 1, extrude(BOX, extent, ExtrudeMode::Add));
    pd
}

pub fn create(
    pd: &mut PersistentData,
    n: u128,
    before: Option<u128>,
    operation: ModelingOperation,
) {
    pd.apply(ModelingTransaction::Create(Create {
        id: id(n),
        before: before.map(id),
        name: format!("Step {n}"),
        operation,
        part_number: None,
        folder: None,
        joins_touching: false,
    }));
}

/// Cuts x `from` to `to` across the whole width, `depth` deep from the top or through all, see [`cut_box`].
pub fn cut(pd: &mut PersistentData, base: u128, (from, to): (f64, f64), depth: Option<f64>) {
    cut_box(pd, base, (from, -40.0), (to, 40.0), depth);
}

/// Cuts from `min` to `max`, `depth` deep from the top or through all, before the step with the pick if there is one.
pub fn cut_box(
    pd: &mut PersistentData,
    base: u128,
    min: (f64, f64),
    max: (f64, f64),
    depth: Option<f64>,
) {
    let sketch = rect_sketch(at(15.0), base * 1000, min, max);
    cut_sketch(pd, base, sketch, depth);
}

/// Cuts a round hole of `radius` around `center`, `depth` deep from the top or through all, before the step with the pick if there is one.
pub fn cut_round(
    pd: &mut PersistentData,
    base: u128,
    center: (f64, f64),
    radius: f64,
    depth: Option<f64>,
) {
    let circle = circle_sketch(at(15.0), base * 1000, center, radius);
    cut_sketch(pd, base, circle, depth);
}

pub fn cut_sketch(pd: &mut PersistentData, base: u128, sketch: Sketch, depth: Option<f64>) {
    let before = before_picking(pd);
    create(pd, base, before, ModelingOperation::Sketch(sketch));
    let extent = depth.map_or(ExtrudeExtent::ThroughAll, |depth| ExtrudeExtent::Blind {
        depth: -depth,
    });
    create(
        pd,
        base + 1,
        before,
        extrude(base, extent, ExtrudeMode::Subtract),
    );
}

/// The step with the pick, if there is one.
pub fn before_picking(pd: &PersistentData) -> Option<u128> {
    pd.steps()
        .iter()
        .any(|s| s.id == id(PICKING))
        .then_some(PICKING)
}

/// The flat faces of the model 15 above the ground, from left to right.
pub fn tops(built: &BuiltModel) -> Vec<TopoRef> {
    let mut tops: Vec<TopoRef> = built
        .shape
        .faces()
        .filter(|face| matches!(face.surface_type(), Some(SurfaceType::Plane { .. })))
        .filter_map(|face| {
            built
                .names
                .reference(&Shape::from_face(&face), &built.shape)
        })
        .filter(|r| (r.fingerprint.centroid[2] - 15.0).abs() < 1e-9)
        .collect();
    tops.sort_by(|a, b| a.fingerprint.centroid[0].total_cmp(&b.fingerprint.centroid[0]));
    tops
}

pub fn volumes(built: &BuiltModel) -> Vec<f64> {
    let mut volumes: Vec<f64> = built.bodies.iter().map(|b| b.shape.volume()).collect();
    volumes.sort_by(f64::total_cmp);
    volumes
}

#[track_caller]
pub fn assert_volumes(built: &BuiltModel, expected: &[f64]) {
    let volumes = volumes(built);
    assert_eq!(volumes.len(), expected.len(), "{volumes:?}");
    for (volume, expected) in volumes.iter().zip(expected) {
        assert!((volume - expected).abs() < 1e-3, "{volumes:?}");
    }
}

#[track_caller]
pub fn assert_silent(built: &BuiltModel) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

/// Widens the box to the right, which changes the size of the right piece.
pub fn widen(pd: &mut PersistentData, to: f64) {
    for (point, y) in [(101, -20.0), (102, 30.0)] {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(BOX),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: id(point),
                pos: Point2D::new(to, y),
            }),
        });
    }
}

/// The one warning of a build without errors, which the step with the pick gives.
#[track_caller]
pub fn only_warning(built: &BuiltModel, pick_again: impl Into<WalkError>) -> StepWarning {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let [warning] = built.warnings.as_slice() else {
        panic!("one warning, got {:?}", built.warnings);
    };
    assert_eq!(warning.step, id(PICKING));
    assert_eq!(warning.pick_again, Some(pick_again.into()));
    warning.clone()
}
