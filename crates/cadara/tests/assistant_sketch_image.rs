//! An assistant gets only the committed geometry of the requested sketch.
#![cfg(not(target_arch = "wasm32"))]

#[path = "common/bare.rs"]
mod bare;
#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;

use assembly_module::AssemblyModule;
use bare::bare;
use common::Fixture;
use desktop_mcp::policy::{render::RenderSketch, Call, Error};
use image::RgbaImage;
use model_cache::ModelCache;
use modeling_module::{
    expression::{Expression, Parameter, Units},
    free_curve::Chain,
    number::Input,
    operation::{
        extrude::{Extrude, ExtrudeExtent, ExtrudeMode},
        sketch::{
            DistanceAxis, Plane, Point2D, Sketch, SketchConstraint as Constraint,
            SketchEntity as Entity, SketchPlane, SketchPoint, ORIGIN,
        },
        sketch_pattern::{AngleSpread, PatternKind, SketchPattern},
        sketch_spline::SplinePoint,
        sketch_text::SketchText,
        ModelingOperation,
    },
    persistent_data::ModelingTransaction as Tx,
    session_data::{Draft, DraftOrigin, SessionChange},
    ModelingModule,
};
use occara::shape::Shape;
use project::{DataId, DocumentId};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

const fn point(n: u128, x: f64, y: f64) -> (Uuid, SketchPoint) {
    (
        id(n),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    )
}

const fn line(a: u128, b: u128) -> Entity {
    Entity::Line {
        start: id(a),
        end: id(b),
    }
}

const fn circle(center: u128, radius: f64) -> Entity {
    Entity::Circle {
        center: id(center),
        radius,
    }
}

const fn arc(center: u128, start: u128, end: u128) -> Entity {
    Entity::Arc {
        center: id(center),
        start: id(start),
        end: id(end),
    }
}

fn part(sketch: Sketch) -> (Fixture, DocumentId, DataId) {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    f.step(data, 1, ModelingOperation::Sketch(sketch));
    (f, doc, data)
}

fn request(doc: DocumentId) -> RenderSketch {
    RenderSketch {
        document: doc.uuid(),
        inline_part: None,
        sketch: id(1),
        width_px: 320,
        height_px: 200,
    }
}

fn draw(sketch: Sketch) -> Result<Value, Error> {
    let (f, doc, _) = part(sketch);
    design::sketch_image::render(&f.view(), &ModelCache::new(modules::kinds()), &request(doc))
}

fn decode(result: &Value) -> RgbaImage {
    let png = data_encoding::BASE64
        .decode(result["image_png"].as_str().unwrap().as_bytes())
        .unwrap();
    let image = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(result["width_px"], image.width());
    assert_eq!(result["height_px"], image.height());
    image
}

fn bracket() -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: vec![
            point(10, -30., -18.),
            point(11, 30., -18.),
            point(12, 30., 0.),
            point(13, 30., 18.),
            point(14, -30., 18.),
            point(15, -30., 0.),
            point(16, 0., 8.),
            point(17, 0., -8.),
            point(18, 11., -8.),
            point(19, -42., 0.),
            point(20, 42., 0.),
        ],
        entities: vec![
            (id(21), line(10, 11)),
            (id(22), arc(12, 11, 13)),
            (id(23), line(13, 14)),
            (id(24), arc(15, 14, 10)),
            (id(25), circle(12, 8.)),
            (id(26), circle(15, 8.)),
            (id(27), circle(16, 3.)),
            (
                id(28),
                Entity::Ellipse {
                    center: id(17),
                    major: id(18),
                    minor: 4.,
                },
            ),
            (id(29), line(19, 20)),
        ],
        construction: vec![id(29)],
        ..Sketch::default()
    }
}

