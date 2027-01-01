//! Reference images in the picture of a Part, and the way from its pixels to a sketch.
use super::{claimed_png, design, render, render_size, Fixture};
use assembly_module::{
    assembly::{AssemblyTransaction, InlinePart},
    AssemblyModule,
};
use desktop_mcp::policy::{Call, Tool};
use image::RgbaImage;
use model_cache::ModelCache;
use modeling_module::{
    operation::{
        reference_image::ReferenceImage,
        sketch::{Plane, SketchPlane},
        ModelingOperation,
    },
    persistent_data::ModelingTransaction,
};
use modeling_workspace::viewport::reference_images::hold_decoding;
use project::{Attachment, DataId, DocumentId};
use serde_json::{json, Value};
use std::{collections::BTreeSet, io::Cursor, sync::Arc};
use uuid::Uuid;

const STEP: u128 = 50;
const PAPER: [u8; 3] = [210; 3];

fn png(image: &image::RgbImage) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    let written = image.write_to(&mut bytes, image::ImageFormat::Png);
    written.unwrap();
    bytes.into_inner()
}

/// A plain picture with a red square from (28, 6) to (32, 10).
fn marked() -> Vec<u8> {
    png(&image::RgbImage::from_fn(40, 20, |x, y| {
        let mark = (28..32).contains(&x) && (6..10).contains(&y);
        image::Rgb(if mark { [255, 0, 0] } else { PAPER })
    }))
}

/// The middle of the red square in the picture's pixels.
const MARK: [f64; 2] = [30., 8.];

fn on(plane: SketchPlane) -> ReferenceImage {
    ReferenceImage {
        image: project::AttachmentId::of(b""),
        pixels: [40, 20],
        plane,
        center: [0.5, 0.5],
        rotation_deg: 0.,
        width: 4.,
        flipped: false,
        opacity: 100.,
    }
}

fn place(f: &mut Fixture, data: DataId, step: u128, bytes: Vec<u8>, mut image: ReferenceImage) {
    image.image = f.attach(Arc::new(Attachment::new(bytes)));
    f.step(data, step, ModelingOperation::ReferenceImage(image));
}

/// A Part with a cube of 1 mm from the origin and the marked picture.
fn with(image: ReferenceImage) -> (Fixture, DocumentId, DataId) {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    place(&mut f, data, STEP, marked(), image);
    (f, doc, data)
}

/// The middle of what is red, from the top left corner of the picture.
fn red(picture: &RgbaImage) -> [f64; 2] {
    let mut sum = [0.; 3];
    for (x, y, pixel) in picture.enumerate_pixels() {
        let share = f64::from(pixel[0].saturating_sub(pixel[1])) * f64::from(pixel[3]);
        sum[0] += share * (f64::from(x) + 0.5);
        sum[1] += share * (f64::from(y) + 0.5);
        sum[2] += share;
    }
    assert!(sum[2] > 0., "the mark shows");
    [sum[0] / sum[2], sum[1] / sum[2]]
}

/// What `map` of a row says about the point `at` of the picture, by the rule in the manual.
fn mapped(map: &Value, at: [f64; 2]) -> [f64; 2] {
    let of = |key: &str, i: usize| map[key][i].as_f64().unwrap();
    [0, 1].map(|i| {
        of("at_top_left", i) + at[0] * of("per_px_right", i) + at[1] * of("per_px_down", i)
    })
}

fn vector(of: &Value) -> nalgebra::Vector3<f64> {
    serde_json::from_value(of.clone()).unwrap()
}

fn near(found: [f64; 2], wanted: [f64; 2], within: f64) {
    let away = (found[0] - wanted[0]).hypot(found[1] - wanted[1]);
    assert!(away < within, "{found:?} is not {wanted:?}");
}

fn row(meta: &Value) -> &Value {
    let rows = meta["images"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["step"], json!(Uuid::from_u128(STEP)));
    &rows[0]
}

