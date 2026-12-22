//! A notice names what an edit of a sketch removes that the user didn't pick, and one Undo brings
//! all of it back.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// The middle of the 8 mm arc of [`rounded`].
const ARC: (f64, f64) = (17.657, 10.657);
/// The center of that arc, which [`turned`] turns its hole about.
const CENTER: (f64, f64) = (12.0, 5.0);

fn sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    match data.session_data.draft.clone() {
        Some(draft) => match draft.item.operation {
            ModelingOperation::Sketch(sketch) => sketch,
            other => panic!("expected a sketch, got {other:?}"),
        },
        None => panic!("the sketch is open"),
    }
}

fn empty_sketch() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

/// Draws with `tool` through `points`, then goes back to Select.
fn draw(part: &mut WorkspaceHarness, tool: &str, points: &[(f64, f64)]) {
    part.msg(&format!("tool:{tool}"));
    for (x, y) in points {
        part.click_sketch(*x, *y);
    }
    if tool == "line" {
        part.msg("escape");
    }
    part.msg("tool:select");
}

/// With Dimension armed, picks `picks`, places the value at `at` and types `value`.
fn dimension(part: &mut WorkspaceHarness, picks: &[(f64, f64)], at: (f64, f64), value: &str) {
    part.msg("constraint:dimension");
    for (x, y) in picks.iter().chain([&at]) {
        part.click_sketch(*x, *y);
    }
    part.msg(&format!("dimval:{value}"));
    part.msg("dimcommit");
    part.msg("tool:select");
}

/// Copies the curve at `source` with a `kind` pattern whose `field` takes `reference`.
fn pattern(
    part: &mut WorkspaceHarness,
    kind: &str,
    source: (f64, f64),
    (field, reference): (&str, (f64, f64)),
) {
    part.msg(&format!("spattern:{kind}"));
    part.click_sketch(source.0, source.1);
    part.msg(&format!("spfield:{field}"));
    part.click_sketch(reference.0, reference.1);
    if kind == "circular" {
        part.msg("value:count=4");
    }
    part.msg("accept");
}

/// A 40 x 25 mm rectangle with an 8 mm fillet on its top right corner and a hole beside it.
fn rounded() -> WorkspaceHarness {
    let mut part = empty_sketch();
    draw(&mut part, "rect", &[(-20.0, -12.0), (20.0, 13.0)]);
    draw(&mut part, "circle", &[(6.0, 5.0), (7.5, 5.0)]);
    part.msg("sfillet:fillet");
    part.click_sketch(20.0, 13.0);
    part.msg("sfvalue:radius=8");
    part.msg("sfaccept");
    part
}

/// [`rounded`] with the hole turned about `center`.
fn turned_about(center: (f64, f64)) -> WorkspaceHarness {
    let mut part = rounded();
    pattern(&mut part, "circular", (7.5, 5.0), ("center", center));
    assert_eq!(sketch(&part).patterns.len(), 1);
    assert_eq!(part.notice(), None);
    part
}

fn turned() -> WorkspaceHarness {
    turned_about(CENTER)
}

/// Clicks the curve at `at` and presses Delete, late enough to be no double-click.
fn delete(part: &mut WorkspaceHarness, at: (f64, f64)) {
    part.wait(600);
    part.click_sketch(at.0, at.1);
    part.ui_key("Delete");
}

/// Runs `edit`, which has to say `notice` and to be undone in one step.
#[track_caller]
fn says(part: &mut WorkspaceHarness, notice: &str, edit: impl FnOnce(&mut WorkspaceHarness)) {
    let before = sketch(part);
    edit(part);
    assert_eq!(part.notice().as_deref(), Some(notice));
    assert_ne!(sketch(part), before);
    part.msg("undo");
    assert_eq!(sketch(part), before, "one Undo brings everything back");
}

