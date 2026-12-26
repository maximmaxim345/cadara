use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::step_error::{FilletError, WalkError};
use modeling_module::topo::name::{
    CurveFragmentKey, Fingerprint, FragmentStart, GeometryKey, NameTag, RefSelector, SubshapeKind,
    TopoName, TopoRef,
};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::geom::{Point, Vector};
use occara::shape::{Edge, Face, Shape, ShapeHistory, Wire};
use uuid::Uuid;

fn square_face(x0: f64, y0: f64, z0: f64) -> Face {
    let p1 = Point::new(x0, y0, z0);
    let p2 = Point::new(x0 + 1.0, y0, z0);
    let p3 = Point::new(x0 + 1.0, y0 + 1.0, z0);
    let p4 = Point::new(x0, y0 + 1.0, z0);
    Wire::new(&[
        &Edge::line(&p1, &p2).unwrap(),
        &Edge::line(&p2, &p3).unwrap(),
        &Edge::line(&p3, &p4).unwrap(),
        &Edge::line(&p4, &p1).unwrap(),
    ])
    .unwrap()
    .face()
    .unwrap()
}

fn side_name(step: Uuid, entity: Uuid) -> TopoName {
    TopoName {
        step,
        kind: SubshapeKind::Face,
        tag: NameTag::ExtrudeSide {
            boundary: CurveFragmentKey {
                entity,
                start: FragmentStart::Own,
            },
        },
        parents: vec![],
    }
}

/// Extrudes a unit square and registers its four side faces, one name per
/// boundary edge, using the kernel history of the extrusion.
fn extruded_box_with_named_sides(step: Uuid) -> (Shape, NameRegistry, Vec<TopoName>) {
    let face = square_face(0.0, 0.0, 0.0);
    let op = face.extrude_op(&Vector::new(0.0, 0.0, 1.0));
    let solid = op.shape().unwrap();

    let mut registry = NameRegistry::default();
    let mut names = Vec::new();
    for (i, edge) in face.edges().enumerate() {
        let entity = Uuid::from_u128(u128::from(u32::try_from(i).unwrap()) + 1);
        let name = side_name(step, entity);
        for generated in op.generated(&Shape::from_edge(&edge)) {
            registry.insert(name.clone(), generated);
        }
        names.push(name);
    }
    (solid, registry, names)
}

#[test]
fn registry_survives_a_boolean() {
    let step = Uuid::from_u128(10);
    let (a, mut registry, names) = extruded_box_with_named_sides(step);

    let b = square_face(0.5, 0.5, 0.5)
        .extrude(&Vector::new(0.0, 0.0, 1.0))
        .unwrap();
    let bool_op = a.fuse_op(&b);
    let result = bool_op.shape().unwrap();
    registry.apply_history(&bool_op, &result);

    for name in &names {
        let live = registry.resolve(name);
        assert!(!live.is_empty(), "name lost through the boolean: {name:?}");
        for sub in live {
            assert!(
                result
                    .faces()
                    .any(|f| Shape::from_face(&f).is_same(&sub.shape)),
                "entry points at a shape not present in the result"
            );
        }
    }
}

#[test]
fn unclaimed_naming_is_deterministic() {
    let run = || {
        let step = Uuid::from_u128(42);
        let a = square_face(0.0, 0.0, 0.0)
            .extrude(&Vector::new(0.0, 0.0, 1.0))
            .unwrap();
        let b = square_face(0.5, 0.5, 0.5)
            .extrude(&Vector::new(0.0, 0.0, 1.0))
            .unwrap();
        let op = a.fuse_op(&b);
        let result = op.shape().unwrap();
        let mut registry = NameRegistry::default();
        registry.name_unnamed(step, &result);

        // Every subshape is unclaimed, so all names are fallbacks. Collect
        // the fallback name of each face, keyed by its centroid fingerprint.
        let mut mapping: Vec<(TopoName, [f64; 3])> = result
            .faces()
            .map(|f| {
                let sub = Shape::from_face(&f);
                let name = registry.name_of(&sub).expect("fallbacks cover all").clone();
                (name, NameRegistry::fingerprint(&sub).centroid)
            })
            .collect();
        mapping.sort_by(|(a, _), (b, _)| a.cmp(b));
        mapping
    };
    assert_eq!(run(), run());
}

