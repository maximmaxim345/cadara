#![cfg(not(target_arch = "wasm32"))]

#[path = "../../modeling-workspace/tests/common/claimed_png.rs"]
mod claimed_png;
#[path = "assistant_render/colors.rs"]
mod colors;
#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;
#[path = "assistant_render/photos.rs"]
mod photos;

use assembly_module::{assembly::AssemblyTransaction, AssemblyModule};
use common::Fixture;
use desktop_mcp::policy::{Call, Error};
use image::RgbaImage;
use model_cache::ModelCache;
use modeling_module::operation::{
    extrude::{Extrude, ExtrudeExtent, ExtrudeMode},
    hole::{Hole, HoleKind},
    sketch::{Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint},
    sweep::{RoundProfile, Sweep},
    ModelingOperation,
};
use project::{DataId, DocumentId};
use serde_json::{json, Value};
use uuid::Uuid;

fn render(f: &Fixture, document: DocumentId, options: Value) -> Result<(Value, RgbaImage), Error> {
    render_size(f, document, options, 200, 200)
}

fn render_size(
    f: &Fixture,
    document: DocumentId,
    options: Value,
    width: u32,
    height: u32,
) -> Result<(Value, RgbaImage), Error> {
    let mut args = json!({"document":document,"width_px":width,"height_px":height,"view":"top"});
    args.as_object_mut()
        .unwrap()
        .extend(options.as_object().unwrap().clone());
    let mut project = f.project().fork_replica(f.project().user());
    let (result, image) = render_of(&mut project, "render", args)?;
    assert_eq!(image.dimensions(), (width, height));
    Ok((result, image))
}

/// The picture `tool` answers with on the branch `project` is on.
fn render_of(
    project: &mut project::Project,
    tool: &str,
    mut args: Value,
) -> Result<(Value, RgbaImage), Error> {
    args["grant"] = json!(Uuid::new_v4());
    let call = Call::parse(tool, args)?;
    let history = project.log_len();
    let result = design::execute(
        project,
        call.tool(),
        &ModelCache::new(modules::kinds()),
        Default::default(),
    );
    assert_eq!(history, project.log_len());
    let result = result?;
    let png = data_encoding::BASE64
        .decode(result["image_png"].as_str().unwrap().as_bytes())
        .unwrap();
    let image = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(result["width_px"], image.width());
    assert_eq!(result["height_px"], image.height());
    Ok((result, image))
}

#[test]
fn adjacent_tiles_match_every_pixel_of_a_single_render() {
    let mut f = Fixture::new();
    let (doc, _) = f.part(11.0);
    for options in [
        json!({"view":"isometric","focus":{"body_step":Uuid::from_u128(2),"mode":"fit"}}),
        json!({"view":{"eye":[2,-3,1],"up":[0,0,1]},"crop":{"center_mm":[11.5,0.5,0.5],"width_mm":1.75}}),
        json!({"section":{"normal":[0,0,1],"offset_mm":0.5}}),
    ] {
        let (meta, full) = render_size(&f, doc, options.clone(), 211, 187).unwrap();
        assert!(meta.get("tile").is_none());
        // Odd boundaries split supersampled edges and cross the hatch pattern.
        for (x, width) in [(0, 79), (79, 132)] {
            for (y, height) in [(0, 103), (103, 84)] {
                let mut request = options.clone();
                let tile = json!({"full_width_px":211,"full_height_px":187,"x_px":x,"y_px":y});
                request["tile"] = tile.clone();
                let (details, piece) = render_size(&f, doc, request, width, height).unwrap();
                assert_eq!(details["tile"], tile);
                for key in ["mm_per_px", "right", "up", "eye"] {
                    assert_eq!(details[key], meta[key]);
                }
                let expected = image::imageops::crop_imm(&full, x, y, width, height);
                assert!(piece == expected.to_image(), "{options}, {tile}");
            }
        }
    }
}

