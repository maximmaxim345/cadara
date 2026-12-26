//! Strokes move toward the camera to win over the faces they lie on. However large that move is
//! in the scene, the near plane cuts none of them off, and what lies in front still hides them.
#![cfg(not(target_arch = "wasm32"))]

mod common;

#[path = "../../model-cache/tests/common/mod.rs"]
mod project_fixture;

#[path = "../../scene/tests/common/mod.rs"]
mod part_fixture;

use std::any::Any;
use std::sync::Arc;

use common::gpu::{Gpu, Target};
use glam::Vec3;
use iced::{wgpu, Rectangle, Size};
use image::{Rgba, RgbaImage};
use model_mesh::rich_mesh::RichMesh;
use modeling_module::operation::sketch::{
    Plane, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::session_data::SessionChange;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::{
    camera::{Camera, StandardView},
    overlays::OverlayContent,
    scene_nodes::SceneGeometryNode,
    sketch_overlay::SketchDrawData,
    state::ModelingViewportState,
    ModelingViewportPlugin, RenderPrimitive, SharedCache,
};
use scene::{Clip, Projection, Scene};
use uuid::Uuid;
use viewport::{DynamicViewportPlugin, Viewport};

/// The backends the modeling view draws with, Vulkan, Metal or Direct3D and the one of browsers.
fn renderers() -> impl Iterator<Item = Gpu> {
    [wgpu::Backends::PRIMARY, wgpu::Backends::GL]
        .into_iter()
        .filter_map(Gpu::rasterizer_for)
}

fn primitive(
    state: ModelingViewportState,
    mesh: &Arc<RichMesh>,
    sketch: &Arc<SketchDrawData>,
) -> RenderPrimitive {
    let geometry = SceneGeometryNode {}.run(mesh).0;
    RenderPrimitive {
        scene: Scene {
            materials: vec![None; geometry.body_count() as usize].into(),
            geometry,
            view: state.view.camera.view(),
            clip: Clip::default(),
            backdrop: None,
            light: glam::DQuat::IDENTITY,
        },
        appearance: state.view.appearance.clone(),
        overlays: OverlayContent {
            state,
            mesh: Arc::clone(mesh),
            before_draft: None,
            sketch: Arc::clone(sketch),
            images: Default::default(),
            others: Default::default(),
        },
    }
}

fn no_model() -> Arc<RichMesh> {
    let empty = modeling_module::persistent_data::PersistentData::default().build();
    part_fixture::shown(&Arc::new(empty))
}

/// What the viewport draws of a sketch on XY being edited that holds the line from `a` to `b`.
fn edited_line(a: Point2D, b: Point2D) -> Arc<SketchDrawData> {
    let id = Uuid::from_u128;
    let point = |pos| SketchPoint { pos, fixed: false };
    let mut project = project_fixture::Fixture::new();
    let part = project.document::<ModelingModule>().1;
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(id(1), point(a)), (id(2), point(b))],
        entities: vec![(
            id(3),
            SketchEntity::Line {
                start: id(1),
                end: id(2),
            },
        )],
        ..Sketch::default()
    };
    project.step(part, 10, ModelingOperation::Sketch(sketch));
    project.session::<ModelingModule>(part, SessionChange::EnterSketch(id(10)));
    let mut viewport = Viewport::new(project.view());
    let plugin = ModelingViewportPlugin {
        data_uuid: part,
        cache: SharedCache(Arc::new(model_cache::ModelCache::new(modules::kinds()))),
        embedding: workspace::Embedding::default(),
    };
    viewport
        .pipeline
        .add_dynamic_plugin(DynamicViewportPlugin::new(plugin.into()).unwrap())
        .unwrap();
    let frame = viewport.compute_primitive().unwrap();
    let frame: &dyn Any = &*frame;
    let frame: &RenderPrimitive = frame.downcast_ref().expect("the modeling plugin draws");
    assert!(frame.overlays.sketch.sketch.is_some(), "the sketch is open");
    Arc::clone(&frame.overlays.sketch)
}

/// What the viewport draws of a finished sketch holding the line from `a` to `b`.
fn finished_line(a: Vec3, b: Vec3) -> Arc<SketchDrawData> {
    Arc::new(SketchDrawData {
        idle_curves: vec![vec![a, b]],
        ..SketchDrawData::default()
    })
}

