//! Steps and sketched unit cubes shared by the tests.
#![allow(dead_code)]

use modeling_module::inputs::{NoProject, ProjectInputs};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, Create, Delete, ModelingTransaction, PersistentData, Rename, RenameBody, Reorder,
    Step, WalkCache,
};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::topo::name::{untwined_parents, CapSide, NameTag, TopoName};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::collections::HashMap;
use uuid::Uuid;
use web_time::Instant;

pub mod datums;
pub mod dialog;
pub mod drum;
pub mod fillets;
pub mod hollow;
pub mod picks;
pub mod plates;
pub mod split;
pub mod threads;
pub mod twin_cases;

/// A clock that stands still, so the trial builds explaining a failure never run out of time.
pub struct Stopped(pub Instant);

impl ProjectInputs for Stopped {
    fn now(&self) -> Instant {
        self.0
    }
}

/// The part data of a saved project log.
pub fn saved_part(log: &[u8]) -> PersistentData {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let project = project::Project::from_bytes(log, &reg).expect("the test file loads");
    let view = project.create_view(&reg).expect("the test file replays");
    let data = view
        .open_data_by_type::<modeling_module::ModelingModule>()
        .next()
        .expect("the test file holds a part");
    data.persistent.clone()
}

/// The part data of document `name` in a saved project log, as it was after the change at Lamport time `as_of`.
pub fn saved_part_at(log: &[u8], name: &str, as_of: u64) -> PersistentData {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let project = project::Project::from_bytes(log, &reg).expect("the test file loads");
    let view = project
        .create_view_at(&reg, project::BranchId::default(), as_of)
        .expect("the test file replays");
    let document = view
        .documents()
        .find(|d| d.name() == name)
        .expect("the test file holds the document");
    let data = document
        .open_data_by_type::<modeling_module::ModelingModule>()
        .next()
        .expect("the document holds a part");
    data.persistent.clone()
}

/// The renames of every step, body and parameter of `pd`, which `built` was built from.
pub fn renames(pd: &PersistentData, built: &BuiltModel) -> Vec<ModelingTransaction> {
    let steps = pd.steps().iter().map(|step| {
        let new_name = format!("{} renamed", step.name);
        ModelingTransaction::Rename(Rename {
            id: step.id,
            new_name,
        })
    });
    let bodies = built.bodies.iter().map(|body| {
        ModelingTransaction::RenameBody(RenameBody {
            id: body.id.clone(),
            new_name: format!("Body {} renamed", body.number),
        })
    });
    let parameters = pd.parameters().iter().map(|parameter| {
        let from = parameter.name.clone();
        let to = format!("{from}_renamed");
        ModelingTransaction::RenameParameter { from, to }
    });
    steps.chain(bodies).chain(parameters).collect()
}

/// Asserts that a walk that goes on from the one before each rename of something in `pd` says the
/// same as a walk from nothing, and that at least one message holds a new name.
pub fn assert_names_in_messages_follow(pd: &PersistentData) {
    let mut pd = pd.clone();
    let cache = WalkCache::default();
    let renames = renames(&pd, &pd.build_cached(&NoProject, &cache.walk()));
    for rename in renames {
        pd.apply(rename.clone());
        let walked = pd.build_cached(&NoProject, &cache.walk());
        let fresh = pd.build();
        assert_eq!(walked.errors, fresh.errors, "{rename:?}");
        assert_eq!(walked.warnings, fresh.warnings, "{rename:?}");
        assert_eq!(walked.notes, fresh.notes, "{rename:?}");
    }
    let built = pd.build();
    let errors = built.errors.iter().map(ToString::to_string);
    let warnings = built.warnings.iter().map(|w| w.message.clone());
    let says: Vec<String> = errors.chain(warnings).collect();
    assert!(says.iter().any(|said| said.contains("renamed")), "{says:?}");
}