#[test]
fn fingerprint_fallback_recovers_lost_name() {
    let step = Uuid::from_u128(10);
    let (_solid, registry, names) = extruded_box_with_named_sides(step);

    let target = &registry.resolve(&names[0])[0];
    let expected = target.shape.clone();
    let fingerprint = target.fingerprint;

    // Simulate a recreated upstream step: same tag, different step uuid.
    let dead_name = TopoName {
        step: Uuid::from_u128(999),
        ..names[0].clone()
    };
    let reference = TopoRef {
        name: dead_name,
        selector: RefSelector::Single,
        fingerprint,
        adjacency: vec![],
    };
    let resolved = registry.resolve_all(&reference);
    assert_eq!(resolved.len(), 1);
    assert!(resolved[0].is_same(&expected));
}

#[test]
fn resolve_all_returns_empty_on_hopeless_reference() {
    let step = Uuid::from_u128(10);
    let (_solid, registry, names) = extruded_box_with_named_sides(step);

    let reference = TopoRef {
        name: TopoName {
            step: Uuid::from_u128(999),
            ..names[0].clone()
        },
        selector: RefSelector::Single,
        // The fingerprint of a real side face, moved far away.
        fingerprint: Fingerprint {
            centroid: [100.0, 100.0, 100.0],
            ..registry.resolve(&names[0])[0].fingerprint
        },
        adjacency: vec![],
    };
    assert!(registry.resolve_all(&reference).is_empty());
}