#[test]
fn the_png_fits_the_named_sketch_in_local_xy_with_y_up_and_dashed_construction() {
    let (mut f, doc, data) = part(bracket());
    f.step(
        data,
        2,
        ModelingOperation::Sketch(Sketch {
            points: vec![point(10, 300., 200.)],
            ..Sketch::default()
        }),
    );
    let mut project = f.project().fork_replica(f.project().user());
    let history = project.log_len();
    let call = Call::parse(
        "render_sketch",
        json!({
            "grant":Uuid::new_v4(),"document":doc,"sketch":id(1)
        }),
    )
    .unwrap();
    let result = design::execute(
        &mut project,
        call.tool(),
        &ModelCache::new(modules::kinds()),
        Default::default(),
    )
    .unwrap();
    assert_eq!(project.log_len(), history);
    assert_eq!(result["document"], json!(doc));
    assert_eq!(result["sketch"], json!(id(1)));
    let image = decode(&result);
    assert_eq!(image.dimensions(), (800, 600));
    assert_eq!(image.get_pixel(0, 0).0, [255; 4]);
    let center: [f64; 2] = serde_json::from_value(result["center_mm"].clone()).unwrap();
    assert!(center.iter().all(|n| n.abs() < 1e-6));
    let mm = result["mm_per_px"].as_f64().unwrap();
    assert!((0.12..0.15).contains(&mm));
    let ink = |x: f64, y: f64| {
        image.enumerate_pixels().any(|(col, row, p)| {
            let px = (f64::from(col) + 0.5 - 400.).mul_add(mm, center[0]);
            let py = (300. - f64::from(row) - 0.5).mul_add(mm, center[1]);
            (px - x).abs() < 2. * mm && (py - y).abs() < 2. * mm && p[0] < 100 && p[2] > 170
        })
    };
    for (x, y) in [
        (0., 18.),
        (-48., 0.),
        (48., 0.),
        (30., 8.),
        (3., 8.),
        (0., -12.),
        (11., -8.),
    ] {
        assert!(ink(x, y), "missing curve at ({x}, {y})");
    }
    assert!(!ink(3., -8.));
    assert!(!ink(11., 8.));
    // The guide alternates colored dashes and white gaps.
    let centerline = (300..500).map(|x| image.get_pixel(x, 300).0);
    assert!(
        centerline
            .clone()
            .filter(|p| p[0] < 150 && p[1] > p[2])
            .count()
            > 60
    );
    assert!(centerline.filter(|p| *p == [255; 4]).count() > 40);
}

fn segment() -> Sketch {
    Sketch {
        points: vec![point(10, -5., 7.), point(11, 5., 7.)],
        entities: vec![(id(12), line(10, 11))],
        ..Sketch::default()
    }
}

#[test]
fn raster_inspection_and_build_agree_before_and_after_a_formula_and_during_a_preview() {
    let mut sketch = segment();
    sketch.points[0].1.fixed = true;
    sketch.constraints = vec![
        (id(13), Constraint::Horizontal { line: id(12) }),
        (
            id(14),
            Constraint::Distance {
                a: id(10),
                b: id(11),
                axis: DistanceAxis::Aligned,
                value: 21.,
            },
        ),
    ];
    let (mut f, doc, data) = part(sketch);
    let cache = ModelCache::new(modules::kinds());
    let check = |f: &Fixture, expected: f64, dimension: f64| {
        let view = f.view();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let model = cache.built(&view, data).unwrap();
        let built = &model.sketches[0].1;
        let read = design::sketch_edit::inspect(part.persistent, &model, id(1), 0).unwrap();
        let items = read["items"].as_array().unwrap();
        let item = |n| items.iter().find(|row| row["id"] == json!(id(n))).unwrap();
        let [a, b] = [10, 11].map(|n| {
            let p = built.point_position(id(n)).unwrap();
            assert_eq!(item(n)["xy_mm"], json!([p.x, p.y]));
            p
        });
        let length = a.distance(b);
        assert!((length - expected).abs() < 1e-5);
        assert!((item(14)["value"].as_f64().unwrap() - dimension).abs() < 1e-5);
        let result = design::sketch_image::render(&view, &cache, &request(doc)).unwrap();
        let center: [f64; 2] = serde_json::from_value(result["center_mm"].clone()).unwrap();
        assert!((center[0] - a.x.midpoint(b.x)).abs() < 1e-5);
        assert!((center[1] - a.y.midpoint(b.y)).abs() < 1e-5);
        let mm = result["mm_per_px"].as_f64().unwrap();
        let image = decode(&result);
        // The fit leaves 12 px each side in this 320 by 200 image.
        assert!((296. * mm - length).abs() < 1e-5);
        assert!(image.get_pixel(160, 100).0[..3].iter().all(|v| *v < 80));
        let span_px = image
            .rows()
            .nth(100)
            .unwrap()
            .filter(|p| p[0] < 100)
            .count();
        let drawn = f64::from(u32::try_from(span_px).unwrap()) * mm;
        assert!((drawn - length).abs() < 7. * mm);
        result
    };
    // A plain sketch builds as stored. The diagnostic solve finds a 21 mm
    // solution, while both committed endpoints are still 10 mm apart.
    check(&f, 10., 21.);
    let mut span = Parameter::new("span", "35 mm");
    f.part_change(data, Tx::SetParameter(span.clone()));
    f.part_change(
        data,
        Tx::SetExpression {
            step_id: id(1),
            input: Input::Dimension(id(14)),
            expression: Some(Expression::new("span", Units::default())),
            settled: None,
        },
    );
    check(&f, 35., 35.);
    span.expression = Expression::new("48 mm", Units::default());
    f.part_change(data, Tx::SetParameter(span));
    let committed = check(&f, 48., 48.);
    let mut item = f
        .view()
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent
        .steps()[0]
        .clone();
    item.operation = ModelingOperation::Sketch(bracket());
    item.expressions.clear();
    f.session::<ModelingModule>(
        data,
        SessionChange::OpenDraft(Draft {
            item,
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        }),
    );
    assert_eq!(
        cache.shown(&f.view(), data).unwrap().model().sketches[0]
            .1
            .entities
            .len(),
        9
    );
    assert_eq!(check(&f, 48., 48.), committed);
}

