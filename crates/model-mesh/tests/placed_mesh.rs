use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::build::{SourceError, Sources};
use assembly_module::session::AssemblySession;
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::{body_count, mesh_with, rich_mesh, RichMesh};
use modeling_module::body::PartId;
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::session_data::SessionData;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use occara::geom::{Direction, Point};
use occara::shape::Shape;
use project::DataId;
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

fn data_id() -> DataId {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.create_data::<modeling_module::ModelingModule>(&mut cb)
}

/// `points` and `entities` sketched on XY and extruded by `depth`.
fn part(points: &[(f64, f64)], entities: &[SketchEntity], depth: f64) -> Arc<BuiltModel> {
    Arc::new(steps(points, entities, depth).build())
}

fn steps(points: &[(f64, f64)], entities: &[SketchEntity], depth: f64) -> PersistentData {
    let id = |i: usize| Uuid::from_u128(100 + i as u128);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: points
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    id(i),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: entities
            .iter()
            .enumerate()
            .map(|(i, entity)| (Uuid::from_u128(200 + i as u128), entity.clone()))
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    for (step, operation) in [
        (1, ModelingOperation::Sketch(sketch)),
        (
            2,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(1),
                extent: ExtrudeExtent::Blind { depth },
                picked_mode: Some(ExtrudeMode::Add),
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(step),
            before: None,
            name: format!("Step {step}"),
            operation,
            part_number: None,
        }));
    }
    pd
}

/// A 10 x 6 plate `depth` thick with a round hole, which has seams, circles and plane faces.
fn plate(depth: f64) -> Arc<BuiltModel> {
    let id = |i: u128| Uuid::from_u128(100 + i);
    let mut entities: Vec<SketchEntity> = (0..4)
        .map(|i| SketchEntity::Line {
            start: id(i),
            end: id((i + 1) % 4),
        })
        .collect();
    entities.push(SketchEntity::Circle {
        center: id(4),
        radius: 1.0,
    });
    part(
        &[(0.0, 0.0), (10.0, 0.0), (10.0, 6.0), (0.0, 6.0), (3.0, 3.0)],
        &entities,
        depth,
    )
}

/// Two apart blocks, each its own body.
fn two_blocks() -> PersistentData {
    let id = |i: u128| Uuid::from_u128(100 + i);
    let square = |first: u128| {
        (0..4).map(move |i| SketchEntity::Line {
            start: id(first + i),
            end: id(first + (i + 1) % 4),
        })
    };
    steps(
        &[
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 4.0),
            (0.0, 4.0),
            (10.0, 0.0),
            (16.0, 0.0),
            (16.0, 4.0),
            (10.0, 4.0),
        ],
        &square(0).chain(square(4)).collect::<Vec<_>>(),
        2.0,
    )
}

fn post() -> Arc<BuiltModel> {
    part(
        &[(0.0, 0.0)],
        &[SketchEntity::Circle {
            center: Uuid::from_u128(100),
            radius: 2.0,
        }],
        5.0,
    )
}

struct Table(Vec<(DataId, Arc<BuiltModel>)>);

impl Sources for Table {
    fn built(
        &self,
        data: DataId,
        _overrides: &ParameterOverrides,
    ) -> Result<Arc<BuiltModel>, SourceError> {
        self.0
            .iter()
            .find(|(d, _)| *d == data)
            .map(|(_, built)| Arc::clone(built))
            .ok_or(SourceError::Missing)
    }
}

const HIDDEN: u128 = 4;