#[test]
fn large_canvas_uses_the_world_crop_and_keeps_empty_tiles_transparent() {
    let mut f = Fixture::new();
    let (doc, _) = f.part(0.0);
    let tile = |x, y| {
        render_size(
            &f,
            doc,
            json!({"crop":{"center_mm":[0.5,0.5,0],"width_mm":16},
                "tile":{"full_width_px":16384,"full_height_px":8192,"x_px":x,"y_px":y}}),
            64,
            64,
        )
        .unwrap()
    };
    let (meta, center) = tile(8192, 4096);
    assert_eq!(meta["mm_per_px"], 1.0 / 1024.0);
    assert_eq!(meta["center_mm"], json!([0.53125, 0.46875, 0.0]));
    assert!(center.pixels().all(|p| p[3] == 255));
    let (_, corner) = tile(16384 - 64, 8192 - 64);
    assert!(corner.pixels().all(|p| p[3] == 0));
}

#[test]
fn each_projected_triangle_charges_only_its_clipped_tile_rectangle() {
    let frame = workspace_kit::ui::thumbnail::Frame {
        width: 16384,
        height: 16384,
        center: [0.0; 2],
        pixels_per_unit: 8192.0,
        cut: None,
    };
    let corners = [
        [-1.0, -1.0, 0.0],
        [1.0, -1.0, 0.0],
        [1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
    ];
    let tile = |budget| {
        frame.render_tile(
            [8192..8256, 8192..8256],
            &corners,
            &[0, 1, 2, 0, 2, 3],
            |_| [255.0; 3],
            budget,
        )
    };
    // Both triangle bounds cover every pixel, at four samples per pixel.
    let cost = 2 * 64 * 64 * 4;
    assert!(tile(cost - 1).is_none());
    assert_eq!(tile(cost).unwrap().len(), 64 * 64 * 4);
    // The model path also charges a one-pixel neighborhood on each side.
    let outlined = |budget| {
        frame.render_model_tile(
            [8192..8256, 8192..8256],
            &corners,
            &[0, 1, 2, 0, 2, 3],
            |_| [255.0; 3],
            &[],
            budget,
        )
    };
    let padded = 2 * 66 * 66 * 4;
    assert!(outlined(padded - 1).is_none());
    assert_eq!(outlined(padded).unwrap(), tile(cost).unwrap());
}

#[test]
fn drafting_patterns_repeat_after_24_bodies_and_keep_their_phase_on_tiles() {
    use workspace_kit::ui::thumbnail::{Cut, Frame, Hatch, BASE};
    let frame = Frame {
        width: 96,
        height: 96,
        center: [0.; 2],
        pixels_per_unit: 48.,
        cut: Some(Cut {
            normal: [0., 0., 1.],
            distance: 0.5,
            hatch: true,
        }),
    };
    // Two back-facing triangles cover the cap.
    let corners = [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]];
    let indices = [0, 2, 1, 0, 3, 2];
    let draw = |tile, hatches: &[Hatch], budget| {
        frame.render_model_tile(tile, &corners, &indices, |_| BASE, hatches, budget)
    };
    let budget = 2 * 96 * 96 * 4;
    let full = [0..96, 0..96];
    assert!(draw(full.clone(), &[Hatch::for_body(0)], budget).is_none());
    assert!(draw(full.clone(), &[Hatch::for_body(1); 2], budget - 1).is_none());
    let original = frame.render(&corners, &indices, |_| BASE, budget).unwrap();
    let mut patterns = std::collections::HashSet::new();
    for body in 0..24 {
        let hatches = [Hatch::for_body(body); 2];
        let pixels = draw(full.clone(), &hatches, budget).unwrap();
        assert_eq!(pixels == original, body == 0);
        let image = RgbaImage::from_raw(96, 96, pixels).unwrap();
        let tile = draw([7..85, 23..93], &hatches, budget).unwrap();
        assert!(
            tile == image::imageops::crop_imm(&image, 7, 23, 78, 70)
                .to_image()
                .into_raw()
        );
        assert!(patterns.insert(image.into_raw()), "repeated at body {body}");
    }
    assert!(draw(full, &[Hatch::for_body(24); 2], budget).unwrap() == original);
}

