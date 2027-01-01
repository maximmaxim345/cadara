//! The same primitive, passes and progress indicator the viewport uses, without a window.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec3;
use iced::{wgpu, widget::shader, Rectangle, Size};
use image::{GenericImageView, RgbaImage};
use model_mesh::mesh_cache::SharedModel;
use model_mesh::rich_mesh::RichMesh;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_workspace::viewport::{
    appearance::{Finish, RenderStatus},
    camera::{Camera, StandardView},
    overlays::OverlayContent,
    reference_images::{image_decoding, ImageFile, ImageQuad},
    scene_nodes::SceneGeometryNode,
    state::ModelingViewportState,
    RenderPrimitive,
};
use module::DataSection;
use project::{Attachment, AttachmentId, ChangeBuilder, Project};
use scene::{Clip, ClipPlane, Geometry, Projection, Scene};
use uuid::Uuid;

#[path = "../../scene/tests/common/mod.rs"]
mod fixture;

#[path = "common/claimed_png.rs"]
mod claimed_png;
mod common;

use common::gpu::{Gpu, PLATE};

const TARGET: Size<u32> = PLATE.size;
const VIEW: Rectangle<u32> = PLATE.view;

fn top_view(mesh: Arc<RichMesh>, eye_height: f32) -> RenderPrimitive {
    let geometry = SceneGeometryNode {}.run(&mesh).0;
    let mut state = ModelingViewportState::default();
    let (yaw, pitch) = StandardView::Top.yaw_pitch();
    state.view.camera = Camera {
        pos: Vec3::new(8.0, 3.0, eye_height),
        target: Vec3::new(8.0, 3.0, 0.0),
        yaw,
        pitch,
        projection: Projection::Orthographic { height: 12.0 },
        ..Camera::default()
    };
    state.inbox.small_view_cube = true;
    state.view.appearance.ray_traced = true;
    state.view.appearance.studio = false;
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
            mesh,
            before_draft: None,
            sketch: Default::default(),
            images: Default::default(),
            others: Default::default(),
        },
    }
}

// Sum a 2 mm patch so lighting checks tolerate variation in individual path samples.
fn patch_rgb(image: &RgbaImage, x: u32) -> [u32; 3] {
    let mut rgb = [0; 3];
    for (_, _, pixel) in image.view(x, 68, 24, 24).pixels() {
        assert_eq!(pixel[3], 255);
        for (sum, channel) in rgb.iter_mut().zip(pixel.0) {
            *sum += u32::from(channel);
        }
    }
    rgb
}

fn check_hover(gpu: &mut Gpu, part: &mut RenderPrimitive, settled: RenderStatus) {
    let image = gpu.pixels(part);
    let mesh = &part.overlays.mesh;
    let face_at = |z: f32| {
        mesh.faces
            .iter()
            .find(|face| {
                mesh.mesh.indices[face.start..face.start + face.count]
                    .iter()
                    .all(|&i| (mesh.mesh.vertices[i as usize].z - z).abs() < 1e-5)
            })
            .unwrap()
            .name
            .clone()
    };
    part.overlays.state.view.hovered = Some(face_at(0.0));
    assert_eq!(gpu.prepare(part), settled);
    assert!(gpu.pixels(part) == image, "the back face is hidden");
    part.overlays.state.view.hovered = Some(face_at(2.0));
    assert_eq!(gpu.prepare(part), settled);
    let hovered = gpu.pixels(part);
    // At 12 pixels per mm the 10 by 6 plate covers these pixels, away from the view cube.
    for y in 40..120 {
        for x in 60..188 {
            let pixel = image.get_pixel(x, y);
            let covered = (64..184).contains(&x) && (44..116).contains(&y);
            assert_eq!(pixel[3] != 0, covered, "plate at {x}, {y}");
            assert_eq!(
                pixel != hovered.get_pixel(x, y),
                covered,
                "hover at {x}, {y}"
            );
        }
    }
    part.overlays.state.clear_hover();
}

#[test]
fn a_settled_surface_keeps_its_depth_for_hover_and_restarts_on_scene_changes() {
    let Some(mut gpu) = Gpu::new() else { return };
    let mut part = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    let initial = gpu.prepare(&part);
    let RenderStatus::Tracing { backend, .. } = initial else {
        panic!("expected tracing, got {initial:?}")
    };
    eprintln!("Testing the {backend} renderer.");
    if cfg!(any(debug_assertions, feature = "debug-driver"))
        && std::env::var_os("CADARA_FORCE_COMPUTE").is_some()
    {
        assert_eq!(backend, "compute");
    }
    let tracing = |samples, refining| RenderStatus::Tracing {
        backend,
        samples,
        size: [VIEW.width, VIEW.height],
        refining,
    };
    assert_eq!(initial, tracing(1, true));
    // iced trims every pipeline after drawing. A frame on the Projects page has
    // no viewport, so its trim releases even a previously active tracer.
    gpu.storage.trim();
    assert_eq!(gpu.prepare(&part), tracing(2, true));
    gpu.storage.trim();
    gpu.storage.trim();
    assert_eq!(gpu.prepare(&part), tracing(1, true));
    let [red, _, blue] = patch_rgb(&gpu.pixels(&part), 142);
    assert!(blue > red, "the satin finish has a cool tint");
    let mut samples = 1;
    while part.appearance.status() == tracing(samples, true) {
        assert!(samples < 256, "the stationary view never settled");
        gpu.prepare(&part);
        samples += 1;
    }
    let settled = tracing(samples, false);
    assert_eq!(part.appearance.status(), settled);
    check_hover(&mut gpu, &mut part, settled);

    part.appearance.finish = Finish::Brass;
    assert_eq!(gpu.prepare(&part), tracing(1, true));
    let [red, _, blue] = patch_rgb(&gpu.pixels(&part), 142);
    assert!(red > blue, "the brass finish has a warm tint");
    assert_eq!(gpu.prepare(&part), tracing(2, true));

    let camera = &mut part.overlays.state.view.camera;
    camera.pos.x += 2.0;
    camera.target.x += 2.0;
    part.scene.view = camera.view();
    assert_eq!(gpu.prepare(&part), tracing(0, true));
    let moved = gpu.pixels(&part);
    assert_eq!(moved.get_pixel(172, 80)[3], 0);
    assert_eq!(moved.get_pixel(52, 80)[3], 255);
    assert_eq!(gpu.prepare(&part), tracing(1, true));
    assert_eq!(gpu.prepare(&part), tracing(2, true));
    part.scene.clip = Clip::of([ClipPlane {
        normal: Vec3::X,
        distance: 5.0,
    }]);
    assert_eq!(gpu.prepare(&part), tracing(1, true));
    let cut = gpu.pixels(&part);
    assert_eq!(cut.get_pixel(52, 80)[3], 255);
    assert_eq!(cut.get_pixel(136, 80)[3], 0);
    assert_eq!(gpu.prepare(&part), tracing(2, true));

    part.overlays.mesh = fixture::shown(&Arc::new(fixture::post().build()));
    part.scene.geometry = Arc::new(Geometry::of(&part.overlays.mesh));
    assert_eq!(gpu.prepare(&part), tracing(1, true));
    let post = gpu.pixels(&part);
    assert_eq!(post.get_pixel(52, 80)[3], 0);
    assert_eq!(post.get_pixel(40, 116)[3], 255);
    part.appearance.ray_traced = false;
    assert_eq!(gpu.prepare(&part), RenderStatus::Modeling);
}

