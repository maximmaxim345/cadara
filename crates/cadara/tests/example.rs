//! The example project a fresh library starts with, and the recorder of its
//! bundled log (`CADARA_RECORD=1 cargo nextest run -p cadara --test example`).

#[allow(dead_code)]
mod common;

use cadara_lib::ui::example::{add_to_fresh, DOCUMENT, PROJECT, PROJECT_LOG};
use cadara_lib::ui::files::{deserialize_project, serialize_project};
use cadara_lib::ui::library::{log_path, scan, Listing};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    DimensionPlacement, DistanceAxis, Plane, PlaneFrame, Point2D, Sketch, SketchConstraint,
    SketchEntity, SketchPlane, SketchPoint, ORIGIN,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, Create, ModelingTransaction, PersistentData, RenameBody,
};
use modeling_module::topo::name::TopoRef;
use modeling_module::ModelingModule;
use module::DataSection;
use occara::shape::Shape;
use project::ProjectSource;
use std::path::PathBuf;
use uuid::Uuid;

const LENGTH: f64 = 120.0;
const WIDTH: f64 = 80.0;
const THICKNESS: f64 = 8.0;
const HOLE_INSET: f64 = 15.0;

fn registry() -> project::ModuleRegistry {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register_references::<assembly_module::AssemblyModule>();
    reg
}

fn fresh_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!("cadara-example-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn the_bundled_example_builds_without_errors_or_warnings() {
    let reg = registry();
    if common::recording() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/example-project.log");
        let bytes = serialize_project(&example_project(&reg), &reg).unwrap();
        std::fs::write(path, bytes).unwrap();
        common::written("assets/example-project.log");
    }
    let project = deserialize_project(PROJECT_LOG, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let documents: Vec<_> = view.documents().collect();
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].name(), DOCUMENT);
    let data = view
        .open_data_by_id::<ModelingModule>(documents[0].data()[0])
        .unwrap();
    let built = data.persistent.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(data.persistent.steps().len(), 8);
    let rounds = 4.0 * 10.0f64.powi(2) * (1.0 - std::f64::consts::FRAC_PI_4);
    let holes = 4.0 * std::f64::consts::PI * 3.3f64.powi(2);
    let cutout = std::f64::consts::PI * 15.0f64.powi(2);
    let expected = THICKNESS * (LENGTH.mul_add(WIDTH, -rounds) - holes - cutout);
    let mass = built.shape.mass();
    assert!(
        (mass - expected).abs() < 1e-3 * expected,
        "{mass} vs {expected}"
    );
}

#[test]
fn a_fresh_library_gets_the_example_project() {
    let reg = registry();
    let root = fresh_root();
    std::fs::write(root.join(".DS_Store"), b"").unwrap();

    let path = add_to_fresh(&root, &reg).unwrap().unwrap();

    let listing = scan(&root, &reg, &Listing::default(), &[]);
    let card = listing.project(&path).unwrap();
    assert_eq!(
        (card.name.as_str(), card.collection.as_str()),
        (PROJECT, "Personal")
    );
    assert_eq!(card.documents.len(), 1);
    assert_eq!(card.documents[0].name, DOCUMENT);
}

#[test]
fn each_library_gets_an_example_project_of_its_own() {
    let reg = registry();
    let ids: Vec<_> = (0..2)
        .map(|_| {
            let path = add_to_fresh(&fresh_root(), &reg).unwrap().unwrap();
            deserialize_project(&std::fs::read(log_path(&path)).unwrap(), &reg)
                .unwrap()
                .uuid()
        })
        .collect();

    assert_ne!(ids[0], ids[1]);
}

#[test]
fn a_deleted_example_never_comes_back() {
    let reg = registry();
    let root = fresh_root();
    let path = add_to_fresh(&root, &reg).unwrap().unwrap();

    std::fs::remove_dir_all(&path).unwrap();

    assert_eq!(add_to_fresh(&root, &reg).unwrap(), None);
    assert!(scan(&root, &reg, &Listing::default(), &[])
        .projects
        .is_empty());
}

#[test]
fn a_library_with_projects_but_no_app_state_gets_no_example() {
    let reg = registry();
    let root = fresh_root();
    let project = root.join("Some project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(log_path(&project), b"a log").unwrap();

    assert_eq!(add_to_fresh(&root, &reg).unwrap(), None);
    let entries: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["Some project"]);
}