/// Spots looked at along a line.
const SPOTS: usize = 19;

/// The pixels of `image` along the line from `a` to `b` in the scene, away from its ends.
fn along(image: &RgbaImage, drawn: &RenderPrimitive, a: Vec3, b: Vec3) -> [Rgba<u8>; SPOTS] {
    let size = glam::UVec2::new(image.width(), image.height());
    let on_image = |at| {
        let shown = drawn.scene.view.on_image(at, size);
        shown.expect("the line lies in view").pixel
    };
    let (a, b) = (on_image(a), on_image(b));
    assert!(a.distance(b) > 40.0, "a line of {a} to {b} shows little");
    std::array::from_fn(|i| {
        let at = a.lerp(b, (i + 1) as f32 / (SPOTS + 1) as f32);
        *image.get_pixel(at.x as u32, at.y as u32)
    })
}

/// How many of `spots` look different than without the stroke.
fn stroked(spots: [Rgba<u8>; SPOTS], without: [Rgba<u8>; SPOTS]) -> usize {
    spots.iter().zip(without).filter(|(p, w)| **p != *w).count()
}

/// What shows of a sketch being edited beside its strokes.
const NOTHING: [Rgba<u8>; SPOTS] = [Rgba([0; 4]); SPOTS];

/// The camera a sketch on XY starts with while the design is empty, in a window of `size` whose
/// panels leave `free` logical pixels of its height to the sketch.
fn new_sketch(size: Size, free: f32) -> ModelingViewportState {
    let mut state = ModelingViewportState::default();
    state.inbox.view_size = size;
    state.inbox.free_frame = Some(Rectangle {
        x: 0.0,
        y: 0.2,
        width: 0.7,
        height: free / size.height,
    });
    state.align_to_sketch(&ResolvedFrame::world(Plane::XY));
    state
}

#[test]
fn a_line_drawn_in_a_new_sketch_shows() {
    // The free height below the header and above the suggestion bar of the app at each size.
    let phones = [(667.0, 375.0, 45.0), (800.0, 360.0, 30.0)];
    let desktop = (1440.0, 900.0, 700.0);
    for mut gpu in renderers() {
        for (width, height, free) in phones.into_iter().chain([desktop]) {
            for zoomed_out in [false, true] {
                let mut state = new_sketch(Size::new(width, height), free);
                if zoomed_out {
                    let camera = &mut state.view.camera;
                    camera.zoom_at(1.0e9, camera.target);
                    camera.clip_to(None);
                }
                let shown = state.view.camera.view_height();
                let (a, b) = (0.05 * shown, 0.25 * shown);
                let sketch = edited_line(
                    Point2D::new(a.into(), 0.0),
                    Point2D::new(b.into(), a.into()),
                );
                let drawn = primitive(state, &no_model(), &sketch);
                for scale in [1.0, 2.0] {
                    gpu.target = Target::window(width, height, scale);
                    gpu.prepare(&drawn);
                    let image = gpu.pixels(&drawn);
                    let line = (Vec3::new(a, 0.0, 0.0), Vec3::new(b, a, 0.0));
                    assert_eq!(
                        stroked(along(&image, &drawn, line.0, line.1), NOTHING),
                        SPOTS,
                        "spots on a line in {width} x {height} at {scale}x showing {shown} mm"
                    );
                }
            }
        }
    }
}

/// A plate of 600 x 400 x 20 mm.
fn plate() -> Arc<RichMesh> {
    let id = |i: u128| Uuid::from_u128(100 + i);
    let sides: Vec<_> = (0..4)
        .map(|i| SketchEntity::Line {
            start: id(i),
            end: id((i + 1) % 4),
        })
        .collect();
    let corners = [(0.0, 0.0), (600.0, 0.0), (600.0, 400.0), (0.0, 400.0)];
    part_fixture::shown(&Arc::new(
        part_fixture::steps(&corners, &sides, 20.0).build(),
    ))
}

const PLATE_TOP: f32 = 20.0;