/// Unit square in the new data model: 4 shared points, 4 lines. Point ids
/// start at `point_base`, line ids at `line_base`.
fn square_sketch(x0: f64, y0: f64, side: f64, point_base: u128, line_base: u128) -> Sketch {
    let point_ids: Vec<Uuid> = (0..4).map(|i| Uuid::from_u128(point_base + i)).collect();
    let corners = [
        (x0, y0),
        (x0 + side, y0),
        (x0 + side, y0 + side),
        (x0, y0 + side),
    ];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .zip(&point_ids)
            .map(|((x, y), id)| {
                (
                    *id,
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4)
            .map(|i| {
                (
                    Uuid::from_u128(line_base + u128::try_from(i).unwrap()),
                    SketchEntity::Line {
                        start: point_ids[i],
                        end: point_ids[(i + 1) % 4],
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

const LINE_IDS: [u128; 4] = [10, 11, 12, 13];
const POINT_BASE: u128 = 50;
const SKETCH_ID: u128 = 100;
const EXTRUDE_ID: u128 = 200;
const FILLET_ID: u128 = 500;

fn add_step(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: "x".into(),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
}

/// Square sketch + extrude. Lines run corner-to-corner counterclockwise, so
/// line 10 and line 11 share the corner point 51 at (1, 0).
fn box_model() -> PersistentData {
    let mut pd = PersistentData::default();
    add_step(
        &mut pd,
        SKETCH_ID,
        ModelingOperation::Sketch(square_sketch(0.0, 0.0, 1.0, POINT_BASE, LINE_IDS[0])),
    );
    add_step(
        &mut pd,
        EXTRUDE_ID,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH_ID),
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
    pd
}

/// The spine edge swept from the corner shared by lines 10 and 11.
fn corner_spine_name() -> TopoName {
    TopoName {
        step: Uuid::from_u128(EXTRUDE_ID),
        kind: SubshapeKind::Edge,
        tag: NameTag::ExtrudeSpineEdge {
            incident: [
                CurveFragmentKey {
                    entity: Uuid::from_u128(LINE_IDS[0]),
                    start: FragmentStart::Own,
                },
                CurveFragmentKey {
                    entity: Uuid::from_u128(LINE_IDS[1]),
                    start: FragmentStart::Own,
                },
            ],
        },
        parents: vec![],
    }
}

fn fillet_face_name(parents: Vec<TopoName>) -> TopoName {
    TopoName {
        step: Uuid::from_u128(FILLET_ID),
        kind: SubshapeKind::Face,
        tag: NameTag::FilletFace,
        parents,
    }
}

#[test]
fn fillet_reference_survives_sketch_edit() {
    let mut pd = box_model();

    // Take the fingerprint of the target edge from a first build.
    let first_build = pd.build();
    let spine = corner_spine_name();
    let live = first_build.names.resolve(&spine);
    assert_eq!(live.len(), 1, "corner spine edge should resolve uniquely");
    let fingerprint = live[0].fingerprint;

    add_step(
        &mut pd,
        FILLET_ID,
        ModelingOperation::Fillet(Fillet::new(
            0.1,
            FilletTarget::Edges(vec![TopoRef {
                name: spine.clone(),
                selector: RefSelector::Single,
                fingerprint,
                adjacency: vec![],
            }]),
        )),
    );

    let filleted = pd.build();
    assert!(filleted.errors.is_empty(), "{:?}", filleted.errors);
    assert!(
        filleted.shape.faces().count() > first_build.shape.faces().count(),
        "the fillet must add a rolled face"
    );
    let fillet_face = fillet_face_name(vec![spine.clone()]);
    assert_eq!(filleted.names.resolve(&fillet_face).len(), 1);

    // Move the shared corner outward, making the box asymmetric.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH_ID),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(POINT_BASE + 1),
            pos: Point2D::new(1.5, -0.5),
        }),
    });

    let rebuilt = pd.build();
    assert!(rebuilt.errors.is_empty(), "{:?}", rebuilt.errors);
    let live = rebuilt.names.resolve(&fillet_face_name(vec![spine]));
    assert_eq!(live.len(), 1, "the fillet must survive the sketch edit");
    let c = live[0].fingerprint.centroid;
    let to_new = ((c[0] - 1.5).powi(2) + (c[1] + 0.5).powi(2)).sqrt();
    let to_old = ((c[0] - 1.0).powi(2) + c[1].powi(2)).sqrt();
    assert!(
        to_new < 0.5 && to_new < to_old,
        "fillet face must sit at the moved corner, centroid {c:?}"
    );
}

#[test]
fn fillet_reports_error_when_reference_dies() {
    let mut pd = box_model();
    let first_build = pd.build();
    let spine = corner_spine_name();
    let fingerprint = first_build.names.resolve(&spine)[0].fingerprint;

    add_step(
        &mut pd,
        FILLET_ID,
        ModelingOperation::Fillet(Fillet::new(
            0.1,
            FilletTarget::Edges(vec![TopoRef {
                name: spine,
                selector: RefSelector::Single,
                fingerprint,
                adjacency: vec![],
            }]),
        )),
    );

    // Delete both lines meeting at the referenced corner and close the
    // profile as a triangle instead.
    for id in [LINE_IDS[0], LINE_IDS[1]] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(SKETCH_ID),
            change: ModelingChange::Sketch(SketchChange::DeleteEntity {
                id: Uuid::from_u128(id),
            }),
        });
    }
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH_ID),
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: Uuid::from_u128(14),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(POINT_BASE),
                end: Uuid::from_u128(POINT_BASE + 2),
            },
        }),
    });

    let rebuilt = pd.build();
    assert!(
        rebuilt
            .errors
            .iter()
            .any(|e| e.step == Uuid::from_u128(FILLET_ID)
                && e.error == WalkError::Fillet(FilletError::MissingTarget)),
        "expected an unresolved-reference error, got {:?}",
        rebuilt.errors
    );
    // The walk continued: the body is the un-filleted triangular prism.
    assert_eq!(rebuilt.shape.faces().count(), 5);
}

