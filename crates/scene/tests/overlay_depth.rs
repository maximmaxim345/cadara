use std::sync::Arc;

use glam::{UVec2, Vec2, Vec3};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use scene::depth::DepthImage;
use scene::{Clip, Geometry, Scene};
use uuid::Uuid;

mod common;
use common::{looking_from, plate, shown};

/// A reference to the edge of `pd` whose centroid lies at `at`.
fn edge_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let c = NameRegistry::fingerprint(e).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the plate has an edge there");
    TopoRef {
        name: built.names.name_of(&edge).expect("named").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&edge),
        adjacency: vec![],
    }
}

/// The plate's top right edge, at x 10 and z 2.
const EDGE: [f64; 3] = [10.0, 3.0, 2.0];

/// A Fillet of `EDGE` open in its dialog with the preview on.
fn filleting(edge: TopoRef) -> SessionData {
    SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(9),
                name: String::new(),
                operation: ModelingOperation::Fillet(Fillet::new(
                    1.0,
                    FilletTarget::Edges(vec![edge]),
                )),
                part_number: None,
                expressions: vec![],
                suppressed: false,
                merged: false,
                joins_touching: true,
                piece_marks: vec![],
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    }
}

fn scene_of(world: &Arc<model_mesh::rich_mesh::RichMesh>) -> Scene {
    let geometry = Geometry::of(world);
    Scene {
        materials: vec![None; geometry.body_count() as usize].into(),
        geometry: Arc::new(geometry),
        clip: Clip::default(),
        view: looking_from(Vec3::new(40.0, -30.0, 30.0)),
        backdrop: None,
        light: glam::DQuat::IDENTITY,
    }
}

#[test]
fn an_edge_preview_shows_the_rounded_body_and_leaves_its_volumes_to_the_overlays() {
    let pd = plate();
    let edge = edge_at(&pd, EDGE);
    let world = shown(&Arc::new(pd.build_session(&filleting(edge))));
    let scene = scene_of(&world);

    let rounded_off = |p: &Vec3| (p.x - 10.0).abs() < 1e-3 && (p.z - 2.0).abs() < 1e-3;
    let [part] = scene.geometry.occurrences() else {
        panic!("a part shows itself once");
    };
    let mesh = &scene.geometry.meshes()[part.mesh];
    assert!(!mesh.positions().is_empty());
    assert!(!mesh.positions().iter().any(rounded_off));
    let removed = &world
        .preview
        .as_ref()
        .expect("the draft previews")
        .removed
        .mesh;
    assert!(removed.vertices.iter().any(rounded_off));
    assert_eq!(
        scene.geometry.world_positions().len(),
        world.mesh.vertices.len()
    );
}

#[test]
fn a_picked_edge_shows_in_front_of_the_visible_depth_and_hides_behind_it() {
    let pd = plate();
    let before = shown(&Arc::new(pd.build()));
    let edge = edge_at(&pd, EDGE);
    let picked = before
        .edges
        .iter()
        .find(|e| e.name == edge.name)
        .expect("the edge picks on the body before the draft");
    let middle = picked.polyline[0].midpoint(picked.polyline[picked.polyline.len() - 1]);
    let scene = scene_of(&shown(&Arc::new(pd.build_session(&filleting(edge)))));
    let size = UVec2::new(200, 100);

    let at = scene
        .view
        .on_image(middle, size)
        .expect("the edge lies in the view");
    let stub =
        |depth: f32| DepthImage::new(size.x, size.y, vec![depth; (size.x * size.y) as usize]);

    assert!(at.pixel.cmpge(Vec2::ZERO).all() && at.pixel.cmplt(size.as_vec2()).all());
    assert!(at.depth > 0.0 && at.depth < 1.0);
    assert!(!stub(1.0).hides(at));
    assert!(!stub(at.depth + 1e-4).hides(at));
    assert!(stub(at.depth).hides(at));
    assert!(stub(at.depth - 1e-4).hides(at));
}