#[test]
fn returning_to_the_traced_view_of_the_same_model_traces_at_once() {
    let Some(mut gpu) = Gpu::new() else { return };
    let plate = fixture::shown(&Arc::new(fixture::plate().build()));
    let mut part = top_view(Arc::clone(&plate), 20.0);
    let RenderStatus::Tracing { backend, .. } = gpu.prepare(&part) else {
        panic!("the plate traces")
    };
    let first = RenderStatus::Tracing {
        backend,
        samples: 1,
        size: [VIEW.width, VIEW.height],
        refining: true,
    };
    // The prepared scene holds the materials of the scene it shows.
    let kept = |part: &RenderPrimitive| Arc::strong_count(&part.scene.materials) > 1;
    for _ in 0..3 {
        part.appearance.ray_traced = false;
        assert_eq!(gpu.prepare_once(&part), RenderStatus::Modeling);
        // iced trims every pipeline after drawing a frame.
        gpu.storage.trim();
        assert_eq!(
            kept(&part),
            backend == "compute",
            "only the portable backend keeps the prepared scene"
        );
        part.appearance.ray_traced = true;
        assert_eq!(gpu.prepare_once(&part), first);
        gpu.storage.trim();
    }

    // Another model in the modeling view lets go of the prepared one.
    part.appearance.ray_traced = false;
    part.scene.geometry = Arc::new(Geometry::of(&fixture::shown(&Arc::new(
        fixture::post().build(),
    ))));
    assert_eq!(gpu.prepare_once(&part), RenderStatus::Modeling);
    gpu.storage.trim();
    assert!(!kept(&part));
    part.appearance.ray_traced = true;
    part.scene.geometry = Arc::new(Geometry::of(&plate));
    if backend == "compute" {
        assert_eq!(gpu.prepare_once(&part), RenderStatus::Preparing);
    }
    assert_eq!(gpu.prepare(&part), first);
}

#[test]
fn a_frame_without_a_viewport_lets_go_of_the_shown_model() {
    let Some(mut gpu) = Gpu::new() else { return };
    let built = Arc::new(fixture::plate().build());
    let model = Arc::downgrade(&built);
    let mut part = top_view(fixture::shown(&built), 20.0);
    part.appearance.ray_traced = false;
    part.overlays.state.view.model = Some(SharedModel(built, true));
    assert_eq!(gpu.prepare(&part), RenderStatus::Modeling);
    drop(part);
    assert!(
        model.upgrade().is_some(),
        "the sketch buffers keep the view state they were built from"
    );
    // iced trims every pipeline after drawing: after a frame that drew the
    // viewport, and on the Projects page after a frame without one.
    gpu.storage.trim();
    assert!(model.upgrade().is_some());
    gpu.storage.trim();
    assert!(
        model.upgrade().is_none(),
        "a frame without a viewport kept the last shown model"
    );
}

// Pixels at most a quarter as bright as each of their four lit neighbours.
fn specks(image: &RgbaImage) -> Vec<(u32, u32)> {
    let sum = |x: u32, y: u32| {
        let p = image.get_pixel(x, y);
        (p[3] == 255).then(|| p.0[..3].iter().map(|&c| u32::from(c)).sum::<u32>())
    };
    let mut found = Vec::new();
    for y in 1..TARGET.height - 1 {
        for x in 1..TARGET.width - 1 {
            let Some(center) = sum(x, y) else { continue };
            let lit = [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]
                .into_iter()
                .map(|(x, y)| sum(x, y))
                .collect::<Option<Vec<_>>>()
                .is_some_and(|around| around.iter().all(|&s| s > 150 && center * 4 < s));
            if lit {
                found.push((x, y));
            }
        }
    }
    found
}

