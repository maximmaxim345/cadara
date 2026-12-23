use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::build::{SourceError, Sources};
use assembly_module::session::AssemblySession;
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::{mesh_with, rich_mesh, RichMesh};
use modeling_module::body::PartId;
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, Create, Derive, ModelingTransaction, PersistentData,
};
use modeling_module::placement::Placement;
use modeling_module::session_data::SessionData;
use modeling_module::topo::name::{NameTag, TopoName};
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
    let built = assembly(&sources(), 0.0, HIDDEN);
    let compound = BuiltModel {
        occurrences: Vec::new(),
        ..(*built).clone()
    };

    let placed = rich_mesh(&built);
    let meshed = rich_mesh(&compound);

    assert_eq!(placed.pieces.len(), 3);
    assert!(!placed.faces.is_empty());
    assert_same(&placed, &meshed);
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

/// The bytes of the outlines `name` and its parents hold.
fn outlines(name: &TopoName) -> usize {
    let own = match &name.tag {
        NameTag::ExtrudeCap { region, .. } => size_of_val(&region.boundary[..]),
        _ => 0,
    };
    own + name.parents.iter().map(outlines).sum::<usize>()
}

#[test]
fn the_size_of_a_gear_counts_the_outline_each_cap_name_holds() {
    let sides = 60_usize;
    let points: Vec<(f64, f64)> = (0..sides)
        .map(|i| {
            let radius = if i % 2 == 0 { 10.0 } else { 9.0 };
            let (sin, cos) = (std::f64::consts::TAU * i as f64 / sides as f64).sin_cos();
            (radius * cos, radius * sin)
        })
        .collect();
    let id = |i: usize| Uuid::from_u128(100 + i as u128);
    let entities: Vec<SketchEntity> = (0..sides)
        .map(|i| SketchEntity::Line {
            start: id(i),
            end: id((i + 1) % sides),
        })
        .collect();
    let mesh = rich_mesh(&part(&points, &entities, 1.0));

    let names = |own: &TopoName, others: &[TopoName]| {
        outlines(own) + others.iter().map(outlines).sum::<usize>()
    };
    let held: usize = mesh
        .faces
        .iter()
        .map(|f| names(&f.name, &f.adjacency) + f.edges.iter().map(outlines).sum::<usize>())
        .chain(mesh.edges.iter().map(|e| names(&e.name, &e.adjacency)))
        .sum();
    let triangles = size_of_val(&mesh.mesh.vertices[..]) + size_of_val(&mesh.mesh.indices[..]);
    assert!(held > 200 * sides * sides, "{held}");
    assert!(mesh.size() > held + triangles, "{} {held}", mesh.size());
}

#[test]
fn the_size_of_placed_parts_is_counted_once_per_source() {
    let sources = sources();
    let inner = assembly(&sources, 1.0, HIDDEN);
    let nested = Table(vec![sources.0[0].clone(), (data_id(), inner)]);
    for built in [
        assembly(&sources, 0.0, HIDDEN),
        assembly(&nested, 0.0, HIDDEN),
    ] {
        let mut mesh = rich_mesh(&built);
        let size = mesh.size();
        // Read back without its sources, it counts every face and edge it holds.
        let read = MeshCache::default().mesh(&SharedModel(sent(&built), true));
        assert!(read.pieces.iter().all(|piece| piece.mesh.is_none()));
        assert_eq!(size, read.size());

        // Moving one part of many must not read the names of all.
        mesh.faces.clear();
        mesh.edges.clear();
        assert_eq!(size, mesh.size());
    }
}

#[test]
fn meshes_nothing_shows_are_kept_up_to_a_size() {
    let sources = sources();
    let models: Vec<SharedModel> = (0..4)
        .map(|i| SharedModel(assembly(&sources, f64::from(i), HIDDEN), true))
        .collect();
    let size = rich_mesh(&models[0].0).size();
    let cache = MeshCache::keeping(size * 3 / 2);
    let shown = cache.mesh(&models[0]);
    let ids: Vec<Uuid> = models[1..]
        .iter()
        .map(|model| cache.mesh(model).mesh.id)
        .collect();
    let again = |index: usize| cache.mesh(&models[index]).mesh.id;

    assert!(Arc::ptr_eq(&shown, &cache.mesh(&models[0])));
    assert_eq!(again(3), ids[2]);
    assert_ne!(again(1), ids[0]);
}

#[test]
fn a_mesh_larger_than_the_cache_keeps_stays_while_a_view_shows_it() {
    let sources = sources();
    let cache = MeshCache::keeping(0);
    let [before, after] =
        [0.0, 3.0].map(|moved| SharedModel(assembly(&sources, moved, HIDDEN), true));
    let first = cache.mesh(&before);
    let second = cache.mesh(&after);

    assert!(Arc::ptr_eq(&first, &cache.mesh(&before)));
    assert!(Arc::ptr_eq(&second, &cache.mesh(&after)));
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
