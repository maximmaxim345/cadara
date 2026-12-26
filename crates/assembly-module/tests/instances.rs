use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceTarget};
use assembly_module::build::{
    placement_beside, placement_beside_others, BuiltAssembly, SourceError,
};
use assembly_module::session::AssemblySession;
use modeling_module::body::Body;
use modeling_module::operation::datum::DatumPlane;
use modeling_module::operation::extrude::{Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::split::{Split, SplitTool};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, Create, Delete, ModelingTransaction, PersistentData,
};
use modeling_module::placement::Placement;
use modeling_module::topo::name::{GeometryKey, NameTag, TopoName};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{
    add, assembly_of, assert_near, bounds, cube, data_id, instance, source_cube, source_cylinder,
    Fixed,
};

const LEG: u128 = 900;
const TOP: u128 = 901;

fn placed_at(placement: Placement) -> Assembly {
    let mut assembly = Assembly::default();
    let mut leg = instance(LEG, data_id(), 0.0, true);
    leg.placement = placement;
    assembly.apply(AssemblyTransaction::AddInstance(leg));
    assembly
}

fn source_of(assembly: &Assembly) -> project::DataId {
    assembly.instances()[0].source
}

#[test]
fn placement_moves_and_turns_the_placed_model() {
    let assembly = placed_at(Placement {
        translation: [5.0, 0.0, 0.0],
        rotation_deg: [0.0, 0.0, 90.0],
    });
    let built = assembly.build(None, &Fixed::of(&[(source_of(&assembly), source_cube())]));
    assert!(
        built.instance_errors.is_empty(),
        "{:?}",
        built.instance_errors
    );
    let (lo, hi) = bounds(&built.model.shape);
    assert_near(lo, [4.0, 0.0, 0.0]);
    assert_near(hi, [5.0, 1.0, 1.0]);
}

#[test]
fn an_unbuildable_source_fails_only_its_instance() {
    let (good, bad) = (data_id(), data_id());
    let mut assembly = assembly_of(good, &[(LEG, 3.0, true)]);
    assembly.apply(AssemblyTransaction::AddInstance(instance(
        TOP, bad, 0.0, false,
    )));
    let mut sources = Fixed::of(&[(good, source_cube())]);
    sources.0.insert(bad, Err(SourceError::Loop));
    let built = assembly.build(None, &sources);
    assert_eq!(
        built.instance_errors,
        [(Uuid::from_u128(TOP), SourceError::Loop)]
    );
    let (lo, _) = bounds(&built.model.shape);
    assert_near(lo, [3.0, 0.0, 0.0]);
}

#[test]
fn placed_faces_are_named_after_their_source_faces() {
    let source = source_cube();
    let assembly = placed_at(Placement {
        translation: [0.0, 2.0, 0.0],
        rotation_deg: [30.0, 0.0, 0.0],
    });
    let built = assembly.build(
        None,
        &Fixed::of(&[(source_of(&assembly), Arc::clone(&source))]),
    );
    let faces: Vec<Shape> = built
        .model
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .collect();
    assert_eq!(faces.len(), 6);
    for face in faces {
        let name = built
            .model
            .names
            .name_of(&face)
            .expect("every placed face is named");
        assert_eq!(name.step, Uuid::from_u128(LEG));
        assert_eq!(name.tag, NameTag::Inserted);
        assert!(!source.names.resolve(&name.parents[0]).is_empty());
    }
}

fn direction(key: &GeometryKey) -> Option<[f64; 3]> {
    match *key {
        GeometryKey::Plane { normal } => Some(normal),
        GeometryKey::Cylinder { axis, .. } | GeometryKey::Circle { axis, .. } => Some(axis),
        GeometryKey::Line { direction } => Some(direction),
        _ => None,
    }
}