/// The depth of the scene's first surface in each pixel of a `size` target, cast ray by ray.
fn ray_cast(scene: &Scene, size: UVec2) -> DepthImage {
    let to_clip = scene
        .view
        .view_projection_matrix(size.x as f32 / size.y as f32);
    let from_clip = to_clip.inverse();
    let positions = scene.geometry.world_positions();
    let triangles: Vec<[Vec3; 3]> = scene
        .geometry
        .world_indices()
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|i| positions[i as usize]))
        .collect();
    let mut depths = Vec::with_capacity((size.x * size.y) as usize);
    for y in 0..size.y {
        for x in 0..size.x {
            let ndc = Vec2::new(
                (x as f32 + 0.5) / size.x as f32 * 2.0 - 1.0,
                1.0 - (y as f32 + 0.5) / size.y as f32 * 2.0,
            );
            let at = |z: f32| from_clip.project_point3(ndc.extend(z));
            let (origin, far) = (at(0.0), at(1.0));
            let hit = triangles
                .iter()
                .filter_map(|t| hit(origin, far - origin, t))
                .fold(f32::INFINITY, f32::min);
            depths.push(if hit.is_finite() {
                let clip = to_clip * (origin + (far - origin) * hit).extend(1.0);
                clip.z / clip.w
            } else {
                1.0
            });
        }
    }
    DepthImage::new(size.x, size.y, depths)
}

/// Where along `dir` from `origin` the ray meets `triangle`.
fn hit(origin: Vec3, dir: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<f32> {
    let (ab, ac) = (*b - *a, *c - *a);
    let p = dir.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let to = origin - *a;
    let u = to.dot(p) / det;
    let q = to.cross(ab);
    let v = dir.dot(q) / det;
    let t = ac.dot(q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
}

#[test]
fn an_overlay_on_the_visible_surface_shows_and_one_behind_it_hides() {
    let world = shown(&Arc::new(plate().build()));
    let mut scene = scene_of(&world);
    scene.view.near = 10.0;
    scene.view.far = 200.0;
    let size = UVec2::new(256, 128);
    let depth = ray_cast(&scene, size);
    // An overlay draws a millimeter nearer than the surface it lies on, as edges do.
    let overlay = |point: Vec3| {
        let mut at = scene.view.on_image(point, size).expect("in view");
        let nearer = point + (scene.view.eye - point).normalize();
        at.depth = scene.view.on_image(nearer, size).expect("in view").depth;
        at
    };
    let top = overlay(Vec3::new(6.0, 1.5, 2.0));
    let bottom = overlay(Vec3::new(5.0, 4.5, 0.0));

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let surface = |at: &scene::depth::OnImage| depth.at(at.pixel.x as u32, at.pixel.y as u32);
    assert!(surface(&top) < 1.0 && surface(&bottom) < 1.0);
    assert!(!depth.hides(top));
    assert!(depth.hides(bottom));
    let far_corner = scene
        .view
        .on_image(Vec3::new(0.0, 6.0, 2.0), size)
        .expect("in view");
    assert!(far_corner.pixel.y < top.pixel.y);
}

#[test]
fn a_point_beside_the_image_is_hidden_only_by_the_empty_depth_outside_it() {
    let mut depths = vec![1.0; 4 * 2];
    depths[0] = 0.1;
    let image = DepthImage::new(4, 2, depths);
    let beside = |pixel: Vec2, depth: f32| scene::depth::OnImage { pixel, depth };

    assert!(!image.hides(beside(Vec2::new(-5.0, 0.5), 0.5)));
    assert!(!image.hides(beside(Vec2::new(0.5, -3.0), 0.5)));
    assert!(image.hides(beside(Vec2::new(0.5, 0.5), 0.5)));
}

#[test]
fn a_point_lands_where_the_projection_and_the_lens_shift_put_it() {
    let mut view = looking_from(Vec3::new(0.0, -50.0, 0.0));
    let size = UVec2::new(200, 100);
    let centered = view.on_image(Vec3::ZERO, size).expect("in view");
    let above = view
        .on_image(Vec3::new(0.0, 0.0, 5.0), size)
        .expect("in view");
    let right = view
        .on_image(Vec3::new(5.0, 0.0, 0.0), size)
        .expect("in view");
    view.lens_shift = Vec2::new(0.5, 0.0);
    let shifted = view.on_image(Vec3::ZERO, size).expect("in view");

    assert!(centered.pixel.distance(Vec2::new(100.0, 50.0)) < 1e-3);
    assert!(above.pixel.y < 50.0 && (above.pixel.x - 100.0).abs() < 1e-3);
    assert!(right.pixel.x > 100.0 && (right.pixel.y - 50.0).abs() < 1e-3);
    assert!(shifted.pixel.distance(Vec2::new(150.0, 50.0)) < 1e-3);
    let near = view.on_image(Vec3::new(0.0, -50.0 + view.near, 0.0), size);
    assert!(near.is_some_and(|at| at.depth.abs() < 1e-4));
    assert!(view.on_image(Vec3::new(0.0, -60.0, 0.0), size).is_none());
}