/// Two plates, one placing only the plate's body and turned about every axis, a post and a
/// fourth plate, `moved` shifting the post and the instance `hidden` hidden.
fn assembly(sources: &Table, moved: f64, hidden: u128) -> Arc<BuiltModel> {
    let mut assembly = Assembly::default();
    let [plate, post] = [sources.0[0].0, sources.0[1].0];
    let body = InstanceTarget::Body(sources.0[0].1.bodies[0].id.clone());
    for (id, source, translation, rotation_deg) in [
        (1, plate, [0.0, 0.0, 0.0], [0.0; 3]),
        (2, plate, [20.0, 5.0, -3.0], [30.0, 10.0, 45.0]),
        (3, post, [-10.0 + moved, 0.0, 0.0], [0.0, 90.0, 0.0]),
        (HIDDEN, plate, [40.0, 0.0, 0.0], [0.0; 3]),
    ] {
        assembly.apply(AssemblyTransaction::AddInstance(Instance {
            id: Uuid::from_u128(id),
            source,
            target: if id == 2 {
                body.clone()
            } else {
                InstanceTarget::Whole
            },
            name: String::new(),
            number: 1,
            placement: Placement {
                translation,
                rotation_deg,
            },
            grounded: id == 1,
            expressions: Default::default(),
            overrides: Default::default(),
        }));
    }
    let session = AssemblySession {
        hidden: BTreeSet::from([Uuid::from_u128(hidden)]),
        ..AssemblySession::default()
    };
    Arc::clone(&assembly.build(Some(&session), sources).model)
}

fn sources() -> Table {
    Table(vec![(data_id(), plate(2.0)), (data_id(), post())])
}

fn close(a: glam::Vec3, b: glam::Vec3) -> bool {
    a.distance(b) < 1e-4
}

fn assert_same(placed: &RichMesh, meshed: &RichMesh) {
    assert_eq!(placed.mesh.indices, meshed.mesh.indices);
    assert_eq!(placed.mesh.vertices.len(), meshed.mesh.vertices.len());
    for (a, b) in placed.mesh.vertices.iter().zip(&meshed.mesh.vertices) {
        assert!(close(*a, *b), "{a:?} {b:?}");
    }
    assert_eq!(placed.normals.len(), placed.mesh.vertices.len());
    assert_eq!(meshed.normals.len(), placed.normals.len());
    for (a, b) in placed.normals.iter().zip(&meshed.normals) {
        assert!(close(*a, *b), "{a:?} {b:?}");
    }
    assert_eq!(placed.faces.len(), meshed.faces.len());
    for (a, b) in placed.faces.iter().zip(&meshed.faces) {
        assert_eq!(
            (&a.name, &a.fingerprint, &a.adjacency, &a.edges),
            (&b.name, &b.fingerprint, &b.adjacency, &b.edges)
        );
        assert_eq!(
            (a.planar, a.axial, a.start, a.count),
            (b.planar, b.axial, b.start, b.count)
        );
        assert_eq!(a.snap.map(|s| s.kind), b.snap.map(|s| s.kind));
        assert!(a.snap.zip(b.snap).is_none_or(|(a, b)| close(a.at, b.at)));
    }
    assert_eq!(placed.edges.len(), meshed.edges.len());
    for (a, b) in placed.edges.iter().zip(&meshed.edges) {
        assert_eq!(
            (&a.name, &a.fingerprint, &a.adjacency, a.axial, a.smooth),
            (&b.name, &b.fingerprint, &b.adjacency, b.axial, b.smooth)
        );
        assert_eq!(a.polyline.len(), b.polyline.len());
        assert!(a
            .polyline
            .iter()
            .zip(&b.polyline)
            .all(|(a, b)| close(*a, *b)));
        assert_eq!(a.snaps.len(), b.snaps.len());
        assert!(a
            .snaps
            .iter()
            .zip(&b.snaps)
            .all(|(a, b)| a.kind == b.kind && close(a.at, b.at)));
    }
    assert_eq!(placed.unnamed_edges.len(), meshed.unnamed_edges.len());
    assert_eq!(placed.unnamed, meshed.unnamed);
}

#[test]
fn placed_meshes_match_meshing_the_placed_shapes() {
    for built in [assembly(&sources(), 0.0, HIDDEN), nested(HIDDEN)] {
        let compound = BuiltModel {
            occurrences: Vec::new(),
            ..(*built).clone()
        };

        let placed = rich_mesh(&built);
        let meshed = rich_mesh(&compound);

        assert_eq!(placed.pieces.len(), 3, "one for each shown instance");
        assert!(!placed.faces.is_empty());
        assert_same(&placed, &meshed);
    }
}