#[test]
fn the_image_and_inspection_keep_the_radius_used_to_extrude_the_solid() {
    let sketch = Sketch {
        points: vec![point(10, 0., 0.), point(11, 12., 0.)],
        entities: vec![(id(12), circle(10, 4.))],
        constraints: vec![(
            id(13),
            Constraint::Radius {
                entity: id(12),
                value: 9.,
            },
        )],
        ..Sketch::default()
    };
    let (mut f, doc, data) = part(sketch);
    f.step(
        data,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(1),
            extent: ExtrudeExtent::Blind { depth: 3. },
            picked_mode: Some(ExtrudeMode::NewBody),
            ..Extrude::default()
        }),
    );
    let cache = ModelCache::new(modules::kinds());
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let model = cache.built(&view, data).unwrap();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let built = &model.sketches[0].1;
    assert_eq!(built.entity(id(12)), Some(circle(10, 4.)));
    let read = design::sketch_edit::inspect(part.persistent, &model, id(1), 0).unwrap();
    let row = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(id(12)))
        .unwrap();
    assert_eq!(row["curve"]["radius_mm"], json!(4.));
    let result = design::sketch_image::render(&view, &cache, &request(doc)).unwrap();
    // The leftmost point of the circle is at -4 mm, the lone point at 12 mm.
    assert_eq!(result["center_mm"], json!([4., 0.]));
    let mm = result["mm_per_px"].as_f64().unwrap();
    assert!((296. * mm - 16.).abs() < 1e-6);
    let radius = (160. - 86.) * mm;
    assert!((model.shape.volume() - std::f64::consts::PI * radius.powi(2) * 3.).abs() < 1e-5);
    let image = decode(&result);
    for column in [12, 86, 160, 308] {
        assert!(image.get_pixel(column, 100)[0] < 100);
    }
}

#[test]
fn a_driven_flag_cannot_hide_a_relation_or_an_anchor_from_the_solver() {
    for driven in [id(10), id(13), id(99)] {
        let mut sketch = segment();
        sketch.points[0].1.fixed = true;
        sketch
            .constraints
            .push((id(13), Constraint::Horizontal { line: id(12) }));
        sketch.driven.push(driven);
        assert!(matches!(draw(sketch), Err(Error::Design(_))));
    }
    let mut driven = segment();
    driven.constraints.push((
        id(13),
        Constraint::Distance {
            a: id(10),
            b: id(11),
            axis: DistanceAxis::Aligned,
            value: 21.,
        },
    ));
    driven.driven.push(id(13));
    let actual = draw(driven).unwrap();
    let plain = draw(segment()).unwrap();
    for field in ["center_mm", "mm_per_px", "image_png"] {
        assert_eq!(actual[field], plain[field]);
    }
}

#[test]
fn redundant_dimensions_do_not_claim_that_a_curve_is_free_or_fully_defined() {
    let mut sketch = segment();
    sketch.points[0].1.fixed = true;
    let length = Constraint::Distance {
        a: id(10),
        b: id(11),
        axis: DistanceAxis::Aligned,
        value: 10.,
    };
    sketch.constraints = vec![
        (id(13), Constraint::Horizontal { line: id(12) }),
        (id(14), length.clone()),
        (id(15), length),
    ];
    let image = decode(&draw(sketch).unwrap());
    for column in [12, 160, 308] {
        let [red, green, blue, _] = image.get_pixel(column, 100).0;
        assert!(red > 65 && red < green && green < blue && blue < 130);
    }
}

