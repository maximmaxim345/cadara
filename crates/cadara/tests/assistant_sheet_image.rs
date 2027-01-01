//! The assistant draws just the requested sheet from the committed project.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;

use desktop_mcp::policy::{render::RenderSheet, Call, Error, ExportFormat};
use drawing_module::{DrawingModule, DrawingTransaction as Tx, Paper, Scale, Sheet};
use model_cache::{ModelCache, ProjectionBudget};
use project::{Change, ChangeBuilder, DataId, Project, ProjectView};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

fn render(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    sheet: Uuid,
    width_px: u32,
    height_px: u32,
) -> Result<Value, Error> {
    design::sheet_image::render(
        view,
        cache,
        &RenderSheet {
            document,
            sheet,
            width_px,
            height_px,
        },
    )
}

fn drawing(view: &ProjectView) -> (Uuid, DataId, &Sheet) {
    view.documents()
        .find_map(|doc| {
            let data = doc.primary();
            let drawing = view.open_data_by_id::<DrawingModule>(data)?.persistent;
            Some((doc.id.uuid(), data, drawing.sheets().first()?))
        })
        .unwrap()
}

fn open_box() -> Project {
    Project::from_bytes(
        include_bytes!("data/assistant-drawing/box"),
        &modules::registry(),
    )
    .unwrap()
}

#[test]
fn the_png_shows_the_views_dimension_labels_and_note_at_their_sheet_coordinates() {
    let mut project = open_box();
    let cache = ModelCache::new(modules::kinds());
    let history = project.log_len();
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    let (doc, _, sheet) = drawing(&view);
    let args = json!({"grant":Uuid::new_v4(),"document":doc,"sheet":sheet.id,"width_px":1100,"height_px":900});
    let call = Call::parse("render_sheet", args).unwrap();
    let result = design::execute(&mut project, call.tool(), &cache, Default::default()).unwrap();
    assert_eq!(project.log_len(), history);
    assert_eq!(result["sheet"], json!(sheet.id));
    assert_eq!(result["paper_mm"], json!(sheet.size()));
    assert_eq!(
        result["center_mm"],
        json!(sheet.size().map(|side| side / 2.))
    );
    let mm = result["mm_per_px"].as_f64().unwrap();
    let png = data_encoding::BASE64
        .decode(result["image_png"].as_str().unwrap().as_bytes())
        .unwrap();
    let image = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(image.dimensions(), (1100, 900));
    assert_eq!(result["width_px"], image.width());
    assert_eq!(result["height_px"], image.height());
    assert_eq!(image.get_pixel(0, 0)[3], 0);
    assert_eq!(image.get_pixel(550, 450).0, [255; 4]);
    let [cx, cy] = sheet.size().map(|n| n / 2.);
    let ink = |area: &Value| {
        let [[left, bottom], [right, top]]: [[f64; 2]; 2] =
            serde_json::from_value(area.clone()).unwrap();
        image
            .enumerate_pixels()
            .filter(|(x, y, p)| {
                if p[3] < 255 || p[0] > 170 {
                    return false;
                }
                let x = (f64::from(*x) + 0.5 - 550.).mul_add(mm, cx);
                let y = (450. - f64::from(*y) - 0.5).mul_add(mm, cy);
                (left..=right).contains(&x) && (bottom..=top).contains(&y)
            })
            .count()
    };
    let rows = design::drawing_edit::read(&view, &cache, doc, 0).unwrap();
    // The title text inside its cell, clear of the border and the grid.
    assert!(ink(&json!([[169., 15.], [230., 22.]])) > 100);
    for row in rows["items"].as_array().unwrap() {
        let bounds = match row["type"].as_str().unwrap() {
            "sheet" => &row["title_block_mm"],
            "dimension" => &row["label_bounds_mm"],
            _ => &row["bounds_mm"],
        };
        assert!(ink(bounds) > 20, "{row}");
    }
}

#[test]
fn a_missing_sheet_or_source_never_substitutes_a_different_sheet() {
    let mut project = open_box();
    let registry = modules::registry();
    let cache = ModelCache::new(modules::kinds());
    let saved = project.create_view(&registry).unwrap();
    let (doc, data, sheet) = drawing(&saved);
    let another = Sheet::new("other", Paper::A4, Scale::FULL);
    let other = another.id;
    let mut cb = ChangeBuilder::from(&saved);
    let mut view = sheet.views()[0].clone();
    view.id = Uuid::new_v4();
    let drawing_module::Shows::Model { source, .. } = &mut view.shows else {
        panic!()
    };
    *source = DataId::from_uuid(Uuid::new_v4());
    for tx in [Tx::AddSheet(another), Tx::AddView { sheet: other, view }] {
        cb.push(Change::new_transaction::<DrawingModule>(data, tx));
    }
    project.apply_changes(cb, &registry).unwrap();
    let current = Arc::new(project.create_view(&registry).unwrap());
    let draw = |id| render(&current, &cache, doc, id, 480, 320);
    assert_eq!(draw(Uuid::new_v4()), Err(Error::Stale));
    assert!(matches!(draw(other), Err(Error::Design(_))));
    assert!(draw(sheet.id).is_ok());
    assert_eq!(
        render(&current, &cache, doc, sheet.id, u32::MAX, 900),
        Err(Error::Invalid)
    );
    assert_eq!(
        render(&current, &cache, doc, sheet.id, 1536, 1536),
        Err(Error::Invalid)
    );
}

