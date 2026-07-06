use modeling_module::topo::name::{
    CurveFragmentKey, Fingerprint, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use modeling_module::topo::registry::NameRegistry;
use occara::geom::{Point, Vector};
use occara::shape::{Edge, Face, Shape, Wire};
use uuid::Uuid;

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn name_registry_is_send_sync() {
    assert_send_sync::<NameRegistry>();
}

fn square_face(x0: f64, y0: f64, z0: f64) -> Face {
    let p1 = Point::new(x0, y0, z0);
    let p2 = Point::new(x0 + 1.0, y0, z0);
    let p3 = Point::new(x0 + 1.0, y0 + 1.0, z0);
    let p4 = Point::new(x0, y0 + 1.0, z0);
    Wire::new(&[
        &Edge::line(&p1, &p2),
        &Edge::line(&p2, &p3),
        &Edge::line(&p3, &p4),
        &Edge::line(&p4, &p1),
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
                fragment: 0,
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

    let b = square_face(0.5, 0.5, 0.5).extrude(&Vector::new(0.0, 0.0, 1.0));
    let bool_op = a.fuse_op(&b);
    let result = bool_op.shape().unwrap();
    registry.apply_operation(&bool_op, Uuid::from_u128(11), &result);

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
        let a = square_face(0.0, 0.0, 0.0).extrude(&Vector::new(0.0, 0.0, 1.0));
        let b = square_face(0.5, 0.5, 0.5).extrude(&Vector::new(0.0, 0.0, 1.0));
        let op = a.fuse_op(&b);
        let result = op.shape().unwrap();
        let mut registry = NameRegistry::default();
        registry.apply_operation(&op, step, &result);

        // Every subshape is unclaimed, so all names are diagnostics. Collect
        // the diagnostic name of each face, keyed by its centroid fingerprint.
        let mut mapping: Vec<(TopoName, [f64; 3])> = result
            .faces()
            .map(|f| {
                let sub = Shape::from_face(&f);
                let name = registry
                    .name_of(&sub)
                    .expect("diagnostics cover all")
                    .clone();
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
    let resolved = registry.resolve_ref(&reference, 0.1);
    assert_eq!(resolved.len(), 1);
    assert!(resolved[0].is_same(&expected));
}

#[test]
fn resolve_ref_returns_empty_on_hopeless_reference() {
    let step = Uuid::from_u128(10);
    let (_solid, registry, names) = extruded_box_with_named_sides(step);

    let reference = TopoRef {
        name: TopoName {
            step: Uuid::from_u128(999),
            ..names[0].clone()
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [100.0, 100.0, 100.0],
            size: 1.0,
        },
        adjacency: vec![],
    };
    assert!(registry.resolve_ref(&reference, 0.1).is_empty());
}

#[test]
fn ui_pickables_are_never_diagnostic_names() {
    use modeling_module::operation::extrude::{Extrude, ExtrudeDirection, ExtrudeMode};
    use modeling_module::operation::fillet::{Fillet, FilletTarget};
    use modeling_module::operation::sketch::{Line, Plane, Point2D, Sketch, SketchPrimitive};
    use modeling_module::operation::ModelingOperation;
    use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
    use module::DataSection;

    let mut pd = PersistentData::default();
    let add = |pd: &mut PersistentData, id: Uuid, operation: ModelingOperation| {
        pd.apply(ModelingTransaction::Create(Create {
            id,
            before: None,
            name: "x".into(),
            operation,
        }));
    };
    let square = |x0: f64, y0: f64, side: f64, base: u128| Sketch {
        plane: Plane::XY,
        primitives: (0..4)
            .map(|i| {
                let corners = [
                    (x0, y0),
                    (x0 + side, y0),
                    (x0 + side, y0 + side),
                    (x0, y0 + side),
                ];
                let (fx, fy) = corners[i];
                let (tx, ty) = corners[(i + 1) % 4];
                (
                    Uuid::from_u128(base + u128::try_from(i).unwrap()),
                    SketchPrimitive::Line(Line {
                        from: Point2D::new(fx, fy),
                        to: Point2D::new(tx, ty),
                    }),
                )
            })
            .collect(),
    };
    let s1 = Uuid::from_u128(100);
    add(
        &mut pd,
        s1,
        ModelingOperation::Sketch(square(0.0, 0.0, 1.0, 10)),
    );
    add(
        &mut pd,
        Uuid::from_u128(200),
        ModelingOperation::Extrude(Extrude {
            sketch_id: s1,
            depth: 1.0,
            direction: ExtrudeDirection::Normal,
            mode: ExtrudeMode::Add,
        }),
    );
    let s2 = Uuid::from_u128(300);
    add(
        &mut pd,
        s2,
        ModelingOperation::Sketch(square(0.25, 0.25, 0.5, 20)),
    );
    add(
        &mut pd,
        Uuid::from_u128(400),
        ModelingOperation::Extrude(Extrude {
            sketch_id: s2,
            depth: 1.0,
            direction: ExtrudeDirection::Normal,
            mode: ExtrudeMode::Subtract,
        }),
    );
    add(
        &mut pd,
        Uuid::from_u128(500),
        ModelingOperation::Fillet(Fillet {
            radius: 0.05,
            target: FilletTarget::WholeBody,
        }),
    );

    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);

    // Degenerate edges are never pickable: mesh_mapped gives them an empty
    // polyline, so the UI cannot hit them.
    let pickables: Vec<Shape> = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(
            built
                .shape
                .edges()
                .filter(|e| e.length() > 1e-9)
                .map(|e| Shape::from_edge(&e)),
        )
        .collect();
    assert!(!pickables.is_empty());
    for sub in &pickables {
        let name = built
            .names
            .name_of(sub)
            .unwrap_or_else(|| panic!("pickable without any name: {sub:?}"));
        assert!(
            !matches!(name.tag, NameTag::UnnamedDiagnostic { .. }),
            "pickable holds a diagnostic-only name: {name:?}"
        );
    }
}