#[test]
fn the_image_requires_a_matching_committed_sketch_in_the_primary_part() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let (empty, _) = f.document::<ModelingModule>();
    let (assembly, _) = f.document::<AssemblyModule>();
    f.inline_part(assembly);
    let cache = ModelCache::new(modules::kinds());
    let render = |f: &Fixture, request| design::sketch_image::render(&f.view(), &cache, &request);
    assert!(render(&f, request(doc)).is_ok());
    let gone = Error::Design("Document not found. Call documents on this branch.".into());
    for (document, sketch, expected) in [
        (empty.uuid(), id(1), Error::Stale),
        (assembly.uuid(), id(1), Error::Invalid),
        (Uuid::new_v4(), id(1), gone),
        (doc.uuid(), id(99), Error::Stale),
        (doc.uuid(), id(2), Error::Invalid),
        (doc.uuid(), Uuid::nil(), Error::Invalid),
        (Uuid::nil(), id(1), Error::Invalid),
    ] {
        let target = RenderSketch {
            document,
            sketch,
            ..request(doc)
        };
        assert_eq!(render(&f, target).map_err(bare), Err(expected));
    }
    for (width_px, height_px) in [(u32::MAX, 64), (64, 0), (1536, 1536)] {
        assert_eq!(
            render(
                &f,
                RenderSketch {
                    width_px,
                    height_px,
                    ..request(doc)
                }
            ),
            Err(Error::Invalid)
        );
    }
    f.part_change(
        data,
        Tx::Suppress {
            step_id: id(1),
            suppressed: true,
        },
    );
    assert!(matches!(render(&f, request(doc)), Err(Error::Design(_))));
}

#[test]
fn a_round_profile_and_a_second_part_with_the_same_step_id_keep_separate_frames() {
    let (mut f, doc, data) = part(Sketch::default());
    let (other, second) = f.document::<ModelingModule>();
    f.step(second, 1, ModelingOperation::Sketch(segment()));
    let cache = ModelCache::new(modules::kinds());
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let profile = serde_json::from_value(json!({
        "action":"round_profile", "sketch":id(1),
        "x_mm":-15, "y_mm":0, "radius_mm":"4 mm"
    }))
    .unwrap();
    let (edits, _, _) = design::sketch_edit::plan(
        part.persistent,
        &cache.built(&view, data).unwrap(),
        &profile,
        id(10),
    )
    .unwrap();
    for edit in edits {
        f.part_change(data, edit);
    }
    let render = |doc| design::sketch_image::render(&f.view(), &cache, &request(doc)).unwrap();
    let circle = render(doc);
    assert_eq!(circle["center_mm"], json!([-15., 0.]));
    let image = decode(&circle);
    for (x, y) in [(160, 100), (160, 12), (160, 188), (72, 100), (248, 100)] {
        assert!(image.get_pixel(x, y).0[..3].iter().all(|v| *v < 105));
    }
    assert_eq!(image.get_pixel(120, 100).0, [255; 4]);
    assert_eq!(render(other)["center_mm"], json!([0., 7.]));
    assert_eq!(render(doc), circle);
}

#[test]
fn a_lone_point_is_visible_but_an_empty_or_partial_sketch_is_refused() {
    let result = draw(Sketch {
        points: vec![point(10, 4., 9.)],
        ..Sketch::default()
    })
    .unwrap();
    assert_eq!(result["center_mm"], json!([4., 9.]));
    assert_eq!(result["mm_per_px"], json!(1.0));
    let image = decode(&result);
    assert!(image.get_pixel(160, 100)[0] < 100);
    assert_eq!(image.get_pixel(10, 10).0, [255; 4]);
    assert!(matches!(draw(Sketch::default()), Err(Error::Design(_))));
    let mut missing = segment();
    missing.points.pop();
    assert!(matches!(draw(missing), Err(Error::Design(_))));
    for curve in [
        Entity::Spline {
            through: vec![SplinePoint::new(id(10))],
            closed: false,
        },
        Entity::Ellipse {
            center: id(10),
            major: id(10),
            minor: 2.,
        },
    ] {
        let mut partial = segment();
        partial.entities.push((id(13), curve));
        assert!(matches!(draw(partial), Err(Error::Design(_))));
    }
    let mut stale = segment();
    stale
        .constraints
        .push((id(13), Constraint::Horizontal { line: id(99) }));
    assert!(matches!(draw(stale), Err(Error::Design(_))));
    let mut wrong = segment();
    wrong.constraints.push((
        id(13),
        Constraint::Radius {
            entity: id(12),
            value: 10.,
        },
    ));
    assert!(matches!(draw(wrong), Err(Error::Design(_))));
    let mut impossible = segment();
    for (_, point) in &mut impossible.points {
        point.fixed = true;
    }
    impossible
        .constraints
        .push((id(13), Constraint::Vertical { line: id(12) }));
    assert!(matches!(draw(impossible), Err(Error::Design(_))));
    let mut text = segment();
    text.entities.push((
        id(13),
        Entity::Text(Box::new(SketchText {
            on: id(12),
            content: "test".into(),
            font: Default::default(),
            height: 2.,
            align: Default::default(),
            stands: Default::default(),
            turned: false,
            mirrored: false,
        })),
    ));
    assert!(matches!(draw(text), Err(Error::Design(_))));
}