#[test]
fn a_pixel_leads_to_the_photo_and_to_the_sketch() {
    let turned = ReferenceImage {
        rotation_deg: 25.,
        center: [3., -2.],
        ..on(SketchPlane::World(Plane::XZ).with_offset(1.5))
    };
    let mirrored = ReferenceImage {
        flipped: true,
        rotation_deg: -100.,
        ..on(SketchPlane::World(Plane::YZ))
    };
    let straight = json!({"image":Uuid::from_u128(STEP)});
    for (image, tilted) in [
        (on(SketchPlane::World(Plane::XY)), json!("top")),
        (turned, json!({"eye":[1,-2,0.7],"up":[0.2,0,1]})),
        (mirrored, json!({"eye":[-3,1,2],"up":[0,1,1]})),
    ] {
        let sketch = image.at_pixel(MARK);
        let (f, doc, _) = with(image);
        for (view, more) in [
            (&straight, json!({})),
            (&tilted, json!({})),
            (
                &tilted,
                json!({"tile":{"full_width_px":900,"full_height_px":700,"x_px":13,"y_px":7}}),
            ),
        ] {
            let (width, height) = if more["tile"].is_null() {
                (400, 300)
            } else {
                (880, 690)
            };
            let mut options = json!({"view":view,"images":"over"});
            options
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            let (meta, picture) = render_size(&f, doc, options, width, height).unwrap();
            let (at, row) = (red(&picture), row(&meta));
            assert_eq!(row["pixels"], json!([40, 20]));
            // A pixel of the photo is 0.1 mm wide.
            near(mapped(&row["image_px"], at), MARK, 0.1);
            let found = mapped(&row["sketch_mm"], at);
            near(found, sketch, 0.01);
            // That point of the image's frame shows at this point of the picture.
            let [origin, across, up] =
                ["origin_mm", "x", "y"].map(|key| vector(&row["frame"][key]));
            let world = origin + across * found[0] + up * found[1];
            let away = (world - vector(&meta["center_mm"])) / meta["mm_per_px"].as_f64().unwrap();
            let shown = [
                f64::from(width) / 2. + away.dot(&vector(&meta["right"])),
                f64::from(height) / 2. - away.dot(&vector(&meta["up"])),
            ];
            near(shown, at, 1e-6);
        }
    }
}

/// A flipped image is seen from behind its plane, where its file reads right too.
#[test]
fn the_straight_view_shows_the_photo_upright() {
    for (flipped, turn) in [(false, 70.), (true, 70.), (true, 0.)] {
        let turned = ReferenceImage {
            rotation_deg: turn,
            flipped,
            ..on(SketchPlane::World(Plane::XZ))
        };
        let (f, doc, _) = with(turned);
        let view = json!({"image":Uuid::from_u128(STEP)});
        // From behind, the cube stands in front of the photo.
        let images = if flipped { "over" } else { "outlines" };
        let options = json!({"view":view,"images":images});
        let (meta, picture) = render_size(&f, doc, options, 400, 200).unwrap();
        assert_eq!(meta["view"], view);
        let map = &row(&meta)["image_px"];
        let per = |key: &str, i: usize| map[key][i].as_f64().unwrap();
        assert!(per("per_px_right", 0) > 0. && per("per_px_down", 1) > 0.);
        assert!(per("per_px_right", 1).abs() < 1e-9 && per("per_px_down", 0).abs() < 1e-9);
        // The mark is in the upper right quarter of the photo.
        let [x, y] = red(&picture);
        assert!(x > 200. && y < 100., "flipped {flipped}: {x}, {y}");
        // Nothing but the mark is red where the photo covers the cube and its outlines.
        if flipped {
            near(mapped(map, [x, y]), MARK, 0.1);
        }

        let other = json!({"view":{"image":Uuid::from_u128(2)}});
        assert!(render(&f, doc, other).is_err());
    }
}

