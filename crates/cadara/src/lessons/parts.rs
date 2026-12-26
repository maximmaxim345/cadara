//! The parts the hinge lesson places: the leaf twice and the pin through both.

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::revolve::Revolve;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{ChangeBuilder, FolderPath, Path as DocPath, PathCreationError, ProjectView};
use uuid::Uuid;

/// The front and the back of the plate, in millimeters. It lies beside the axis, so a second
/// leaf turned over closes against it with a gap.
const PLATE: [f64; 2] = [1.0, 4.0];
const HEIGHT: f64 = 40.0;
/// The radius of the barrel, whose axis is Z and which is half as high as the plate, so the
/// barrel of a second leaf turned over fits above it.
const BARREL: f64 = 4.0;
const PIN: f64 = 2.0;
/// The gap around the pin, wide enough to print both parts.
const PLAY: f64 = 0.2;
/// The radius and the height of the pin's head.
const HEAD: [f64; 2] = [5.0, 2.5];
/// How far the pin comes out of the lower barrel, and how much its rims are broken.
const TIP: f64 = 1.0;

/// A part a lesson has ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    HingeLeaf,
    HingePin,
}

/// Adds the document `name` with the steps of `part`, unless one of that name is there.
pub(super) fn add(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    part: Part,
    name: &str,
) -> Result<(), PathCreationError> {
    if view.documents().any(|document| document.name() == name) {
        return Ok(());
    }
    let at = DocPath::in_folder(&FolderPath::Root, name)?;
    let mut document = view.create_document::<ModelingModule>(cb, at);
    let steps = match part {
        Part::HingeLeaf => leaf(),
        Part::HingePin => pin(),
    };
    let mut data = document.primary_data::<ModelingModule>();
    for (id, name, operation) in steps {
        data.apply_persistent(ModelingTransaction::Create(Create {
            id,
            before: None,
            name,
            operation,
            part_number: None,
            folder: None,
            joins_touching: true,
        }));
    }
    Ok(())
}

/// Half a hinge with its barrel standing on the ground plane.
fn leaf() -> Vec<(Uuid, String, ModelingOperation)> {
    let blind = |depth| ExtrudeExtent::Blind { depth };
    let steps = [
        (rectangle([5.0, 35.0]), blind(HEIGHT), ExtrudeMode::Add),
        (rectangle([0.0, 6.0]), blind(HEIGHT / 2.0), ExtrudeMode::Add),
        (
            circles(Plane::XY, &[(0.0, 0.0)], BARREL),
            blind(HEIGHT / 2.0),
            ExtrudeMode::Add,
        ),
        (
            circles(Plane::XY, &[(0.0, 0.0)], PIN + PLAY),
            ExtrudeExtent::ThroughAll,
            ExtrudeMode::Subtract,
        ),
        (
            circles(Plane::XZ, &[(22.0, 10.0), (22.0, 30.0)], 2.5),
            ExtrudeExtent::ThroughAll,
            ExtrudeMode::Subtract,
        ),
    ];
    let steps = (1..).zip(steps).flat_map(|(n, (sketch, extent, mode))| {
        let sketch_id = Uuid::new_v4();
        let extrude = Extrude {
            sketch_id,
            extent,
            picked_mode: Some(mode),
            ..Extrude::default()
        };
        [
            (
                sketch_id,
                format!("Sketch {n}"),
                ModelingOperation::Sketch(sketch),
            ),
            (
                Uuid::new_v4(),
                format!("Extrude {n}"),
                ModelingOperation::Extrude(extrude),
            ),
        ]
    });
    steps.collect()
}

/// The pin on its head, so the shoulder that lands on the hinge faces up beside it.
fn pin() -> Vec<(Uuid, String, ModelingOperation)> {
    let [head, under] = HEAD;
    let end = under + HEIGHT + TIP;
    let half = [
        (0.0, 0.0),
        (head - TIP, 0.0),
        (head, TIP),
        (head, under),
        (PIN, under),
        (PIN, end - TIP),
        (PIN - TIP, end),
        (0.0, end),
    ];
    let sketch_id = Uuid::new_v4();
    let revolve = Revolve {
        sketch_id,
        axis: Some(Axis {
            reference: AxisRef::World(WorldAxis::Z),
            flip: false,
            oriented: true,
        }),
        ..Revolve::default()
    };
    vec![
        (
            sketch_id,
            "Sketch 1".to_owned(),
            ModelingOperation::Sketch(polygon(Plane::XZ, &half)),
        ),
        (
            Uuid::new_v4(),
            "Revolve 1".to_owned(),
            ModelingOperation::Revolve(revolve),
        ),
    ]
}

fn point(sketch: &mut Sketch, x: f64, y: f64) -> Uuid {
    let id = Uuid::new_v4();
    let pos = Point2D::new(x, y);
    sketch.points.push((id, SketchPoint { pos, fixed: false }));
    id
}

/// As thick as the plate, from the first to the second of `xs`.
fn rectangle(xs: [f64; 2]) -> Sketch {
    let [front, back] = PLATE;
    let corners = [(xs[0], front), (xs[1], front), (xs[1], back), (xs[0], back)];
    polygon(Plane::XY, &corners)
}

fn polygon(plane: Plane, corners: &[(f64, f64)]) -> Sketch {
    let mut sketch = Sketch {
        plane: SketchPlane::World(plane),
        ..Sketch::default()
    };
    let corners: Vec<Uuid> = corners
        .iter()
        .map(|(x, y)| point(&mut sketch, *x, *y))
        .collect();
    for (at, start) in corners.iter().enumerate() {
        let end = corners[(at + 1) % corners.len()];
        let line = SketchEntity::Line { start: *start, end };
        sketch.entities.push((Uuid::new_v4(), line));
    }
    sketch
}

fn circles(plane: Plane, centers: &[(f64, f64)], radius: f64) -> Sketch {
    let mut sketch = Sketch {
        plane: SketchPlane::World(plane),
        ..Sketch::default()
    };
    for (x, y) in centers {
        let center = point(&mut sketch, *x, *y);
        let circle = SketchEntity::Circle { center, radius };
        sketch.entities.push((Uuid::new_v4(), circle));
    }
    sketch
}