#[test]
fn a_replaced_hole_needs_confirmation_before_the_sheet_is_drawn() {
    let registry = modules::registry();
    let project =
        Project::from_bytes(include_bytes!("data/assistant-drawing/plate"), &registry).unwrap();
    let history = project.history(&registry).unwrap();
    let cache = ModelCache::new(modules::kinds());
    let at = |index| {
        let key = history.entry(index).unwrap().key;
        let copy = project
            .read_only_at(&registry, Some(key), project::UserStateAt::Present)
            .unwrap();
        let view = Arc::new(copy.create_view(&registry).unwrap());
        let (doc, _, sheet) = drawing(&view);
        render(&view, &cache, doc, sheet.id, 640, 480)
    };
    assert!(at(11).is_ok());
    assert!(matches!(at(12), Err(Error::Design(_))));
    assert!(matches!(at(13), Err(Error::Design(_))));
    assert!(at(14).is_ok());
}

#[test]
fn oversized_text_and_strokes_are_refused_instead_of_truncated() {
    let registry = modules::registry();
    let cache = ModelCache::new(modules::kinds());
    let project = open_box();
    let saved = project.create_view(&registry).unwrap();
    let (doc, data, sheet) = drawing(&saved);
    for tx in [
        Tx::EditNote {
            id: sheet.notes()[0].id,
            change: drawing_module::NoteChange::SetText("A".repeat(16_385)),
        },
        Tx::EditView {
            id: sheet.views()[0].id,
            change: drawing_module::ViewChange::SetScale(Scale::new(1_000_000, 1)),
        },
    ] {
        let mut scratch = project.fork_replica(project.user());
        let mut changes = ChangeBuilder::from(&scratch.create_view(&registry).unwrap());
        changes.push(Change::new_transaction::<DrawingModule>(data, tx));
        scratch.apply_changes(changes, &registry).unwrap();
        let live = Arc::new(scratch.create_view(&registry).unwrap());
        assert_eq!(
            render(&live, &cache, doc, sheet.id, 640, 480),
            Err(Error::TooLarge)
        );
    }
}

#[test]
fn the_same_projection_is_charged_every_time_it_is_placed() {
    let cache = ModelCache::new(modules::kinds());
    let saved = Arc::new(open_box().create_view(&modules::registry()).unwrap());
    let (doc, _, sheet) = drawing(&saved);
    let mut work = ProjectionBudget {
        inputs: 1_000_000,
        looks: 16_000_000,
    };
    let mut place = |left: &mut usize| {
        design::drawing_edit::projection_bounded(
            &saved,
            &cache,
            doc,
            sheet.views()[0].id,
            &mut work,
            left,
        )
    };
    let mut left = usize::MAX;
    let first = place(&mut left).unwrap();
    let mut exact = usize::MAX - left;
    assert!(exact >= first.lines.len());
    assert_eq!(place(&mut exact).unwrap().size, first.size);
    assert_eq!(exact, 0);
    assert!(matches!(
        place(&mut exact),
        Err(e) if e.is_too_large()
    ));
    work.looks = 0;
    assert!(matches!(
        design::drawing_edit::projection_bounded(
            &saved,
            &cache,
            doc,
            sheet.views()[0].id,
            &mut work,
            &mut left
        ),
        Err(e) if e.is_too_large()
    ));
}

#[test]
fn the_pdf_counts_title_text_across_pages_before_fitting_it_to_the_cells() {
    let registry = modules::registry();
    let cache = ModelCache::new(modules::kinds());
    let mut project = open_box();
    let saved = project.create_view(&registry).unwrap();
    let (doc, data, sheet) = drawing(&saved);
    let mut changes = ChangeBuilder::from(&saved);
    let mut other = Sheet::new("other", Paper::A4, Scale::FULL);
    let second = other.id;
    other.title.title = "B".repeat(8_200);
    let mut view = sheet.views()[0].clone();
    view.id = Uuid::new_v4();
    for tx in [
        Tx::EditSheet {
            id: sheet.id,
            change: drawing_module::SheetChange::SetTitle {
                field: drawing_module::TitleField::Title,
                text: "A".repeat(8_200),
            },
        },
        Tx::AddSheet(other),
        Tx::AddView {
            sheet: second,
            view,
        },
    ] {
        changes.push(Change::new_transaction::<DrawingModule>(data, tx));
    }
    project.apply_changes(changes, &registry).unwrap();
    let live = Arc::new(project.create_view(&registry).unwrap());
    for id in [sheet.id, second] {
        assert!(render(&live, &cache, doc, id, 640, 480).is_ok());
    }
    assert_eq!(
        design::export::build(&project, &cache, doc, ExportFormat::Pdf, || Some(
            Arc::default()
        )),
        Err(Error::TooLarge)
    );
}