/// The picture of a part modeled in an Assembly has its photo in the part's own coordinates, and
/// the one of the Assembly has none.
#[test]
fn a_part_modeled_inside_shows_its_own_photo() {
    let mut f = Fixture::new();
    let (doc, root) = f.document::<AssemblyModule>();
    let [traced, sibling] = [1, 2].map(|id| {
        let data = f.inline_part(doc);
        let name = "Inside".into();
        f.change(
            root,
            AssemblyTransaction::AddInlinePart(InlinePart { data, name }),
        );
        f.place(root, id, data, 20.);
        data
    });
    let image = on(SketchPlane::World(Plane::XZ));
    let sketch = image.at_pixel(MARK);
    place(&mut f, traced, STEP, marked(), image);
    let straight = json!({"image":Uuid::from_u128(STEP)});
    let options = json!({"inline_part":traced,"view":straight,"images":"over"});
    let (meta, picture) = render(&f, doc, options).unwrap();
    let (at, map) = (red(&picture), row(&meta));
    near(mapped(&map["image_px"], at), MARK, 0.1);
    near(mapped(&map["sketch_mm"], at), sketch, 0.03);
    assert_eq!(vector(&map["frame"]["origin_mm"]).norm(), 0.);

    for more in [json!({}), json!({"inline_part":sibling})] {
        assert!(render(&f, doc, more.clone())
            .unwrap()
            .0
            .get("images")
            .is_none());
        let mut onto = more;
        onto["view"] = straight.clone();
        assert!(render(&f, doc, onto).is_err());
    }
}

/// The picture of a cube with the photo in the middle of its height, seen from above, at a
/// place above the cube and one beside it.
fn both(f: &Fixture, doc: DocumentId, images: Option<&str>) -> (Value, [[u8; 4]; 2]) {
    let mut options = json!({"crop":{"center_mm":[0.5,0.5,0],"width_mm":4}});
    if let Some(images) = images {
        options["images"] = json!(images);
    }
    let (meta, picture) = render(f, doc, options).unwrap();
    // Away from the mark and from every edge.
    (
        meta,
        [[110, 110], [40, 110]].map(|[x, y]| picture.get_pixel(x, y).0),
    )
}

#[test]
fn bodies_and_photos_cover_each_other_as_asked() {
    let half = ReferenceImage {
        opacity: 60.,
        ..on(SketchPlane::World(Plane::XY).with_offset(0.5))
    };
    let (mut f, doc, data) = with(half);
    let (none, [body, empty]) = both(&f, doc, Some("none"));
    assert!(none.get("images").is_none() && empty[3] == 0);
    let (meta, shown) = both(&f, doc, None);
    assert_eq!(row(&meta)["opacity"], 60.);
    let [r, g, b] = PAPER;
    assert_eq!(
        shown,
        [body, [r, g, b, 153]],
        "the body hides the photo below its top"
    );
    assert!(both(&f, doc, Some("shown")).1 == shown);

    let (_, [mixed, beside]) = both(&f, doc, Some("over"));
    assert_eq!(beside, [r, g, b, 128]);
    for i in 0..3 {
        let middle = u8::midpoint(body[i], PAPER[i]);
        assert!(mixed[i].abs_diff(middle) <= 1, "{mixed:?}");
    }
    assert_eq!(both(&f, doc, Some("outlines")).1, [[r, g, b, 255]; 2]);

    // The four edges of the cube's top lie on the photo, and nothing else does.
    let options = json!({"images":"outlines","crop":{"center_mm":[0.5,0.5,0],"width_mm":4}});
    let (_, picture) = render(&f, doc, options).unwrap();
    let line = |pixel: &image::Rgba<u8>| pixel[0] > 215 && pixel[1] < 120 && pixel[2] > 130;
    for (x, y, pixel) in picture.enumerate_pixels() {
        let near_edge = |at: u32, other: u32| {
            (at.abs_diff(75) <= 2 || at.abs_diff(125) <= 2) && (73..=127).contains(&other)
        };
        assert!(
            !line(pixel) || near_edge(x, y) || near_edge(y, x),
            "{x}, {y}"
        );
    }
    for at in [[75, 100], [125, 100], [100, 75], [100, 125]] {
        let close = |d: u32| {
            let [x, y] = if at[0] == 100 {
                [100, at[1] + d - 2]
            } else {
                [at[0] + d - 2, 100]
            };
            line(picture.get_pixel(x, y))
        };
        assert!((0..5).any(close), "no edge at {at:?}");
    }

    // On the top of the cube it covers the face, as a sticker does.
    let placed = on(SketchPlane::World(Plane::XY).with_offset(1.));
    place(&mut f, data, STEP + 1, marked(), placed);
    assert_eq!(both(&f, doc, None).1[0], [r, g, b, 255]);
}