#[test]
fn placed_fingerprints_are_their_source_fingerprints_moved() {
    let source = source_cylinder();
    let assembly = placed_at(Placement {
        translation: [3.0, -2.0, 1.0],
        rotation_deg: [30.0, 0.0, 45.0],
    });
    let built = assembly.build(
        None,
        &Fixed::of(&[(source_of(&assembly), Arc::clone(&source))]),
    );
    let placement = built.model.occurrences[0].placement;
    let shape = &built.model.shape;
    let subs: Vec<Shape> = shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(shape.edges().map(|e| Shape::from_edge(&e)))
        .collect();
    assert_eq!(subs.len(), 6);
    for sub in subs {
        let (name, fingerprint) = built
            .model
            .names
            .live_of(&sub)
            .expect("every placed subshape is named");
        let [held] = source.names.resolve(&name.parents[0]) else {
            panic!("each source name holds one subshape");
        };
        assert_eq!(fingerprint, held.fingerprint.transformed(&placement));
        let measured = NameRegistry::fingerprint(&sub);
        assert_near(fingerprint.centroid, measured.centroid);
        assert!((fingerprint.size - measured.size).abs() < 1e-6);
        assert_eq!(
            std::mem::discriminant(&fingerprint.geometry),
            std::mem::discriminant(&measured.geometry)
        );
        assert_near(
            direction(&fingerprint.geometry).expect("a cylinder has only directed geometry"),
            direction(&measured.geometry).expect("a cylinder has only directed geometry"),
        );
    }
}

#[test]
fn the_names_beside_a_placed_one_are_those_of_its_instance() {
    let source = data_id();
    let assembly = assembly_of(source, &[(LEG, 0.0, true), (TOP, 3.0, false)]);
    let build = || assembly.build(None, &Fixed::of(&[(source, source_cube())]));
    let built = build().model;
    // Names read one instance at a time, before the names of the whole.
    let apart = build().model;
    let subs = |model: &BuiltModel| {
        let faces = model.shape.faces().map(|f| Shape::from_face(&f));
        let edges = model.shape.edges().map(|e| Shape::from_edge(&e));
        faces.chain(edges).collect::<Vec<_>>()
    };
    let (whole, alone) = (subs(&built), subs(&apart));
    assert_eq!((whole.len(), alone.len()), (36, 36));
    for (sub, own) in whole.iter().zip(&alone) {
        let named = built
            .names
            .live_of(sub)
            .expect("every placed subshape is named");
        let beside = apart.names.beside(named.0);
        assert_eq!(beside.live_of(own), Some(named));
        let held = alone.iter().filter(|s| beside.live_of(s).is_some());
        assert_eq!(held.count(), 18);
    }
}

#[test]
fn occurrences_keep_the_source_model_and_its_placement() {
    let source = source_cube();
    let assembly = placed_at(Placement {
        translation: [5.0, 0.0, 0.0],
        rotation_deg: [0.0, 0.0, 90.0],
    });
    let built = assembly.build(
        None,
        &Fixed::of(&[(source_of(&assembly), Arc::clone(&source))]),
    );
    let [occurrence] = built.model.occurrences.as_slice() else {
        panic!("one instance gives one occurrence");
    };
    assert_eq!(occurrence.id, Uuid::from_u128(LEG));
    assert!(Arc::ptr_eq(&occurrence.source, &source));
    let corner = occurrence.placement * nalgebra::Point3::new(1.0, 1.0, 1.0);
    assert!((corner - nalgebra::Point3::new(4.0, 1.0, 1.0)).norm() < 1e-9);
}

#[test]
fn hidden_instances_stay_placed_but_leave_the_shape() {
    let source = data_id();
    let assembly = assembly_of(source, &[(LEG, 0.0, true), (TOP, 3.0, false)]);
    let session = AssemblySession {
        hidden: [Uuid::from_u128(LEG)].into(),
        ..AssemblySession::default()
    };
    let built = assembly.build(Some(&session), &Fixed::of(&[(source, source_cube())]));
    assert_eq!(built.model.occurrences.len(), 2);
    let (lo, _) = bounds(&built.model.shape);
    assert_near(lo, [3.0, 0.0, 0.0]);
}