/// An 80 x 50 x 30 block with a wall 47 mm high and 20 mm thick along its front.
fn l_body() -> PersistentData {
    let rectangle = |first: u128, [x, y]: [f64; 2]| {
        let id = |i: u128| Uuid::from_u128(first + i);
        let corners = [(0.0, 0.0), (x, 0.0), (x, y), (0.0, y)];
        let points = (0..4)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    id(i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect();
        let entities = (0..4)
            .map(|i| {
                (
                    id(10 + i),
                    SketchEntity::Line {
                        start: id(i),
                        end: id((i + 1) % 4),
                    },
                )
            })
            .collect();
        (points, entities)
    };
    let mut data = PersistentData::default();
    for (step, plane, size, depth) in [
        (1, Plane::XY, [80.0, 50.0], 30.0),
        (3, Plane::XZ, [80.0, 47.0], 20.0),
    ] {
        let (points, entities) = rectangle(100 * step, size);
        let sketch = Sketch {
            plane: SketchPlane::World(plane),
            points,
            entities,
            ..Sketch::default()
        };
        let extrude = Extrude {
            sketch_id: Uuid::from_u128(step),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        };
        for (id, operation) in [
            (step, ModelingOperation::Sketch(sketch)),
            (step + 1, ModelingOperation::Extrude(extrude)),
        ] {
            data.apply(ModelingTransaction::Create(Create {
                id: Uuid::from_u128(id),
                before: None,
                name: format!("Step {id}"),
                operation,
                part_number: None,
                joins_touching: true,
                folder: None,
            }));
        }
    }
    data
}

#[test]
fn faces_meeting_a_hidden_side_at_an_edge_have_no_black_pixels() {
    let Some(mut gpu) = Gpu::new() else { return };
    let mut part = top_view(fixture::shown(&Arc::new(l_body().build())), 20.0);
    part.appearance.studio = true;
    // A pixel center lies close enough to the far edge of the wall for a tie in only a few views.
    let mut seen = Vec::new();
    for step in 0..200 {
        let camera = &mut part.overlays.state.view.camera;
        camera.target = Vec3::new(40.0, 15.0, 23.5);
        camera.yaw = 2.356 + (step as f32 - 100.0) * 0.003;
        camera.pitch = -0.6155;
        camera.projection = Projection::Perspective { fov: 0.611 };
        camera.pos = camera.target - camera.front() * 284.0;
        camera.near = 2.84;
        camera.far = 28400.0;
        part.scene.view = camera.view();
        for _ in 0..16 {
            gpu.prepare(&part);
        }
        let found = specks(&gpu.pixels(&part));
        if !found.is_empty() {
            seen.push((step, found));
        }
    }
    assert!(seen.is_empty(), "black pixels in views {seen:?}");
}

#[test]
fn desktop_gl_with_compute_limits_still_draws_the_modeling_view() {
    let Some(mut gpu) = Gpu::for_backends(wgpu::Backends::GL) else {
        return;
    };
    let part = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    assert_eq!(gpu.prepare(&part), RenderStatus::Unsupported);
    assert_eq!(gpu.pixels(&part).get_pixel(120, 80)[3], 255);
}

#[test]
fn clipping_an_instance_behind_the_camera_removes_its_shadow() {
    let Some(mut gpu) = Gpu::new() else { return };
    // The eye sits in the gap between the plates. Only secondary rays can hit the upper one.
    let plates = fixture::assembled(
        &fixture::sources(),
        &[
            (1, 0, [0.0; 3], [0.0; 3]),
            (2, 0, [5.0, 0.0, 2.5], [0.0; 3]),
        ],
        &[],
    );
    let mut view = top_view(fixture::shown(&plates), 2.25);
    let mut brightness = |view: &RenderPrimitive| {
        assert!(matches!(
            gpu.prepare(view),
            RenderStatus::Tracing { samples: 1, .. }
        ));
        let frame = gpu.pixels(view);
        // Compare equal patches on the exposed left and covered right of the lower plate.
        [82, 142].map(|x| patch_rgb(&frame, x).into_iter().sum::<u32>())
    };
    let [exposed, shaded] = brightness(&view);
    view.scene.clip = Clip::of([ClipPlane {
        normal: Vec3::Z,
        distance: 2.25,
    }]);
    let [left, right] = brightness(&view);
    assert!(shaded < exposed / 2, "exposed {exposed}, shaded {shaded}");
    assert!(right > shaded * 2, "before {shaded}, after {right}");
    assert!(
        left.abs_diff(right) < left / 8,
        "left {left}, right {right}"
    );
}

fn empty_view() -> RenderPrimitive {
    let empty = modeling_module::persistent_data::PersistentData::default().build();
    let mut part = top_view(fixture::shown(&Arc::new(empty)), 20.0);
    part.appearance.studio = true;
    part
}

/// The empty view with the image `files`, all over the middle of it.
fn view_of_images(files: &[Arc<[u8]>]) -> RenderPrimitive {
    let mut view = empty_view();
    view.appearance.ray_traced = false;
    view.overlays.images.images = files
        .iter()
        .map(|file| ImageQuad {
            image: AttachmentId::of(file),
            file: None,
            corners: [(3.0, 0.0), (13.0, 0.0), (13.0, 6.0), (3.0, 6.0)]
                .map(|(x, y)| Vec3::new(x, y, 0.0)),
            opacity: 1.0,
        })
        .collect();
    view
}

fn red_png(size: [u32; 2]) -> Arc<[u8]> {
    let mut file = std::io::Cursor::new(Vec::new());
    RgbaImage::from_pixel(size[0], size[1], RED)
        .write_to(&mut file, image::ImageFormat::Png)
        .unwrap();
    file.into_inner().into()
}

const RED: image::Rgba<u8> = image::Rgba([255, 0, 0, 255]);

/// The pixel in the middle of the view once it is red, whatever it is after 20 s.
fn middle_once_red(gpu: &mut Gpu, view: &RenderPrimitive) -> image::Rgba<u8> {
    let start = Instant::now();
    loop {
        gpu.prepare_once(view);
        let middle = *gpu.pixels(view).get_pixel(160, 80);
        if middle == RED || start.elapsed() > Duration::from_secs(20) {
            return middle;
        }
    }
}

#[test]
fn a_reference_image_shows_its_outline_while_it_decodes() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    let file = red_png([3000, 1800]);
    let mut view = view_of_images(std::slice::from_ref(&file));
    gpu.prepare_once(&view);
    let without_file = gpu.pixels(&view);

    view.overlays.state.inbox.picked_image = Some(Arc::new(Attachment::new(file.to_vec())));
    gpu.prepare_once(&view);
    assert!(
        gpu.pixels(&view) == without_file,
        "the first frame waited for the image"
    );
    assert_eq!(middle_once_red(&mut gpu, &view), RED);

    view.overlays.images.images[0].opacity = 0.5;
    gpu.prepare_once(&view);
    let faded = gpu.pixels(&view);
    assert_ne!(*faded.get_pixel(160, 80), RED);
    assert!(faded != without_file, "it decoded again");
}