#[test]
fn a_visible_step_on_the_tile_boundary_is_whole_and_only_drawn_when_visible() {
    let mut f = Fixture::new();
    let (single, part) = f.part(0.);
    let (doc, root) = f.document::<AssemblyModule>();
    f.place(root, 1, part, 0.);
    let mut upper = common::instance(2, part, 0.5);
    upper.placement.translation[2] = 1.;
    f.change(root, AssemblyTransaction::AddInstance(upper));
    let crop = json!({"center_mm":[0.5,0.5,1],"width_mm":2});
    for mode in ["plain", "highlight"] {
        let mut options = json!({"crop":crop});
        if mode == "highlight" {
            options["focus"] = json!({"mode":mode,"path":[Uuid::from_u128(2)]});
        }
        let (_, full) = render_size(&f, doc, options.clone(), 256, 192).unwrap();
        // The step falls exactly between the last column of the left
        // tile and the first column of the right tile.
        for y in 40..152 {
            assert!(full.get_pixel(127, y)[0] < full.get_pixel(126, y)[0]);
            assert!(full.get_pixel(128, y)[0] < full.get_pixel(129, y)[0]);
            // The base ends at 192, completely behind the upper cube.
            assert!((190..195).all(|x| full.get_pixel(x, y) == full.get_pixel(160, y)));
        }
        for x in [0, 128] {
            options["tile"] = json!({"full_width_px":256,"full_height_px":192,"x_px":x,"y_px":0});
            let (_, tile) = render_size(&f, doc, options.clone(), 128, 192).unwrap();
            assert!(tile == image::imageops::crop_imm(&full, x, 0, 128, 192).to_image());
        }
    }
    let mut isolated = json!({"crop":crop,"focus":{"mode":"isolate","path":[Uuid::from_u128(1)]}});
    let (_, alone) = render(&f, doc, isolated.clone()).unwrap();
    assert!(alone == render(&f, single, json!({"crop":crop})).unwrap().1);
    isolated["focus"]["path"] = json!([Uuid::from_u128(2)]);
    let (_, alone) = render(&f, doc, isolated).unwrap();
    assert_eq!(alone.get_pixel(99, 100)[3], 0);
    assert_eq!(alone.get_pixel(100, 100), alone.get_pixel(130, 100));
    // The upper placement must leave no trace once cut away.
    let section = json!({"crop":crop,"section":{"normal":[0,0,1],"offset_mm":0.5,"hatch":false}});
    let (_, cut) = render(&f, doc, section.clone()).unwrap();
    assert!(cut == render(&f, single, section).unwrap().1);
}

#[test]
fn a_steep_continuous_surface_has_no_triangle_outlines() {
    use workspace_kit::ui::thumbnail::{Frame, BASE};
    let frame = Frame {
        width: 128,
        height: 128,
        center: [0.; 2],
        pixels_per_unit: 64.,
        cut: None,
    };
    let indices = [0, 1, 2, 0, 2, 3];
    for corner in [500., 760.] {
        let vertices = [
            [-1., -1., -500.],
            [1., -1., corner],
            [1., 1., 500.],
            [-1., 1., -500.],
        ];
        let plain = frame
            .render(&vertices, &indices, |_| BASE, 200_000)
            .unwrap();
        let model = frame
            .render_model_tile(
                [0..128, 0..128],
                &vertices,
                &indices,
                |_| BASE,
                &[],
                200_000,
            )
            .unwrap();
        assert!(plain == model);
    }
}