#[test]
fn a_part_with_only_a_photo_can_be_looked_at() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<modeling_module::ModelingModule>();
    assert!(render(&f, doc, json!({})).is_err());
    let image = on(SketchPlane::World(Plane::XY));
    place(&mut f, data, STEP, marked(), image);
    let (meta, picture) = render(&f, doc, json!({})).unwrap();
    near(mapped(&row(&meta)["image_px"], red(&picture)), MARK, 0.1);
    // The whole photo fits, with room around it.
    assert!((meta["mm_per_px"].as_f64().unwrap() - 4. / 180.).abs() < 1e-9);
    let none = json!({"images":"none"});
    assert!(render(&f, doc, none).is_err());
}

#[test]
fn a_photo_from_its_edge_or_without_a_readable_file_says_so() {
    let (f, doc, _) = with(on(SketchPlane::World(Plane::XY)));
    let (meta, _) = render(&f, doc, json!({"view":"front"})).unwrap();
    assert_eq!(row(&meta)["edge_on"], true);
    assert!(row(&meta).get("image_px").is_none());

    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let image = on(SketchPlane::World(Plane::XY));
    place(&mut f, data, STEP, vec![1, 2, 3], image.clone());
    f.step(data, STEP + 1, ModelingOperation::ReferenceImage(image));
    let (meta, picture) = render(&f, doc, json!({"images":"outlines"})).unwrap();
    let rows = meta["images"].as_array().unwrap();
    assert!(rows[0]["problem"]
        .as_str()
        .unwrap()
        .contains("can't be read"));
    assert_eq!(rows[1]["problem"], "The image file is missing.");
    assert!(
        picture.pixels().any(|pixel| pixel[3] != 0),
        "the cube still shows"
    );
}

#[test]
fn a_body_on_its_own_has_no_photo_unless_asked() {
    let (f, doc, _) = with(on(SketchPlane::World(Plane::XY)));
    let focus = json!({"mode":"isolate","body_step":Uuid::from_u128(2)});
    let (meta, _) = render(&f, doc, json!({"focus":focus})).unwrap();
    assert!(meta.get("images").is_none());
    let (meta, _) = render(&f, doc, json!({"focus":focus,"images":"over"})).unwrap();
    assert!(meta.get("images").is_some());
}

/// Noise, the worst a photo can be for a PNG.
fn noise(width: u32, height: u32) -> Vec<u8> {
    let mut state = 1_u32;
    png(&image::RgbImage::from_fn(width, height, |_, _| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [_, r, g, b] = state.to_be_bytes();
        image::Rgb([r, g, b])
    }))
}

#[test]
fn a_large_photo_fits_the_reply_and_says_what_it_lost() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let mut image = on(SketchPlane::World(Plane::XY));
    image.pixels = [2100, 1050];
    let file = Arc::new(Attachment::new(noise(2100, 1050)));
    image.image = f.attach(Arc::clone(&file));
    f.step(data, STEP, ModelingOperation::ReferenceImage(image));
    // One pixel of the picture for each of the photo.
    let crop = json!({"center_mm":[0.5,0.5,0],"width_mm":2});
    let options = json!({"images":"outlines","crop":crop});
    let (first, picture) = render_size(&f, doc, options.clone(), 1024, 1024).unwrap();
    assert!(first.to_string().len() < desktop_mcp::transport::MAX_REPLY);
    let shades: BTreeSet<_> = picture.pixels().map(|pixel| pixel[0]).collect();
    assert!((4..128).contains(&shades.len()), "{} shades", shades.len());
    // The assistant can tell the bands from the photo.
    assert_eq!(first["colors_reduced"], true);
    let (small, _) = render_size(&f, doc, options, 64, 64).unwrap();
    assert!(small.get("colors_reduced").is_none());
}

#[test]
fn a_suppressed_photo_is_gone() {
    let (mut f, doc, data) = with(on(SketchPlane::World(Plane::XY)));
    let (step_id, suppressed) = (Uuid::from_u128(STEP), true);
    f.modeling(
        data,
        ModelingTransaction::Suppress {
            step_id,
            suppressed,
        },
    );
    let (meta, _) = render(&f, doc, json!({})).unwrap();
    assert!(meta.get("images").is_none());
}