#[test]
fn an_image_that_decoded_is_done_before_a_frame_takes_it() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    let file = red_png([3000, 1800]);
    let mut view = view_of_images(std::slice::from_ref(&file));
    view.overlays.state.inbox.picked_image = Some(Arc::new(Attachment::new(file.to_vec())));
    gpu.prepare_once(&view);
    assert!(image_decoding());
    let start = Instant::now();
    // The Projects page draws no view that would take the image.
    while image_decoding() {
        assert!(start.elapsed() < Duration::from_secs(20), "never done");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(middle_once_red(&mut gpu, &view), RED);
}

#[test]
fn an_image_dropped_while_it_decodes_keeps_no_later_one_from_showing() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    let (dropped, file) = (red_png([3000, 1800]), red_png([40, 24]));
    for file in [dropped, file.clone()] {
        let mut view = view_of_images(std::slice::from_ref(&file));
        view.overlays.state.inbox.picked_image = Some(Arc::new(Attachment::new(file.to_vec())));
        gpu.prepare_once(&view);
    }
    let mut view = view_of_images(std::slice::from_ref(&file));
    view.overlays.state.inbox.picked_image = Some(Arc::new(Attachment::new(file.to_vec())));
    assert_eq!(middle_once_red(&mut gpu, &view), RED);
}

#[test]
fn an_image_that_uploads_in_parts_has_each_row_in_its_place() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    // 29 MB as a texture, more than one frame uploads.
    const BANDS: u32 = 12;
    let shade = |y: u32| image::Rgb([20 * (1 + y * BANDS / 2400), 0, 0].map(|c| c as u8));
    let mut file = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(3000, 2400, |_, y| shade(y))
        .write_to(&mut file, image::ImageFormat::Png)
        .unwrap();
    let file: Arc<[u8]> = file.into_inner().into();
    let mut view = view_of_images(std::slice::from_ref(&file));
    view.overlays.images.images[0].file = Some(ImageFile(stored(&file)));
    gpu.prepare_once(&view);
    let outline = gpu.pixels(&view);
    let start = Instant::now();
    let picture = loop {
        gpu.prepare_once(&view);
        let picture = gpu.pixels(&view);
        if picture != outline {
            break picture;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "never shown");
    };
    let mut bands: Vec<u8> = (0..picture.height())
        .map(|y| picture.get_pixel(160, y).0)
        .filter(|[r, g, b, _]| g == b && *b == 0 && *r > 0 && r % 20 == 0)
        .map(|[r, ..]| r / 20)
        .collect();
    bands.dedup();
    let whole: Vec<u8> = (1..=BANDS as u8).collect();
    assert_eq!(bands, whole, "the picture has the rows in another order");
}

/// `file` as a project shares it.
fn stored(file: &[u8]) -> Arc<Attachment> {
    let reg = modules::registry();
    let mut project = Project::new();
    let mut changes = ChangeBuilder::from(&project.create_view(&reg).unwrap());
    changes.add_attachment(file.to_vec());
    project.apply_changes(changes, &reg).unwrap();
    let (_, stored) = project.attachments().next().unwrap();
    Arc::clone(stored)
}

#[test]
fn a_damaged_or_huge_reference_image_keeps_no_later_one_from_showing() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    let file = red_png([40, 24]);
    let huge = claimed_png::claiming(200_000_000, 1);
    for damaged in [b"no image".to_vec(), huge] {
        let damaged: Arc<[u8]> = damaged.into();
        let mut view = view_of_images(&[damaged.clone(), file.clone()]);
        view.overlays.images.images[0].file = Some(ImageFile(stored(&damaged)));
        view.overlays.state.inbox.picked_image = Some(Arc::new(Attachment::new(file.to_vec())));
        assert_eq!(middle_once_red(&mut gpu, &view), RED);
        refusal(&mut gpu, &view, AttachmentId::of(&damaged));
        let unread = &view.overlays.state.outbox.unread_images;
        assert_eq!(unread.reason(AttachmentId::of(&file)), None);
    }
}