#[test]
fn a_bent_handle_renders_at_full_resolution_from_an_oblique_view() {
    let mut f = Fixture::new();
    let (doc, part) = f.document::<modeling_module::ModelingModule>();
    let id = Uuid::from_u128;
    let point = |x, z| SketchPoint {
        pos: Point2D::new(x, z),
        fixed: true,
    };
    let line = |a, b| SketchEntity::Line {
        start: id(a),
        end: id(b),
    };
    let bend = |a, center, b| SketchEntity::Arc {
        start: id(a),
        center: id(center),
        end: id(b),
    };
    let path = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: vec![
            (id(1), point(45., 0.)),
            (id(2), point(45., 22.)),
            (id(3), point(33., 34.)),
            (id(4), point(-33., 34.)),
            (id(5), point(-45., 22.)),
            (id(6), point(-45., 0.)),
            (id(7), point(33., 22.)),
            (id(8), point(-33., 22.)),
        ],
        entities: vec![
            (id(11), line(1, 2)),
            (id(12), bend(2, 7, 3)),
            (id(13), line(3, 4)),
            (id(14), bend(4, 8, 5)),
            (id(15), line(5, 6)),
        ],
        ..Sketch::default()
    };
    let curves = path.entities.iter().map(|(curve, _)| *curve).collect();
    f.step(part, 100, ModelingOperation::Sketch(path));
    f.step(
        part,
        101,
        ModelingOperation::Sweep(Sweep {
            path_sketch: id(100),
            path: curves,
            round: Some(RoundProfile {
                diameter: 20.,
                wall: Some(1.5),
            }),
            ..Sweep::default()
        }),
    );

    // The 90 mm handle's hollow grip projects to long, thin triangles.
    // Charging bounding boxes cost 112 million samples for this view,
    // above the 96 million limit.
    let (_, image) = render_size(
        &f,
        doc,
        json!({
            "view":{"eye":[0.42,-1,0.64],"up":[0,0,1]},
            "crop":{"center_mm":[0,0,12.5],"width_mm":146}
        }),
        1344,
        704,
    )
    .unwrap();
    // Follow the projected centerline across both legs, bends and the bridge.
    for (x, y) in [(290, 270), (320, 134), (672, 182), (1024, 285), (1054, 434)] {
        assert_eq!(image.get_pixel(x, y)[3], 255, "missing grip at {x},{y}");
    }
    assert_eq!(image.get_pixel(672, 352)[3], 0);
}

#[test]
fn the_top_view_shows_the_raised_hub_without_outlining_flat_triangles_or_a_hidden_hub() {
    let mut f = Fixture::new();
    let (doc, part) = f.document::<modeling_module::ModelingModule>();
    let id = Uuid::from_u128;
    for (step, radius, depth) in [(1, 64., 8.), (3, 26., 24.)] {
        let center = id(100 + step);
        f.step(
            part,
            step,
            ModelingOperation::Sketch(Sketch {
                points: vec![(
                    center,
                    SketchPoint {
                        pos: Point2D::new(0., 0.),
                        fixed: true,
                    },
                )],
                entities: vec![(id(200 + step), SketchEntity::Circle { center, radius })],
                ..Sketch::default()
            }),
        );
        f.step(
            part,
            step + 1,
            ModelingOperation::Extrude(Extrude {
                sketch_id: id(step),
                extent: ExtrudeExtent::Blind { depth },
                picked_mode: Some(ExtrudeMode::Add),
                ..Extrude::default()
            }),
        );
    }
    let bolts = (0..8)
        .map(|i| {
            let angle = f64::from(i) * std::f64::consts::FRAC_PI_4;
            Point2D::new(52. * angle.cos(), 52. * angle.sin())
        })
        .collect();
    for (step, diameter, centers) in [(5, 32., vec![Point2D::new(0., 0.)]), (6, 10., bolts)] {
        f.step(
            part,
            step,
            ModelingOperation::Hole(Hole {
                plane: SketchPlane::World(Plane::XY),
                centers,
                kind: HoleKind::Simple { diameter },
                extent: ExtrudeExtent::ThroughAll,
                drill: None,
                ..Hole::default()
            }),
        );
    }
    let (meta, top) = render_size(&f, doc, json!({}), 896, 896).unwrap();
    let scale = meta["mm_per_px"].as_f64().unwrap();
    let material = top.get_pixel(580, 448);
    assert_eq!(material, top.get_pixel(670, 448));
    assert_eq!(top.get_pixel(448, 448)[3], 0);
    let mut ink = 0;
    for (x, y, p) in top.enumerate_pixels() {
        if p[3] == 255 && p[0] < material[0] {
            let r = (f64::from(x) - 447.5).hypot(f64::from(y) - 447.5);
            assert!((r - 26. / scale).abs() < 1.5, "unexpected line at {x},{y}");
            ink += 1;
        }
    }
    assert!(ink > 800, "the ring around the hub is missing");
    let (_, bottom) = render(&f, doc, json!({"view":"bottom"})).unwrap();
    assert!(bottom
        .pixels()
        .all(|p| p[3] == 0 || p.0[..3] == material.0[..3]));
}

