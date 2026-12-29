#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;

use assembly_module::AssemblyModule;
use common::Fixture;
use desktop_mcp::policy::{Call, Error};
use image::RgbaImage;
use model_cache::ModelCache;
use modeling_module::operation::{
    extrude::ExtrudeExtent,
    hole::{Hole, HoleKind},
    sketch::{Plane, Point2D, SketchPlane},
    ModelingOperation,
};
use project::DocumentId;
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
    let mut args = json!({"grant":Uuid::new_v4(),"document":document,"width_px":width,"height_px":height,"view":"top"});
    args.as_object_mut()
        .unwrap()
        .extend(options.as_object().unwrap().clone());
    let call = Call::parse("render", args)?;
    let mut project = f.project().fork_replica(f.project().user());
    let history = project.log_len();
    let result = design::execute(
        &mut project,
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
    assert_eq!(image.dimensions(), (width, height));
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

#[test]
fn a_section_caps_material_leaves_a_hole_open_and_flips_the_kept_side() {
    let mut f = Fixture::new();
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
    let section = |normal: [i32; 3], offset: f64, flip: bool, hatch: bool| {
        render(
            &f,
            doc,
            json!({"section":{"normal":normal,"offset_mm":offset,"flip":flip,"hatch":hatch}}),
        )
    };
    let (_, cut) = section([0, 0, 2], 0.5, false, true).unwrap();
    assert_eq!(cut.get_pixel(100, 100)[3], 0);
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
