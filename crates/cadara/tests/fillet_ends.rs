//! A Fillet whose radius changes along its edge, driven through the debug driver's messages,
//! clicks in the view and the widgets of the page.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent};
use modeling_module::operation::fillet::{EndRadius, Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData, Step};
use modeling_module::ModelingModule;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::fillets::{block, click_text, dump_line, fillet, step, BACK, FRONT, RIGHT};

/// The block with a Fillet dialog on its front edge, 3 mm at one end and 5 mm at the other.
fn changing() -> WorkspaceHarness {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(FRONT);
    part.msg("value:3");
    part.msg("changeradius:1");
    part.msg("value:end_radius=5");
    part
}

/// The start radius and the end radius of the first set.
fn radii(fillet: &Fillet) -> (f64, Option<f64>) {
    (fillet.radius, fillet.end.as_ref().map(|end| end.radius))
}

/// Where the first set's radius starts, along X.
fn start(part: &WorkspaceHarness) -> f64 {
    let end = fillet(part).end.expect("the radius changes");
    end.start.corner.fingerprint.centroid[0]
}

fn typed(step: &Step) -> Vec<(Input, &str)> {
    step.expressions
        .iter()
        .map(|(input, e)| (*input, e.text.as_str()))
        .collect()
}

/// The label, value and place of the handle in the view.
fn handle(part: &WorkspaceHarness) -> String {
    dump_line(part, "debug dump value handle:")
}

#[test]
fn a_radius_changes_along_the_edge_only_when_asked_to() {
    let mut part = block();
    part.msg("add:fillet");
    assert_eq!(part.ui_text("Change along the edge"), None);
    part.click_world(FRONT);
    assert_eq!(part.ui_text("End radius"), None);
    part.msg("value:3");
    click_text(&mut part, "Change along the edge");
    assert_eq!(radii(&fillet(&part)), (3.0, Some(3.0)));
    assert!(part.ui_text("Start radius").is_some());
    assert!(part.ui_text("End radius").is_some());
}

#[test]
fn typing_goes_to_the_end_radius_once_it_shows() {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(FRONT);
    part.msg("value:3");
    part.msg("changeradius:1");
    assert!(handle(&part).contains("End radius=3 "), "{}", handle(&part));
}

#[test]
fn the_handle_stays_at_the_end_whose_radius_was_clicked_into() {
    let mut part = changing();
    for (text, label) in [("5", "End radius=5 "), ("3", "Start radius=3 ")] {
        let fields = part.ui_fields();
        let place = part.ui_field_texts().iter().position(|t| t == text);
        part.ui_click(fields[place.expect("the dialog shows the radius")].center());
        // A press elsewhere in the dialog leaves the field.
        click_text(&mut part, "Type");
        assert!(handle(&part).contains(label), "{}", handle(&part));
    }
}

#[test]
fn an_accepted_fillet_builds_with_both_radii() {
    let mut part = changing();
    part.msg("accept");
    assert_eq!(radii(&fillet(&part)), (3.0, Some(5.0)));
    let model = model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds");
    assert_eq!(model.errors, []);
}

#[test]
fn swapping_the_ends_moves_the_start_and_keeps_the_radii() {
    let mut part = changing();
    let before = start(&part);
    click_text(&mut part, "Swap ends");
    assert!((start(&part) - (60.0 - before)).abs() < 1e-6);
    assert_eq!(radii(&fillet(&part)), (3.0, Some(5.0)));
    part.msg("swapends:1");
    assert!((start(&part) - before).abs() < 1e-6);
}

#[test]
fn one_radius_again_keeps_the_start_radius_and_undoes_in_one_step() {
    let mut part = changing();
    part.msg("value:end_radius=r * 2");
    let before = step(&part);
    click_text(&mut part, "Use one radius");
    assert_eq!(radii(&fillet(&part)), (3.0, None));
    assert!(typed(&step(&part))
        .iter()
        .all(|(input, _)| *input != Input::Number(Number::EndRadius)));
    part.msg("undo");
    assert_eq!(step(&part), before);
}

#[test]
fn an_end_radius_typed_anew_on_an_accepted_fillet_drops_what_it_was_typed_as() {
    let mut part = changing();
    part.msg("value:end_radius=r * 2");
    part.msg("accept");
    assert_eq!(radii(&fillet(&part)), (3.0, Some(4.0)));
    part.msg("edit:2");
    click_text(&mut part, "Use one radius");
    click_text(&mut part, "Change along the edge");
    let shown = step(&part);
    assert_eq!(radii(&fillet(&part)), (3.0, Some(3.0)));
    part.msg("accept");
    assert_eq!(step(&part), shown);
}

#[test]
fn picking_another_edge_instead_starts_the_radius_at_one_of_its_ends() {
    let mut part = changing();
    part.click_world(FRONT);
    part.click_world(BACK);
    let end = fillet(&part).end.expect("the radius still changes");
    assert!((end.start.corner.fingerprint.centroid[1] - 40.0).abs() < 1e-6);
    let failed = part
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump status:"));
    assert_eq!(failed, None);
}

