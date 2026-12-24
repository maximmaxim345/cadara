//! Picks look only at what lies near the cursor and still give what looking at every edge and
//! triangle gives: the face, the edges near it and their order, to the last bit.

mod whole_mesh;

use cadara_lib::example::PROJECT_LOG;
use glam::Vec3;
use iced::{Point, Rectangle};
use model_cache::ModelCache;
use model_mesh::rich_mesh::{rich_mesh, RichMesh};
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::picking::{
    face_hit, near_edges, pick_within, screen_ray, work, EDGE_PICK_RADIUS, TOUCH_EDGE_PICK_RADIUS,
};
use scene::clip::{Clip, ClipPlane};
use std::sync::Arc;
use storage::files::deserialize_project;

/// The mesh of the document `name` of a project's log.
fn mesh_of(log: &[u8], name: &str) -> RichMesh {
    let reg = modules::registry();
    let project = deserialize_project(log, &reg).expect("the project loads");
    let view = Arc::new(project.create_view(&reg).expect("the project replays"));
    let data = view
        .documents()
        .find(|document| document.name() == name)
        .expect("the project holds the document")
        .primary();
    let shown = ModelCache::new(modules::kinds())
        .shown(&view, data)
        .expect("the document builds");
    rich_mesh(shown.model())
}

const WIDE: Rectangle = Rectangle {
    x: 0.0,
    y: 0.0,
    width: 1440.0,
    height: 900.0,
};
const NARROW: Rectangle = Rectangle {
    x: 12.0,
    y: 40.0,
    width: 390.0,
    height: 700.0,
};

/// A camera looking along `yaw` and `pitch` at the box, which fills the view at `zoom` 1.
fn camera(
    (min, max): (Vec3, Vec3),
    (yaw, pitch): (f32, f32),
    zoom: f32,
    orthographic: bool,
    bounds: Rectangle,
) -> Camera {
    let mut camera = Camera {
        yaw,
        pitch,
        ..Camera::default()
    };
    camera.set_aspect(bounds.width, bounds.height);
    camera.set_orthographic(orthographic);
    camera.fit(
        min,
        max,
        Rectangle::new(Point::ORIGIN, iced::Size::new(1.0, 1.0)),
    );
    let corner = camera
        .focal_point(camera.pos, camera.front())
        .lerp(max, 0.3);
    camera.zoom_at(1.0 / zoom, corner);
    camera.clip_to(Some((min, max)));
    camera
}

fn views(size: (Vec3, Vec3)) -> Vec<(String, Camera, Rectangle)> {
    use std::f32::consts::FRAC_PI_2;
    let mut views = Vec::new();
    for (label, angles) in [
        ("tilted", (-0.9, -0.55)),
        ("top", (-FRAC_PI_2, -FRAC_PI_2)),
        ("front", (FRAC_PI_2, 0.0)),
        ("grazing", (2.1, 0.012)),
    ] {
        for orthographic in [false, true] {
            for zoom in [1.0, 14.0] {
                for (shape, bounds) in [("wide", WIDE), ("narrow", NARROW)] {
                    views.push((
                        format!("{label} orthographic={orthographic} zoom={zoom} {shape}"),
                        camera(size, angles, zoom, orthographic, bounds),
                        bounds,
                    ));
                }
            }
        }
    }
    views
}