/// A registry holding the unit square at height `z` under its own name.
fn insert_square(registry: &mut NameRegistry, z: f64, id: u128) {
    registry.insert(
        side_name(Uuid::from_u128(id), Uuid::from_u128(id)),
        Shape::from_face(&square_face(0.0, 0.0, z)),
    );
}

fn dead_reference(fingerprint: Fingerprint) -> TopoRef {
    TopoRef {
        name: side_name(Uuid::from_u128(999), Uuid::from_u128(999)),
        selector: RefSelector::Single,
        fingerprint,
        adjacency: vec![],
    }
}

#[test]
fn fingerprint_repair_refuses_two_equally_close_faces() {
    let mut registry = NameRegistry::default();
    insert_square(&mut registry, 0.0, 1);
    insert_square(&mut registry, 0.1, 2);
    let between = Fingerprint {
        centroid: [0.5, 0.5, 0.05],
        ..NameRegistry::fingerprint(&Shape::from_face(&square_face(0.0, 0.0, 0.0)))
    };
    assert!(registry.resolve_all(&dead_reference(between)).is_empty());
}

#[test]
fn fingerprint_repair_needs_the_same_kind_of_surface() {
    let mut registry = NameRegistry::default();
    insert_square(&mut registry, 0.0, 1);
    let square = NameRegistry::fingerprint(&Shape::from_face(&square_face(0.0, 0.0, 0.0)));
    assert_eq!(registry.resolve_all(&dead_reference(square)).len(), 1);
    let cylinder = Fingerprint {
        geometry: GeometryKey::Cylinder {
            axis: [0.0, 0.0, 1.0],
            radius: 0.5,
        },
        ..square
    };
    assert!(registry.resolve_all(&dead_reference(cylinder)).is_empty());
}

#[test]
fn stored_fingerprints_match_fresh_ones_after_a_fillet_and_a_pattern() {
    let mut pd = PersistentData::default();
    // Bosses standing on the plate's bottom plane merge their caps into its bottom face, which then holds every cap's name.
    for (i, (x0, side, depth)) in [(0.0, 6.0, 1.0), (1.0, 1.0, 2.0), (4.0, 1.0, 2.0)]
        .into_iter()
        .enumerate()
    {
        let base = 1000 * (i as u128 + 1);
        add_step(
            &mut pd,
            base,
            ModelingOperation::Sketch(square_sketch(x0, 1.0, side, base + 50, base + 10)),
        );
        add_step(
            &mut pd,
            base + 1,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(base),
                extent: ExtrudeExtent::Blind { depth },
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
    let built = pd.build();
    let top_edge = built
        .shape
        .edges()
        .find(|e| {
            Shape::from_edge(e)
                .vertices()
                .all(|v| (v.point().z() - 2.0).abs() < 1e-9)
        })
        .expect("a boss has a top edge");
    let reference = built
        .names
        .reference(&Shape::from_edge(&top_edge), &built.shape)
        .unwrap();
    add_step(
        &mut pd,
        FILLET_ID,
        ModelingOperation::Fillet(Fillet::new(0.2, FilletTarget::Edges(vec![reference]))),
    );
    let body = pd.build().bodies[0].id.clone();
    add_step(
        &mut pd,
        FILLET_ID + 1,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Bodies {
                bodies: vec![body],
                new_body: false,
            },
            direction: Axis::world(WorldAxis::X),
            count: 2,
            spacing: 10.0,
            second: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let subshapes: Vec<Shape> = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .chain(built.shape.vertices().map(|v| Shape::from_vertex(&v)))
        .collect();
    for sub in subshapes {
        let stored = built.names.reference(&sub, &built.shape).unwrap();
        assert_eq!(
            stored.fingerprint,
            NameRegistry::fingerprint(&sub),
            "{:?}",
            stored.name
        );
    }
}