#[test]
fn edges_that_form_no_chain_say_so_and_keep_one_radius() {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(FRONT);
    part.click_world(BACK);
    part.msg("changeradius:1");
    assert_eq!(fillet(&part).end, None);
    let notice = part.take_notices().concat();
    assert!(
        notice.contains("A radius changes along one edge"),
        "{notice}"
    );
}

#[test]
fn a_fillet_that_changes_along_its_edge_stays_a_fillet() {
    let mut part = changing();
    let before = step(&part);
    part.msg("edgekind:chamfer");
    assert_eq!(step(&part), before);
}

#[test]
fn the_second_set_changes_along_its_edge_and_keeps_that_when_it_becomes_the_first() {
    let mut part = block();
    part.msg("add:fillet");
    part.click_world(BACK);
    part.msg("addradius");
    part.click_world(RIGHT);
    part.msg("changeradius:2");
    part.msg("value:set_2_start_radius=r");
    part.msg("value:set_2_end_radius=r * 2");
    let end = fillet(&part).more_sets[0].end.clone();
    assert!(end.is_some());
    part.msg("removeradius:1");
    assert_eq!(fillet(&part).end, end);
    assert_eq!(
        typed(&step(&part)),
        [
            (Input::Number(Number::Radius), "r"),
            (Input::Number(Number::EndRadius), "r * 2")
        ]
    );
}

/// The steps of a round bar 10 mm tall with a flat 8 mm from its axis, facing `turned` radians from X.
fn flat_bar(turned: f64) -> Vec<ModelingOperation> {
    let id = Uuid::from_u128;
    let on_circle = |angle: f64| Point2D::new(10.0 * angle.cos(), 10.0 * angle.sin());
    let half = 0.8_f64.acos();
    let places = [
        Point2D::new(0.0, 0.0),
        on_circle(turned - half),
        on_circle(turned + half),
    ];
    let outline = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (100..)
            .zip(places)
            .map(|(point, pos)| (id(point), SketchPoint { pos, fixed: false }))
            .collect(),
        entities: vec![
            (
                id(110),
                SketchEntity::Line {
                    start: id(101),
                    end: id(102),
                },
            ),
            (
                id(111),
                SketchEntity::Arc {
                    center: id(100),
                    start: id(102),
                    end: id(101),
                },
            ),
        ],
        ..Sketch::default()
    };
    let bar = Extrude {
        sketch_id: id(1),
        extent: ExtrudeExtent::Blind { depth: 10.0 },
        ..Extrude::default()
    };
    vec![
        ModelingOperation::Sketch(outline),
        ModelingOperation::Extrude(bar),
    ]
}

fn created(steps: Vec<ModelingOperation>) -> impl Iterator<Item = ModelingTransaction> {
    (1..).zip(steps).map(|(id, operation)| {
        ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: format!("Step {id}"),
            operation,
            part_number: None,
            folder: None,
            joins_touching: true,
        })
    })
}

/// A Part with the bar turned a little after the top edge of its flat got 1 mm at its clockwise end and 3 mm at the other.
fn turned_after_its_fillet() -> WorkspaceHarness {
    let mut before = PersistentData::default();
    created(flat_bar(0.0)).for_each(|tx| before.apply(tx));
    let built = before.build();
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            e.as_edge()
                .and_then(|e| e.centroid())
                .is_some_and(|c| (c.x() - 8.0).abs() < 1e-6 && (c.z() - 10.0).abs() < 1e-6)
        })
        .and_then(|e| built.names.reference(&e, &built.shape))
        .expect("the flat has a top edge");
    let start = built
        .radius_ends(std::slice::from_ref(&edge))
        .expect("the edge has two ends")
        .into_iter()
        .find(|end| end.corner.fingerprint.centroid[1] < 0.0)
        .expect("one end lies clockwise");
    let mut fillet = Fillet::new(1.0, FilletTarget::Edges(vec![edge]));
    fillet.end = Some(Box::new(EndRadius { radius: 3.0, start }));
    let mut steps = flat_bar(0.05);
    steps.push(ModelingOperation::Fillet(fillet));

    let reg = modules::registry();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).expect("modules are registered");
    let mut cb = project::ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/bar".try_into().expect("a valid path"))
        .primary;
    project.apply_changes(cb, &reg).expect("the changes apply");
    for tx in created(steps) {
        let view = project.create_view(&reg).expect("modules are registered");
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .expect("the part was created");
        let mut cb = project::ChangeBuilder::from(&part);
        part.apply_persistent(tx, &mut cb);
        project.apply_changes(cb, &reg).expect("the changes apply");
    }
    let log = storage::files::serialize_project(&project, &reg).expect("the project saves");
    let archive = storage::files::archive_project(&log, []).expect("the archive writes");
    WorkspaceHarness::import(&archive, data)
}

#[test]
fn swapping_the_ends_of_an_edge_that_turned_since_moves_the_start_every_time() {
    let mut part = turned_after_its_fillet();
    part.msg("edit:2");
    let y = |part: &WorkspaceHarness| {
        let end = fillet(part).end.expect("the radius changes");
        end.start.corner.fingerprint.centroid[1]
    };
    part.msg("swapends:1");
    assert!(y(&part) > 0.0, "{}", y(&part));
    part.msg("swapends:1");
    assert!(y(&part) < 0.0, "{}", y(&part));
}