/// Gearbox places two plates, a post and a hidden third plate, and the outer assembly places it
/// twice around a plate.
fn nested(hidden: u128) -> Arc<BuiltModel> {
    let mut sources = sources();
    let gearbox = data_id();
    sources.0.push((gearbox, assembly(&sources, 0.0, hidden)));
    let mut outer = Assembly::default();
    for (id, source, translation, rotation_deg) in [
        (11, gearbox, [100.0, 0.0, 0.0], [0.0, 0.0, 90.0]),
        (12, sources.0[0].0, [0.0; 3], [0.0; 3]),
        (13, gearbox, [-100.0, 0.0, 0.0], [0.0; 3]),
    ] {
        outer.apply(AssemblyTransaction::AddInstance(Instance {
            id: Uuid::from_u128(id),
            source,
            target: InstanceTarget::Whole,
            name: String::new(),
            number: 1,
            placement: Placement {
                translation,
                rotation_deg,
            },
            grounded: id == 11,
            expressions: Default::default(),
            overrides: Default::default(),
        }));
    }
    Arc::clone(&outer.build(None, &sources).model)
}

#[test]
fn a_nested_assembly_numbers_its_bodies_part_by_part_hidden_ones_included() {
    for hidden in 1..=4 {
        let built = nested(hidden);
        let leaves = built.leaves();
        assert_eq!(leaves.len(), 9);
        assert_eq!(body_count(&built), 9, "each part has one body");
        let mesh = rich_mesh(&built);
        for (number, leaf) in (0..).zip(&leaves) {
            let drawn: Vec<glam::Vec3> = mesh
                .mesh
                .vertices
                .iter()
                .zip(&mesh.bodies)
                .filter(|(_, body)| **body == number)
                .map(|(vertex, _)| *vertex)
                .collect();
            assert_eq!(
                drawn.is_empty(),
                !leaf.shown,
                "part {number}, {hidden} hidden"
            );
            let (min, max) = leaf.occurrence().source.shape.bounding_box().unwrap();
            let own = drawn.iter().map(|vertex| {
                leaf.placement
                    .inverse_transform_point(&nalgebra::Point3::from(vertex.as_dvec3().to_array()))
            });
            for point in own {
                assert!(
                    (0..3).all(|i| (min[i] - 1e-3..=max[i] + 1e-3).contains(&point[i])),
                    "part {number} draws {point} of another"
                );
            }
        }
    }
}

#[test]
fn a_part_of_a_nested_assembly_has_the_path_of_the_instances_placing_it() {
    let built = nested(HIDDEN);
    let ids = |path: &[u128]| {
        path.iter()
            .map(|id| Uuid::from_u128(*id))
            .collect::<Vec<_>>()
    };
    let paths: Vec<_> = built
        .leaves()
        .iter()
        .map(|leaf| (leaf.ids(), leaf.shown))
        .collect();
    let inside = |outer| (1..=4).map(move |inner| (vec![outer, inner], inner != HIDDEN));
    let expected: Vec<_> = inside(11)
        .chain([(vec![12], true)])
        .chain(inside(13))
        .map(|(path, shown)| (ids(&path), shown))
        .collect();
    assert_eq!(paths, expected);
}

#[test]
fn a_part_hidden_inside_a_placed_assembly_leaves_its_mesh_and_renumbers_no_body() {
    let whole = nested(HIDDEN);
    let hide = |outer: u128, inner: u128| {
        let mut occurrences = whole.occurrences.clone();
        let placed = (occurrences.iter_mut()).find(|o| o.id == Uuid::from_u128(outer));
        placed.unwrap().hide_inside(&[vec![Uuid::from_u128(inner)]]);
        rich_mesh(&BuiltModel {
            occurrences,
            ..(*whole).clone()
        })
    };
    let drawn = |mesh: &RichMesh| mesh.bodies.iter().copied().collect::<BTreeSet<u32>>();
    assert_eq!(drawn(&rich_mesh(&whole)), [0, 1, 2, 4, 5, 6, 7].into());
    assert_eq!(drawn(&hide(11, 2)), [0, 2, 4, 5, 6, 7].into());
    assert_eq!(drawn(&hide(13, 1)), [0, 1, 2, 4, 6, 7].into());
}

