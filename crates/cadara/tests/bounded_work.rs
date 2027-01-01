//! A change that stops at a bound on the work of a replay (`docs/specs/saved-format.md`
//! section 11) tells the user why nothing moved.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_pattern::{
    copy_id, AngleSpread, PatternKind, SketchPattern,
};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_solve::TOO_LARGE_TO_SOLVE;
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use uuid::Uuid;

const START: Uuid = Uuid::from_u128(1);
const END: Uuid = Uuid::from_u128(2);
const LINE: Uuid = Uuid::from_u128(3);

const fn stored(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

/// 165 construction triangles, each around the mirror image of a corner of the one before about a
/// line of its own. Gives the last image, which reads hundreds of points.
fn images(sketch: &mut Sketch, first: u128, x: f64) -> Uuid {
    let id = |k: u128| Uuid::from_u128(first + k);
    let mut image = (id(0), stored(x, 1.0));
    for level in 1..=165_u32 {
        let own = u128::from(level) * 100;
        let (polygon, axis, pattern) = (id(own), id(own + 1), id(own + 2));
        let (start, end) = (id(own + 3), id(own + 4));
        let part = |part| polygon_part(polygon, part);
        // Each change places all polygons and patterns of its sketch anew, so every level is made
        // in a sketch of its own.
        let (at, mut alone) = (image.1.pos, Sketch::default());
        // Corner 1 lies 3 mm right of the center and the line halfway, so the image is on the center.
        alone.points.extend([
            image,
            (part(PolygonPart::Corner(0)), stored(at.x - 1.5, at.y - 2.6)),
            (start, stored(at.x + 1.5, at.y - 5.0)),
            (end, stored(at.x + 1.5, at.y + 5.0)),
        ]);
        let line = SketchEntity::Line { start, end };
        alone.entities.push((axis, line));
        alone.apply_change(SketchChange::SetPolygon {
            id: polygon,
            polygon: SketchPolygon {
                center: image.0,
                sides: 3,
                fit: PolygonFit::Inscribed,
            },
        });
        alone.apply_change(SketchChange::SetPattern {
            id: pattern,
            pattern: SketchPattern {
                sources: vec![part(PolygonPart::Side(1))],
                kind: PatternKind::Mirror { axis },
                mixed_ids: false,
            },
        });
        // The next level brings its center, the last one has none after it.
        let next = copy_id(pattern, part(PolygonPart::Corner(1)), 1);
        let pos = alone.point_position(next).expect("the image is placed");
        image = (next, SketchPoint { pos, fixed: false });
        alone.points.retain(|(id, _)| *id != next);
        sketch.points.append(&mut alone.points);
        sketch.entities.append(&mut alone.entities);
        sketch.polygons.append(&mut alone.polygons);
        sketch.patterns.append(&mut alone.patterns);
    }
    sketch.points.push(image);
    // Hundreds of closed curves across each other would take minutes to split into regions.
    sketch.construction = sketch.entities.iter().map(|(id, _)| *id).collect();
    image.0
}

/// A sketch holding one line, from (-60, 0) to (-20, 9).
fn one_line() -> Sketch {
    let mut sketch = Sketch::default();
    sketch.points.push((START, stored(-60.0, 0.0)));
    sketch.points.push((END, stored(-20.0, 9.0)));
    let line = SketchEntity::Line {
        start: START,
        end: END,
    };
    sketch.entities.push((LINE, line));
    sketch
}

/// A part whose only step is `sketch`, opened from its saved project.
fn part_with(sketch: Sketch) -> WorkspaceHarness {
    let reg = modules::registry();
    let mut project = project::Project::new();
    let blank = project.create_view(&reg).expect("an empty project replays");
    let mut cb = project::ChangeBuilder::from(&blank);
    let _ =
        blank.create_document::<ModelingModule>(&mut cb, "/Part".try_into().expect("a valid path"));
    project.apply_changes(cb, &reg).expect("the part is added");
    let view = project.create_view(&reg).expect("the project replays");
    let mut cb = project::ChangeBuilder::from(&view);
    let part = view
        .open_data_by_type::<ModelingModule>()
        .next()
        .expect("the project holds the part");
    part.apply_persistent(
        ModelingTransaction::Create(Create {
            id: Uuid::from_u128(9),
            before: None,
            name: "Sketch".into(),
            operation: ModelingOperation::Sketch(sketch),
            part_number: None,
            joins_touching: true,
            folder: None,
        }),
        &mut cb,
    );
    project
        .apply_changes(cb, &reg)
        .expect("the sketch is added");
    let folder = std::env::temp_dir().join(format!("cadara-bounded-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("the temporary folder is writable");
    storage::files::write_project(&storage::layout::log_path(&folder), &project, &reg)
        .expect("the project saves");
    let opened = WorkspaceHarness::load(&folder, part.id);
    std::fs::remove_dir_all(&folder).expect("the folder was just made");
    opened
}

/// Renames and deletes a parameter many others read, on a tab that has none yet.
fn rename_and_delete(tab: &mut WorkspaceHarness) {
    let uses = vec!["d"; 16_000].join("+");
    tab.msg(&format!("addparam:d=1{}", "0".repeat(280)));
    tab.msg(&format!("addparam:sum={uses}"));
    tab.msg("openparams");
    tab.show_side_panels();

    tab.msg("editparam:d");
    tab.msg(&format!("paramname:{}", "a".repeat(300)));
    tab.msg("paramcommit");
    let error = "Renaming “d” would make a formula too long. Try a shorter name.";
    assert!(
        tab.ui_text(error).is_some(),
        "the row says why it stays open"
    );
    tab.msg("paramname:e");
    assert!(tab.ui_text(error).is_none());
    tab.msg("paramname:d");
    tab.msg("paramcommit");

    tab.take_notices();
    tab.msg("delparam:d");
    tab.msg("confirmdelparam");
    assert_eq!(
        tab.take_notices(),
        ["Couldn't delete “d”. Replacing it with its value would make a formula too long. Simplify the formulas that use it first."]
    );
}

#[test]
fn a_part_says_why_a_parameter_keeps_its_name_or_stays() {
    let mut part = WorkspaceHarness::part();
    rename_and_delete(&mut part);
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let names: Vec<&str> = data
        .persistent
        .parameters()
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["d", "sum"]);
}

#[test]
fn an_assembly_says_why_a_parameter_keeps_its_name_or_stays() {
    let mut assembly = WorkspaceHarness::assembly();
    rename_and_delete(&mut assembly);
    let view = assembly.view();
    let data = view
        .open_data_by_id::<assembly_module::AssemblyModule>(assembly.data())
        .expect("the assembly is open");
    let names: Vec<&str> = data
        .persistent
        .parameters()
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["d", "sum"]);
}

#[test]
fn a_constraint_on_a_sketch_too_large_to_solve_says_so() {
    let mut sketch = one_line();
    let (a, b) = (
        images(&mut sketch, 100_000, 0.0),
        images(&mut sketch, 200_000, 200.0),
    );
    let apart = SketchConstraint::Distance {
        a,
        b,
        value: 150.0,
        axis: DistanceAxis::Aligned,
    };
    sketch.constraints.push((Uuid::from_u128(5), apart));
    let mut part = part_with(sketch);
    part.msg("edit:0");
    part.frame_sketch(Point2D::new(-40.0, 4.5), 5.0);
    part.click_sketch(-40.0, 4.5);
    let notice = part.msg_notice("constraint:horizontal");
    assert_eq!(notice.as_deref(), Some(TOO_LARGE_TO_SOLVE));
    assert!(part.ui_text("Too large to solve").is_some());
}

#[test]
fn a_pattern_past_the_copies_of_a_sketch_says_why_it_cannot_be_accepted() {
    let mut sketch = one_line();
    let pattern = SketchPattern {
        sources: vec![LINE; 100_000],
        kind: PatternKind::Circular {
            center: START,
            count: 500,
            angle: std::f64::consts::TAU,
            spread: AngleSpread::Total,
        },
        mixed_ids: false,
    };
    sketch.patterns.push((Uuid::from_u128(4), pattern));
    let mut part = part_with(sketch);
    part.msg("edit:0");
    part.msg("editpat:0");
    let blocker = "The patterns of this sketch would make too many copies.";
    assert!(part.dump().iter().any(|line| line.contains(blocker)));
}
