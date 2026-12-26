//! Parts to pin comments on, and where their pins sit.

use annotations::{PartPins, Pin, PinState, Target};
use modeling_module::body::PartId;
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Hole, HoleChange, HoleKind};
use modeling_module::operation::pattern::{Pattern, PatternChange};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, Create, Delete, ModelingTransaction, PersistentData,
};
use modeling_module::session_data::{Rollback, ShownSession};
use module::DataSection;
use occara::geom::Point;
use occara::shape::{Shape, Vertex};
use project::DataId;
use std::collections::BTreeSet;
use uuid::Uuid;

pub const BASE: u128 = 1;
pub const PLATE: u128 = 2;
pub const CUT_SKETCH: u128 = 3;
pub const CUT: u128 = 4;

pub type Corner = (f64, f64);

/// An axis-aligned rectangle on XY, its points numbered from `ids`, its lines from `ids + 10`.
pub fn rectangle(ids: u128, min: Corner, max: Corner) -> ModelingOperation {
    let corners = [min, (max.0, min.1), max, (min.0, max.1)];
    ModelingOperation::Sketch(Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (ids..)
            .zip(corners)
            .map(|(id, (x, y))| {
                let pos = Point2D::new(x, y);
                (Uuid::from_u128(id), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..4)
            .map(|i| (Uuid::from_u128(ids + 10 + i), line(ids, i)))
            .collect(),
        ..Sketch::default()
    })
}

/// The side `i` of the rectangle numbered from `ids`.
pub fn line(ids: u128, i: u128) -> SketchEntity {
    SketchEntity::Line {
        start: Uuid::from_u128(ids + i),
        end: Uuid::from_u128(ids + (i + 1) % 4),
    }
}

pub fn extrude(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

pub fn add(part: &mut PersistentData, id: u128, operation: ModelingOperation) {
    part.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: format!("Step {id}"),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
}

/// An 80 x 50 x 30 plate with a corner at the origin.
pub fn plate() -> PersistentData {
    let mut part = PersistentData::default();
    add(&mut part, BASE, rectangle(100, (0.0, 0.0), (80.0, 50.0)));
    add(&mut part, PLATE, extrude(BASE, 30.0, ExtrudeMode::Add));
    part
}

/// Cuts a 10 wide groove across the middle of the plate, `depth` deep from below.
pub fn groove(part: &mut PersistentData, depth: f64) {
    add(part, CUT_SKETCH, rectangle(300, (35.0, -5.0), (45.0, 55.0)));
    add(part, CUT, extrude(CUT_SKETCH, depth, ExtrudeMode::Subtract));
}

pub fn set_depth(part: &mut PersistentData, step: u128, depth: f64) {
    part.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(step),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth })),
    });
}

pub fn move_point(part: &mut PersistentData, step: u128, point: u128, to: Corner) {
    part.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(step),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(point),
            pos: Point2D::new(to.0, to.1),
        }),
    });
}

pub fn delete_entity(part: &mut PersistentData, step: u128, id: u128) {
    part.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(step),
        change: ModelingChange::Sketch(SketchChange::DeleteEntity {
            id: Uuid::from_u128(id),
        }),
    });
}

pub fn delete(part: &mut PersistentData, step: u128) {
    part.apply(ModelingTransaction::Delete(Delete {
        id: Uuid::from_u128(step),
        name: String::new(),
    }));
}

pub fn suppress(part: &mut PersistentData, step: u128, suppressed: bool) {
    part.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(step),
        suppressed,
    });
}

/// Pins the face or edge of `part` holding the point `at`.
pub fn pin(part: &PersistentData, at: [f64; 3], subs: fn(&Shape) -> Vec<Shape>) -> Pin {
    let built = part.build();
    let point = Shape::from_vertex(&Vertex::from_point(&Point::new(at[0], at[1], at[2])));
    let on = subs(&built.shape)
        .into_iter()
        .find(|sub| sub.distance(&point).is_some_and(|d| d.value < 1e-6))
        .expect("something of the part holds the point");
    let hidden = BTreeSet::new();
    PartPins::new(part, &built, shown(Rollback::End, &hidden))
        .pin(DataId::from_uuid(Uuid::from_u128(9)), &on, at)
        .expect("every face and edge has a name")
}