/// Two unit boxes side by side as two bodies, the left one at the origin.
fn two_bodies() -> PersistentData {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    cube(&mut pd, 3.0, 3);
    pd
}

fn body_instance(target: InstanceTarget, source: &PersistentData) -> BuiltAssembly {
    let data = data_id();
    let mut assembly = Assembly::default();
    let mut leg = instance(LEG, data, 0.0, true);
    leg.target = target;
    assembly.apply(AssemblyTransaction::AddInstance(leg));
    assembly.build(None, &Fixed::of(&[(data, Arc::new(source.build()))]))
}

#[test]
fn a_body_instance_places_only_that_body() {
    let source = two_bodies();
    let left = source.build().bodies[0].id.clone();
    let built = body_instance(InstanceTarget::Body(left), &source);
    let solids = built.model.shape.solids();
    assert_eq!(solids.len(), 1);
    assert!(solids[0]
        .mesh()
        .unwrap()
        .vertices()
        .iter()
        .all(|v| v.x() < 1.1));
}

#[test]
fn a_body_instance_names_only_that_body() {
    let source = two_bodies();
    let parts = source.build();
    let face_names = |body: &Body| -> Vec<TopoName> {
        body.shape
            .faces()
            .filter_map(|f| parts.names.name_of(&Shape::from_face(&f)).cloned())
            .collect()
    };
    let (left, right) = (face_names(&parts.bodies[0]), face_names(&parts.bodies[1]));
    let built = body_instance(InstanceTarget::Body(parts.bodies[0].id.clone()), &source);
    let names = &built.model.occurrences[0].source.names;
    assert!(left.iter().all(|n| !names.resolve(n).is_empty()));
    assert!(right.iter().all(|n| names.resolve(n).is_empty()));
}

/// Deletes the `lines` of the cube at step `base` of `source` and draws them again where they were, so they come last.
fn redraw(source: &mut PersistentData, base: u128, lines: std::ops::Range<u128>) {
    let id = Uuid::from_u128(base);
    let steps = source.steps().iter();
    let sketched = steps
        .clone()
        .find(|s| s.id == id)
        .expect("the cube is there");
    let ModelingOperation::Sketch(mut sketch) = sketched.operation.clone() else {
        panic!("a cube starts with its sketch");
    };
    let (redrawn, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut sketch.entities)
        .into_iter()
        .partition(|(entity, _)| lines.contains(&(entity.as_u128() - base * 100 - 10)));
    let again = redrawn
        .into_iter()
        .map(|(entity, line)| (Uuid::from_u128(entity.as_u128() + 1000), line));
    sketch.entities = kept.into_iter().chain(again).collect();
    let after = steps.skip_while(|s| s.id != id).nth(1).map(|s| s.id);
    let name = sketched.name.clone();
    source.apply(ModelingTransaction::Delete(Delete {
        id,
        name: name.clone(),
    }));
    source.apply(ModelingTransaction::Create(Create {
        id,
        before: after,
        name,
        operation: ModelingOperation::Sketch(sketch),
        part_number: None,
        folder: None,
        joins_touching: false,
    }));
}

#[test]
fn a_body_instance_follows_its_body_when_a_line_of_its_profile_is_redrawn() {
    let mut source = two_bodies();
    let bodies = source.build().bodies;
    let (left, right) = (bodies[0].id.clone(), bodies[1].id.clone());
    redraw(&mut source, 1, 0..1);
    redraw(&mut source, 3, 0..4);
    assert!(source.build().bodies.iter().all(|b| b.id != left));
    let built = body_instance(InstanceTarget::Body(left), &source);
    assert_eq!(built.instance_errors, []);
    let (lo, hi) = bounds(&built.model.shape);
    assert_near(lo, [0.0, 0.0, 0.0]);
    assert_near(hi, [1.0, 1.0, 1.0]);
    // Nothing of the right one's outline is left to know it by.
    let built = body_instance(InstanceTarget::Body(right), &source);
    assert_eq!(
        built.instance_errors,
        [(Uuid::from_u128(LEG), SourceError::MissingBody)]
    );
}