fn example_project(reg: &project::ModuleRegistry) -> project::Project {
    let mut project = project::Project::new();
    let view = project
        .create_view(reg)
        .expect("an empty project uses no modules");
    let mut cb = project::ChangeBuilder::from(&view);
    let at = project::Path::in_folder(&project::FolderPath::Root, DOCUMENT)
        .expect("the document name is not empty");
    let mut document = view.create_document::<ModelingModule>(&mut cb, at);
    let mut data = document.primary_data::<ModelingModule>();
    for transaction in mounting_plate() {
        data.apply_persistent(transaction);
    }
    project
        .apply_changes(cb, reg)
        .expect("changes planned against the current view apply");
    project
}

/// The transactions modeling the mounting plate, in the order the tools would apply them.
fn mounting_plate() -> Vec<ModelingTransaction> {
    let mut model = Recorder::default();
    for (name, value) in [
        ("length", LENGTH),
        ("width", WIDTH),
        ("thickness", THICKNESS),
    ] {
        model.apply(ModelingTransaction::SetParameter(Parameter::new(
            name,
            format!("{value} mm"),
        )));
    }

    let (outline, length, width) = plate_outline();
    let outline_id = model.create("Plate outline", ModelingOperation::Sketch(outline));
    model.expression(outline_id, Input::Dimension(length), "length");
    model.expression(outline_id, Input::Dimension(width), "width");

    let plate = model.create(
        "Plate",
        ModelingOperation::Extrude(Extrude {
            sketch_id: outline_id,
            extent: ExtrudeExtent::Blind { depth: THICKNESS },
            picked_mode: None,
            regions: RegionSelection::All,
            faces: Vec::new(),
        }),
    );
    model.expression(plate, Input::Number(Number::Depth), "thickness");

    let built = model.data.build();
    model.apply(ModelingTransaction::RenameBody(RenameBody {
        id: built.bodies[0].id.clone(),
        new_name: DOCUMENT.into(),
    }));
    model.create(
        "Corner rounds",
        ModelingOperation::Fillet(Fillet {
            radius: 10.0,
            target: FilletTarget::Edges(vertical_edges(&built)),
        }),
    );

    let (top, frame_hint, center) = hole_on_top_face(&model.data.build());
    let hole = model.create(
        "Mounting hole",
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::Face {
                reference: Box::new(top),
                frame_hint,
            },
            centers: vec![center],
            kind: HoleKind::Simple { diameter: 6.6 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
        }),
    );
    let row = model.create(
        "Hole row",
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![hole]),
            direction: Axis::world(WorldAxis::X),
            count: 2,
            spacing: 2.0f64.mul_add(-HOLE_INSET, LENGTH),
        }),
    );
    model.expression(row, Input::Number(Number::Spacing), "length - 30 mm");
    let grid = model.create(
        "Hole grid",
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![hole, row]),
            direction: Axis::world(WorldAxis::Y),
            count: 2,
            spacing: 2.0f64.mul_add(-HOLE_INSET, WIDTH),
        }),
    );
    model.expression(grid, Input::Number(Number::Spacing), "width - 30 mm");

    let (cutout, x, y) = cutout_sketch();
    let cutout_id = model.create("Cutout sketch", ModelingOperation::Sketch(cutout));
    model.expression(cutout_id, Input::Dimension(x), "length / 2");
    model.expression(cutout_id, Input::Dimension(y), "width / 2");
    model.create(
        "Cutout",
        ModelingOperation::Extrude(Extrude {
            sketch_id: cutout_id,
            extent: ExtrudeExtent::ThroughAll,
            picked_mode: Some(ExtrudeMode::Subtract),
            regions: RegionSelection::All,
            faces: Vec::new(),
        }),
    );
    model.transactions
}

fn vertical_edges(built: &BuiltModel) -> Vec<TopoRef> {
    built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .filter(|edge| {
            edge.bounding_box().is_some_and(|(min, max)| {
                (max[0] - min[0]).abs() < 1e-6
                    && (max[1] - min[1]).abs() < 1e-6
                    && max[2] - min[2] > 1e-6
            })
        })
        .filter_map(|edge| built.names.reference(&edge, &built.shape))
        .collect()
}

/// The plate's top face, a frame hint at the hole and the hole's center in that frame, as the Hole tool stores a click on the face.
fn hole_on_top_face(built: &BuiltModel) -> (TopoRef, PlaneFrame, Point2D) {
    let top = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|face| {
            face.bounding_box().is_some_and(|(min, max)| {
                (min[2] - THICKNESS).abs() < 1e-6 && max[2] - min[2] < 1e-6
            })
        })
        .and_then(|face| built.names.reference(&face, &built.shape))
        .expect("the plate has a named top face");
    let at = [HOLE_INSET, HOLE_INSET, THICKNESS];
    let frame_hint = PlaneFrame {
        origin_hint: at,
        x_hint: [1.0, 0.0, 0.0],
    };
    let center = built
        .face_frame(&top, &frame_hint)
        .expect("the top face is flat")
        .project(at.into());
    (top, frame_hint, center)
}