#[test]
fn a_path_reaches_a_placed_part_and_the_assembly_between() {
    let built = nested(HIDDEN);
    let ids = |path: &[u128]| {
        path.iter()
            .map(|id| Uuid::from_u128(*id))
            .collect::<Vec<_>>()
    };
    for leaf in built.leaves() {
        let found = built.placed_at(&leaf.ids()).unwrap();
        assert_eq!(found.ids(), leaf.ids());
        assert_eq!(found.shown, leaf.shown);
        let apart = found.placement.to_homogeneous() - leaf.placement.to_homogeneous();
        assert!(apart.abs().max() < 1e-12);
    }
    let gearbox = built.placed_at(&ids(&[13])).unwrap();
    assert_eq!(gearbox.occurrence().source.occurrences.len(), 4);
    for gone in [&[][..], &[14], &[12, 1], &[13, 12]] {
        assert!(built.placed_at(&ids(gone)).is_none(), "{gone:?}");
    }
}

#[test]
fn a_name_inside_a_nested_assembly_tells_the_instances_holding_it() {
    let built = nested(HIDDEN);
    let mesh = rich_mesh(&built);
    let ids = |path: &[u128]| {
        path.iter()
            .map(|id| Uuid::from_u128(*id))
            .collect::<Vec<_>>()
    };
    for face in &mesh.faces {
        let path: Vec<Uuid> = face.name.instances().collect();
        assert!(built.placed_at(&path).unwrap().shown);
        assert!(!face.name.placed_by(&[]));
        assert!(face.name.placed_by(&path[..1]) && face.name.placed_by(&path));
        let mut deeper = path.clone();
        deeper.push(Uuid::from_u128(1));
        assert!(!face.name.placed_by(&deeper));
    }
    let faces = |path: &[u128]| {
        let path = ids(path);
        mesh.faces
            .iter()
            .filter(|f| f.name.placed_by(&path))
            .count()
    };
    assert!(faces(&[13, 1]) > 0);
    assert_eq!(faces(&[13, HIDDEN]), 0);
    assert_eq!(
        faces(&[13]),
        (1..=4).map(|inner| faces(&[13, inner])).sum::<usize>()
    );
}

#[test]
fn a_cone_tip_shared_by_many_triangles_has_no_single_normal() {
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let cone = BuiltModel {
        shape: Shape::cone(&axis, 1.0, 0.0, 1.0).unwrap(),
        ..PersistentData::default().build()
    };
    let mesh = rich_mesh(&cone);
    let mut tips = 0;
    for (point, normal) in mesh.mesh.vertices.iter().zip(&mesh.normals) {
        if point.z > 0.999_999 {
            assert_eq!(*normal, glam::Vec3::ZERO);
            tips += 1;
        } else {
            assert!(normal.is_normalized());
        }
    }
    assert!(tips > 0);
}

#[test]
fn moving_one_instance_keeps_the_pieces_of_the_others() {
    let sources = sources();
    let cache = MeshCache::default();
    let mesh = |built: &Arc<BuiltModel>| cache.mesh(&SharedModel(Arc::clone(built), true));
    let edited = Table(vec![(sources.0[0].0, plate(3.0)), sources.0[1].clone()]);
    let (before, after) = (
        assembly(&sources, 0.0, HIDDEN),
        assembly(&sources, 3.0, HIDDEN),
    );
    let edited = assembly(&edited, 0.0, HIDDEN);

    let keys = |mesh: &RichMesh| mesh.pieces.iter().map(|p| p.key).collect::<Vec<_>>();
    let (before, after, edited) = (
        keys(&mesh(&before)),
        keys(&mesh(&after)),
        keys(&mesh(&edited)),
    );

    assert_eq!(before[..2], after[..2]);
    assert_ne!(before[2], after[2]);
    assert!(before.iter().zip(&edited).take(2).all(|(b, e)| b != e));
}