/// Cameras straight above the plate that see it 300 pixels wide in a window 360 high, the top
/// of the plate just behind their near plane.
fn close_to_the_near_plane() -> [Camera; 2] {
    let height = 720.0;
    let (yaw, pitch) = StandardView::Top.yaw_pitch();
    let fov = 0.6_f32;
    [
        (Projection::Orthographic { height }, 1.0),
        (
            Projection::Perspective { fov },
            height / 2.0 / (fov / 2.0).tan(),
        ),
    ]
    .map(|(projection, above)| {
        let target = Vec3::new(300.0, 200.0, PLATE_TOP);
        Camera {
            pos: target + Vec3::Z * above,
            target,
            yaw,
            pitch,
            projection,
            near: above * 0.9999,
            far: above + 1000.0,
            ..Camera::default()
        }
    })
}

fn over_the_plate(
    gpu: &mut Gpu,
    camera: &Camera,
    sketch: &Arc<SketchDrawData>,
) -> (RgbaImage, RenderPrimitive) {
    let mut state = ModelingViewportState::default();
    state.view.camera = camera.clone();
    let drawn = primitive(state, &plate(), sketch);
    gpu.prepare(&drawn);
    (gpu.pixels(&drawn), drawn)
}

#[test]
fn strokes_just_behind_the_near_plane_lie_on_the_faces_they_belong_to() {
    let lying = |z| (Vec3::new(100.0, 100.0, z), Vec3::new(400.0, 300.0, z));
    for mut gpu in renderers() {
        for scale in [1.0, 2.0] {
            gpu.target = Target::window(720.0, 360.0, scale);
            for camera in close_to_the_near_plane() {
                let seen = format!("{:?} at {scale}x", camera.projection);
                let (bare, plain) = over_the_plate(&mut gpu, &camera, &Arc::default());
                let (a, b) = lying(PLATE_TOP);
                let face = along(&bare, &plain, a, b);
                assert_eq!(face, [face[0]; SPOTS], "the plate shows in {seen}");
                assert_eq!(face[0][3], 255, "the plate shows in {seen}");

                // The inner half of an edge of the plate.
                let (from, to) = (
                    Vec3::new(0.0, 399.0, PLATE_TOP),
                    Vec3::new(600.0, 399.0, PLATE_TOP),
                );
                assert_eq!(
                    stroked(along(&bare, &plain, from, to), face),
                    SPOTS,
                    "spots on the plate's edge in {seen}"
                );

                let (image, drawn) = over_the_plate(&mut gpu, &camera, &finished_line(a, b));
                assert_eq!(
                    stroked(along(&image, &drawn, a, b), face),
                    SPOTS,
                    "spots on the sketch on the plate's top in {seen}"
                );

                // Three pixels are 6 mm here, the sketch lies 20 mm below the top.
                let (a, b) = lying(0.0);
                let (image, _) = over_the_plate(&mut gpu, &camera, &finished_line(a, b));
                assert!(
                    image == bare,
                    "the plate hides the sketch below it in {seen}"
                );
            }
        }
    }
}

#[test]
fn a_finished_sketch_shows_however_far_the_view_zooms_out() {
    for mut gpu in renderers() {
        for orthographic in [false, true] {
            let mut camera = Camera::default();
            camera.set_orthographic(orthographic);
            camera.zoom_at(1.0e4, camera.target);
            camera.clip_to(None);
            let shown = camera.view_height();
            let (a, b) = (Vec3::ZERO, Vec3::new(0.3, 0.1, 0.0) * shown);
            let mut state = ModelingViewportState::default();
            state.view.camera = camera;
            let without = primitive(state.clone(), &no_model(), &Arc::default());
            let drawn = primitive(state, &no_model(), &finished_line(a, b));
            for scale in [1.0, 2.0] {
                gpu.target = Target::window(1440.0, 900.0, scale);
                gpu.prepare(&without);
                let without = along(&gpu.pixels(&without), &drawn, a, b);
                gpu.prepare(&drawn);
                let image = gpu.pixels(&drawn);
                assert_eq!(
                    stroked(along(&image, &drawn, a, b), without),
                    SPOTS,
                    "spots on a line showing {shown} mm at {scale}x, orthographic {orthographic}"
                );
            }
        }
    }
}