/// No cut, a cut through the middle, and two cuts crossing off the middle.
fn clips((min, max): (Vec3, Vec3)) -> [(&'static str, Clip); 3] {
    let plane = |normal: Vec3, share: f32| ClipPlane {
        normal,
        distance: normal.dot(min.lerp(max, share)),
    };
    let tilted = Vec3::new(0.6, 0.0, 0.8);
    [
        ("whole", Clip::default()),
        ("cut", Clip::of([plane(Vec3::Y, 0.5)])),
        (
            "cut twice",
            Clip::of([plane(tilted, 0.7), plane(Vec3::NEG_X, 0.3)]),
        ),
    ]
}

/// Of how many positions along each side to compare each one in every view and cut, from
/// `CADARA_PICK_GRID`. Without it each view and cut compares one position of a 3 by 3 grid.
fn density() -> Option<u16> {
    let grid = std::env::var("CADARA_PICK_GRID").ok()?;
    Some(3 * grid.parse::<u16>().expect("CADARA_PICK_GRID is a count"))
}

/// Compares the picks of `mesh` in every view and cut.
fn compare(name: &str, mesh: &RichMesh) {
    let size = mesh.bounds().expect("the model has a body");
    let density = density();
    let side = density.unwrap_or(3);
    let (mut faces, mut edges, mut positions) = (0, 0, 0);
    for (v, (view, camera, bounds)) in views(size).into_iter().enumerate() {
        let whole = whole_mesh::View::new(mesh, &camera, bounds);
        for (c, (cut, clip)) in clips(size).into_iter().enumerate() {
            let grid = (0..side).flat_map(|column| (0..side).map(move |row| (column, row)));
            // 7 and 5 share no factor with the 9 positions, so views and cuts go through them all.
            let chosen = density.is_none().then_some((7 * v + 5 * c) % 9);
            for (_, (column, row)) in grid
                .enumerate()
                .filter(|(at, _)| chosen.is_none_or(|chosen| chosen == *at))
            {
                // Off the pixel grid, as a pointer on a scaled screen.
                let at = Point::new(
                    (f32::from(column) + 0.37).mul_add(bounds.width / f32::from(side), bounds.x),
                    (f32::from(row) + 0.61).mul_add(bounds.height / f32::from(side), bounds.y),
                );
                let place = || format!("{name}, {view}, {cut}, at {at:?}");
                let ray = screen_ray(&camera, at, bounds);
                let radius = if row % 2 == 0 {
                    EDGE_PICK_RADIUS
                } else {
                    TOUCH_EDGE_PICK_RADIUS
                };
                let face = whole_mesh::face_hit(mesh, &ray, clip);
                assert_eq!(face_hit(mesh, &ray, clip), face, "{}", place());
                let near = whole_mesh::near_edges(&whole, at, clip, radius);
                assert_eq!(
                    near_edges(mesh, &camera, at, bounds, clip, radius),
                    near,
                    "{}",
                    place()
                );
                positions += 1;
                faces += usize::from(face.is_some());
                edges += usize::from(!near.is_empty());
                assert_eq!(
                    pick_within(mesh, &camera, at, bounds, clip, radius),
                    whole_mesh::pick_within(&whole, at, clip, radius, face, near),
                    "{}",
                    place()
                );
            }
        }
    }
    println!("{name}: {positions} positions, {faces} on a face, {edges} near an edge");
    assert!(
        faces * 10 > positions && edges * 20 > positions,
        "{name}: too few of {positions} positions meet the model, {faces} faces, {edges} edges"
    );
}

#[test]
fn an_assembly_of_many_parts_picks_as_before_from_little_of_its_mesh() {
    let mesh = mesh_of(PROJECT_LOG, "Riser");
    looks_at_little(&mesh);
    compare("Riser", &mesh);
}

#[test]
fn a_nested_assembly_picks_as_before() {
    compare("Reach", &mesh_of(PROJECT_LOG, "Reach"));
}

#[test]
fn a_part_with_curved_faces_picks_as_before() {
    compare("Reflector", &mesh_of(PROJECT_LOG, "Reflector"));
}

/// A pick on `mesh`, of a large assembly, looks at few of its triangles and segments.
fn looks_at_little(mesh: &RichMesh) {
    let index = mesh.pick_index();
    let size = mesh.bounds().expect("the assembly has parts");
    let (triangles, segments) = (index.triangle_count() as u64, index.segment_count() as u64);
    let camera = camera(size, (-0.9, -0.55), 1.0, false, WIDE);
    let mut most = (0, 0);
    let before = work();
    let positions = 24 * 15;
    for (column, row) in (0..24_u16).flat_map(|c| (0..15_u16).map(move |r| (c, r))) {
        let at = Point::new(f32::from(column) * 60.0, f32::from(row) * 60.0);
        let start = work();
        let _ = pick_within(mesh, &camera, at, WIDE, Clip::default(), EDGE_PICK_RADIUS);
        let end = work();
        most = (
            most.0.max(end.triangles - start.triangles),
            most.1.max(end.segments - start.segments),
        );
    }
    let all = work();
    println!(
        "of {triangles} triangles and {segments} segments a pick looks at {} and {}, at most {most:?}",
        (all.triangles - before.triangles) / positions,
        (all.segments - before.segments) / positions
    );
    assert!((all.triangles - before.triangles) / positions < triangles / 50);
    // Under some positions lie thousands of small edges, most of them hidden.
    assert!(most.0 < triangles / 20);
    assert!((all.segments - before.segments) / positions < segments / 50);
}