#[test]
fn deleting_a_fillet_names_the_pattern_turned_about_its_center() {
    const GONE: &str = "Deleting Fillet 1 removed Circular pattern 1";
    says(&mut turned(), GONE, |part| delete(part, ARC));
    says(&mut turned(), GONE, |part| part.msg("delfillet:0"));
    says(&mut turned(), GONE, |part| {
        part.msg("selfillet:0");
        part.msg("delcon");
    });
}

#[test]
fn leaving_the_corner_out_of_the_fillet_names_the_pattern() {
    says(
        &mut turned(),
        "Fillet 1 removed Circular pattern 1",
        |part| {
            part.msg("editfillet:0");
            part.click_sketch(-20.0, -12.0);
            part.click_sketch(ARC.0, ARC.1);
            part.msg("sfaccept");
        },
    );
}

#[test]
fn deleting_a_chamfer_names_the_pattern_turned_about_its_end() {
    let mut part = empty_sketch();
    draw(&mut part, "rect", &[(-20.0, -12.0), (20.0, 13.0)]);
    draw(&mut part, "circle", &[(6.0, 5.0), (7.5, 5.0)]);
    part.msg("sfillet:chamfer");
    part.click_sketch(20.0, 13.0);
    part.msg("sfvalue:distance=8");
    part.msg("sfaccept");
    pattern(&mut part, "circular", (7.5, 5.0), ("center", (20.0, 5.0)));
    assert_eq!(sketch(&part).patterns.len(), 1);
    says(
        &mut part,
        "Deleting Chamfer 1 removed Circular pattern 1",
        |part| part.msg("delfillet:0"),
    );
}

#[test]
fn deleting_the_arc_of_a_released_fillet_names_the_pattern() {
    let mut part = turned();
    part.msg("releasefillet:0");
    assert_eq!(part.notice(), None);
    says(
        &mut part,
        "Deleting Arc 1 removed Circular pattern 1 and Radius R 8 mm",
        |part| delete(part, ARC),
    );
}

#[test]
fn taking_control_of_a_fillet_names_the_pattern_turned_about_its_corner() {
    says(
        &mut turned_about((20.0, 13.0)),
        "Taking control of Fillet 1 removed Circular pattern 1",
        |part| part.msg("releasefillet:0"),
    );
}

#[test]
fn deleting_a_trimmed_side_names_the_fillet() {
    says(&mut rounded(), "Deleting Line 2 removed Fillet 1", |part| {
        delete(part, (20.0, -5.0));
    });
}

/// A hole of 5 mm radius at (15, 0) mirrored about a vertical line on x = 0.
fn mirrored() -> WorkspaceHarness {
    let mut part = empty_sketch();
    draw(&mut part, "line", &[(0.0, -20.0), (0.0, 25.0)]);
    draw(&mut part, "circle", &[(15.0, 0.0), (20.0, 0.0)]);
    pattern(&mut part, "mirror", (20.0, 0.0), ("line", (0.0, 20.0)));
    assert_eq!(sketch(&part).patterns.len(), 1);
    part
}

#[test]
fn deleting_or_trimming_the_mirror_line_names_the_mirror() {
    says(
        &mut mirrored(),
        "Deleting Line 1 removed Mirror 1",
        |part| {
            delete(part, (0.0, 20.0));
        },
    );
    says(&mut mirrored(), "Trim removed Mirror 1", |part| {
        part.msg("tool:trim");
        part.click_sketch(0.0, 20.0);
    });
}

#[test]
fn deleting_the_only_source_names_the_pattern_or_offset() {
    says(
        &mut mirrored(),
        "Deleting Circle 1 removed Mirror 1",
        |part| {
            delete(part, (20.0, 0.0));
        },
    );
    let mut part = empty_sketch();
    draw(&mut part, "circle", &[(0.0, 0.0), (10.0, 0.0)]);
    part.msg("spattern:offset");
    part.click_sketch(10.0, 0.0);
    part.msg("accept");
    assert_eq!(sketch(&part).patterns.len(), 1);
    says(&mut part, "Deleting Circle 1 removed Offset 1", |part| {
        delete(part, (10.0, 0.0));
    });
}

