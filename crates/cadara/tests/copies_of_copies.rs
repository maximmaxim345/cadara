//! Copies of copies in a sketch, driven without a window through the debug driver's messages and
//! clicks and drags at sketch coordinates (`docs/specs/sketch-patterns.md` section 1).
#![cfg(debug_driver)]

use assembly_module::assembly::{AssemblyTransaction, InlinePart};
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchPoint};
use modeling_module::operation::sketch_pattern::PatternKind;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, Project};
use uuid::Uuid;

/// The sketch of the open draft, else the first step's as stored.
fn sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.as_ref();
    let step = draft.map_or_else(|| &data.persistent.steps()[0], |draft| &draft.item);
    match &step.operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

fn drag(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    let from = part.sketch_on_screen(from.0, from.1);
    let to = part.sketch_on_screen(to.0, to.1);
    part.move_to(from);
    part.press();
    for step in 1..=5u8 {
        part.wait(30);
        part.move_to(from + (to - from) * (f32::from(step) / 5.0));
    }
    part.wait(30);
    part.release();
}

/// How far the farthest copy made by moving its source along X lies from its place.
fn behind(sketch: &Sketch) -> f64 {
    let at = |id: Uuid| sketch.point_position(id).expect("the point exists");
    let copies = sketch.pattern_copies();
    let points = copies
        .iter()
        .filter(|(id, _)| sketch.points.iter().any(|(point, _)| point == id));
    let off = points.map(|(id, copy)| {
        let Some(PatternKind::Linear { first, .. }) =
            sketch.pattern(copy.pattern).map(|p| p.kind.clone())
        else {
            panic!("a linear pattern");
        };
        let from = at(copy.source);
        let by = first.spacing * f64::from(copy.index);
        at(*id).distance(Point2D::new(from.x + by, from.y))
    });
    off.fold(0.0, f64::max)
}

fn line(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    part.msg("tool:line");
    part.click_sketch(from.0, from.1);
    part.wait(600);
    part.click_sketch(to.0, to.1);
    part.wait(600);
    part.msg("escape");
    part.msg("tool:select");
}

fn row(part: &mut WorkspaceHarness, on: (f64, f64), spacing: u32) {
    part.click_sketch(on.0, on.1);
    part.wait(600);
    part.msg("spattern:linear");
    part.msg("value:count=2");
    part.msg(&format!("value:spacing={spacing}"));
    part.msg("accept");
}

/// A line with a copy 30 to its right.
fn copied_line() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    line(&mut part, (-40.0, -10.0), (-30.0, -4.0));
    row(&mut part, (-35.0, -7.0), 30);
    part
}

#[test]
fn a_dragged_line_takes_the_copies_of_its_copies_along() {
    let mut part = copied_line();
    line(&mut part, (0.0, -4.0), (8.0, 12.0));
    row(&mut part, (4.0, 4.0), 20);
    assert_eq!(sketch(&part).patterns.len(), 2);
    drag(&mut part, (-30.0, -4.0), (-28.0, -16.0));
    let dragged = sketch(&part);
    let moved = |to: (f64, f64)| {
        let near = |(_, p): &(Uuid, SketchPoint)| p.pos.distance(Point2D::new(to.0, to.1)) < 0.2;
        dragged.points.iter().any(near)
    };
    assert!(moved((2.0, -16.0)), "{:?}", dragged.points);
    assert!(moved((22.0, -16.0)), "{:?}", dragged.points);
    assert!(behind(&dragged) < 1e-9);
}

/// A direction, mirror line or center that moves with the pattern's own copies would place them
/// from themselves.
#[test]
fn a_pattern_refuses_to_be_measured_from_its_own_copies() {
    let mut part = copied_line();
    line(&mut part, (-40.0, -40.0), (0.0, -4.0));
    let before = sketch(&part);
    part.msg("editpat:0");
    part.msg("spfield:direction");
    part.click_sketch(-20.0, -22.0);
    assert_eq!(
        part.notice().as_deref(),
        Some("Direction can't move with the copies this pattern makes.")
    );
    part.msg("accept");
    assert_eq!(sketch(&part).patterns, before.patterns);

    // A line beside them does.
    line(&mut part, (-40.0, -60.0), (0.0, -52.0));
    part.msg("editpat:0");
    part.msg("spfield:direction");
    part.click_sketch(-20.0, -56.0);
    part.msg("accept");
    assert_ne!(sketch(&part).patterns, before.patterns);
}

/// A 40 mm line with its offset 10 to the left, and a line capping the gap at its right end.
fn capped_offset() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    line(&mut part, (-20.0, -20.0), (20.0, -20.0));
    part.msg("spattern:offset");
    part.click_sketch(0.0, -20.0);
    part.msg("value:distance=10");
    part.msg("accept");
    let up = sketch(&part)
        .points
        .iter()
        .map(|(_, p)| p.pos.y)
        .sum::<f64>()
        > -80.0;
    let side = if up { -10.0 } else { -30.0 };
    line(&mut part, (20.0, -20.0), (20.0, side));
    part
}