/// Asserts that a walk that goes on from the one before says and builds the same as a walk from nothing after each step
/// of `pd` is renamed, suppressed, deleted or moved to either end, and after each of these is undone.
pub fn assert_cached_edits_build_afresh(pd: &PersistentData) {
    let cache = WalkCache::default();
    let same = |pd: &PersistentData, fresh: &BuiltModel, edit: &dyn std::fmt::Debug| {
        let walked = pd.build_cached(&NoProject, &cache.walk());
        assert_eq!(walked.errors, fresh.errors, "{edit:?}");
        assert_eq!(walked.warnings, fresh.warnings, "{edit:?}");
        assert_eq!(walked.notes, fresh.notes, "{edit:?}");
        let apart = (walked.shape.volume() - fresh.shape.volume()).abs();
        assert!(apart < 1e-6, "{apart} after {edit:?}");
    };
    let before = pd.build();
    same(pd, &before, &"nothing");
    let ids: Vec<Uuid> = pd.steps().iter().map(|step| step.id).collect();
    for &id in &ids {
        let moved = |before| {
            ModelingTransaction::Reorder(Reorder {
                id,
                before,
                folder: None,
            })
        };
        let edits = [
            ModelingTransaction::Rename(Rename {
                id,
                new_name: "Another name".into(),
            }),
            ModelingTransaction::Suppress {
                step_id: id,
                suppressed: true,
            },
            ModelingTransaction::Delete(Delete {
                id,
                name: String::new(),
            }),
            moved(ids.iter().copied().find(|first| *first != id)),
            moved(None),
        ];
        for edit in edits {
            let mut edited = pd.clone();
            edited.apply(edit.clone());
            same(&edited, &edited.build(), &edit);
            same(pd, &before, &("undone", edit));
        }
    }
}

pub fn add(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: format!("Step {id}"),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
}

pub fn square_sketch(x0: f64, id_base: u128) -> Sketch {
    rect_sketch(
        SketchPlane::World(Plane::XY),
        id_base,
        (x0, 0.0),
        (x0 + 1.0, 1.0),
    )
}

