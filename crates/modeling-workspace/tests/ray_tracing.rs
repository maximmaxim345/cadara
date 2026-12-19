//! The same primitive, passes and progress indicator the viewport uses, without a window.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec3;
use iced::{futures::executor::block_on, wgpu, widget::shader, Rectangle, Size};
use image::{GenericImageView, RgbaImage};
use model_mesh::rich_mesh::RichMesh;
use modeling_workspace::viewport::{
    appearance::{Finish, RenderStatus},
    camera::{Camera, StandardView},
    overlays::OverlayContent,
    scene_nodes::SceneGeometryNode,
    state::ModelingViewportState,
    RenderPrimitive,
};
use scene::{Clip, ClipPlane, Geometry, Projection, Scene};
use viewport::ErasedPrimitive;

#[path = "../../scene/tests/common/mod.rs"]
mod fixture;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const TARGET: Size<u32> = Size::new(320, 160);
const VIEW: Rectangle<u32> = Rectangle {
    x: 8,
    y: 8,
    width: 304,
    height: 144,
};

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    storage: shader::Storage,
}

impl Gpu {
    fn new() -> Option<Self> {
        Self::for_backends(wgpu::Backends::PRIMARY)
    }

    fn for_backends(backends: wgpu::Backends) -> Option<Self> {
        Self::configured(
            backends,
            wgpu::InstanceFlags::default(),
            wgpu::MemoryHints::default(),
        )
    }

    fn configured(
        backends: wgpu::Backends,
        instance_flags: wgpu::InstanceFlags,
        memory_hints: wgpu::MemoryHints,
    ) -> Option<Self> {
        diagnostics::install_logger();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            flags: instance_flags,
            ..Default::default()
        });
        let Ok(adapter) =
            block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        else {
            eprintln!("No headless graphics adapter is available.");
            return None;
        };
        diagnostics::describe(&adapter, instance_flags, &memory_hints);
        let flags = adapter.get_downlevel_capabilities().flags;
        if backends != wgpu::Backends::GL
            && !flags.contains(wgpu::DownlevelFlags::SHADER_F16_IN_F32)
        {
            eprintln!("The compute adapter lacks half packing in float shaders.");
            return None;
        }
        // iced falls back to downlevel limits, with only four storage buffers per stage.
        if !wgpu::Limits::default().check_limits(&adapter.limits())
            || !flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
        {
            eprintln!("The adapter lacks the compute limits required for tracing.");
            return None;
        }
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            memory_hints,
            ..Default::default()
        }))
        .expect("the adapter meets the requested limits");
        // wgpu drops errors of a lost device, so the next mapped upload would only report an invalid buffer.
        device.set_device_lost_callback(|reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                panic!(
                    "The graphics device was lost: {message}\nWhere it was lost:\n{}",
                    std::backtrace::Backtrace::force_capture()
                );
            }
        });
        Some(Self {
            device,
            queue,
            storage: shader::Storage::default(),
        })
    }

    fn prepare(&mut self, primitive: &RenderPrimitive) -> RenderStatus {
        let start = Instant::now();
        loop {
            primitive.prepare(
                &self.device,
                &self.queue,
                FORMAT,
                &mut self.storage,
                &VIEW.into(),
                &shader::Viewport::with_physical_size(TARGET, 1.0),
            );
            let status = primitive.appearance.status();
            if status != RenderStatus::Preparing {
                return status;
            }
            // The portable renderer builds its trees off the render thread.
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the mesh never became ready"
            );
            std::thread::yield_now();
        }
    }

    fn pixels(&self, primitive: &RenderPrimitive) -> RgbaImage {
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: TARGET.width,
                height: TARGET.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        primitive.render(&mut encoder, &self.storage, &view, &VIEW);
        let output = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(TARGET.width * TARGET.height * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &output,
                layout: wgpu::TexelCopyBufferLayout {
                    bytes_per_row: Some(TARGET.width * 4),
                    ..Default::default()
                },
            },
            target.size(),
        );
        self.queue.submit([encoder.finish()]);
        let slice = output.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let bytes = slice.get_mapped_range().to_vec();
        RgbaImage::from_raw(TARGET.width, TARGET.height, bytes).unwrap()
    }
}

fn top_view(mesh: Arc<RichMesh>, eye_height: f32) -> RenderPrimitive {
    let geometry = SceneGeometryNode {}.run(&mesh);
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
            geometry: geometry.geometry,
            materials: geometry.materials,
            view: state.view.camera.view(),
            clip: Clip::default(),
        },
        appearance: state.view.appearance.clone(),
        overlays: OverlayContent {
            state,
            mesh,
            before_draft: None,
            sketch: Default::default(),
            images: Default::default(),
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

#[test]
fn the_apps_device_settings_trace_a_first_frame() {
    // iced 0.14 creates its instance without validation and asks for memory usage over speed.
    let Some(mut gpu) = Gpu::configured(
        wgpu::Backends::PRIMARY,
        wgpu::InstanceFlags::empty(),
        wgpu::MemoryHints::MemoryUsage,
    ) else {
        return;
    };
    let part = top_view(fixture::shown(&Arc::new(fixture::plate().build())), 20.0);
    let status = gpu.prepare(&part);
    eprintln!("With the app's device settings the first frame is {status:?}.");
    assert!(matches!(status, RenderStatus::Tracing { .. }));
    assert_eq!(gpu.pixels(&part).get_pixel(120, 80)[3], 255);
}

mod diagnostics {
    use iced::wgpu;

    struct Stderr;

    impl log::Log for Stderr {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.level() <= log::Level::Warn
                || (metadata.target().starts_with("wgpu_hal")
                    && metadata.level() <= log::Level::Info)
        }

        fn log(&self, record: &log::Record<'_>) {
            if self.enabled(record.metadata()) {
                eprintln!("[{} {}] {}", record.level(), record.target(), record.args());
            }
        }

        fn flush(&self) {}
    }

    static LOGGER: Stderr = Stderr;

    pub fn install_logger() {
        if log::set_logger(&LOGGER).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
    }

    pub fn describe(
        adapter: &wgpu::Adapter,
        flags: wgpu::InstanceFlags,
        hints: &wgpu::MemoryHints,
    ) {
        let limits = adapter.limits();
        eprintln!("Adapter: {:?}", adapter.get_info());
        eprintln!("Instance flags: {flags:?}, memory hints: {hints:?}");
        eprintln!(
            "Downlevel: {:?}",
            adapter.get_downlevel_capabilities().flags
        );
        eprintln!("Features: {:?}", adapter.features());
        eprintln!(
            "Limits: buffer {}, storage binding {}, storage buffers {}, storage textures {}, \
             invocations {}, workgroup storage {}, color bytes {}",
            limits.max_buffer_size,
            limits.max_storage_buffer_binding_size,
            limits.max_storage_buffers_per_shader_stage,
            limits.max_storage_textures_per_shader_stage,
            limits.max_compute_invocations_per_workgroup,
            limits.max_compute_workgroup_storage_size,
            limits.max_color_attachment_bytes_per_sample,
        );
    }
}