#[test]
fn several_things_are_listed_the_pattern_before_the_dimensions() {
    let mut part = mirrored();
    dimension(&mut part, &[(0.0, 20.0)], (-30.0, 5.0), "50");
    says(
        &mut part,
        "Deleting Line 1 removed Mirror 1 and Distance 50 mm",
        |part| delete(part, (0.0, 20.0)),
    );
}

#[test]
fn past_four_a_notice_names_three_and_counts_the_rest() {
    let mut part = empty_sketch();
    draw(&mut part, "line", &[(0.0, -20.0), (0.0, 25.0)]);
    for y in [-15.0, -5.0, 5.0, 15.0] {
        draw(&mut part, "circle", &[(15.0, y), (18.0, y)]);
        pattern(&mut part, "mirror", (18.0, y), ("line", (0.0, 22.0)));
    }
    assert_eq!(sketch(&part).patterns.len(), 4);
    says(
        &mut part,
        "Deleting Line 1 removed Mirror 1, Mirror 2, Mirror 3 and Mirror 4",
        |part| delete(part, (0.0, 22.0)),
    );
    dimension(&mut part, &[(0.0, 22.0)], (-30.0, 5.0), "50");
    says(
        &mut part,
        "Deleting Line 1 removed Mirror 1, Mirror 2, Mirror 3 and 2 more",
        |part| delete(part, (0.0, 22.0)),
    );
}

#[test]
fn a_smaller_count_names_what_stood_on_the_dropped_copies() {
    let mut part = empty_sketch();
    draw(&mut part, "circle", &[(20.0, 0.0), (23.0, 0.0)]);
    part.msg("spattern:circular");
    part.click_sketch(23.0, 0.0);
    part.msg("value:count=4");
    part.msg("accept");
    draw(&mut part, "line", &[(0.0, -20.0), (-40.0, -30.0)]);
    assert_eq!(sketch(&part).entities.len(), 5);
    says(&mut part, "Circular pattern 1 removed Line 1", |part| {
        part.msg("editpat:0");
        part.msg("value:count=2");
        part.msg("accept");
    });
}

/// A hexagon centered on the mirrored copy of the end of a line.
fn hexagon_on_a_copy() -> WorkspaceHarness {
    let mut part = empty_sketch();
    draw(&mut part, "line", &[(0.0, -10.0), (0.0, 30.0)]);
    draw(&mut part, "line", &[(10.0, 0.0), (10.0, 5.0)]);
    pattern(&mut part, "mirror", (10.0, 2.5), ("line", (0.0, 20.0)));
    draw(&mut part, "polygon", &[(-10.0, 0.0), (-16.0, 0.0)]);
    part
}

#[test]
fn deleting_a_pattern_deletes_and_names_the_polygon_centered_on_a_copy() {
    let mut part = hexagon_on_a_copy();
    let delete_mirror = |part: &mut WorkspaceHarness| {
        part.msg("selpat:0");
        part.msg("delcon");
    };
    says(
        &mut part,
        "Deleting Mirror 1 removed Polygon 1",
        delete_mirror,
    );

    delete_mirror(&mut part);
    let left = sketch(&part);
    assert!(left.polygons.is_empty(), "{:?}", left.polygons);
    assert_eq!(left.entities.len(), 2, "no side stays behind");
}