#[test]
fn standard_views_match_a_right_handed_camera_and_crop_in_world_mm() {
    let mut f = Fixture::new();
    let (doc, _) = f.part(11.0);
    for (view, eye, up) in [
        ("front", [0, -1, 0], [0, 0, 1]),
        ("back", [0, 1, 0], [0, 0, 1]),
        ("right", [1, 0, 0], [0, 0, 1]),
        ("left", [-1, 0, 0], [0, 0, 1]),
        ("top", [0, 0, 1], [0, 1, 0]),
        ("bottom", [0, 0, -1], [0, -1, 0]),
        ("isometric", [1, -1, 1], [0, 0, 1]),
    ] {
        let (meta, image) = render(&f, doc, json!({"view":view})).unwrap();
        let (_, custom) = render(&f, doc, json!({"view":{"eye":eye,"up":up}})).unwrap();
        assert!(image == custom, "camera differs from {view}");
        assert_eq!(image.get_pixel(100, 100)[3], 255);
        assert_eq!(image.get_pixel(0, 0)[3], 0);
        assert_eq!(meta["projection"], "orthographic");
    }
    let (meta, crop) = render(
        &f,
        doc,
        json!({"crop":{"center_mm":[11.0,0.5,0.0],"width_mm":0.5}}),
    )
    .unwrap();
    assert_eq!(meta["mm_per_px"], 0.0025);
    assert_eq!(crop.get_pixel(20, 50)[3], 0);
    assert_eq!(crop.get_pixel(120, 50)[3], 255);
    assert!(render(&f, doc, json!({"crop":{"center_mm":[0,0,0],"width_mm":1}})).is_err());
}

fn drilled_cube(f: &mut Fixture) -> (DocumentId, DataId) {
    let (doc, data) = f.part(0.0);
    f.step(
        data,
        3,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.5, 0.5)],
            kind: HoleKind::Simple { diameter: 0.4 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            size: None,
            thread: None,
            concentric: None,
            along: None,
            cylinder: None,
        }),
    );
    (doc, data)
}

#[test]
fn a_section_caps_material_leaves_a_hole_open_and_flips_the_kept_side() {
    let mut f = Fixture::new();
    let (doc, _) = drilled_cube(&mut f);
    let section = |normal: [i32; 3], offset: f64, flip: bool, hatch: bool| {
        render(
            &f,
            doc,
            json!({"section":{"normal":normal,"offset_mm":offset,"flip":flip,"hatch":hatch}}),
        )
    };
    let (_, cut) = section([0, 0, 2], 0.5, false, true).unwrap();
    assert_eq!(cut.get_pixel(100, 100)[3], 0);
    // Keep the original single-body ink, paper and 12 px repeat.
    for x in [20, 32, 44] {
        assert_eq!(cut.get_pixel(x, 100).0, [67, 70, 86, 255]);
        assert_eq!(cut.get_pixel(x + 6, 100).0, [216, 219, 236, 255]);
    }
    let band = |x| cut.get_pixel(x, 100)[0];
    assert!((25..45).any(|x| band(x) > 200));
    assert!((25..45).any(|x| band(x) < 100));
    let (_, plain) = section([0, 0, 1], 0.5, false, false).unwrap();
    assert!((25..45).all(|x| plain.get_pixel(x, 100)[0] > 200));
    for flip in [false, true] {
        let (_, half) = section([1, 0, 0], 0.5, flip, true).unwrap();
        assert_eq!(half.get_pixel(30, 100)[3] == 0, flip);
        assert_eq!(half.get_pixel(170, 100)[3] == 255, flip);
    }
    assert!(section([0, 0, 1], 0.0, false, true).is_err());
    let (_, tangent) = section([0, 0, 1], 1.0, false, true).unwrap();
    assert!(tangent == render(&f, doc, json!({})).unwrap().1);
}

