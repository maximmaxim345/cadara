//! The assembly around a part edited in place is drawn see-through (`docs/specs/edit-in-place.md`
//! section 2.1).
#![cfg(not(target_arch = "wasm32"))]

mod common;

#[path = "../../scene/tests/common/mod.rs"]
mod fixture;

use std::sync::Arc;

use common::gpu::Gpu;
use glam::{DAffine3, DVec3, Vec3};
use iced::wgpu;
use image::{Rgba, RgbaImage};
use model_mesh::rich_mesh::RichMesh;
use modeling_workspace::viewport::{
    camera::{Camera, StandardView},
    overlays::OverlayContent,
    reference_images::{image_decoding, ImageFile, ImageQuad},
    state::ModelingViewportState,
    RenderPrimitive,
};
use project::Attachment;
use scene::{Clip, ClipPlane, Geometry, Projection, Scene};

/// The backends the modeling view draws with, Vulkan, Metal or Direct3D and the one of browsers.
fn renderers() -> impl Iterator<Item = Gpu> {
    [wgpu::Backends::PRIMARY, wgpu::Backends::GL]
        .into_iter()
        .filter_map(Gpu::rasterizer_for)
}

fn plate() -> Arc<RichMesh> {
    fixture::shown(&Arc::new(fixture::plate().build()))
}

/// Plates of an assembly at `places`.
fn plates(places: &[[f64; 3]]) -> Arc<Geometry> {
    let placed: Vec<_> = (1..)
        .zip(places)
        .map(|(id, at)| (id, 0, *at, [0.0; 3]))
        .collect();
    let built = fixture::assembled(&fixture::sources(), &placed, &[]);
    Arc::new(Geometry::of(&fixture::shown(&built)))
}