/// Why `view` doesn't show `image`.
fn refusal(gpu: &mut Gpu, view: &RenderPrimitive, image: AttachmentId) -> Arc<str> {
    let start = Instant::now();
    loop {
        gpu.prepare_once(view);
        if let Some(why) = view.overlays.state.outbox.unread_images.reason(image) {
            return why;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "never refused");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_view_takes_images_of_up_to_200_million_pixels() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    // Red, green, blue and alpha of 16 bits each, the most memory a pixel takes.
    let mut why = |width, height| {
        let file: Arc<[u8]> = claimed_png::claiming_depth(width, height, [16, 6]).into();
        let mut view = view_of_images(std::slice::from_ref(&file));
        view.overlays.state.inbox.picked_image = Some(Arc::new(Attachment::new(file.to_vec())));
        refusal(&mut gpu, &view, AttachmentId::of(&file))
    };
    let why_not = why(20_001, 10_000);
    assert!(why_not.contains("too many pixels"), "{why_not}");
    // The largest one gets as far as its missing pixels.
    let why_not = why(20_000, 10_000);
    assert!(!why_not.contains("too many pixels"), "{why_not}");
    assert!(!why_not.contains("limit"), "{why_not}");
}

#[test]
fn an_empty_view_traces_the_studio_backdrop_with_one_sample() {
    let Some(mut gpu) = Gpu::new() else { return };
    let part = empty_view();
    let status = gpu.prepare(&part);
    let RenderStatus::Tracing { backend, .. } = status else {
        panic!("an empty view traces, not {status:?}")
    };
    let settled = RenderStatus::Tracing {
        backend,
        samples: 1,
        size: [VIEW.width, VIEW.height],
        refining: false,
    };
    assert_eq!(part.appearance.status(), settled, "one sample settles");
    assert_eq!(gpu.prepare(&part), settled, "no second sample");
    assert_eq!(
        gpu.pixels(&part).get_pixel(120, 80)[3],
        255,
        "the studio backdrop covers the view"
    );

    let mut plain = part;
    plain.appearance.studio = false;
    assert_eq!(gpu.prepare(&plain), settled);
    assert_eq!(
        gpu.pixels(&plain).get_pixel(120, 80)[3],
        0,
        "the plain background shows through"
    );
}

#[test]
fn a_model_appearing_in_and_leaving_an_empty_view_traces_on_the_same_backend() {
    let Some(mut gpu) = Gpu::new() else { return };
    let mut part = empty_view();
    let status = gpu.prepare(&part);
    let RenderStatus::Tracing { backend, .. } = status else {
        panic!("an empty view traces, not {status:?}")
    };
    let empty = Arc::clone(&part.scene.geometry);
    let plate = Arc::new(Geometry::of(&fixture::shown(&Arc::new(
        fixture::plate().build(),
    ))));
    for geometry in [&plate, &empty, &plate, &empty] {
        part.scene.geometry = Arc::clone(geometry);
        let status = gpu.prepare(&part);
        assert!(
            matches!(status, RenderStatus::Tracing { backend: b, samples: 1, .. } if b == backend),
            "{status:?} after {backend}"
        );
    }
}

#[test]
fn the_studio_catches_a_shadow_without_changing_the_plate_or_the_viewport_bounds() {
    let Some(mut gpu) = Gpu::new() else { return };
    let mut part = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    part.appearance.studio = true;
    for _ in 0..16 {
        gpu.prepare(&part);
    }
    let lit = gpu.pixels(&part);
    assert_eq!(lit.get_pixel(4, 80)[3], 0, "outside the viewport");
    let brightness = |x| {
        lit.view(x, 68, 6, 24)
            .pixels()
            .map(|(_, _, p)| {
                assert_eq!(p[3], 255, "the backdrop is opaque");
                u32::from(p[1])
            })
            .sum::<u32>()
    };
    // The softbox on the left casts a shadow immediately to the right of the plate.
    assert!(brightness(186) < brightness(54) * 9 / 10);

    part.appearance.studio = false;
    assert!(matches!(
        gpu.prepare(&part),
        RenderStatus::Tracing { samples: 1, .. }
    ));
    let plain = gpu.pixels(&part);
    assert_eq!(plain.get_pixel(186, 80)[3], 0);
    assert_eq!(plain.get_pixel(120, 80)[3], 255);
}

#[test]
fn placements_of_one_mesh_use_their_own_materials_and_refresh_after_an_edit() {
    let Some(mut gpu) = Gpu::new() else { return };
    let plates = fixture::assembled(
        &fixture::sources(),
        &[
            (1, 0, [-3.0, 0.0, 0.0], [0.0; 3]),
            (2, 0, [8.0, 0.0, 0.0], [0.0; 3]),
        ],
        &[],
    );
    let mut scene = top_view(fixture::shown(&plates), 20.0);
    scene.appearance.finish = Finish::Brass;
    scene.scene.materials = Arc::from([
        Some(scene::Material {
            id: uuid::Uuid::from_u128(7),
            name: "Green".into(),
            look: scene::Look {
                base_color: [0.03, 0.62, 0.06],
                base_metalness: 0.0,
                specular_roughness: 0.4,
            },
        }),
        None,
    ]);
    for left_green in [true, false] {
        assert!(matches!(
            gpu.prepare(&scene),
            RenderStatus::Tracing { samples: 1, .. }
        ));
        gpu.prepare(&scene);
        let image = gpu.pixels(&scene);
        for (x, is_green) in [(84, left_green), (184, !left_green)] {
            let [red, green, blue] = patch_rgb(&image, x);
            if is_green {
                assert!(green > red && green > blue, "assigned material at {x}");
            } else {
                assert!(red > green && green > blue, "preview finish at {x}");
            }
        }
        Arc::make_mut(&mut scene.scene.materials).swap(0, 1);
    }
}

fn material(base_color: [f64; 3]) -> scene::Material {
    scene::Material {
        id: uuid::Uuid::from_u128(7),
        name: "Test".into(),
        look: scene::Look {
            base_color,
            base_metalness: 0.0,
            specular_roughness: 0.4,
        },
    }
}

#[test]
fn the_modeling_view_draws_each_body_in_its_material_and_the_others_as_before() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    let plates = fixture::assembled(
        &fixture::sources(),
        &[
            (1, 0, [-3.0, 0.0, 0.0], [0.0; 3]),
            (2, 0, [8.0, 0.0, 0.0], [0.0; 3]),
        ],
        &[],
    );
    let mut scene = top_view(fixture::shown(&plates), 20.0);
    scene.appearance.ray_traced = false;
    gpu.prepare(&scene);
    let plain = gpu.pixels(&scene);
    let plain = [84, 184].map(|x| patch_rgb(&plain, x));
    for (materials, green) in [
        ([Some(material([0.03, 0.62, 0.06])), None], [true, false]),
        ([None, Some(material([0.03, 0.62, 0.06]))], [false, true]),
        ([None, None], [false, false]),
    ] {
        scene.scene.materials = Arc::from(materials);
        gpu.prepare(&scene);
        let image = gpu.pixels(&scene);
        for ((x, green), plain) in [84, 184].into_iter().zip(green).zip(plain) {
            let patch = patch_rgb(&image, x);
            if green {
                assert!(
                    patch[1] > patch[0] && patch[1] > patch[2],
                    "the material at {x}: {patch:?}"
                );
            } else {
                assert_eq!(patch, plain, "the default look at {x}");
            }
        }
    }
}