// On a patch of cut material, every sample (including the antialiasing)
// repeats along the hatch and changes across it.
fn assert_diagonal(image: &RgbaImage, x: u32, y: u32, reverse: bool) {
    let band = x..x + 36;
    assert!(band.clone().any(|i| image.get_pixel(i, y)[0] < 100));
    assert!(band.clone().any(|i| image.get_pixel(i, y)[0] > 200));
    for i in band {
        let next = if reverse { i + 3 } else { i - 3 };
        assert_eq!(image.get_pixel(i, y), image.get_pixel(next, y + 3));
    }
}

#[test]
fn touching_copies_keep_opposite_hatches_across_holes_crops_and_tiles() {
    let mut f = Fixture::new();
    let (single, part) = drilled_cube(&mut f);
    let nested = f.assembly();
    f.place(nested, 3, part, 0.);
    let (doc, root) = f.document::<AssemblyModule>();
    f.place(root, 4, nested, 0.);
    f.place(root, 5, nested, 1.);
    let options = json!({
        "section":{"normal":[0,0,1],"offset_mm":0.5},
        "crop":{"center_mm":[1.05,0.55,0],"width_mm":2.4}
    });
    let draw = |doc, options| render_size(&f, doc, options, 480, 260).unwrap().1;
    let full = draw(doc, options.clone());
    // At 200 pixels per mm the seam falls between columns 229 and 230.
    for x in [130, 330] {
        assert_eq!(full.get_pixel(x, 140)[3], 0);
    }
    for x in [229, 230] {
        assert!((40..240).all(|y| full.get_pixel(x, y)[3] == 255));
    }
    for x in [40, 185] {
        assert_diagonal(&full, x, 140, false);
        assert_diagonal(&full, x + 200, 140, true);
    }
    let left = draw(single, options.clone());
    assert!((0..230).all(|x| (0..260).all(|y| full.get_pixel(x, y) == left.get_pixel(x, y))));

    let mut tiled = options.clone();
    tiled["tile"] = json!({"full_width_px":480,"full_height_px":260,"x_px":111,"y_px":75});
    let (_, tile) = render_size(&f, doc, tiled, 277, 170).unwrap();
    assert!(tile == image::imageops::crop_imm(&full, 111, 75, 277, 170).to_image());

    let mut focused = options.clone();
    let id = Uuid::from_u128;
    focused["focus"] = json!({"mode":"isolate","path":[id(5),id(3)],"body_step":id(2)});
    let right = draw(doc, focused.clone());
    assert_eq!(right.get_pixel(220, 140)[3], 0);
    assert!((230..480).all(|x| (0..260).all(|y| full.get_pixel(x, y) == right.get_pixel(x, y))));
    focused["focus"]["mode"] = json!("highlight");
    let lit = draw(doc, focused);
    assert!((240..275).all(|x| lit.get_pixel(x, 140)[0] > lit.get_pixel(x, 140)[2]));
    assert_eq!(lit.get_pixel(220, 140), full.get_pixel(220, 140));

    let mut plain = options;
    plain["section"]["hatch"] = json!(false);
    let unhatched = draw(doc, plain);
    assert!((195..265).all(|x| unhatched.get_pixel(x, 140)[0] > 200));
}