/// The answer to `options` when the person hides the image of [`STEP`].
fn hidden(f: &Fixture, doc: DocumentId, options: &Value) -> String {
    let mut args = json!({"grant":Uuid::new_v4(),"document":doc,"view":"top"});
    args.as_object_mut()
        .unwrap()
        .extend(options.as_object().unwrap().clone());
    let call = Call::parse("render", args).unwrap();
    let Tool::Render(mut request) = call.tool().clone() else {
        unreachable!()
    };
    request.hidden_images.insert(Uuid::from_u128(STEP));
    let mut project = f.project().fork_replica(f.project().user());
    let cache = model_cache::ModelCache::new(modules::kinds());
    let tool = Tool::Render(request);
    let refused = design::execute(&mut project, &tool, &cache, Default::default());
    refused.unwrap_err().to_string()
}

#[test]
fn a_picture_without_anything_in_it_says_why_no_image_shows() {
    let only = |bytes: Vec<u8>, image: ReferenceImage| {
        let mut f = Fixture::new();
        let (doc, data) = f.document::<modeling_module::ModelingModule>();
        place(&mut f, data, STEP, bytes, image);
        (f, doc)
    };
    let flat = || on(SketchPlane::World(Plane::XY));
    let why = |(f, doc): &(Fixture, DocumentId), options: Value| {
        render(f, *doc, options).unwrap_err().to_string()
    };
    let fine = only(marked(), flat());
    let straight = json!({"view":{"image":Uuid::from_u128(STEP)}});
    for options in [json!({}), straight] {
        let said = hidden(&fine.0, fine.1, &options);
        assert!(said.contains("The person hides"), "{said}");
    }
    let said = why(&fine, json!({"view":"front"}));
    assert!(said.contains("from its edge"), "{said}");
    // Nothing is known of an image beside the crop.
    let beside = json!({"crop":{"center_mm":[500,0,0],"width_mm":4}});
    assert!(why(&fine, beside).contains("Check the crop"));

    let clear = ReferenceImage {
        opacity: 0.,
        ..flat()
    };
    let said = why(&only(marked(), clear), json!({}));
    assert!(said.contains("fully transparent"), "{said}");
    let said = why(&only(vec![1, 2, 3], flat()), json!({}));
    assert!(said.contains("can't be read"), "{said}");
    // The window shows an image of this size.
    let huge = claimed_png::claiming(10_000, 14_000);
    let said = why(&only(huge, flat()), json!({}));
    assert!(said.contains("10000 x 14000"), "{said}");
}

#[test]
fn only_an_image_in_the_picture_is_read() {
    // A file that can't be read says so once it is.
    let said = |opacity, options: Value| {
        let mut f = Fixture::new();
        let (doc, data) = f.part(0.);
        let image = ReferenceImage {
            opacity,
            ..on(SketchPlane::World(Plane::XY))
        };
        place(&mut f, data, STEP, vec![1, 2, 3], image);
        let (meta, _) = render(&f, doc, options).unwrap();
        row(&meta).get("problem").is_some()
    };
    // The image reaches from X = -1.5 to 2.5.
    let near_it = json!({"crop":{"center_mm":[0.5,0.5,0],"width_mm":2}});
    assert!(said(100., near_it.clone()));
    assert!(!said(0., near_it));
    assert!(said(0., json!({"images":"outlines"})));
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    f.bar(
        data,
        [9., 10.],
        20,
        modeling_module::operation::extrude::ExtrudeMode::NewBody,
    );
    place(
        &mut f,
        data,
        STEP,
        vec![1, 2, 3],
        on(SketchPlane::World(Plane::XY)),
    );
    let beside = json!({"crop":{"center_mm":[9.5,0.5,0],"width_mm":2}});
    let (meta, _) = render(&f, doc, beside).unwrap();
    assert!(row(&meta).get("problem").is_none());
}

