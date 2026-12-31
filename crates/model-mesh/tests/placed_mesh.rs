use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::build::{SourceError, Sources};
use assembly_module::flexible::PlacedWith;
use assembly_module::session::AssemblySession;
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::names_around::NamesAround;
use model_mesh::pick_index::boxed;
use model_mesh::rich_mesh::{body_count, mesh_with, rich_mesh, RichMesh};
use modeling_module::body::PartId;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::thread_step::{ThreadSize, ThreadStep};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, Create, Derive, ModelingTransaction, PersistentData,
};
use modeling_module::placement::Placement;
use modeling_module::session_data::SessionData;
use modeling_module::topo::name::{NameTag, TopoName};
use modeling_module::transfer::{Crossed, ModelIndex, Reader, Writer};
use module::DataSection;
use occara::geom::{Direction, Point};
use occara::shape::Shape;
use project::DataId;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::ops::ControlFlow;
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
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(step),
            before: None,
            name: format!("Step {step}"),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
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
    Arc::new(post_steps().build())
}

fn post_steps() -> PersistentData {
    steps(
        &[(0.0, 0.0)],
        &[SketchEntity::Circle {
            center: Uuid::from_u128(100),
            radius: 2.0,
        }],
        5.0,
    )
}

/// The post with an M4 thread.
fn threaded_post() -> Arc<BuiltModel> {
    let mut pd = post_steps();
    let built = pd.build();
    let mut faces = built.shape.faces();
    let wall = faces.find(|face| face.cylinder_radius().is_some());
    let wall = Shape::from_face(&wall.expect("the post is round"));
    let mut thread = ThreadStep {
        faces: vec![(built.neighbors().reference(&wall)).expect("the wall has a name")],
        ..ThreadStep::default()
    };
    thread.pick_size(Some(ThreadSize::metric("M4")));
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(3),
        before: None,
        name: "Thread 1".to_string(),
        operation: ModelingOperation::Thread(thread),
        part_number: None,
        folder: None,
        joins_touching: true,
    }));
    Arc::new(pd.build())
}

struct Table(Vec<(DataId, Arc<BuiltModel>)>);