#[test]
fn a_strong_color_is_not_washed_out_in_the_modeling_view() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    let part = Arc::new(fixture::plate().build());
    let mut scene = top_view(fixture::shown(&part), 20.0);
    scene.appearance.ray_traced = false;
    // #CC2211, matte.
    let mut red = material([0.604, 0.016, 0.0056]);
    red.look.specular_roughness = 0.5;
    scene.scene.materials = Arc::from([Some(red)]);
    gpu.prepare(&scene);
    let shown = patch_rgb(&gpu.pixels(&scene), 142).map(|sum| sum / (24 * 24));
    // What the sRGB target of these tests makes of 140 and 60.
    assert!(shown[0] > 195, "{shown:?}");
    assert!(shown[1] < 133 && shown[2] < 133, "{shown:?}");
}

#[test]
fn a_black_body_stays_apart_from_its_ink_edges_in_the_modeling_view() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    let part = Arc::new(fixture::plate().build());
    let mut scene = top_view(fixture::shown(&part), 20.0);
    scene.appearance.ray_traced = false;
    let mut shade = |color| {
        scene.scene.materials = Arc::from([Some(material(color))]);
        gpu.prepare(&scene);
        patch_rgb(&gpu.pixels(&scene), 142)[1] / (24 * 24)
    };
    let black = shade([0.0; 3]);
    // The ink of an edge, 0.15, in the sRGB target of these tests.
    assert!(black > 108 + 25, "black shows as {black}");
    assert!(shade([1.0; 3]) > black + 60, "white is far from black");
}

#[test]
fn orbiting_a_polished_face_moves_the_reflection_with_the_camera() {
    let Some(mut gpu) = Gpu::new() else { return };
    let mut part = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    part.appearance.finish = Finish::Aluminium;
    // Keep the same point on the top face centered as the studio window
    // moves out of the reflection. The depth and normal still match.
    let look = |part: &mut RenderPrimitive, pitch: f32| {
        let camera = &mut part.overlays.state.view.camera;
        camera.target = Vec3::new(5.0, 3.0, 2.0);
        camera.yaw = -2.58;
        camera.pitch = pitch;
        camera.pos = camera.target - camera.front() * 20.0;
        part.scene.view = camera.view();
    };
    let brightness = |gpu: &mut Gpu, part: &RenderPrimitive, frames| {
        for _ in 0..frames {
            gpu.prepare(part);
        }
        patch_rgb(&gpu.pixels(part), 148).iter().sum::<u32>() / (3 * 24 * 24)
    };
    look(&mut part, -1.10);
    let lit = brightness(&mut gpu, &part, 16);
    look(&mut part, -1.24);
    let moving = brightness(&mut gpu, &part, 1);
    let still = brightness(&mut gpu, &part, 16);
    assert!(lit > still + 20, "the camera moved off the bright window");
    assert!(
        moving.abs_diff(still) < moving.abs_diff(lit),
        "brightness went from {lit} to {moving} during the orbit and settled at {still}"
    );
}

/// The modeling view of the plate seen from the top, drawn with each vertex's normal replaced
/// by `normal` where given.
fn modeling_patch(gpu: &mut Gpu, normal: Option<Vec3>) -> [u32; 3] {
    let mut mesh = (*fixture::shown(&Arc::new(fixture::plate().build()))).clone();
    if let Some(normal) = normal {
        mesh.normals.fill(normal);
    }
    let mut part = top_view(Arc::new(mesh), 20.0);
    part.appearance.ray_traced = false;
    // The face buffers are kept by mesh, so each variant draws on a fresh pipeline.
    gpu.storage = shader::Storage::default();
    let status = gpu.prepare(&part);
    assert!(
        matches!(status, RenderStatus::Modeling | RenderStatus::Unsupported),
        "the modeling view draws, not {status:?}"
    );
    patch_rgb(&gpu.pixels(&part), 142)
}

/// The patch sum `faces.wgsl` gives a face lit by `normal`, in the sRGB target.
fn modeling_shade(normal: Vec3) -> [u32; 3] {
    let light = Vec3::new(0.4, 0.8, 0.45).normalize();
    let diffuse = 0.45 + 0.55 * normal.normalize().dot(light).max(0.0);
    let base = [0.72, 0.76, 0.88];
    base.map(|linear: f32| {
        let linear = linear * diffuse;
        let srgb = if linear <= 0.003_130_8 {
            12.92 * linear
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (srgb * 255.0).round() as u32 * 24 * 24
    })
}

#[test]
fn the_modeling_view_shades_faces_with_their_vertex_normals() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    // One level in every pixel of a patch.
    let level = 24 * 24;
    let near = |a: [u32; 3], b: [u32; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= level);
    let kernel = modeling_patch(&mut gpu, None);
    assert!(
        near(kernel, modeling_shade(Vec3::Z)),
        "the top face shades by its normal: {kernel:?} against {:?}",
        modeling_shade(Vec3::Z)
    );
    let undefined = modeling_patch(&mut gpu, Some(Vec3::ZERO));
    assert!(
        near(kernel, undefined),
        "a flat face shades like its triangles: {kernel:?} against {undefined:?}"
    );
    // Turned away from x and toward y, so a swap of the two shades differently.
    let normal = Vec3::new(0.7, -0.2, 0.55).normalize();
    let tilted = modeling_patch(&mut gpu, Some(normal));
    assert!(
        near(tilted, modeling_shade(normal)),
        "the face shades by the normal it was given: {tilted:?} against {:?}",
        modeling_shade(normal)
    );
}