/// The plate of 10 by 6 by 2 mm seen from above at 12 pixels per mm, x 8 mm and y 3 mm in the
/// middle, with `around` as the assembly it is edited in.
fn in_place(around: Option<Arc<Geometry>>) -> RenderPrimitive {
    let mesh = plate();
    let geometry = Arc::new(Geometry::of(&mesh));
    // Apart from the blue gray of the surroundings, so a tint of them shows on it.
    let red = scene::Material {
        id: uuid::Uuid::from_u128(7),
        name: "Red".into(),
        look: scene::Look {
            base_color: [0.6, 0.05, 0.05],
            base_metalness: 0.0,
            specular_roughness: 0.4,
        },
    };
    let mut state = ModelingViewportState::default();
    let (yaw, pitch) = StandardView::Top.yaw_pitch();
    state.view.camera = Camera {
        pos: Vec3::new(8.0, 3.0, 40.0),
        target: Vec3::new(8.0, 3.0, 0.0),
        yaw,
        pitch,
        projection: Projection::Orthographic { height: 12.0 },
        ..Camera::default()
    };
    state.inbox.small_view_cube = true;
    RenderPrimitive {
        scene: Scene {
            materials: Arc::from([Some(red)]),
            geometry,
            view: state.view.camera.view(),
            clip: Clip::default(),
            backdrop: around.map(|geometry| scene::Backdrop {
                geometry,
                transform: DAffine3::IDENTITY,
            }),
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

fn drawn(gpu: &mut Gpu, primitive: &RenderPrimitive) -> RgbaImage {
    gpu.prepare(primitive);
    gpu.pixels(primitive)
}

/// The pixel at `x` and `y` mm.
fn at(image: &RgbaImage, x: f32, y: f32) -> Rgba<u8> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let pixel = |mm: f32| (mm * 12.0) as u32;
    *image.get_pixel(pixel(x) + 64, 116 - pixel(y))
}

/// How far two colors lie apart in their channel furthest apart.
fn apart(a: Rgba<u8>, b: Rgba<u8>) -> u8 {
    (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0)
}

/// How far two pictures lie apart in `columns` of row 104, where they do most.
fn strongest(columns: std::ops::Range<u32>, a: &RgbaImage, b: &RgbaImage) -> u8 {
    columns
        .map(|x| apart(*a.get_pixel(x, 104), *b.get_pixel(x, 104)))
        .max()
        .expect("there are pixels")
}

const BESIDE: f32 = 14.0;
/// On the plate and on one moved by 6 mm.
const BOTH: f32 = 8.5;

#[test]
fn the_part_keeps_its_color_behind_another_whose_edges_cross_it() {
    for mut gpu in renderers() {
        let alone = drawn(&mut gpu, &in_place(None));
        let covered = drawn(&mut gpu, &in_place(Some(plates(&[[6.0, 0.0, 5.0]]))));
        let empty = at(&alone, BESIDE, 1.0);
        let part = at(&alone, BOTH, 1.0);
        let around = at(&covered, BESIDE, 1.0);
        assert!(
            apart(around, empty) > 20,
            "the other part shows: {around:?}"
        );
        assert_eq!(at(&covered, BOTH, 1.0), part);
        // The end of the other plate at x 6 mm.
        let line = (134..139)
            .map(|x| apart(*covered.get_pixel(x, 104), part))
            .max()
            .expect("there are pixels");
        assert!((4..60).contains(&line), "faint but readable: {line}");
    }
}

#[test]
fn many_parts_in_a_row_are_no_denser_than_one() {
    for mut gpu in renderers() {
        let row: Vec<[f64; 3]> = (0..12)
            .map(|k| [6.0, 0.0, 30.0 - 2.5 * f64::from(k)])
            .collect();
        let one = drawn(&mut gpu, &in_place(Some(plates(&row[..1]))));
        let many = drawn(&mut gpu, &in_place(Some(plates(&row))));
        for x in [BOTH, BESIDE] {
            let (one, many) = (at(&one, x, 1.0), at(&many, x, 1.0));
            assert!(
                apart(one, many) <= 1,
                "{many:?} behind twelve, {one:?} behind one"
            );
        }
        // Their ends at x 6 mm, one over the other.
        assert_eq!(strongest(134..139, &many, &one), 0);
    }
}

#[test]
fn a_part_behind_the_edited_one_leaves_it_as_it_is() {
    for mut gpu in renderers() {
        let alone = drawn(&mut gpu, &in_place(None));
        let before = drawn(&mut gpu, &in_place(Some(plates(&[[6.0, 0.0, -5.0]]))));
        assert_eq!(at(&before, BOTH, 1.0), at(&alone, BOTH, 1.0));
        assert!(apart(at(&before, BESIDE, 1.0), at(&alone, BESIDE, 1.0)) > 20);
    }
}

#[test]
fn a_part_right_behind_the_edited_one_stays_hidden_from_far_away() {
    for mut gpu in renderers() {
        // The part is 2 mm thick, a pixel is 1 mm, and the end of the other at x 6 mm lies in
        // the middle of the part.
        let mut far = |around| {
            let mut view = in_place(around);
            view.scene.view.eye.x = 5.0;
            view.scene.view.projection = Projection::Orthographic { height: 144.0 };
            drawn(&mut gpu, &view)
        };
        let alone = far(None);
        let before = far(Some(plates(&[[6.0, 0.0, -2.1]])));
        for x in 158..164 {
            assert_eq!(
                before.get_pixel(x, 80),
                alone.get_pixel(x, 80),
                "column {x}"
            );
        }
        assert_ne!(before.get_pixel(168, 80), alone.get_pixel(168, 80));
    }
}

#[test]
fn the_edges_of_a_part_standing_on_the_edited_one_show_unbroken() {
    // The end and the side of the upper plate, where they stand on the face of the lower one.
    let edges = [
        [Vec3::new(4.0, 2.0, 2.0), Vec3::new(9.5, 2.0, 2.0)],
        [Vec3::new(4.0, 2.0, 2.0), Vec3::new(4.0, 5.5, 2.0)],
    ];
    for mut gpu in renderers() {
        let view = gpu.target.view;
        let mut broken = Vec::new();
        for step in 0..24_u16 {
            // Around the corner of the upper plate, from steep to flat, and from near to where the
            // lower one is some 15 pixels long.
            let turn = f32::from(step);
            let camera = Camera {
                yaw: 0.35 + 0.045 * turn,
                pitch: -0.2 - 0.045 * f32::from(step * 7 % 24),
                ..Camera::default()
            };
            let away = [30.0, 70.0, 150.0][usize::from(step % 3)];
            let mut seen = |around| {
                let mut shown = in_place(around);
                let mut camera = camera.clone();
                camera.projection = if step % 2 == 0 {
                    Projection::Perspective { fov: 0.6 }
                } else {
                    Projection::Orthographic { height: away * 0.6 }
                };
                camera.pos = Vec3::new(5.0, 3.0, 2.0) - camera.front() * away;
                (camera.near, camera.far) = (away * 0.01, away * 100.0);
                shown.scene.view = camera.view();
                (drawn(&mut gpu, &shown), shown.scene.view)
            };
            let (alone, looking) = seen(None);
            let (standing, _) = seen(Some(plates(&[[4.0, 2.0, 2.0]])));
            for [from, to] in edges {
                let missing = (1..40_u16)
                    .filter(|&k| {
                        let on = looking
                            .on_image(
                                from.lerp(to, f32::from(k) / 40.0),
                                glam::UVec2::new(view.width, view.height),
                            )
                            .expect("it lies in the view")
                            .pixel;
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let (x, y) = (on.x as u32 + view.x, on.y as u32 + view.y);
                        (x - 1..=x + 1).all(|x| {
                            (y - 1..=y + 1)
                                .all(|y| standing.get_pixel(x, y) == alone.get_pixel(x, y))
                        })
                    })
                    .count();
                if missing > 0 {
                    broken.push((step, away, missing));
                }
            }
        }
        assert!(
            broken.is_empty(),
            "step, distance and how many of 39 points miss: {broken:?}"
        );
    }
}

#[test]
fn the_parts_own_edges_draw_over_what_lies_in_front() {
    for mut gpu in renderers() {
        // The end of the part at x 10 mm in the middle of the pixels of column 183.
        let mut view = in_place(None);
        view.scene.view.eye.x += 0.5 / 12.0;
        let edge = |image: &RgbaImage| *image.get_pixel(183, 104);
        let alone = drawn(&mut gpu, &view);
        assert!(apart(edge(&alone), *alone.get_pixel(178, 104)) > 40);
        // One plate over that end, and one whose own end lies over it.
        view.scene.backdrop = in_place(Some(plates(&[[4.0, 0.0, 5.0], [10.0, 0.0, 8.0]])))
            .scene
            .backdrop;
        assert_eq!(edge(&drawn(&mut gpu, &view)), edge(&alone));
    }
}

#[test]
fn the_edges_of_the_others_cross_an_opaque_reference_image_as_faintly_as_the_part() {
    let mut file = std::io::Cursor::new(Vec::new());
    RgbaImage::from_pixel(8, 8, Rgba([200, 160, 90, 255]))
        .write_to(&mut file, image::ImageFormat::Png)
        .expect("a PNG in memory");
    let file = Arc::new(Attachment::new(file.into_inner()));
    // Beside the part, below the end of the other plate at x 16 mm.
    let image = |opacity| ImageQuad {
        image: file.id(),
        file: Some(ImageFile(Arc::clone(&file))),
        corners: [(12.0, 0.0), (18.0, 0.0), (18.0, 6.0), (12.0, 6.0)]
            .map(|(x, y)| Vec3::new(x, y, 0.0)),
        opacity,
    };
    for mut gpu in renderers() {
        let mut shown = |around: Option<Arc<Geometry>>, opacity| {
            let mut view = in_place(around);
            view.overlays.images.images = vec![image(opacity)];
            let start = std::time::Instant::now();
            loop {
                let picture = drawn(&mut gpu, &view);
                // The outline alone draws while the image decodes.
                if at(&picture, 13.0, 3.0)[3] > 0 && !image_decoding() {
                    return picture;
                }
                assert!(start.elapsed().as_secs() < 20, "the image never shows");
            }
        };
        let around = || Some(plates(&[[6.0, 0.0, 5.0]]));
        let (alone, covered) = (shown(None, 1.0), shown(around(), 1.0));
        assert_eq!(at(&covered, 13.0, 1.0), at(&alone, 13.0, 1.0));
        let line = strongest(253..259, &covered, &alone);
        assert!((4..60).contains(&line), "faint but readable: {line}");

        // The image makes the lines over the part no stronger.
        let without = drawn(&mut gpu, &in_place(around()));
        assert_eq!(strongest(134..139, &covered, &without), 0);
    }
}

#[test]
fn a_cap_of_the_cut_part_hides_what_lies_behind_it() {
    for mut gpu in renderers() {
        // The section at z 1 mm cuts the plate and leaves the lower one whole.
        let cut = |around| {
            let mut view = in_place(around);
            view.scene.clip = Clip::of([ClipPlane {
                normal: Vec3::Z,
                distance: 1.0,
            }]);
            view
        };
        let alone = drawn(&mut gpu, &cut(None));
        let before = drawn(&mut gpu, &cut(Some(plates(&[[6.0, 0.0, -5.0]]))));
        let above = drawn(&mut gpu, &cut(Some(plates(&[[6.0, 0.0, 5.0]]))));
        for x in [4.5, 5.0, BOTH, 9.0] {
            assert_eq!(at(&before, x, 1.0), at(&alone, x, 1.0), "the cap at {x}");
            assert_eq!(
                at(&above, x, 1.0),
                at(&alone, x, 1.0),
                "the section cuts away what lies in front at {x}"
            );
        }
        assert_eq!(at(&above, BESIDE, 1.0), at(&alone, BESIDE, 1.0));
    }
}

#[test]
fn a_part_hidden_by_another_shows_its_edges_faintly() {
    for mut gpu in renderers() {
        let front = [6.0, 0.0, 5.0];
        let one = drawn(&mut gpu, &in_place(Some(plates(&[front]))));
        let two = drawn(&mut gpu, &in_place(Some(plates(&[front, [2.5, 0.0, 2.5]]))));
        // The end of the hidden plate at x 12.5 mm.
        let line = (212..216)
            .map(|x| apart(*one.get_pixel(x, 104), *two.get_pixel(x, 104)))
            .max()
            .expect("there are pixels");
        assert!((4..60).contains(&line), "faint but readable: {line}");
    }
}

#[test]
fn the_edges_of_the_others_show_from_close_up() {
    for mut gpu in renderers() {
        // The end of the other plate in the middle of a view 0.2 mm high, away from grid lines.
        let mut view = in_place(Some(plates(&[[6.3733, 0.0, -5.0]])));
        view.scene.view.eye = Vec3::new(16.3733, 1.0037, 40.0);
        view.scene.view.projection = Projection::Orthographic { height: 0.2 };
        let image = drawn(&mut gpu, &view);
        let (middle, row) = (image.width() / 2, image.height() / 2);
        let face = *image.get_pixel(middle - 12, row);
        // Either on the face or on the paper beside it, and unlike both.
        let line = (middle - 1..=middle)
            .map(|x| apart(*image.get_pixel(x, row), face))
            .min_by_key(|&off| off.abs_diff(60))
            .expect("there are pixels");
        assert!((15..120).contains(&line), "the edge shows: {line}");
    }
}

#[test]
fn a_part_shown_on_its_own_again_draws_no_surroundings() {
    for mut gpu in renderers() {
        let alone = drawn(&mut gpu, &in_place(None));
        drawn(&mut gpu, &in_place(Some(plates(&[[6.0, 0.0, 5.0]]))));
        assert!(drawn(&mut gpu, &in_place(None)) == alone);
    }
}

#[test]
fn surroundings_that_moved_draw_where_they_are_now() {
    for mut gpu in renderers() {
        let mut view = in_place(Some(plates(&[[6.0, 0.0, 5.0]])));
        let shown = drawn(&mut gpu, &view);
        let far = DAffine3::from_translation(DVec3::new(100.0, 0.0, 0.0));
        view.scene
            .backdrop
            .as_mut()
            .expect("it was given")
            .transform = far;
        let moved = drawn(&mut gpu, &view);
        let alone = drawn(&mut gpu, &in_place(None));
        assert_ne!(at(&shown, BESIDE, 1.0), at(&alone, BESIDE, 1.0));
        assert!(moved == alone);
    }
}