/// The height of the capped offset.
fn offset_side(part: &WorkspaceHarness) -> f64 {
    let sketch = sketch(part);
    let off = |(_, p): &&(Uuid, SketchPoint)| (p.pos.y + 20.0).abs() > 1.0;
    sketch.points.iter().find(off).expect("the copy").1.pos.y
}

const FOLLOWS: &str = "Curves can't move with the copies this pattern makes.";

/// An offset point at a corner also lies on the offset of the next curve, so a curve that ends on
/// the offset would be placed from itself.
#[test]
fn an_offset_refuses_a_curve_that_ends_on_it() {
    let mut part = capped_offset();
    let before = sketch(&part);
    assert_eq!(before.patterns[0].1.sources.len(), 1);
    let cap = (offset_side(&part) - 20.0) / 2.0;
    part.msg("editpat:0");
    part.msg("spfield:curves");
    part.click_sketch(20.0, cap);
    assert_eq!(part.notice().as_deref(), Some(FOLLOWS));
    part.msg("accept");
    assert_eq!(sketch(&part).patterns, before.patterns);
}

#[test]
fn an_offset_refuses_a_box_around_a_curve_that_ends_on_it() {
    let mut part = capped_offset();
    let before = sketch(&part);
    let cap = (offset_side(&part) - 20.0) / 2.0;
    part.msg("editpat:0");
    part.msg("spfield:curves");
    let [from, to] =
        [(26.0, cap - 7.0), (14.0, cap + 7.0)].map(|(x, y)| part.sketch_on_screen(x, y));
    part.msg("boxselect");
    part.move_to(from);
    part.press();
    for step in 1..=6u8 {
        part.wait(30);
        part.move_to(from + (to - from) * (f32::from(step) / 6.0));
    }
    part.wait(30);
    part.release();
    assert_eq!(part.notice().as_deref(), Some(FOLLOWS));
    part.msg("accept");
    assert_eq!(sketch(&part).patterns, before.patterns);
}

#[test]
fn an_offset_refuses_a_region_with_a_curve_that_ends_on_it() {
    let mut part = capped_offset();
    let side = offset_side(&part);
    line(&mut part, (-20.0, -20.0), (-20.0, side));
    let before = sketch(&part);
    part.msg("editpat:0");
    part.msg("spfield:curves");
    part.click_sketch(0.0, (side - 20.0) / 2.0);
    assert_eq!(part.notice().as_deref(), Some(FOLLOWS));
    part.msg("accept");
    assert_eq!(sketch(&part).patterns, before.patterns);
}

/// A curve on the next corner is offset along with the first as before.
#[test]
fn an_offset_takes_a_curve_beside_it() {
    let mut part = capped_offset();
    let other_side = -40.0 - offset_side(&part);
    line(&mut part, (-20.0, -20.0), (-32.0, other_side));
    part.msg("editpat:0");
    part.msg("spfield:curves");
    part.click_sketch(-26.0, (other_side - 20.0) / 2.0);
    part.msg("accept");
    let sketch = sketch(&part);
    let (id, offset) = &sketch.patterns[0];
    assert_eq!(offset.sources.len(), 2);
    assert!(!offset
        .sources
        .iter()
        .any(|c| sketch.follows_copies_of(*c, *id)));
}

/// A project saved before copies of copies followed, with a triangle on a copied corner whose copy
/// the last change of a parameter left behind (`docs/specs/saved-format.md` section 11).
fn old_project() -> WorkspaceHarness {
    let archive = include_bytes!("data/baselines/copies-of-copies.cadara");
    let id = serde_json::from_value("b532e314-a049-4094-a73b-5da11949079e".into());
    let part = WorkspaceHarness::import(archive, id.expect("a data id"));
    assert!(!sketch(&part).settles);
    part
}

/// Where the open sketch shows its `n`th point, solved for the parameters.
fn shown_point(part: &WorkspaceHarness, n: usize) -> Point2D {
    let dump = part.dump();
    let points = dump.iter().find(|l| l.starts_with("debug dump points:"));
    let points = points.expect("dump logs the points");
    let start = points
        .find(&format!("Point {n} ("))
        .expect("the point is shown");
    let (at, _) = points[start..].split_once(')').expect("a position");
    let (_, at) = at.split_once('(').expect("a position");
    let (x, y) = at.split_once(", ").expect("two numbers");
    Point2D::new(x.parse().expect("a number"), y.parse().expect("a number"))
}

/// How far the copy of the triangle's corner lies from its place, 20 to the right of the corner.
fn copy_of_the_corner_off_by(part: &WorkspaceHarness) -> f64 {
    let (corner, copy) = (shown_point(part, 11), shown_point(part, 15));
    copy.distance(Point2D::new(corner.x + 20.0, corner.y))
}

fn set_width(part: &mut WorkspaceHarness, width: u32) {
    part.msg("editparamvalue:wide");
    part.msg(&format!("paramexpr:{width}"));
    part.msg("paramcommit");
}