#[test]
fn a_body_instance_of_a_split_body_fails_when_a_line_of_its_profile_is_redrawn() {
    let mut source = PersistentData::default();
    cube(&mut source, 0.0, 1);
    // A slab over Z 0.4 to 0.6 out of the unit cube.
    cube(&mut source, 0.0, 3);
    let slab = Uuid::from_u128(3);
    source.apply(ModelingTransaction::Edit {
        step_id: slab,
        change: ModelingChange::Sketch(SketchChange::SetPlane(SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::XY)),
            distance: 0.4,
        })),
    });
    let cut = Uuid::from_u128(4);
    for change in [
        ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth: 0.2 }),
        ExtrudeChange::SetMode(Some(ExtrudeMode::Subtract)),
    ] {
        source.apply(ModelingTransaction::Edit {
            step_id: cut,
            change: ModelingChange::Extrude(change),
        });
    }
    let bodies = source.build().bodies;
    assert_eq!(bodies.len(), 2);
    let half = bodies[0].id.clone();
    assert_eq!(
        body_instance(InstanceTarget::Body(half.clone()), &source).instance_errors,
        []
    );
    redraw(&mut source, 1, 0..1);
    assert_eq!(source.build().bodies.len(), 2);
    let built = body_instance(InstanceTarget::Body(half), &source);
    assert_eq!(
        built.instance_errors,
        [(Uuid::from_u128(LEG), SourceError::MissingBody)]
    );
}

#[test]
fn a_body_instance_of_a_gone_body_fails() {
    let source = two_bodies();
    let mut gone = source.build().bodies[0].id.clone();
    gone.step = Uuid::from_u128(1234);
    let built = body_instance(InstanceTarget::Body(gone), &source);
    assert_eq!(
        built.instance_errors,
        [(Uuid::from_u128(LEG), SourceError::MissingBody)]
    );
}

/// Three posts, 2 wide at x 0, 4 and 8, whose lower ends lie at y `ends`, on a bar from y 6 to y 8, split at `y`.
fn split_posts(ends: [f64; 3], y: f64) -> PersistentData {
    let [a, b, c] = ends;
    split_prism(
        &[
            (0.0, a),
            (2.0, a),
            (2.0, 6.0),
            (4.0, 6.0),
            (4.0, b),
            (6.0, b),
            (6.0, 6.0),
            (8.0, 6.0),
            (8.0, c),
            (10.0, c),
            (10.0, 8.0),
            (0.0, 8.0),
        ],
        y,
    )
}