/// An axis-aligned rectangle from `min` to `max` on `plane`, point ids from
/// `id_base`, line ids from `id_base + 10`, counterclockwise from `min`.
pub fn rect_sketch(plane: SketchPlane, id_base: u128, min: (f64, f64), max: (f64, f64)) -> Sketch {
    let corners = [min, (max.0, min.1), max, (min.0, max.1)];
    Sketch {
        plane,
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(id_base + i as u128),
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
                    Uuid::from_u128(id_base + 10 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(id_base + i),
                        end: Uuid::from_u128(id_base + (i + 1) % 4),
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
    }
}

/// A unit cube with its corner at (`x0`, 0, 0), built from steps `base` and `base + 1`.
pub fn cube(pd: &mut PersistentData, x0: f64, base: u128) {
    add(
        pd,
        base,
        ModelingOperation::Sketch(square_sketch(x0, base * 100)),
    );
    add(
        pd,
        base + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(base),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
}

/// A bottle revolved from its half section on XZ about the Z axis, 80 tall, its bottom on XY,
/// whose bottom lies on a plane with a left-handed axis.
pub fn bottle(sketch_id: u128, revolve_id: u128) -> PersistentData {
    let corners = [
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 50.0),
        (8.0, 65.0),
        (8.0, 80.0),
        (0.0, 80.0),
    ];
    let count = corners.len() as u128;
    let point = |i: u128| Uuid::from_u128(100 + i % count);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: (0..count)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    point(i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..count)
            .map(|i| {
                (
                    Uuid::from_u128(200 + i),
                    SketchEntity::Line {
                        start: point(i),
                        end: point(i + 1),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, sketch_id, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        revolve_id,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(sketch_id),
            axis: Some(Axis::picked(AxisRef::SketchLine {
                sketch: Uuid::from_u128(sketch_id),
                entity: Uuid::from_u128(200 + count - 1),
            })),
            angle: std::f64::consts::TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    pd
}

/// Asserts that no two names numbered among equal parents, also as a parent
/// of another name, untwin alike, so a name a build gave before twins had
/// names of their own still names one subshape.
pub fn assert_numbered_apart(built: &BuiltModel) {
    fn visit<'a>(name: &'a TopoName, seen: &mut HashMap<TopoName, &'a TopoName>) {
        if matches!(
            name.tag,
            NameTag::EdgeBetween { .. }
                | NameTag::VertexOf { .. }
                | NameTag::FaceAmong { .. }
                | NameTag::FaceExtrudeSide { .. }
                | NameTag::FaceExtrudeCapEdge { .. }
                | NameTag::FaceExtrudeSpineEdge { .. }
        ) {
            let untwined = TopoName {
                parents: untwined_parents(&name.parents),
                ..name.clone()
            };
            if let Some(other) = seen.insert(untwined, name) {
                assert_eq!(other, name, "two names untwin alike");
            }
        }
        for parent in &name.parents {
            visit(parent, seen);
        }
    }
    let mut seen = HashMap::new();
    let subshapes: Vec<Shape> = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .chain(built.shape.vertices().map(|v| Shape::from_vertex(&v)))
        .collect();
    for sub in &subshapes {
        if let Some(name) = built.names.name_of(sub) {
            visit(name, &mut seen);
        }
    }
}

/// Where the middle of the end named `side` of the sweep `step` lies.
#[track_caller]
pub fn end_of(built: &BuiltModel, step: Uuid, side: CapSide) -> [f64; 3] {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mut faces = built.shape.faces().map(|f| Shape::from_face(&f));
    let cap = faces.find(|f| {
        built.names.name_of(f).is_some_and(|name| {
            matches!(&name.tag, NameTag::ExtrudeCap { side: s, .. } if *s == side)
                && name.step == step
        })
    });
    NameRegistry::fingerprint(&cap.expect("the end has a name")).centroid
}

/// `pd` as saved before `Step::joins_touching`.
pub fn saved_before_joining(pd: &PersistentData) -> PersistentData {
    let mut saved = serde_json::to_value(pd).expect("the data serializes");
    let steps = saved["steps"].as_array_mut().expect("the steps are a list");
    for step in steps {
        let step = step.as_object_mut().expect("a step is an object");
        assert_eq!(step.remove("joins_touching"), Some(true.into()));
    }
    serde_json::from_value(saved).expect("data without the field reads")
}
/// A session with a new step running `operation` in its open dialog, which previews.
pub fn drafting(operation: ModelingOperation) -> SessionData {
    SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(9),
                name: String::new(),
                operation,
                part_number: None,
                expressions: vec![],
                suppressed: false,
                merged: false,
                piece_marks: vec![],
                joins_touching: true,
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    }
}

/// Turns a half disk of `radius` about `center` on `plane` once around its straight side, which
/// runs along the plane's Y, the half disk right of it or left of it for a negative `radius`. The
/// sketch is step `step`, the revolve `step + 1`.
pub fn ball(
    pd: &mut PersistentData,
    step: u128,
    plane: Plane,
    center: (f64, f64),
    radius: f64,
    mode: ExtrudeMode,
) {
    let id = |i| Uuid::from_u128(step * 100 + i);
    let (x, y) = center;
    let sketch = Sketch {
        plane: SketchPlane::World(plane),
        points: [(x, y), (x, y - radius), (x, y + radius)]
            .into_iter()
            .zip(0..)
            .map(|((x, y), i)| {
                (
                    id(i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: vec![
            (
                id(10),
                SketchEntity::Arc {
                    center: id(0),
                    start: id(1),
                    end: id(2),
                },
            ),
            (
                id(11),
                SketchEntity::Line {
                    start: id(1),
                    end: id(2),
                },
            ),
        ],
        ..Sketch::default()
    };
    add(pd, step, ModelingOperation::Sketch(sketch));
    add(
        pd,
        step + 1,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(step),
            axis: Some(Axis::picked(AxisRef::SketchLine {
                sketch: Uuid::from_u128(step),
                entity: id(11),
            })),
            angle: std::f64::consts::TAU,
            mode,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
            owns_faces: false,
        }),
    );
}