#[test]
fn a_polygon_deleted_with_the_copy_under_it_loads_as_shown() {
    let mut part = hexagon_on_a_copy();
    part.msg("finish");
    part.msg("edit:0");
    part.msg("selpat:0");
    part.msg("delcon");
    let shown = sketch(&part);
    assert_eq!(shown.entities.len(), 2);
    part.msg("finish");

    let folder = std::env::temp_dir().join(format!("cadara-lost-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("a scratch folder");
    part.save(&folder);
    let mut loaded = WorkspaceHarness::load(&folder, part.data());
    std::fs::remove_dir_all(&folder).expect("the scratch folder is there");
    loaded.msg("edit:0");
    assert_eq!(sketch(&loaded), shown);
}

/// A circle mirrored about the top side of a hexagon of 20 mm radius.
fn mirrored_about_a_side() -> WorkspaceHarness {
    let mut part = empty_sketch();
    draw(&mut part, "polygon", &[(0.0, 0.0), (20.0, 0.0)]);
    draw(&mut part, "circle", &[(0.0, 26.0), (3.0, 26.0)]);
    pattern(&mut part, "mirror", (3.0, 26.0), ("line", (5.0, 17.32)));
    assert_eq!(sketch(&part).patterns.len(), 1);
    part
}

#[test]
fn deleting_a_polygon_side_names_the_mirror_and_how_to_keep_the_sides() {
    says(
        &mut mirrored_about_a_side(),
        "Deleting Polygon 1 removed Mirror 1. Take control in its dialog first to delete single sides.",
        |part| delete(part, (5.0, 17.32)),
    );
}

#[test]
fn deleting_two_curves_calls_them_the_selection() {
    let mut part = mirrored();
    draw(&mut part, "line", &[(30.0, -10.0), (30.0, 10.0)]);
    says(
        &mut part,
        "Deleting the selection removed Mirror 1",
        |part| {
            part.click_sketch(0.0, 20.0);
            delete(part, (30.0, 5.0));
        },
    );
}

#[test]
fn a_curve_that_takes_only_its_own_constraints_goes_without_a_word() {
    let mut part = rounded();
    draw(&mut part, "line", &[(30.0, -10.0), (30.0, 10.0)]);
    delete(&mut part, (30.0, 5.0));
    assert_eq!(part.notice(), None);
    delete(&mut part, ARC);
    assert_eq!(part.notice(), None);
}

/// A sketch on a 40 x 25 x 10 mm plate with one edge projected and a hole mirrored about it.
fn mirrored_about_an_edge() -> WorkspaceHarness {
    let mut part = empty_sketch();
    draw(&mut part, "rect", &[(0.0, 0.0), (40.0, 25.0)]);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:project");
    part.click_world([40.0, 12.5, 0.0]);
    part.msg("tool:select");
    assert_eq!(sketch(&part).entities.len(), 1);
    draw(&mut part, "circle", &[(55.0, 10.0), (60.0, 10.0)]);
    pattern(&mut part, "mirror", (60.0, 10.0), ("line", (40.0, 18.0)));
    assert_eq!(sketch(&part).patterns.len(), 1);
    part
}

#[test]
fn deleting_a_projected_edge_names_the_mirror_about_it() {
    says(
        &mut mirrored_about_an_edge(),
        "Deleting Line 1 removed Mirror 1",
        |part| delete(part, (40.0, 18.0)),
    );
}

#[test]
fn a_smaller_count_deletes_the_polygon_centered_on_a_dropped_copy() {
    let mut part = empty_sketch();
    draw(&mut part, "circle", &[(20.0, 0.0), (23.0, 0.0)]);
    part.msg("spattern:circular");
    part.click_sketch(23.0, 0.0);
    part.msg("value:count=4");
    part.msg("accept");
    draw(&mut part, "polygon", &[(0.0, -20.0), (8.0, -20.0)]);
    assert_eq!(sketch(&part).entities.len(), 4 + 7);
    let fewer = |part: &mut WorkspaceHarness| {
        part.msg("editpat:0");
        part.msg("value:count=2");
        part.msg("accept");
    };
    says(&mut part, "Circular pattern 1 removed Polygon 1", fewer);

    fewer(&mut part);
    assert_eq!(sketch(&part).entities.len(), 2, "no side stays behind");
}