#[test]
fn extreme_and_nested_inputs_are_rejected_before_rendering() {
    for x in [1_000_001., -1e200, f64::INFINITY, f64::NAN] {
        let mut large = segment();
        large.points[0].1.pos.x = x;
        assert_eq!(draw(large), Err(Error::TooLarge));
    }
    let mut large = segment();
    large.entities.push((id(13), circle(10, 1e200)));
    assert_eq!(draw(large), Err(Error::TooLarge));
    let large = Sketch {
        points: (10..1035).map(|n| point(n, 2., 4.)).collect(),
        ..Sketch::default()
    };
    assert_eq!(draw(large), Err(Error::TooLarge));
    let mut large = segment();
    large.entities.push((
        id(13),
        Entity::Spline {
            through: vec![SplinePoint::new(id(10)); 8192],
            closed: false,
        },
    ));
    assert_eq!(draw(large), Err(Error::TooLarge));
    let mut pattern = segment();
    pattern.patterns.push((
        id(13),
        SketchPattern {
            sources: vec![id(12)],
            kind: PatternKind::Circular {
                center: ORIGIN,
                count: 500,
                angle: std::f64::consts::TAU,
                spread: AngleSpread::Total,
            },
            mixed_ids: true,
        },
    ));
    assert_eq!(draw(pattern), Err(Error::TooLarge));
    let mut duplicate = segment();
    duplicate.points.push(point(10, 4., 2.));
    assert_eq!(draw(duplicate), Err(Error::Invalid));
    let mut nil = segment();
    nil.entities[0].0 = Uuid::nil();
    assert_eq!(draw(nil), Err(Error::Invalid));
    let tiny = Sketch {
        points: vec![point(10, 0., 0.), point(11, f64::MIN_POSITIVE, 0.)],
        ..Sketch::default()
    };
    assert_eq!(draw(tiny), Err(Error::TooLarge));
}

#[test]
fn expressions_cannot_hide_a_missing_parameter_or_an_oversized_plane_offset() {
    let (mut f, doc, data) = part(segment());
    let cache = ModelCache::new(modules::kinds());
    let parameter = Parameter::new("height", "1000001 mm");
    f.part_change(
        data,
        Tx::SetExpression {
            step_id: id(1),
            input: Input::SketchOffset,
            expression: Some(Expression::new("height", Units::default())),
            settled: None,
        },
    );
    let render = |f: &Fixture| design::sketch_image::render(&f.view(), &cache, &request(doc));
    assert!(matches!(render(&f), Err(Error::Design(_))));
    f.part_change(data, Tx::SetParameter(parameter));
    assert_eq!(render(&f), Err(Error::TooLarge));
}

#[test]
fn the_curve_follows_its_spline_arm_without_showing_or_fitting_the_handle() {
    let curve = Entity::Spline {
        through: vec![
            SplinePoint {
                handle: Some(id(12)),
                ..SplinePoint::new(id(10))
            },
            SplinePoint::new(id(11)),
        ],
        closed: false,
    };
    let sketch = Sketch {
        points: vec![point(10, -10., 0.), point(11, 10., 0.), point(12, -7., 40.)],
        entities: vec![(id(13), curve)],
        ..Sketch::default()
    };
    let halfway = Chain::of(&sketch, &sketch.entities[0].1).unwrap().pieces()[0].at(0.5);
    let result = draw(sketch).unwrap();
    let [cx, cy]: [f64; 2] = serde_json::from_value(result["center_mm"].clone()).unwrap();
    let mm = result["mm_per_px"].as_f64().unwrap();
    let image = decode(&result);
    assert!(cy + 100. * mm < 40., "the arm is outside the visible frame");
    assert!(halfway.y > 1.);
    assert!(image.enumerate_pixels().any(|(x, y, p)| {
        let local_x = (f64::from(x) + 0.5 - 160.).mul_add(mm, cx);
        let local_y = (100. - f64::from(y) - 0.5).mul_add(mm, cy);
        p[0] < 100 && (local_x - halfway.x).abs() < 2. * mm && (local_y - halfway.y).abs() < 2. * mm
    }));
}