/// A circle this wide takes some 15,000 straight pieces to stay within a hair of the curve.
#[test]
fn a_sheet_with_too_many_lines_names_the_view_that_no_longer_fits() {
    use drawing_module::{Direction, Shows, View};
    use modeling_module::operation::{
        extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection},
        sketch::{Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint},
        ModelingOperation,
    };

    let mut f = common::Fixture::new();
    let (_, part) = f.document::<modeling_module::ModelingModule>();
    let [center, circle] = [101, 102].map(Uuid::from_u128);
    let middle = SketchPoint {
        pos: Point2D::new(0., 0.),
        fixed: false,
    };
    let round = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(center, middle)],
        entities: vec![(
            circle,
            SketchEntity::Circle {
                center,
                radius: 100_000.,
            },
        )],
        ..Sketch::default()
    };
    f.step(part, 1, ModelingOperation::Sketch(round));
    let disc = Extrude {
        sketch_id: Uuid::from_u128(1),
        extent: ExtrudeExtent::Blind { depth: 1000. },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.,
    };
    f.step(part, 2, ModelingOperation::Extrude(disc));
    let (doc, data) = f.document::<DrawingModule>();
    let view = f.view();
    let mut changes = ChangeBuilder::from(&*view);
    let mut views = Vec::new();
    let sheets = [
        (25, Direction::Top),
        (100, Direction::Top),
        (100, Direction::Front),
    ];
    let [normal, full, costly] = sheets.map(|(count, direction)| {
        let sheet = Sheet::new("Sheet", Paper::A4, Scale::new(1, 10_000).unwrap());
        let id = sheet.id;
        changes.push(Change::new_transaction::<DrawingModule>(
            data,
            Tx::AddSheet(sheet),
        ));
        for _ in 0..count {
            let view = View::new(Shows::Model {
                source: part,
                direction,
                at: [100., 100.].map(|at: f64| at.try_into().unwrap()),
                explosion: None,
                left_out: std::collections::BTreeSet::new(),
            });
            views.push(view.id.to_string());
            let tx = Tx::AddView { sheet: id, view };
            changes.push(Change::new_transaction::<DrawingModule>(data, tx));
        }
        id
    });
    let mut project = f.project().fork_replica(f.project().user());
    project.apply_changes(changes, f.registry()).unwrap();
    let live = Arc::new(project.create_view(f.registry()).unwrap());
    let cache = ModelCache::new(modules::kinds());
    render(&live, &cache, doc.uuid(), normal, 640, 480).unwrap();
    let refuse = |sheet| {
        let refused = render(&live, &cache, doc.uuid(), sheet, 640, 480).unwrap_err();
        assert_eq!(refused.code(), "too_large");
        let why = refused.to_string();
        assert!(views.iter().any(|id| why.contains(id)), "{why}");
        why
    };
    let why = refuse(full);
    assert!(why.contains("too many lines"), "{why}");
    assert!(why.contains("1048576"), "{why}");
    // From the front each view has a few lines, but finding them takes as much work.
    let why = refuse(costly);
    assert!(why.contains("too detailed"), "{why}");
    assert!(!why.contains("1048576"), "{why}");
}

#[test]
fn many_empty_notes_still_count_toward_the_annotation_limit() {
    let registry = modules::registry();
    let cache = ModelCache::new(modules::kinds());
    let mut project = open_box();
    let saved = project.create_view(&registry).unwrap();
    let (doc, data, sheet) = drawing(&saved);
    let mut changes = ChangeBuilder::from(&saved);
    for _ in 0..4096 {
        let note = drawing_module::Note {
            id: Uuid::new_v4(),
            at: sheet.notes()[0].at,
            text: String::new(),
        };
        let tx = Tx::AddNote {
            sheet: sheet.id,
            note,
        };
        changes.push(Change::new_transaction::<DrawingModule>(data, tx));
    }
    project.apply_changes(changes, &registry).unwrap();
    let live = Arc::new(project.create_view(&registry).unwrap());
    assert_eq!(
        render(&live, &cache, doc, sheet.id, 640, 480),
        Err(Error::TooLarge)
    );
    assert_eq!(
        design::export::build(&project, &cache, doc, ExportFormat::Pdf, || Some(
            Arc::default()
        )),
        Err(Error::TooLarge)
    );
}