#[test]
fn images_that_cover_the_picture_too_often_are_named() {
    let pile = |opacity| {
        let mut f = Fixture::new();
        let (doc, data) = f.part(0.);
        for step in 0..24 {
            let image = ReferenceImage {
                opacity,
                ..on(SketchPlane::World(Plane::XY).with_offset(-1.))
            };
            place(&mut f, data, STEP + step, marked(), image);
        }
        (f, doc)
    };
    let draw = |(f, doc): &(Fixture, DocumentId), images| {
        let crop = json!({"center_mm":[0.5,0.5,0],"width_mm":1.5});
        render_size(f, *doc, json!({"crop":crop,"images":images}), 1024, 1024)
    };
    let covered = pile(100.);
    let said = draw(&covered, "shown").unwrap_err().to_string();
    assert!(said.contains("Set images to none"), "{said}");
    assert!(draw(&covered, "none").is_ok());
    assert!(draw(&pile(0.), "shown").is_ok());
}

#[test]
fn a_picture_shows_no_more_images_than_it_lists() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let red = png(&image::RgbImage::from_pixel(8, 8, image::Rgb([255, 0, 0])));
    // A row of 40, 2 mm apart from X = 2 on, right of the cube.
    for place_in_row in 0..40 {
        let image = ReferenceImage {
            pixels: [8, 8],
            center: [f64::from(place_in_row).mul_add(2., 3.), 0.5],
            width: 1.,
            ..on(SketchPlane::World(Plane::XY))
        };
        let step = STEP + place_in_row as u128;
        place(&mut f, data, step, red.clone(), image);
    }
    let crop = json!({"center_mm":[42,0.5,0],"width_mm":80});
    let (_, picture) = render_size(&f, doc, json!({"crop":crop}), 640, 64).unwrap();
    let shown = (0..40).filter(|i| {
        let [r, g, _, _] = picture.get_pixel(8 + 16 * i, 32).0;
        r > 200 && g < 60
    });
    assert_eq!(shown.count(), 32);
}

#[test]
fn no_image_decodes_once_nobody_takes_the_picture() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let beside = |x| ReferenceImage {
        center: [x, 0.5],
        ..on(SketchPlane::World(Plane::XY))
    };
    // Files that can't be read say so once they were.
    place(&mut f, data, STEP, vec![1, 2, 3], beside(3.));
    place(&mut f, data, STEP + 1, vec![4, 5, 6], beside(8.));
    let mut project = f.project().fork_replica(f.project().user());
    let cache = ModelCache::new(modules::kinds());
    let mut read = |images: &str, cache: &ModelCache| {
        let args = json!({"grant":Uuid::new_v4(),"document":doc,"view":"top","images":images});
        let call = Call::parse("render", args).unwrap();
        let answer = design::execute(&mut project, call.tool(), cache, Default::default()).unwrap();
        let rows = answer["images"].as_array().cloned().unwrap_or_default();
        rows.iter().filter(|r| r.get("problem").is_some()).count()
    };
    // Builds the model, which a stopped cache doesn't.
    assert_eq!(read("none", &cache), 0);

    let held = hold_decoding();
    let decoded = std::thread::scope(|scope| {
        let picture = scope.spawn(|| read("shown", &cache));
        // Long enough to wait for its first image.
        std::thread::sleep(std::time::Duration::from_millis(500));
        cache.stop_builds();
        drop(held);
        picture.join().unwrap()
    });
    assert!(decoded <= 1, "{decoded} images decoded");
    assert_eq!(read("shown", &ModelCache::new(modules::kinds())), 2);
}

#[test]
fn a_list_of_images_that_is_cut_starts_with_those_in_the_picture() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    for step in 0..40 {
        let beside = if step == 39 { 0.5 } else { 50. };
        let image = ReferenceImage {
            center: [beside, 0.5],
            ..on(SketchPlane::World(Plane::XY))
        };
        place(&mut f, data, STEP + step, marked(), image);
    }
    let crop = json!({"crop":{"center_mm":[0.5,0.5,0],"width_mm":4}});
    let (meta, _) = render(&f, doc, crop).unwrap();
    let rows = meta["images"].as_array().unwrap();
    assert_eq!(rows.len(), 32);
    assert_eq!(rows[0]["step"], json!(Uuid::from_u128(STEP + 39)));
    assert_eq!(rows[1]["step"], json!(Uuid::from_u128(STEP)));
    assert_eq!(meta["images_left_out"], 8);
}