#[test]
fn bodies_in_one_part_have_their_own_hatches_even_when_focusing_one() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    f.bar(data, [1., 2.], 3, ExtrudeMode::NewBody);
    let mut options = json!({
        "section":{"normal":[0,0,1],"offset_mm":0.5},
        "crop":{"center_mm":[1.,0.5,0],"width_mm":2.5}
    });
    let (_, both) = render(&f, doc, options.clone()).unwrap();
    assert_diagonal(&both, 40, 100, false);
    assert_diagonal(&both, 120, 100, true);
    options["focus"] = json!({"mode":"isolate","body_step":Uuid::from_u128(4)});
    let (_, second) = render(&f, doc, options).unwrap();
    assert_eq!(second.get_pixel(50, 100)[3], 0);
    assert!((100..200).all(|x| (0..200).all(|y| both.get_pixel(x, y) == second.get_pixel(x, y))));

    // The second placement starts after both bodies of the first one.
    let (doc, root) = f.document::<AssemblyModule>();
    f.place(root, 5, data, 0.);
    f.place(root, 6, data, 2.);
    let options = json!({
        "section":{"normal":[0,0,1],"offset_mm":0.5},
        "crop":{"center_mm":[2.,0.5,0],"width_mm":5.}
    });
    let (_, four) = render_size(&f, doc, options, 400, 160).unwrap();
    for (x, reverse, spacing) in [
        (60, false, 12),
        (140, true, 12),
        (220, false, 16),
        (300, true, 16),
    ] {
        assert_diagonal(&four, x, 80, reverse);
        assert!((x..x + 36).all(|i| four.get_pixel(i, 80) == four.get_pixel(i + spacing, 80)));
    }
}

#[test]
fn focus_distinguishes_repeated_placements_and_preserves_world_coordinates() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.0);
    let nested = f.assembly();
    f.place(nested, 3, part, 1.0);
    let (doc, root) = f.document::<AssemblyModule>();
    f.place(root, 4, nested, 0.0);
    f.place(root, 5, nested, 2.0);
    let id = Uuid::from_u128;
    let focus = |mode: &str| {
        render(
            &f,
            doc,
            json!({"focus":{"mode":mode,"path":[id(5),id(3)],"body_step":id(2)}}),
        )
        .unwrap()
    };
    let (full, highlight) = focus("highlight");
    let left = highlight.get_pixel(40, 100);
    let right = highlight.get_pixel(160, 100);
    assert!(left[2] > left[0] && right[0] > right[2]);
    for mode in ["fit", "isolate"] {
        let (meta, image) = focus(mode);
        assert_eq!(meta["center_mm"], json!([3.5, 0.5, 0.5]));
        assert!(meta["mm_per_px"].as_f64().unwrap() < full["mm_per_px"].as_f64().unwrap());
        assert_eq!(image.get_pixel(100, 100)[3], 255);
    }
    let (_, alone) = render(
        &f,
        doc,
        json!({
            "focus":{"mode":"isolate","path":[id(4)]},
            "crop":{"center_mm":[2.5,0.5,0],"width_mm":4}
        }),
    )
    .unwrap();
    assert_eq!(alone.get_pixel(50, 100)[3], 255);
    assert_eq!(alone.get_pixel(150, 100)[3], 0);
    for focus in [
        json!({"path":[id(3)]}),
        json!({"body_step":id(2)}),
        json!({"path":[id(4),id(3)],"body_step":id(9)}),
    ] {
        let mut options = json!({"focus":focus});
        options["focus"]["mode"] = json!("highlight");
        assert!(render(&f, doc, options).is_err());
    }
}