/// A session with nothing being edited.
pub fn shown(rollback: Rollback, hidden: &BTreeSet<PartId>) -> ShownSession<'_> {
    ShownSession {
        draft: None,
        rollback,
        hidden_parts: hidden,
        handle_drag: false,
    }
}

pub fn pin_face(part: &PersistentData, at: [f64; 3]) -> Pin {
    pin(part, at, |shape| {
        shape.faces().map(|f| Shape::from_face(&f)).collect()
    })
}

pub fn pin_edge(part: &PersistentData, at: [f64; 3]) -> Pin {
    pin(part, at, |shape| {
        shape.edges().map(|e| Shape::from_edge(&e)).collect()
    })
}

pub fn state_in(
    part: &PersistentData,
    built: &BuiltModel,
    rollback: Rollback,
    hidden: &BTreeSet<PartId>,
    pin: &Pin,
) -> PinState {
    PartPins::new(part, built, shown(rollback, hidden)).state(pin)
}

/// The state of `pin` with everything shown.
pub fn state(part: &PersistentData, pin: &Pin) -> PinState {
    state_in(part, &part.build(), Rollback::End, &BTreeSet::new(), pin)
}

pub fn assert_found(part: &PersistentData, pin: &Pin, expected: [f64; 3]) {
    match state(part, pin) {
        PinState::Found { at } => assert_near(at, expected),
        other => panic!("{other:?} instead of found at {expected:?}"),
    }
}

pub fn assert_near(at: [f64; 3], expected: [f64; 3]) {
    let near = at.iter().zip(&expected).all(|(a, b)| (a - b).abs() < 1e-6);
    assert!(near, "at {at:?} instead of {expected:?}");
}

/// A circle around `center` on `plane`, its point `ids` and its curve `ids + 10`.
pub fn circle(plane: SketchPlane, ids: u128, center: Corner, radius: f64) -> ModelingOperation {
    let pos = Point2D::new(center.0, center.1);
    ModelingOperation::Sketch(Sketch {
        plane,
        points: vec![(Uuid::from_u128(ids), SketchPoint { pos, fixed: false })],
        entities: vec![(
            Uuid::from_u128(ids + 10),
            SketchEntity::Circle {
                center: Uuid::from_u128(ids),
                radius,
            },
        )],
        ..Sketch::default()
    })
}

/// A Hole step 5 mm across through everything above XY at `centers`.
pub fn holes(centers: &[Corner]) -> ModelingOperation {
    ModelingOperation::Hole(Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: points(centers),
        extent: ExtrudeExtent::ThroughAll,
        drill: None,
        ..Hole::new(5.0)
    })
}

fn points(centers: &[Corner]) -> Vec<Point2D> {
    centers.iter().map(|&(x, y)| Point2D::new(x, y)).collect()
}

pub fn set_centers(part: &mut PersistentData, step: u128, centers: &[Corner]) {
    part.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(step),
        change: ModelingChange::Hole(HoleChange::SetCenters(points(centers))),
    });
}

pub fn set_diameter(part: &mut PersistentData, step: u128, diameter: f64) {
    part.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(step),
        change: ModelingChange::Hole(HoleChange::SetKind(HoleKind::Simple { diameter })),
    });
}

/// A 1 mm Fillet step on the edges of `part` holding the points `at`.
pub fn round(part: &mut PersistentData, step: u128, at: &[[f64; 3]]) {
    let picks = at.iter().map(|at| match pin_edge(part, *at).on {
        Target::Item { on, .. } => *on,
        _ => unreachable!("a pinned edge is an item"),
    });
    let target = FilletTarget::Edges(picks.collect());
    let fillet = Fillet {
        radius: 1.0,
        target,
        more_sets: vec![],
        end: None,
    };
    add(part, step, ModelingOperation::Fillet(fillet));
}

pub fn set_pattern(part: &mut PersistentData, step: u128, pattern: Pattern) {
    part.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(step),
        change: ModelingChange::Pattern(PatternChange::Set(pattern)),
    });
}