/// Fails unless both meshes hold the same, bit for bit, whichever source meshes they place.
fn assert_equal(a: &RichMesh, b: &RichMesh) {
    assert_eq!(a.mesh.vertices, b.mesh.vertices);
    assert_eq!(a.mesh.indices, b.mesh.indices);
    assert_eq!(a.normals, b.normals);
    assert_eq!(a.bodies, b.bodies);
    assert_eq!(a.faces, b.faces);
    assert_eq!(a.edges, b.edges);
    assert_eq!(a.unnamed_edges, b.unnamed_edges);
    assert_eq!(a.unnamed, b.unnamed);
    let runs = |mesh: &RichMesh| {
        mesh.pieces
            .iter()
            .flat_map(|piece| &piece.parts)
            .map(|p| {
                let mesh = p.mesh.as_ref().map(|mesh| mesh.nodes().to_vec());
                let faces = (p.faces.clone(), p.edges.clone(), p.unnamed_edges.clone());
                (p.vertices.clone(), p.indices.clone(), faces, mesh)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(runs(a), runs(b));
}

/// Whether each placed part of `after` shares its names with one of `before`.
fn copied(before: &RichMesh, after: &RichMesh) -> Vec<bool> {
    after
        .pieces
        .iter()
        .flat_map(|piece| &piece.parts)
        .map(|part| {
            let names = &after.faces[part.faces.start].names;
            before.faces.iter().any(|f| Arc::ptr_eq(&f.names, names))
        })
        .collect()
}

#[test]
fn a_mesh_copying_what_did_not_move_equals_a_fresh_one() {
    let sources = sources();
    let first = assembly(&sources, 0.0, HIDDEN);
    for (moved, hidden, expected) in [
        (3.0, HIDDEN, [true, true, false]),
        // Without the first plate every other run starts elsewhere in the mesh.
        (0.0, 1, [true, true, false]),
        (3.0, 2, [true, false, false]),
    ] {
        let cache = MeshCache::default();
        let mesh = |built: Arc<BuiltModel>| cache.mesh(&SharedModel(built, true));
        let before = mesh(Arc::clone(&first));
        let built = assembly(&sources, moved, hidden);
        let after = mesh(Arc::clone(&built));

        assert_eq!(copied(&before, &after), expected);
        assert_equal(&after, &rich_mesh(&built));
    }
}

#[test]
fn a_mesh_copies_from_the_one_shown_before_its_model_was_let_go() {
    let sources = sources();
    let cache = MeshCache::default();
    let mesh = |built: Arc<BuiltModel>| cache.mesh(&SharedModel(built, true));
    let before = mesh(assembly(&sources, 0.0, HIDDEN));

    let after = mesh(assembly(&sources, 3.0, HIDDEN));

    assert_eq!(copied(&before, &after), [true, true, false]);
}

#[test]
fn each_part_of_a_nested_assembly_that_did_not_move_is_copied() {
    let inner = sources();
    let nested_id = data_id();
    let nested = |moved: f64, moved_inside: f64| {
        let sources = Table(vec![
            (nested_id, assembly(&inner, moved_inside, HIDDEN)),
            inner.0[1].clone(),
        ]);
        let mut table = Assembly::default();
        for (id, source, x) in [(1, 0, 0.0), (2, 1, 90.0 + moved), (3, 0, 200.0)] {
            table.apply(AssemblyTransaction::AddInstance(Instance {
                id: Uuid::from_u128(id),
                source: sources.0[source].0,
                target: InstanceTarget::Whole,
                name: String::new(),
                number: 1,
                placement: Placement {
                    translation: [x, 0.0, 0.0],
                    rotation_deg: [0.0, 0.0, 30.0],
                },
                grounded: id == 1,
                expressions: Default::default(),
                overrides: Default::default(),
            }));
        }
        Arc::clone(&table.build(None, &sources).model)
    };
    let first = nested(0.0, 1.0);
    for (moved, moved_inside, expected) in [
        (4.0, 1.0, [true, true, true, false, true, true, true]),
        (0.0, 2.0, [true, true, false, true, true, true, false]),
    ] {
        let cache = MeshCache::default();
        let before = cache.mesh(&SharedModel(Arc::clone(&first), true));
        let built = nested(moved, moved_inside);

        let after = cache.mesh(&SharedModel(Arc::clone(&built), true));

        assert_eq!(copied(&before, &after), expected);
        assert_equal(&after, &rich_mesh(&built));
    }
}

/// `built` meshed in a worker and read back on the page.
fn sent(built: &Arc<BuiltModel>) -> Arc<BuiltModel> {
    mesh_with(built);
    let mut writer = Writer::new();
    let index = writer.model(built);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.finish(&index).unwrap()).unwrap();
    Arc::clone(reader.model(index).unwrap())
}

#[test]
fn an_assembly_sent_from_a_worker_keeps_the_pieces_of_unmoved_instances() {
    let sources = sources();
    let page = MeshCache::default();
    let keys = |built: Arc<BuiltModel>| {
        let mesh = page.mesh(&SharedModel(sent(&built), true));
        mesh.pieces.iter().map(|p| p.key).collect::<Vec<_>>()
    };

    let (before, after) = (
        keys(assembly(&sources, 0.0, HIDDEN)),
        keys(assembly(&sources, 3.0, HIDDEN)),
    );

    assert_eq!(before.len(), 3);
    assert_eq!(before[..2], after[..2]);
    assert_ne!(before[2], after[2]);
}

/// The body ids the triangles of each piece of `mesh` carry.
fn piece_bodies(mesh: &RichMesh) -> Vec<BTreeSet<u32>> {
    mesh.pieces
        .iter()
        .map(|piece| {
            mesh.mesh.indices[piece.indices.clone()]
                .iter()
                .map(|i| mesh.bodies[*i as usize])
                .collect()
        })
        .collect()
}

#[test]
fn each_instance_has_its_own_body_ids_which_hiding_another_keeps() {
    let sources = sources();
    let ids = |hidden| piece_bodies(&rich_mesh(&assembly(&sources, 0.0, hidden)));

    assert_eq!(ids(HIDDEN), [0, 1, 2].map(|id| BTreeSet::from([id])));
    assert_eq!(ids(2), [0, 2, 3].map(|id| BTreeSet::from([id])));
}

#[test]
fn every_triangle_of_a_part_carries_the_index_of_its_body() {
    let built = two_blocks().build();
    let mesh = rich_mesh(&built);
    let boxes: Vec<_> = built
        .bodies
        .iter()
        .map(|body| body.shape.bounding_box().unwrap())
        .collect();

    assert_eq!(boxes.len(), 2);
    for triangle in mesh.mesh.indices.chunks(3) {
        let center = triangle
            .iter()
            .map(|i| mesh.mesh.vertices[*i as usize])
            .sum::<glam::Vec3>()
            / 3.0;
        let inside = |(lo, hi): &([f64; 3], [f64; 3])| {
            (0..3).all(|axis| {
                let at = f64::from(center[axis]);
                lo[axis] - 1e-3 <= at && at <= hi[axis] + 1e-3
            })
        };
        let body = boxes.iter().position(inside).unwrap() as u32;
        assert!(triangle.iter().all(|i| mesh.bodies[*i as usize] == body));
    }
}

#[test]
fn an_instance_counts_one_body_id_for_each_body_of_its_part() {
    let sources = Table(vec![
        (data_id(), Arc::new(two_blocks().build())),
        (data_id(), post()),
    ]);
    let ids = piece_bodies(&rich_mesh(&assembly(&sources, 0.0, HIDDEN)));

    assert_eq!(
        ids,
        [
            BTreeSet::from([0, 1]),
            BTreeSet::from([2]),
            BTreeSet::from([3])
        ]
    );
}

#[test]
fn hiding_a_body_of_a_part_keeps_the_ids_of_the_others() {
    let data = two_blocks();
    let first = data.build().bodies[0].id.clone();
    let session = SessionData {
        hidden_parts: BTreeSet::from([PartId::Body(first)]),
        ..SessionData::default()
    };
    let mesh = rich_mesh(&data.build_session(&session));

    assert!(!mesh.bodies.is_empty());
    assert!(mesh.bodies.iter().all(|&body| body == 1));
}