#[test]
fn rendering_a_saved_explosion_moves_only_the_named_copy_and_its_children() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.0);
    let nested = f.assembly();
    f.place(nested, 3, part, 1.0);
    let (doc, root) = f.document::<AssemblyModule>();
    let (other, reference) = f.document::<AssemblyModule>();
    for (data, x) in [(root, 2.), (reference, 5.)] {
        f.place(data, 4, nested, 0.);
        f.place(data, 5, nested, x);
    }
    let id = Uuid::from_u128;
    let explosion = id(6);
    f.change(root, common::pulled_apart(explosion, 5, [3., 0., 0.]));
    let (meta, together) = render(&f, doc, json!({})).unwrap();
    assert!(meta.get("explosion").is_none());
    assert_eq!(meta["center_mm"], json!([2.5, 0.5, 0.5]));
    // Compare every pixel and coordinate with a second Assembly in
    // which the moving copy really stands 3 mm farther to the right.
    for options in [
        json!({}),
        json!({"view":"isometric", "focus":{"path":[id(5),id(3)],"mode":"highlight"}}),
        json!({"focus":{"path":[id(5)],"mode":"fit"}}),
        json!({"focus":{"path":[id(5),id(3)],"body_step":id(2),"mode":"isolate"}}),
        // A world plane through the new location must cut the moved copy.
        json!({"view":"right","focus":{"path":[id(5)],"mode":"isolate"},
            "section":{"normal":[1,0,0],"offset_mm":6.5}}),
        json!({"crop":{"center_mm":[6.5,0.5,0.5],"width_mm":2.},
            "section":{"normal":[0,0,1],"offset_mm":0.5},
            "tile":{"full_width_px":317,"full_height_px":255,"x_px":111,"y_px":47}}),
    ] {
        let (expected, pixels) = render(&f, other, options.clone()).unwrap();
        let mut apart = options;
        apart["explosion"] = json!(explosion);
        let (mut actual, image) = render(&f, doc, apart).unwrap();
        assert_eq!(
            actual.as_object_mut().unwrap().remove("explosion"),
            Some(json!(explosion))
        );
        assert!(pixels.pixels().any(|p| p[3] != 0));
        assert!(image == pixels);
        assert!(actual == expected);
    }
    let (after, image) = render(&f, doc, json!({})).unwrap();
    assert!(image == together);
    assert!(after == meta);
}

#[test]
fn a_missing_or_incomplete_explosion_never_returns_an_assembled_image() {
    let mut f = Fixture::new();
    let (source, part) = f.part(0.0);
    let (doc, data) = f.document::<AssemblyModule>();
    f.place(data, 4, part, 0.);
    let id = Uuid::from_u128;
    let explosion = id(8);
    let options = json!({"explosion":explosion});
    assert!(render(&f, source, options.clone()).is_err());
    assert!(matches!(
        render(&f, doc, options.clone()),
        Err(Error::Stale)
    ));
    let AssemblyTransaction::AddExplosion(mut saved) =
        common::pulled_apart(explosion, 4, [3., 0., 0.])
    else {
        unreachable!()
    };
    saved.steps[0].instances.insert(id(9));
    f.change(data, AssemblyTransaction::AddExplosion(saved));
    assert!(matches!(render(&f, doc, options), Err(Error::Stale)));
    assert!(render(&f, doc, json!({})).is_ok());
}

#[test]
fn exploded_images_use_the_same_step_and_placement_limits_as_drawings() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (doc, data) = f.document::<AssemblyModule>();
    for i in 0_u32..33 {
        f.place(data, 10 + u128::from(i), part, f64::from(i) * 2.);
    }
    for (number, count, per_step, extra, allowed) in [
        (100, 64, 4, false, true),
        (101, 65, 1, false, false),
        (102, 64, 4, true, false),
        (103, 1, 32, false, true),
        (104, 1, 33, false, false),
    ] {
        let explosion = Uuid::from_u128(number);
        let AssemblyTransaction::AddExplosion(mut saved) =
            common::pulled_apart(explosion, 10, [0., 1., 0.])
        else {
            unreachable!()
        };
        let mut step = saved.steps.pop().unwrap();
        step.instances = (10..10 + per_step).map(Uuid::from_u128).collect();
        saved.steps = (0..count)
            .map(|i| {
                let mut item = step.clone();
                item.id = Uuid::from_u128(1000 * number + i);
                item
            })
            .collect();
        if extra {
            saved.steps[0]
                .instances
                .insert(Uuid::from_u128(10 + per_step));
        }
        f.change(data, AssemblyTransaction::AddExplosion(saved));
        let result = render(&f, doc, json!({"explosion":explosion}));
        if allowed {
            assert_eq!(result.unwrap().0["explosion"], json!(explosion));
        } else {
            assert!(matches!(&result, Err(e) if e.limit().is_some()), "{number}");
        }
    }
}