impl Sources for Table {
    fn built(&self, data: DataId, _with: PlacedWith<'_>) -> Result<Arc<BuiltModel>, SourceError> {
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
            origin: None,
            flexible: None,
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
            origin: None,
            flexible: None,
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

#[test]
fn moving_an_instance_puts_no_triangle_in_boxes_again() {
    let sources = sources();
    let cache = MeshCache::default();
    let index = |moved: f64| {
        let start = boxed();
        // The two plates left place the same model.
        let built = assembly(&sources, moved, 2);
        let mesh = cache.mesh(&SharedModel(built, true));
        let index = mesh.pick_index();
        let shown = index.triangle_count() + index.segment_count();
        (boxed() - start, shown, mesh.bounds())
    };

    let (first, shown, before) = index(0.0);
    let (moved, _, after) = index(-30.0);

    assert!(0 < first && first < shown, "both plates share boxes");
    assert_eq!(moved, 0);
    assert_ne!(before, after);
}

#[test]
fn a_model_whose_settled_flag_changes_keeps_its_boxes() {
    let cache = MeshCache::default();
    let built = Arc::clone(&assembly(&sources(), 0.0, 2).occurrences[0].source);
    let settled = cache.mesh(&SharedModel(Arc::clone(&built), true));
    assert!(settled.pick_index().triangle_count() > 0);
    let start = boxed();
    let standing_in = cache.mesh(&SharedModel(built, false));
    assert_ne!(standing_in.model, settled.model);
    assert!(std::ptr::eq(standing_in.pick_index(), settled.pick_index()));
    assert_eq!(boxed(), start);
}

#[test]
fn the_bounds_and_step_faces_of_a_mesh_put_nothing_in_boxes() {
    let built = assembly(&sources(), 0.0, 2);
    let read = MeshCache::default().mesh(&SharedModel(sent(&built), true));
    let start = boxed();
    assert!(read.bounds().is_some());
    assert!(!read.step_faces().is_empty());
    assert_eq!(boxed(), start);
    let _ = read.pick_index();
    assert!(boxed() > start);
}

/// Every triangle and segment of `mesh` lies in each box its pick index opens for it.
fn assert_boxed(mesh: &RichMesh) {
    let index = mesh.pick_index();
    let inside = |(min, max): (glam::Vec3, glam::Vec3), points: &[glam::Vec3]| {
        points
            .iter()
            .all(|p| p.cmpge(min).all() && p.cmple(max).all())
    };
    // The last box opened before an item is handed out is the one holding it.
    let last = Cell::new((glam::Vec3::ZERO, glam::Vec3::ZERO));
    let open = |min, max| {
        last.set((min, max));
        Some(0.0)
    };

    let mut triangles = Vec::new();
    index.visit_triangles(open, |face, first| {
        let corners: Vec<_> = mesh.mesh.indices[first..first + 3]
            .iter()
            .map(|i| mesh.mesh.vertices[*i as usize])
            .collect();
        assert!(inside(last.get(), &corners));
        triangles.push((face, first));
        ControlFlow::Continue(())
    });
    triangles.sort_unstable();
    let all = mesh.faces.iter().enumerate().flat_map(|(face, span)| {
        (span.start..span.start + span.count)
            .step_by(3)
            .map(move |first| (face, first))
    });
    assert_eq!(triangles, all.collect::<Vec<_>>());

    let mut segments = Vec::new();
    index.visit_segments(open, |edge, first| {
        assert!(inside(
            last.get(),
            &mesh.edges[edge].polyline[first..first + 2]
        ));
        segments.push((edge, first));
        ControlFlow::Continue(())
    });
    segments.sort_unstable();
    let all =
        mesh.edges.iter().enumerate().flat_map(|(edge, shape)| {
            (0..shape.polyline.len() - 1).map(move |first| (edge, first))
        });
    assert_eq!(segments, all.collect::<Vec<_>>());
}

#[test]
fn the_boxes_of_turned_instances_hold_their_triangles_and_edges() {
    let built = assembly(&sources(), 0.0, HIDDEN);
    assert_boxed(&rich_mesh(&built));
    assert_boxed(&rich_mesh(&built.occurrences[0].source));
    assert_boxed(&MeshCache::default().mesh(&SharedModel(sent(&built), true)));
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

    let names = |own: &TopoName, others: &NamesAround| {
        outlines(own) + others.iter().map(|name| outlines(&name)).sum::<usize>()
    };
    let held: usize = mesh
        .faces
        .iter()
        .map(|f| names(&f.name, &f.adjacency) + f.edges.iter().map(|e| outlines(&e)).sum::<usize>())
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
        // Without its sources it counts every face and edge it holds.
        let mut counted = mesh.clone();
        for part in counted.pieces.iter_mut().flat_map(|piece| &mut piece.parts) {
            part.mesh = None;
        }
        assert_eq!(size, counted.size());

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

#[test]
fn the_source_meshes_kept_meshes_place_count_once() {
    let sources = sources();
    let models: Vec<SharedModel> = (0..3)
        .map(|i| SharedModel(assembly(&sources, f64::from(i), HIDDEN), true))
        .collect();
    let other = SharedModel(Arc::new(two_blocks().build()), true);
    let mesh = rich_mesh(&models[0].0);
    let placed: HashMap<Uuid, usize> = (mesh.pieces.iter())
        .flat_map(|piece| &piece.parts)
        .map(|part| part.mesh.as_ref().unwrap())
        .map(|source| (source.id(), source.size()))
        .collect();
    assert_eq!(placed.len(), 3, "the plate, its body and the post");
    let bytes = 3 * mesh.size() + placed.values().sum::<usize>();

    for (bytes, stays) in [(bytes, true), (bytes - 1, false)] {
        let cache = MeshCache::keeping(bytes);
        let ids: Vec<Uuid> = models.iter().map(|m| cache.mesh(m).mesh.id).collect();
        let _ = cache.mesh(&other);
        assert_eq!(cache.mesh(&models[0]).mesh.id == ids[0], stays);
    }
}

#[test]
fn a_source_mesh_no_mesh_places_is_kept_up_to_a_size() {
    let sources = sources();
    let [plate, post] = [0, 1].map(|part: usize| &sources.0[part].1);
    let other = SharedModel(Arc::new(two_blocks().build()), true);
    let size = MeshCache::default().source(post).size();
    for (bytes, stay) in [
        (usize::MAX, [true; 2]),
        (size, [false, true]),
        (0, [false; 2]),
    ] {
        let cache = MeshCache::keeping(bytes);
        let ids = [plate, post].map(|part| cache.source(part).id());
        let _ = cache.mesh(&other);
        let again = [plate, post].map(|part| cache.source(part).id());
        assert_eq!([again[0] == ids[0], again[1] == ids[1]], stay);
    }
}

#[test]
fn moves_inside_a_placed_assembly_read_no_part_again_whatever_the_size() {
    let sources = sources();
    let plate = &sources.0[0].1;
    let cache = MeshCache::keeping(0);
    let read = cache.source(plate).id();
    for moved in 0..3 {
        let inner = assembly(&sources, f64::from(moved), HIDDEN);
        let _ = cache.mesh(&SharedModel(outer(&inner, &sources.0[1], 0.0), true));
    }
    assert_eq!(cache.source(plate).id(), read);

    let _ = cache.mesh(&SharedModel(Arc::new(two_blocks().build()), true));
    assert_ne!(cache.source(plate).id(), read, "no mesh needs it any more");
}

#[test]
fn dropping_placed_meshes_spares_those_shown_and_those_of_parts() {
    let sources = sources();
    let cache = MeshCache::default();
    let [shown, hidden] =
        [0.0, 3.0].map(|moved| SharedModel(assembly(&sources, moved, HIDDEN), true));
    let part = SharedModel(plate(1.0), true);
    let drawn = cache.mesh(&shown);
    let let_go = Arc::downgrade(&cache.mesh(&hidden));
    let of_part = cache.mesh(&part).mesh.id;

    assert!(cache.drop_placed());

    assert!(let_go.upgrade().is_none());
    assert!(Arc::ptr_eq(&drawn, &cache.mesh(&shown)));
    assert_eq!(of_part, cache.mesh(&part).mesh.id);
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
    assert_eq!(a.thread_lines, b.thread_lines);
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
fn a_copied_thread_points_at_its_face_in_the_new_mesh() {
    let sources = Table(vec![(data_id(), plate(2.0)), (data_id(), threaded_post())]);
    let cache = MeshCache::default();
    let mesh = |built: Arc<BuiltModel>| cache.mesh(&SharedModel(built, true));
    let before = mesh(assembly(&sources, 0.0, HIDDEN));
    let built = assembly(&sources, 0.0, 1);

    let after = mesh(Arc::clone(&built));

    assert_eq!(copied(&before, &after), [true, true, false]);
    let post = &after.pieces[1].parts[0].faces;
    let mut threads = after.faces.iter().filter_map(|face| face.thread).peekable();
    assert!(threads.peek().is_some() && threads.all(|of| post.contains(&of.stands)));
    assert_equal(&after, &rich_mesh(&built));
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

/// An assembly placing `inner` twice, turned, and the post between them, shifted by `moved`.
fn outer(inner: &Arc<BuiltModel>, post: &(DataId, Arc<BuiltModel>), moved: f64) -> Arc<BuiltModel> {
    let sources = Table(vec![(data_id(), Arc::clone(inner)), post.clone()]);
    let mut outer = Assembly::default();
    for (id, source, x) in [(1, 0, 0.0), (2, 1, 90.0 + moved), (3, 0, 200.0)] {
        outer.apply(AssemblyTransaction::AddInstance(Instance {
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
            origin: None,
            flexible: None,
        }));
    }
    Arc::clone(&outer.build(None, &sources).model)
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
                origin: None,
                flexible: None,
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

#[test]
fn a_nested_assembly_shows_what_meshing_its_placed_shape_shows() {
    let sources = sources();
    let inner = assembly(&sources, 1.0, HIDDEN);
    let built = outer(&inner, &sources.0[1], 0.0);
    let compound = BuiltModel {
        occurrences: Vec::new(),
        ..(*built).clone()
    };

    let placed = rich_mesh(&built);

    assert_same(&placed, &rich_mesh(&compound));
    // The hidden plate of the first inner assembly keeps id 3.
    let runs = [
        BTreeSet::from([0, 1, 2]),
        BTreeSet::from([4]),
        BTreeSet::from([5, 6, 7]),
    ];
    assert_eq!(piece_bodies(&placed), runs);
}

#[test]
fn an_assembly_two_levels_down_shows_its_parts_and_counts_its_hidden_ones() {
    let sources = sources();
    let post = &sources.0[1];
    let middle = outer(&assembly(&sources, 1.0, HIDDEN), post, 0.0);
    let built = outer(&middle, post, 0.0);
    let compound = BuiltModel {
        occurrences: Vec::new(),
        ..(*built).clone()
    };

    let placed = rich_mesh(&built);

    assert_same(&placed, &rich_mesh(&compound));
    // Each middle assembly has nine bodies, the hidden plates being 3 and 8.
    let runs = [
        BTreeSet::from([0, 1, 2, 4, 5, 6, 7]),
        BTreeSet::from([9]),
        BTreeSet::from([10, 11, 12, 14, 15, 16, 17]),
    ];
    assert_eq!(piece_bodies(&placed), runs);
}

#[test]
fn a_mesh_places_the_source_meshes_read_before() {
    let sources = sources();
    let cache = MeshCache::default();
    let [plate, post] = [&sources.0[0].1, &sources.0[1].1].map(|part| cache.source(part));

    let mesh = cache.mesh(&SharedModel(assembly(&sources, 0.0, HIDDEN), true));

    let placed = |piece: usize| mesh.pieces[piece].parts[0].mesh.as_ref().unwrap();
    assert!(Arc::ptr_eq(placed(0), &plate));
    assert!(Arc::ptr_eq(placed(2), &post));
}

/// `built` meshed in a worker and read back on the page.
fn sent(built: &Arc<BuiltModel>) -> Arc<BuiltModel> {
    mesh_with(built);
    let mut writer = Writer::new();
    let index = writer.model(built);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.message(&index).unwrap()).unwrap();
    Arc::clone(reader.model(index).unwrap())
}

#[test]
fn an_assembly_sent_from_a_worker_copies_the_unmoved_instances_the_page_shows() {
    let sources = sources();
    let page = MeshCache::default();
    let (mut worker, mut read) = (Crossed::default(), Crossed::default());
    let mut shown = None;
    let mut show = |built: &Arc<BuiltModel>| {
        mesh_with(built);
        let held = read.held(&shown);
        let mut writer = Writer::beside(std::mem::take(&mut worker), held.ids());
        let index = writer.model(built);
        let message = writer.message(&index).unwrap();
        worker = writer.into_crossed();
        let mut reader = Reader::default();
        let index: ModelIndex = reader.take(&message, &mut read).unwrap();
        let model = Arc::clone(reader.model(index).unwrap());
        shown = Some(Arc::clone(&model));
        page.mesh(&SharedModel(model, true))
    };
    let before = show(&assembly(&sources, 0.0, HIDDEN));
    let built = assembly(&sources, 3.0, HIDDEN);

    let after = show(&built);

    assert_eq!(copied(&before, &after), [true, true, false]);
    assert_equal(&after, &rich_mesh(&built));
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

/// `name` of a part as the `instances` leading to it name it, the outermost first.
fn placed(name: &TopoName, instances: &[Uuid]) -> TopoName {
    instances
        .iter()
        .rev()
        .fold(name.clone(), |name, instance| TopoName {
            step: *instance,
            kind: name.kind,
            tag: NameTag::Inserted,
            parents: vec![name],
        })
}

#[test]
fn the_names_around_a_placed_face_are_those_of_its_part_as_the_instances_name_them() {
    let sources = sources();
    let inner = assembly(&sources, 1.0, HIDDEN);
    let nested = Table(vec![sources.0[0].clone(), (data_id(), inner)]);
    let mesh = rich_mesh(&assembly(&nested, 0.0, HIDDEN));
    let parts: Vec<_> = sources.0.iter().map(|(_, part)| rich_mesh(part)).collect();
    let mut deepest = 0;
    for face in &mesh.faces {
        let instances: Vec<_> = face.name.instances().collect();
        deepest = deepest.max(instances.len());
        let shown = instances
            .iter()
            .fold(&face.name, |name, _| &name.parents[0]);
        // Both parts are made by steps of the same ids, so either can have a face of that name.
        let own = parts.iter().flat_map(|part| &part.faces);
        let mut own = own.filter(|of| of.name == *shown);
        let as_placed = |names: &NamesAround| -> Vec<_> {
            names.iter().map(|name| placed(&name, &instances)).collect()
        };
        assert!(own.any(|of| {
            face.adjacency.to_vec() == as_placed(&of.adjacency)
                && face.edges.to_vec() == as_placed(&of.edges)
        }));
        for names in [&face.adjacency, &face.edges] {
            assert!(!names.is_empty());
            for name in names.iter() {
                assert!(names.contains(&name));
                assert!(!names.contains(&name.parents[0]), "the part's own name");
            }
            let read: NamesAround =
                serde_json::from_str(&serde_json::to_string(names).unwrap()).unwrap();
            assert_eq!((&read, names.to_vec()), (names, read.to_vec()));
            assert_eq!(read.len(), names.len());
        }
    }
    assert_eq!(deepest, 2);
    // The same part placed twice has the same names around it but for the instance.
    let others = |face: &model_mesh::rich_mesh::PickableFace| {
        let mut around = mesh.faces.iter().filter(|f| f.name != face.name);
        !around.any(|f| f.edges == face.edges)
    };
    assert!(mesh.faces.iter().all(others));
}