/// Applies transactions to a model of its own as it records them, so later steps can pick what earlier ones built.
#[derive(Default)]
struct Recorder {
    data: PersistentData,
    transactions: Vec<ModelingTransaction>,
}

impl Recorder {
    fn apply(&mut self, transaction: ModelingTransaction) {
        self.data.apply(transaction.clone());
        self.transactions.push(transaction);
    }

    /// Creates a step as its dialog stores it, one that may make a body taking the next free part number.
    fn create(&mut self, name: &str, operation: ModelingOperation) -> Uuid {
        let id = Uuid::new_v4();
        let part_number = matches!(
            operation,
            ModelingOperation::Extrude(_) | ModelingOperation::Pattern(_)
        )
        .then(|| {
            self.data
                .build()
                .bodies
                .iter()
                .map(|b| b.number)
                .max()
                .unwrap_or(0)
                + 1
        });
        self.apply(ModelingTransaction::Create(Create {
            id,
            before: None,
            name: name.into(),
            operation,
            part_number,
        }));
        id
    }

    fn expression(&mut self, step_id: Uuid, input: Input, text: &str) {
        self.apply(ModelingTransaction::SetExpression {
            step_id,
            input,
            expression: Some(Expression::new(text, Units::default())),
        });
    }
}

fn point(x: f64, y: f64) -> (Uuid, SketchPoint) {
    (
        Uuid::new_v4(),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    )
}

/// The plate's rectangle from the origin, with the ids of its length and width dimensions.
fn plate_outline() -> (Sketch, Uuid, Uuid) {
    let points = [
        point(0.0, 0.0),
        point(LENGTH, 0.0),
        point(LENGTH, WIDTH),
        point(0.0, WIDTH),
    ];
    let corner = |i: usize| points[i % 4].0;
    let lines: Vec<(Uuid, SketchEntity)> = (0..4)
        .map(|i| {
            (
                Uuid::new_v4(),
                SketchEntity::Line {
                    start: corner(i),
                    end: corner(i + 1),
                },
            )
        })
        .collect();
    let (length, width, on_origin) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let constraints = vec![
        (
            on_origin,
            SketchConstraint::Coincident {
                a: corner(0),
                b: ORIGIN,
            },
        ),
        (
            Uuid::new_v4(),
            SketchConstraint::Horizontal { line: lines[0].0 },
        ),
        (
            Uuid::new_v4(),
            SketchConstraint::Vertical { line: lines[1].0 },
        ),
        (
            Uuid::new_v4(),
            SketchConstraint::Horizontal { line: lines[2].0 },
        ),
        (
            Uuid::new_v4(),
            SketchConstraint::Vertical { line: lines[3].0 },
        ),
        (
            length,
            SketchConstraint::Distance {
                a: corner(0),
                b: corner(1),
                value: LENGTH,
                axis: DistanceAxis::Aligned,
            },
        ),
        (
            width,
            SketchConstraint::Distance {
                a: corner(1),
                b: corner(2),
                value: WIDTH,
                axis: DistanceAxis::Aligned,
            },
        ),
    ];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: points.to_vec(),
        entities: lines,
        constraints,
        automatic: vec![(on_origin, ORIGIN)],
        dimension_labels: [length, width]
            .map(|id| {
                (
                    id,
                    DimensionPlacement {
                        along: None,
                        across: -12.0,
                    },
                )
            })
            .to_vec(),
        ..Sketch::default()
    };
    (sketch, length, width)
}

/// A circle centered on the plate, with the ids of the dimensions placing its center along X and Y.
fn cutout_sketch() -> (Sketch, Uuid, Uuid) {
    let center = point(LENGTH / 2.0, WIDTH / 2.0);
    let circle = Uuid::new_v4();
    let (x, y) = (Uuid::new_v4(), Uuid::new_v4());
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![center],
        entities: vec![(
            circle,
            SketchEntity::Circle {
                center: center.0,
                radius: 15.0,
            },
        )],
        constraints: vec![
            (
                x,
                SketchConstraint::Distance {
                    a: ORIGIN,
                    b: center.0,
                    value: LENGTH / 2.0,
                    axis: DistanceAxis::Horizontal,
                },
            ),
            (
                y,
                SketchConstraint::Distance {
                    a: ORIGIN,
                    b: center.0,
                    value: WIDTH / 2.0,
                    axis: DistanceAxis::Vertical,
                },
            ),
            (
                Uuid::new_v4(),
                SketchConstraint::Radius {
                    entity: circle,
                    value: 15.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    (sketch, x, y)
}
