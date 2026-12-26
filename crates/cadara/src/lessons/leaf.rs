//! The part the hinge lesson places twice.

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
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

/// Adds the document `name` with half a hinge, unless one of that name is there.
pub(super) fn add(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    name: &str,
) -> Result<(), PathCreationError> {
    if view.documents().any(|document| document.name() == name) {
        return Ok(());
    }
    let at = DocPath::in_folder(&FolderPath::Root, name)?;
    let mut document = view.create_document::<ModelingModule>(cb, at);
    let mut part = document.primary_data::<ModelingModule>();
    let mut create = |name: String, operation| {
        let id = Uuid::new_v4();
        part.apply_persistent(ModelingTransaction::Create(Create {
            id,
            before: None,
            name,
            operation,
            part_number: None,
            folder: None,
            joins_touching: true,
        }));
        id
    };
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
            circles(Plane::XZ, &[(22.0, 10.0), (22.0, 30.0)], 2.5),
            ExtrudeExtent::ThroughAll,
            ExtrudeMode::Subtract,
        ),
    ];
    for (n, (sketch, extent, mode)) in (1..).zip(steps) {
        let sketch_id = create(format!("Sketch {n}"), ModelingOperation::Sketch(sketch));
        let extrude = Extrude {
            sketch_id,
            extent,
            picked_mode: Some(mode),
            ..Extrude::default()
        };
        create(format!("Extrude {n}"), ModelingOperation::Extrude(extrude));
    }
    Ok(())
}

fn point(sketch: &mut Sketch, x: f64, y: f64) -> Uuid {
    let id = Uuid::new_v4();
    let pos = Point2D::new(x, y);
    sketch.points.push((id, SketchPoint { pos, fixed: false }));
    id
}

/// As thick as the plate, from the first to the second of `xs`.
fn rectangle(xs: [f64; 2]) -> Sketch {
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..Sketch::default()
    };
    let [front, back] = PLATE;
    let corners = [(xs[0], front), (xs[1], front), (xs[1], back), (xs[0], back)];
    let corners = corners.map(|(x, y)| point(&mut sketch, x, y));
    for (at, start) in corners.into_iter().enumerate() {
        let end = corners[(at + 1) % corners.len()];
        let line = SketchEntity::Line { start, end };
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