/// `corners` on XY extruded 1 up, split at `y` with the piece below it in front.
fn split_prism(corners: &[(f64, f64)], y: f64) -> PersistentData {
    let id = Uuid::from_u128;
    let count = corners.len() as u128;
    let sketch = Sketch {
        points: (100..)
            .zip(corners)
            .map(|(n, &(x, y))| {
                let pos = Point2D::new(x, y);
                (id(n), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..count)
            .map(|i| {
                let (start, end) = (id(100 + i), id(100 + (i + 1) % count));
                (id(200 + i), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: id(1),
        extent: ExtrudeExtent::Blind { depth: 1.0 },
        ..Extrude::default()
    };
    add(&mut pd, 2, ModelingOperation::Extrude(extrude));
    // XZ looks along -y.
    let plane = DatumPlane {
        base: SketchPlane::World(Plane::XZ),
        offset: -y,
        ..DatumPlane::default()
    };
    add(&mut pd, 3, ModelingOperation::Datum(plane));
    let bodies = vec![pd.build().bodies[0].id.clone()];
    let tool = Some(SplitTool::Datum(id(3)));
    add(&mut pd, 4, ModelingOperation::Split(Split { bodies, tool }));
    pd
}

#[test]
fn an_instance_of_a_split_off_piece_never_shows_another_piece() {
    let ends = [0.0, 2.0, 0.0];
    let before = split_posts(ends, 3.0);
    let built = before.build();
    let at = |x: f64| {
        let body = built.bodies.iter().find(|body| {
            let (lo, hi) = bounds(&body.shape);
            (lo[0] - x).abs() < 1e-3 && hi[1] < 3.1
        });
        InstanceTarget::Body(body.expect("a post is a body").id.clone())
    };
    // The plane leaves the short post in the middle out.
    let after = split_posts(ends, 1.0);
    let middle = body_instance(at(4.0), &after);
    let gone = [(Uuid::from_u128(LEG), SourceError::MissingBody)];
    assert_eq!(middle.instance_errors, gone);
    let last = body_instance(at(8.0), &after);
    assert!(
        last.instance_errors.is_empty(),
        "{:?}",
        last.instance_errors
    );
    let (lo, hi) = bounds(&last.model.shape);
    assert_near(lo, [8.0, 0.0, 0.0]);
    assert_near(hi, [10.0, 1.0, 1.0]);
}

#[test]
fn an_instance_of_a_split_off_piece_stays_when_another_end_is_farther_from_the_cut() {
    let bar = |left: f64, right: f64| {
        let corners = [
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, right),
            (2.0, right),
            (2.0, left),
            (0.0, left),
        ];
        split_prism(&corners, 5.0)
    };
    let before = bar(10.0, 8.0).build();
    let upper = InstanceTarget::Body(before.bodies[1].id.clone());
    let built = body_instance(upper, &bar(10.0, 11.0));
    assert!(
        built.instance_errors.is_empty(),
        "{:?}",
        built.instance_errors
    );
    let (lo, hi) = bounds(&built.model.shape);
    assert_near(lo, [0.0, 5.0, 0.0]);
    assert_near(hi, [4.0, 11.0, 1.0]);
}

#[test]
fn sub_assembly_placements_add_up() {
    let part = data_id();
    let inner = assembly_of(part, &[(LEG, 2.0, true)]);
    let inner_model = inner
        .build(None, &Fixed::of(&[(part, source_cube())]))
        .model;
    let sub = data_id();
    let outer = assembly_of(sub, &[(TOP, 3.0, true)]);
    let built = outer.build(None, &Fixed::of(&[(sub, inner_model)]));
    assert!(
        built.instance_errors.is_empty(),
        "{:?}",
        built.instance_errors
    );
    let (lo, _) = bounds(&built.model.shape);
    assert_near(lo, [5.0, 0.0, 0.0]);
}

#[test]
fn new_instances_sit_beside_earlier_parts() {
    let source = data_id();
    let sources = Fixed::of(&[(source, source_cube())]);
    let empty = Assembly::default().build(None, &sources).model;
    assert_eq!(
        placement_beside(&empty, Some(&source_cube())),
        Placement::default()
    );
    let placed = assembly_of(source, &[(LEG, 2.0, true)])
        .build(None, &sources)
        .model;
    let beside = placement_beside(&placed, Some(&source_cube()));
    assert_eq!(beside.translation, [13.0, 0.0, 0.0]);
    let empty_part = placement_beside(&placed, None);
    assert_eq!(empty_part.translation, [13.0, 0.0, 0.0]);
}

#[test]
fn a_placed_instance_goes_beside_the_others() {
    let source = data_id();
    let sources = Fixed::of(&[(source, source_cube())]);
    let both = assembly_of(source, &[(LEG, 2.0, true), (TOP, 40.0, false)])
        .build(None, &sources)
        .model;
    let beside = placement_beside_others(&both, Uuid::from_u128(TOP), Some(&source_cube()));
    assert_eq!(beside.translation, [13.0, 0.0, 0.0]);

    let alone = assembly_of(source, &[(LEG, 2.0, true)])
        .build(None, &sources)
        .model;
    let first = placement_beside_others(&alone, Uuid::from_u128(LEG), Some(&source_cube()));
    assert_eq!(first, Placement::default());
    let missing = placement_beside_others(&alone, Uuid::from_u128(TOP), Some(&source_cube()));
    assert_eq!(missing.translation, [13.0, 0.0, 0.0]);
}
