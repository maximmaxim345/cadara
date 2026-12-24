//! Plates with holes, pockets and bosses, imported from a STEP file like a body without steps to edit.
use super::{add, rect_sketch};
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::import::{FileFormat, Import};
use modeling_module::operation::sketch::{PlaneFrame, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::topo::name::TopoRef;
use occara::geom::{Direction, Point, Vector};
use occara::shape::{AddableToWire, Edge, Face, Shape, SurfaceType, Wire};
use std::sync::Arc;

/// The id of the import step.
const IMPORT: u128 = 1;
/// The volume of [`plate`].
pub const PLATE: f64 = 60_000.0;

pub struct Files(Arc<project::Attachment>);

impl ProjectInputs for Files {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Some(Arc::clone(&self.0))
    }
}

/// A part holding only the import of `solid` written to a STEP file.
pub fn imported(solid: &Shape) -> (Files, PersistentData) {
    let product = occara::step::Product {
        name: "Part".into(),
        content: occara::step::Content::Part(solid.clone(), None),
    };
    let reg = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut cb = project::ChangeBuilder::from(&project);
    let attachment = cb.add_attachment(occara::step::write(&product).unwrap());
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let files = Files(Arc::clone(view.attachment(attachment).unwrap()));
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        IMPORT,
        ModelingOperation::Import(Import {
            attachment,
            file_name: "part.step".into(),
            placed_as_written: true,
            part: None,
            names: None,
            format: FileFormat::Step,
        }),
    );
    (files, pd)
}

pub fn block(min: [f64; 3], max: [f64; 3]) -> Shape {
    let corners = [
        Point::new(min[0], min[1], min[2]),
        Point::new(max[0], min[1], min[2]),
        Point::new(max[0], max[1], min[2]),
        Point::new(min[0], max[1], min[2]),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, max[2] - min[2]))
        .unwrap()
}

pub fn plate() -> Shape {
    block([0.0; 3], [100.0, 60.0, 10.0])
}

pub fn rod(x: f64, bottom: f64, radius: f64, height: f64) -> Shape {
    let axis = Point::new(x, 30.0, bottom).plane_axis_with(&Direction::z());
    Shape::cylinder(&axis, radius, height).unwrap()
}

/// A plate with a 40 by 20 pocket 6 deep around (40, 30).
pub fn pocketed() -> Shape {
    plate()
        .subtract(&block([20.0, 20.0, 4.0], [60.0, 40.0, 12.0]))
        .unwrap()
}

pub fn filleted(solid: &Shape, radius: f64, at: impl Fn([f64; 3]) -> bool) -> Shape {
    let mut fillet = solid.fillet().unwrap();
    for edge in solid.edges().filter(|e| at(middle(&e.centroid().unwrap()))) {
        fillet.add(radius, &edge).unwrap();
    }
    fillet.build().unwrap()
}

pub fn middle(point: &Point) -> [f64; 3] {
    [point.x(), point.y(), point.z()]
}

pub fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

pub fn is_round(face: &Face) -> bool {
    !matches!(face.surface_type(), Some(SurfaceType::Plane { .. }))
}

pub fn in_pocket(at: [f64; 3]) -> bool {
    at[2] > 3.9 && at[2] < 9.9 && at[0] > 19.9 && at[0] < 60.1 && at[1] > 19.9 && at[1] < 40.1
}

pub fn refs(built: &BuiltModel, pick: impl Fn(&Face, [f64; 3]) -> bool) -> Vec<TopoRef> {
    let around = built.names.neighbors(&built.shape);
    built
        .shape
        .faces()
        .filter(|f| pick(f, middle(&f.centroid().unwrap())))
        .map(|f| around.reference(&Shape::from_face(&f)).unwrap())
        .collect()
}

/// A sketch of a small rectangle on `face` with its origin at `origin`.
pub fn sketch_on(face: TopoRef, origin: [f64; 3]) -> ModelingOperation {
    let plane = SketchPlane::Face {
        reference: Box::new(face),
        frame_hint: PlaneFrame::new(origin, [1.0, 0.0, 0.0]),
    };
    ModelingOperation::Sketch(rect_sketch(plane, 500, (0.0, 0.0), (2.0, 1.0)))
}

/// Asserts that the first sketch of `built` has its origin at `origin`.
pub fn assert_sketch_at(built: &BuiltModel, origin: [f64; 3]) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (_, frame) = &built.sketch_frames[0];
    let at = [frame.origin.x, frame.origin.y, frame.origin.z];
    assert!((0..3).all(|i| near(at[i], origin[i])), "{at:?}");
}

pub fn assert_volume(built: &BuiltModel, volume: f64) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let made = built.shape.volume();
    assert!((made - volume).abs() < volume * 1e-7, "{made} vs {volume}");
}