/// A plate with a post standing on it, or one of them alone, cut where they touch.
fn cut_at_contact(plate: bool, post: bool, keep_plate: bool, ray_traced: bool) -> RenderPrimitive {
    let instances = [
        (1, 0, [0.0; 3], [0.0; 3]),
        (2, 1, [7.0, 3.0, 2.0], [0.0; 3]),
    ];
    let hidden: Vec<u128> = [(1, plate), (2, post)]
        .into_iter()
        .filter_map(|(id, shown)| (!shown).then_some(id))
        .collect();
    let both = fixture::assembled(&fixture::sources(), &instances, &hidden);
    let mut view = top_view(fixture::shown(&both), 20.0);
    view.appearance.ray_traced = ray_traced;
    let up = if keep_plate { 1.0 } else { -1.0 };
    view.scene.clip = Clip::of([ClipPlane {
        normal: Vec3::Z * up,
        distance: 2.0 * up,
    }]);
    view
}

/// Looks at the contact from `yaw` and `pitch`, upward from below with a positive pitch.
fn look_at_contact(view: &mut RenderPrimitive, (yaw, pitch): (f32, f32)) {
    let camera = &mut view.overlays.state.view.camera;
    (camera.yaw, camera.pitch) = (yaw, pitch);
    camera.target = Vec3::new(6.0, 3.0, 2.0);
    camera.pos = camera.target - camera.front() * 20.0;
    view.scene.view = camera.view();
}

fn check_contact(gpu: &mut Gpu, ray_traced: bool) {
    let views = [
        StandardView::Top.yaw_pitch(),
        StandardView::Bottom.yaw_pitch(),
        (2.3, -0.6),
        (0.7, 0.5),
    ];
    for keep_plate in [true, false] {
        for at in views {
            let mut drawn = |plate, post| {
                let mut view = cut_at_contact(plate, post, keep_plate, ray_traced);
                look_at_contact(&mut view, at);
                gpu.prepare(&view);
                gpu.pixels(&view)
            };
            let both = drawn(true, true);
            let alone = drawn(keep_plate, !keep_plate);
            let differing = both.pixels().zip(alone.pixels()).filter(|(a, b)| {
                let apart = |i: usize| a[i].abs_diff(b[i]);
                (0..4).any(|i| apart(i) > 2)
            });
            assert_eq!(
                differing.count(),
                0,
                "the removed body shows from {at:?} with the plate kept {keep_plate}"
            );
        }
    }
}

#[test]
fn a_body_cut_away_where_it_touches_another_leaves_nothing() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    check_contact(&mut gpu, false);
}

#[test]
fn a_body_cut_away_where_it_touches_another_leaves_nothing_in_the_traced_view() {
    let Some(mut gpu) = Gpu::new() else { return };
    check_contact(&mut gpu, true);
}

/// The plate seen from above with a second plate as its backdrop, moved by `x` and `z` mm.
fn hosted_plate(x: f64, z: f64, ray_traced: bool) -> RenderPrimitive {
    let mut part = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    part.appearance.ray_traced = ray_traced;
    part.scene.backdrop = Some(scene::Backdrop {
        geometry: Arc::new(Geometry::of(&fixture::shown(&Arc::new(
            fixture::plate().build(),
        )))),
        transform: glam::DAffine3::from_translation(glam::DVec3::new(x, 0.0, z)),
    });
    part
}

/// Prepares `primitive` until its surface settles, so a traced frame no longer refines.
fn settled_pixels(gpu: &mut Gpu, primitive: &RenderPrimitive) -> RgbaImage {
    for _ in 0..256 {
        if !matches!(
            gpu.prepare(primitive),
            RenderStatus::Tracing { refining: true, .. }
        ) {
            break;
        }
    }
    gpu.pixels(primitive)
}

/// Checks the plate's backdrop, a second plate 6 mm to the right: in front of the plate or behind
/// it, the plate shows as without it, and beside the plate the backdrop shows faded on its own. At 12 pixels per mm, the row at y 100
/// crosses the plate at x 2 mm (pixel 88), both at x 8 mm (160) and the backdrop alone at x
/// 14 mm (232), away from edges, holes and the view cube.
fn check_backdrop(gpu: &mut Gpu, ray_traced: bool) {
    let mut alone = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    alone.appearance.ray_traced = ray_traced;
    let alone = settled_pixels(gpu, &alone);
    let above = settled_pixels(gpu, &hosted_plate(6.0, 1.0, ray_traced));
    let below = settled_pixels(gpu, &hosted_plate(6.0, -1.0, ray_traced));
    let at = |image: &RgbaImage, x: u32| *image.get_pixel(x, 100);
    // As over the paper the app draws under the view.
    let lightness = |p: image::Rgba<u8>| {
        let color: u32 = p.0[..3].iter().map(|&c| u32::from(c)).sum();
        color + 3 * (255 - u32::from(p[3]))
    };
    let faded = at(&above, 232);
    assert_ne!(
        faded,
        at(&alone, 232),
        "the backdrop shows beside the plate"
    );
    assert!(
        lightness(faded) > lightness(at(&alone, 160)),
        "the backdrop is lighter than the plate: {faded:?}"
    );
    for image in [&above, &below] {
        assert_eq!(
            at(image, 160),
            at(&alone, 160),
            "the plate shows whether it lies in front of the backdrop or behind it"
        );
        assert_eq!(
            at(image, 88),
            at(&alone, 88),
            "the plate away from the backdrop"
        );
    }
}