#[test]
fn a_parameter_changed_in_an_old_project_brings_its_copies_along_and_keeps_its_picks() {
    let mut part = old_project();
    let before = sketch(&part);
    part.msg("edit:0");
    assert!((copy_of_the_corner_off_by(&part) - 1.0).abs() < 1e-3);
    part.msg("cancel");

    set_width(&mut part, 25);
    let after = sketch(&part);
    assert!(after.settles);
    let curves = |sketch: &Sketch| sketch.entities.clone();
    assert_eq!(curves(&before), curves(&after));
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data());
    let built = data.expect("the part is open").persistent.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    part.msg("edit:0");
    assert!(copy_of_the_corner_off_by(&part) < 2e-3);
    part.msg("cancel");

    // One Undo takes both back, and the next change brings them along again.
    part.msg("undo");
    assert_eq!(sketch(&part), before);
    set_width(&mut part, 23);
    set_width(&mut part, 21);
    assert!(sketch(&part).settles);
}

#[test]
fn an_edit_of_an_old_sketch_brings_its_copies_along() {
    let mut part = old_project();
    part.msg("edit:0");
    // Wider copies of the rectangle move the corner the triangle stands on.
    part.msg("editpat:1");
    part.msg("value:spacing=33");
    part.msg("accept");
    assert!(copy_of_the_corner_off_by(&part) < 2e-3);
    part.msg("finish");
    let after = sketch(&part);
    assert!(after.settles);
    assert!(behind(&after) < 1e-9, "{} behind", behind(&after));
}

/// An assembly with the parameter of [`old_project`], and an inline part with the sketch of it, which
/// reads that parameter.
fn assembly_around_an_old_sketch() -> (WorkspaceHarness, DataId) {
    let old = old_project();
    let view = old.view();
    let part = view.open_data_by_id::<ModelingModule>(old.data());
    let part = &part.expect("the part is open").persistent;
    let step = part.steps()[0].clone();

    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).expect("it replays");
    let mut cb = ChangeBuilder::from(&view);
    let path = "/Table".try_into().expect("a valid document path");
    let document = view.create_document::<AssemblyModule>(&mut cb, path);
    let (document, table) = (document.id, document.primary);
    project.apply_changes(cb, &reg).expect("it applies");

    let view = project.create_view(&reg).expect("it replays");
    let mut cb = ChangeBuilder::from(&view);
    let document = view.open_document(document).expect("the document exists");
    let leg = document.create_data::<ModelingModule>(&mut cb).id;
    project.apply_changes(cb, &reg).expect("it applies");

    let view = project.create_view(&reg).expect("it replays");
    let mut cb = ChangeBuilder::from(&view);
    let assembly = view.open_data_by_id::<AssemblyModule>(table);
    let assembly = assembly.expect("the assembly exists");
    let name = "Leg".to_string();
    assembly.apply_persistent(
        AssemblyTransaction::AddInlinePart(InlinePart { data: leg, name }),
        &mut cb,
    );
    for parameter in part.parameters().iter().cloned() {
        assembly.apply_persistent(AssemblyTransaction::SetParameter(parameter), &mut cb);
    }
    let inline = view.open_data_by_id::<ModelingModule>(leg);
    let inline = inline.expect("the part exists");
    inline.apply_persistent(
        ModelingTransaction::Create(Create {
            id: step.id,
            before: None,
            name: step.name,
            operation: step.operation,
            part_number: None,
            folder: None,
            joins_touching: true,
        }),
        &mut cb,
    );
    for (input, expression) in step.expressions {
        inline.apply_persistent(
            ModelingTransaction::SetExpression {
                step_id: step.id,
                input,
                expression: Some(expression),
                settled: None,
            },
            &mut cb,
        );
    }
    project.apply_changes(cb, &reg).expect("it applies");

    let saved = project.to_bytes(&reg).expect("it saves");
    let archive = storage::files::archive_project(&saved, []).expect("it packs");
    (WorkspaceHarness::import(&archive, table), leg)
}

#[test]
fn a_parameter_changed_in_an_assembly_brings_the_copies_in_its_parts_along() {
    let (mut table, leg) = assembly_around_an_old_sketch();
    let settles = |table: &WorkspaceHarness| {
        let view = table.view();
        let part = view.open_data_by_id::<ModelingModule>(leg);
        let part = part.expect("the inline part exists");
        match &part.persistent.steps()[0].operation {
            ModelingOperation::Sketch(sketch) => sketch.settles,
            other => panic!("expected a sketch, got {other:?}"),
        }
    };
    assert!(!settles(&table));
    table.msg("addparam:other=3");
    assert!(!settles(&table), "the part does not read it");

    set_width(&mut table, 25);
    assert!(settles(&table));
    // One Undo takes both back.
    table.msg("undo");
    assert!(!settles(&table));
    set_width(&mut table, 23);
    assert!(settles(&table));
    table.open_tab(leg);
    table.msg("edit:0");
    let off = copy_of_the_corner_off_by(&table);
    assert!(off < 2e-3, "{off}");
}