#[test]
fn a_projected_edge_and_vertex_use_the_committed_body_and_fail_if_it_disappears() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    let cache = ModelCache::new(modules::kinds());
    let model = cache.built(&f.view(), data).unwrap();
    let edge = model
        .shape
        .edges()
        .find(|edge| {
            let c = edge.centroid().unwrap();
            (c.x() - 2.5).abs() < 1e-6 && c.y().abs() < 1e-6 && (c.z() - 1.).abs() < 1e-6
        })
        .unwrap();
    let end_on = model
        .shape
        .edges()
        .find(|edge| {
            let c = edge.centroid().unwrap();
            (c.x() - 3.).abs() < 1e-6 && (c.y() - 1.).abs() < 1e-6 && (c.z() - 0.5).abs() < 1e-6
        })
        .unwrap();
    let vertex = model
        .shape
        .vertices()
        .find(|v| {
            let p = v.point();
            (p.x() - 2.).abs() < 1e-6 && (p.y() - 1.).abs() < 1e-6 && (p.z() - 1.).abs() < 1e-6
        })
        .unwrap();
    let projection = |sub: &Shape| Entity::Projected {
        reference: Arc::new(model.names.reference(sub, &model.shape).unwrap()),
    };
    f.step(
        data,
        3,
        ModelingOperation::Sketch(Sketch {
            entities: vec![
                (id(10), projection(&Shape::from_edge(&edge))),
                (id(11), projection(&Shape::from_vertex(&vertex))),
                (id(12), projection(&Shape::from_edge(&end_on))),
            ],
            ..Sketch::default()
        }),
    );
    let render = |f: &Fixture| {
        design::sketch_image::render(
            &f.view(),
            &cache,
            &RenderSketch {
                sketch: id(3),
                ..request(doc)
            },
        )
    };
    let result = render(&f).unwrap();
    assert_eq!(result["center_mm"], json!([2.5, 0.5]));
    let image = decode(&result);
    assert_eq!(image.get_pixel(248, 12).0, [255; 4]);
    for (x, y) in [(160, 188), (72, 12)] {
        let [r, g, b, _] = image.get_pixel(x, y).0;
        assert!(
            b > r && r > g && g < 110,
            "missing projection at ({x}, {y})"
        );
    }
    f.part_change(
        data,
        Tx::Suppress {
            step_id: id(2),
            suppressed: true,
        },
    );
    assert!(matches!(render(&f), Err(Error::Design(_))));
}

#[test]
fn every_overlapping_construction_stroke_counts_against_the_raster_limit() {
    let mut guides = segment();
    guides.entities = (100..500).map(|n| (id(n), line(10, 11))).collect();
    guides.construction = (100..500).map(id).collect();
    let (f, doc, _) = part(guides);
    let cache = ModelCache::new(modules::kinds());
    let render = |width_px| {
        design::sketch_image::render(
            &f.view(),
            &cache,
            &RenderSketch {
                width_px,
                height_px: 64,
                ..request(doc)
            },
        )
    };
    assert_eq!(render(1536), Err(Error::TooLarge));
    assert!(render(64).is_ok());
}

#[test]
fn the_fit_preserves_a_small_vertical_span_far_from_the_origin() {
    let mut sketch = segment();
    sketch.points = vec![
        point(10, 950_000., 800_000.),
        point(11, 950_000., 800_000.001),
    ];
    let result = draw(sketch).unwrap();
    let [cx, cy]: [f64; 2] = serde_json::from_value(result["center_mm"].clone()).unwrap();
    assert!((cx - 950_000.).abs() < 1e-8);
    assert!((cy - 800_000.000_5).abs() < 1e-8);
    let mm = result["mm_per_px"].as_f64().unwrap();
    assert!((176. * mm - 0.001).abs() < 1e-9);
    let image = decode(&result);
    for row in [12, 100, 188] {
        assert!(image.get_pixel(160, row)[0] < 100);
    }
    assert_eq!(image.get_pixel(160, 1).0, [255; 4]);
}