#[test]
fn a_backdrop_draws_see_through_around_the_model() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    check_backdrop(&mut gpu, false);
}

#[test]
fn the_traced_view_draws_the_backdrop_around_the_traced_model() {
    let Some(mut gpu) = Gpu::new() else { return };
    check_backdrop(&mut gpu, true);
}

#[test]
fn the_studio_lies_behind_the_backdrop_and_the_model() {
    let Some(mut gpu) = Gpu::new() else { return };
    let mut studio = hosted_plate(6.0, 1.0, true);
    studio.appearance.studio = true;
    let hosted = settled_pixels(&mut gpu, &studio);
    studio.scene.backdrop = None;
    let alone = settled_pixels(&mut gpu, &studio);
    // Beside both plates, on the plate and on the backdrop alone, at the places of `check_backdrop`.
    for x in [20, 88, 160] {
        assert_eq!(hosted.get_pixel(x, 100), alone.get_pixel(x, 100), "at {x}");
    }
    assert_ne!(hosted.get_pixel(232, 100), alone.get_pixel(232, 100));
}

#[test]
fn the_modeling_view_shades_faces_by_the_light_of_the_frame_the_scene_is_set_in() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    let level = 24 * 24;
    let near = |a: [u32; 3], b: [u32; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= level);
    let mut part = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    part.appearance.ray_traced = false;
    // The plate set in a frame turned 60 degrees about x: its top faces that frame's (0, 0.87, 0.5).
    let turn = glam::DQuat::from_rotation_x(-60f64.to_radians());
    part.scene.light = turn;
    let status = gpu.prepare(&part);
    assert!(
        matches!(status, RenderStatus::Modeling | RenderStatus::Unsupported),
        "the modeling view draws, not {status:?}"
    );
    let turned = patch_rgb(&gpu.pixels(&part), 142);
    let expected = modeling_shade(turn.as_quat() * Vec3::Z);
    assert!(
        near(turned, expected),
        "the top face shades as it faces in the frame: {turned:?} against {expected:?}"
    );
    assert!(
        !near(turned, modeling_shade(Vec3::Z)),
        "the turn changes the shade: {turned:?}"
    );
}

#[test]
fn metal_mirrors_the_floor_and_ceiling_of_the_frame_the_scene_is_set_in() {
    let Some(mut gpu) = Gpu::rasterizer() else {
        return;
    };
    let mut part = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    part.appearance.ray_traced = false;
    let mut steel = material([0.6; 3]);
    steel.look.base_metalness = 1.0;
    part.scene.materials = Arc::from([Some(steel)]);
    let mut shade = |turn| {
        part.scene.light = turn;
        gpu.prepare(&part);
        patch_rgb(&gpu.pixels(&part), 142)[1] / (24 * 24)
    };
    // A half turn about the light keeps the light and turns the top face toward the floor.
    let light = glam::DVec3::new(0.4, 0.8, 0.45).normalize();
    let toward_floor = shade(glam::DQuat::from_axis_angle(light, std::f64::consts::PI));
    let toward_ceiling = shade(glam::DQuat::IDENTITY);
    assert!(
        toward_floor + 20 < toward_ceiling,
        "{toward_floor} toward the floor, {toward_ceiling} toward the ceiling"
    );
}

#[test]
fn the_studio_casts_its_shadow_from_the_light_of_the_frame_the_scene_is_set_in() {
    let Some(mut gpu) = Gpu::new() else { return };
    let mut part = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    part.appearance.studio = true;
    // Set in a frame turned half around its up axis, the softbox lights the plate from the right.
    part.scene.light = glam::DQuat::from_rotation_z(std::f64::consts::PI);
    for _ in 0..16 {
        gpu.prepare(&part);
    }
    let lit = gpu.pixels(&part);
    let brightness = |x| {
        lit.view(x, 68, 6, 24)
            .pixels()
            .map(|(_, _, p)| {
                assert_eq!(p[3], 255, "the backdrop is opaque");
                u32::from(p[1])
            })
            .sum::<u32>()
    };
    assert!(brightness(54) < brightness(186) * 9 / 10);
}

#[test]
fn the_studio_floor_lies_under_the_backdrop_too() {
    let Some(mut gpu) = Gpu::new() else { return };
    // An assembly whose other part, out of sight, rests 40 mm below the plate: its floor
    // lies that far down, so the plate's shadow falls well away from it.
    let mut part = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    part.appearance.studio = true;
    part.scene.backdrop = Some(scene::Backdrop {
        geometry: Arc::new(Geometry::of(&fixture::shown(&Arc::new(
            fixture::plate().build(),
        )))),
        transform: glam::DAffine3::from_translation(glam::DVec3::new(0.0, -100.0, -40.0)),
    });
    for _ in 0..16 {
        gpu.prepare(&part);
    }
    let lit = gpu.pixels(&part);
    let brightness = |x| {
        lit.view(x, 68, 6, 24)
            .pixels()
            .map(|(_, _, p)| u32::from(p[1]))
            .sum::<u32>()
    };
    // Resting on the plate's own floor the shadow darkens this patch by a tenth or more.
    assert!(
        brightness(186) * 10 >= brightness(54) * 9,
        "no shadow beside the plate: {} against {}",
        brightness(186),
        brightness(54)
    );
}
