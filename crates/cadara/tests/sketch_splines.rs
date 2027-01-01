//! Splines in a sketch of the Part workspace, drawn, shaped and refused through the tools of the view.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::free_curve::Chain;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchConstraint, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use part_workspace::{Message, PartWorkspace};
use workspace_kit::kinds::WorkspaceMessage;

/// Corners of a wave the tests draw, in millimeters.
const WAVE: [(f64, f64); 4] = [(5.0, 7.0), (15.0, 21.0), (31.0, 9.0), (44.0, 26.0)];

fn start() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

/// Clicks `clicks` with the Spline tool, leaving it running.
fn spline(part: &mut WorkspaceHarness, clicks: &[(f64, f64)]) {
    part.msg("tool:spline");
    for (x, y) in clicks {
        part.wait(600);
        part.click_sketch(*x, *y);
    }
}

fn click(part: &mut WorkspaceHarness, (x, y): (f64, f64)) {
    part.wait(600);
    part.click_sketch(x, y);
}

/// Presses Enter outside of any field.
fn enter(part: &mut WorkspaceHarness) {
    part.send(WorkspaceMessage::of::<PartWorkspace>(Message::Confirm));
}

/// Presses the tile `label` of the suggestion bar.
fn press_tile(part: &mut WorkspaceHarness, label: &str) {
    let bar = line_of(part, "debug dump suggestions:");
    let tiles = &bar[bar.find('[').expect("the bar lists its tiles")..];
    let place = tiles
        .split("\", \"")
        .position(|tile| tile.contains(label))
        .unwrap_or_else(|| panic!("no {label} in {bar}"));
    part.msg(&format!("suggest:{}", place + 1));
}

fn sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data
        .session_data
        .draft
        .as_ref()
        .expect("the sketch is open");
    match &draft.item.operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// How many points each spline runs through and whether it is closed.
fn splines(part: &WorkspaceHarness) -> Vec<(usize, bool)> {
    sketch(part)
        .entities
        .iter()
        .filter_map(|(_, e)| match e {
            SketchEntity::Spline { through, closed } => Some((through.len(), *closed)),
            _ => None,
        })
        .collect()
}

fn line_of(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("the dump has no {start}"))
}

/// A point of the wave's curve between its second and third point.
fn on_curve(part: &WorkspaceHarness) -> (f64, f64) {
    let at = chain(part).at(1.5);
    (at.x, at.y)
}

/// The curve of the first spline.
fn chain(part: &WorkspaceHarness) -> Chain {
    let sketch = sketch(part);
    let (_, entity) = sketch
        .entities
        .iter()
        .find(|(_, e)| matches!(e, SketchEntity::Spline { .. }))
        .expect("the spline is drawn");
    Chain::of(&sketch, entity).expect("it draws")
}

#[test]
fn enter_ends_a_spline_and_undo_takes_one_point_back() {
    let mut part = start();
    spline(&mut part, &WAVE);
    assert_eq!(splines(&part), [(4, false)]);
    part.msg("undo");
    assert_eq!(splines(&part), [(3, false)]);
    click(&mut part, (50.0, 12.0));
    assert_eq!(splines(&part), [(4, false)]);
    enter(&mut part);
    click(&mut part, (60.0, 30.0));
    assert_eq!(splines(&part), [(4, false)], "Enter ended it");
}

#[test]
fn a_closed_spline_extrudes_from_the_bar() {
    let mut part = start();
    spline(&mut part, &WAVE);
    click(&mut part, WAVE[0]);
    assert_eq!(splines(&part), [(4, true)]);
    let bar = line_of(&part, "debug dump suggestions:");
    assert!(bar.contains("Finish and extrude"), "{bar}");
}

#[test]
fn a_double_click_on_a_spline_adds_a_point_and_shows_it_selected() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    part.msg("tool:select");
    let at = on_curve(&part);
    click(&mut part, at);
    part.wait(80);
    part.click_sketch(at.0, at.1);
    assert_eq!(splines(&part), [(5, false)]);
    let bar = line_of(&part, "debug dump suggestions:");
    assert!(
        bar.contains("1 spline") && bar.contains("Add point"),
        "{bar}"
    );
}

#[test]
fn delete_takes_a_selected_point_out_of_its_spline() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    part.msg("tool:select");
    click(&mut part, WAVE[1]);
    press_tile(&mut part, "Remove point");
    assert_eq!(splines(&part), [(3, false)]);
    assert_eq!(sketch(&part).points.len(), 3);
}

#[test]
fn a_pulled_arm_bends_the_spline_in_one_undo_step() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    part.msg("tool:select");
    let on = on_curve(&part);
    click(&mut part, on);
    let before = sketch(&part);
    let (id, _) = before.entities[0];
    let (_, back) = before.arm_ends(id, 1).expect("every point has an arm");
    let (from, to) = (
        part.sketch_on_screen(back.x, back.y),
        part.sketch_on_screen(back.x - 4.0, back.y + 3.0),
    );
    pull(&mut part, from, to, 0);
    let after = sketch(&part);
    let (_, back) = after.arm_ends(id, 1).expect("every point has an arm");
    let at = part.sketch_on_screen(back.x, back.y);
    assert!(at.distance(to) < 1.0, "{at:?} is not {to:?}");
    assert_eq!(after.points.len(), 5, "one arm is stored");
    part.msg("undo");
    assert_eq!(sketch(&part), before);
}

/// Drags from `from` to `to` after holding still for `hold_ms`.
fn pull(part: &mut WorkspaceHarness, from: iced::Point, to: iced::Point, hold_ms: u64) {
    part.move_to(from);
    part.wait(400);
    part.press();
    for _ in 0..hold_ms / 50 {
        part.wait(50);
        part.move_to(from);
    }
    for step in 1..=10u8 {
        let t = f32::from(step) / 10.0;
        part.wait(40);
        part.move_to(from + (to - from) * t);
    }
    part.release();
}

#[test]
fn an_arm_end_held_still_before_the_pull_draws_no_box() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    part.msg("tool:select");
    let on = on_curve(&part);
    click(&mut part, on);
    let id = sketch(&part).entities[0].0;
    let ahead = |part: &WorkspaceHarness| {
        let (ahead, _) = sketch(part)
            .arm_ends(id, 1)
            .expect("every point has an arm");
        part.sketch_on_screen(ahead.x, ahead.y)
    };
    // Clear of the curve first, where a held press may draw a box.
    for (off, hold_ms) in [((0.0, -70.0), 0), ((25.0, 10.0), 1000)] {
        let from = ahead(&part);
        let to = from + iced::Vector::new(off.0, off.1);
        pull(&mut part, from, to, hold_ms);
        let at = ahead(&part);
        assert!(at.distance(to) < 1.0, "{at:?} is not {to:?}");
    }
}

#[test]
fn a_clicked_arm_end_takes_a_horizontal() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    part.msg("tool:select");
    let on = on_curve(&part);
    click(&mut part, on);
    let id = sketch(&part).entities[0].0;
    let (ahead, _) = sketch(&part)
        .arm_ends(id, 1)
        .expect("every point has an arm");
    click(&mut part, (ahead.x, ahead.y));
    // Clear of the curve, only the arm is left selected.
    let on = on_curve(&part);
    click(&mut part, on);
    press_tile(&mut part, "Horizontal");
    let after = sketch(&part);
    let (ahead, back) = after.arm_ends(id, 1).expect("the arm is stored");
    assert!((ahead.y - back.y).abs() < 1e-3, "{ahead:?} {back:?}");
}

#[test]
fn deleting_the_last_point_names_the_dimension_its_neighbor_loses() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    part.msg("tool:select");
    click(&mut part, WAVE[2]);
    let id = sketch(&part).entities[0].0;
    let ahead = |part: &WorkspaceHarness| {
        let (ahead, _) = sketch(part)
            .arm_ends(id, 2)
            .expect("every point has an arm");
        ahead
    };
    let from = ahead(&part);
    let from = part.sketch_on_screen(from.x, from.y);
    pull(&mut part, from, from + iced::Vector::new(20.0, -30.0), 0);
    click(&mut part, (2.0, 34.0));
    part.msg("constraint:dimension");
    let end = ahead(&part);
    click(&mut part, (end.x, end.y));
    click(&mut part, WAVE[2]);
    let (x, y) = (WAVE[2].0 + end.x, WAVE[2].1 + end.y);
    click(&mut part, (x / 2.0 - 1.0, y / 2.0 + 1.0));
    part.msg("dimcommit");
    part.msg("tool:select");
    let held = sketch(&part);
    assert_eq!(held.constraints.len(), 1);

    click(&mut part, WAVE[3]);
    press_tile(&mut part, "Remove point");
    let after = sketch(&part);
    assert_eq!(after.constraints, []);
    let (_, before) = held.arm_ends(id, 2).expect("the arm is used");
    let (_, now) = after.arm_ends(id, 2).expect("the arm is used");
    assert!(now.distance(before) < 1e-9, "the curve jumps");
    let notice = part.notice().expect("it says what went");
    assert!(
        notice.starts_with("Deleting Point 4 removed Distance "),
        "{notice}"
    );
    part.msg("undo");
    assert_eq!(sketch(&part), held);
}

#[test]
fn tangent_joins_a_spline_smoothly_to_a_line() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    part.msg("tool:line");
    click(&mut part, WAVE[3]);
    click(&mut part, (60.0, 21.0));
    part.msg("tool:select");
    let on = on_curve(&part);
    click(&mut part, on);
    click(&mut part, (52.0, 23.5));
    press_tile(&mut part, "Tangent");
    let after = sketch(&part);
    assert!(after
        .constraints
        .iter()
        .any(|(_, c)| matches!(c, SketchConstraint::Parallel { .. })));
    let held: Vec<String> = part
        .dump()
        .into_iter()
        .filter(|line| line.contains("Tangent [Line 1, Spline 1]"))
        .collect();
    assert_eq!(held.len(), 1, "it is named as the Tangent it was asked for");
}

#[test]
fn trim_cuts_a_spline_at_the_line_across_it_in_one_undo_step() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    let before = chain(&part);
    let at = before.at(1.5);
    part.msg("tool:line");
    click(&mut part, (at.x - 4.0, at.y - 9.0));
    click(&mut part, (at.x + 4.0, at.y + 9.0));
    let whole = sketch(&part);
    part.msg("tool:trim");
    let far = before.at(2.6);
    click(&mut part, (far.x, far.y));
    let after = chain(&part);
    assert!(
        after.at(after.end()).distance(at) < 6.0,
        "it ends at the line"
    );
    for i in 0..=100 {
        let p = after.at(after.end() * f64::from(i) / 100.0);
        assert!(before.nearest(p).1 < 1e-9, "the kept part stays");
    }
    assert!(sketch(&part)
        .constraints
        .iter()
        .any(|(_, c)| matches!(c, SketchConstraint::PointOnEntity { .. })));
    part.msg("undo");
    assert_eq!(sketch(&part), whole);
}

#[test]
fn extend_runs_a_spline_straight_on_to_the_next_curve() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    let before = chain(&part);
    let (end, way) = (before.at(before.end()), before.direction(before.end()));
    let long = way.distance(Point2D::default());
    let (x, y) = (way.x / long, way.y / long);
    let hit = (end.x + 12.0 * x, end.y + 12.0 * y);
    part.msg("tool:line");
    click(&mut part, (hit.0 - 8.0 * y, hit.1 + 8.0 * x));
    click(&mut part, (hit.0 + 8.0 * y, hit.1 - 8.0 * x));
    part.msg("tool:extend");
    let near = before.at(before.end() - 0.2);
    click(&mut part, (near.x, near.y));
    let after = chain(&part);
    let reached = after.at(after.end());
    assert!(
        reached.distance(Point2D::new(hit.0, hit.1)) < 1e-2,
        "{reached:?}"
    );
    for i in 0..=100 {
        let p = before.at(before.end() * f64::from(i) / 100.0);
        assert!(after.nearest(p).1 < 1e-9, "the part before stays");
    }
}

#[test]
fn a_dragged_point_snaps_onto_a_spline_and_stays_there() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    let at = chain(&part).at(1.5);
    part.msg("tool:line");
    click(&mut part, (at.x + 1.0, at.y + 25.0));
    click(&mut part, (at.x, at.y));
    part.msg("tool:select");
    let after = sketch(&part);
    let id = after.entities[0].0;
    assert!(after.constraints.iter().any(
        |(_, c)| matches!(c, SketchConstraint::PointOnEntity { entity, .. } if *entity == id)
    ));
}

#[test]
fn a_fillet_at_a_spline_says_why_not_at_the_bottom() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    let at = on_curve(&part);
    part.take_notices();
    part.msg("sfillet");
    click(&mut part, at);
    let notice = part.notice().unwrap_or_default();
    let says = "This doesn't work with a spline. Extrude it, then use Fillet or Chamfer on the edge of the solid.";
    assert!(notice.starts_with(says), "{notice}");
    assert_eq!(splines(&part), [(4, false)]);
}

#[test]
fn offset_copies_a_clicked_spline() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    let at = on_curve(&part);
    part.msg("tool:select");
    part.msg("spattern:offset");
    click(&mut part, at);
    part.msg("value:distance=2");
    let dump = line_of(&part, "debug dump patterns:");
    assert!(
        dump.contains("Offset 1 sources=1 copies=1 ") && dump.contains("blocker=None"),
        "{dump}"
    );
    part.msg("accept");
    let after = sketch(&part);
    let copy = after.entities.iter().find_map(|(_, e)| match e {
        SketchEntity::Curve(_) => Chain::of(&after, e),
        _ => None,
    });
    let (copy, own) = (copy.expect("the copy is there"), chain(&part));
    for i in 0..=50 {
        let p = copy.at(copy.end() * f64::from(i) / 50.0);
        assert!((own.nearest(p).1 - 2.0).abs() < 1e-4, "{p:?}");
    }
    // Far past the bends of the wave, each of which is tighter than this.
    part.msg("editpat:0");
    part.msg("value:distance=40");
    let dump = line_of(&part, "debug dump patterns:");
    assert!(dump.contains("The distance is too large"), "{dump}");
}

#[test]
fn a_point_picked_with_a_spline_is_held_on_it_from_the_bar() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    part.msg("tool:point");
    let off = (60.0, 30.0);
    click(&mut part, off);
    part.msg("tool:select");
    click(&mut part, off);
    let on = on_curve(&part);
    click(&mut part, on);
    press_tile(&mut part, "Coincident");
    let held = sketch(&part);
    let point = held.points.last().expect("the point is stored").1.pos;
    assert!(point.distance(Point2D::new(off.0, off.1)) > 1.0);
    assert_eq!(held.constraints.len(), 1);
}

/// A spline with a used arm at its second point and the Dimension tool on.
fn dimensioning(part: &mut WorkspaceHarness) {
    spline(part, &WAVE);
    enter(part);
    part.msg("tool:select");
    let on = on_curve(part);
    click(part, on);
    let (from, _) = arm_ends(part);
    let to = from + iced::Vector::new(20.0, -30.0);
    pull(part, from, to, 0);
    // Off the curve, so the tool starts without the selection.
    click(part, (2.0, 34.0));
    part.msg("constraint:dimension");
}

/// Both ends of the arm at the second point on screen, the one toward the next point first.
fn arm_ends(part: &WorkspaceHarness) -> (iced::Point, iced::Point) {
    let sketch = sketch(part);
    let (ahead, back) = sketch
        .arm_ends(sketch.entities[0].0, 1)
        .expect("every point has an arm");
    (
        part.sketch_on_screen(ahead.x, ahead.y),
        part.sketch_on_screen(back.x, back.y),
    )
}

/// How long the arm at the second point is toward the point before.
fn back_length(part: &WorkspaceHarness) -> f64 {
    let sketch = sketch(part);
    let (id, entity) = &sketch.entities[0];
    let SketchEntity::Spline { through, .. } = entity else {
        panic!("the spline is drawn first");
    };
    let point = sketch
        .point_position(through[1].point)
        .expect("its points are stored");
    let (_, back) = sketch.arm_ends(*id, 1).expect("every point has an arm");
    back.distance(point)
}

/// The values of the dimensions on the other side of an arm.
fn arm_lengths(part: &WorkspaceHarness) -> Vec<f64> {
    let sketch = sketch(part);
    let length = |(_, c): &(_, SketchConstraint)| match c {
        SketchConstraint::ArmLength { value, .. } => Some(*value),
        _ => None,
    };
    sketch.constraints.iter().filter_map(length).collect()
}

/// Picks the end of the arm toward the point before, places its value and types `text`.
fn hold_back(part: &mut WorkspaceHarness, text: &str) {
    let (_, back) = arm_ends(part);
    part.wait(600);
    part.move_to(back);
    part.press();
    part.release();
    click(part, (2.0, 34.0));
    part.msg(&format!("dimval:{text}"));
    part.msg("dimcommit");
}

#[test]
fn the_other_side_of_an_arm_takes_a_typed_length() {
    let mut part = start();
    dimensioning(&mut part);
    let before = sketch(&part);
    hold_back(&mut part, "6.5");
    assert_eq!(arm_lengths(&part), [6.5]);
    assert!((back_length(&part) - 6.5).abs() < 1e-9);
    assert!(part.ui_text("6.5 mm").is_some(), "its value shows");

    let held = sketch(&part);
    for refused in ["0", "-3"] {
        part.msg("dim:0");
        part.msg(&format!("dimval:{refused}"));
        assert!(part
            .ui_text("Enter a length above 0, like 5 or 5 mm.")
            .is_some());
        part.msg("dimcommit");
        assert_eq!(sketch(&part), held, "{refused} is refused");
        part.key("Escape");
    }

    part.msg("undo");
    assert_eq!(arm_lengths(&part), [0.0; 0]);
    assert!((back_length(&part) - 6.5).abs() > 1e-3);
    assert_eq!(sketch(&part).points, before.points);
}

#[test]
fn a_parameter_drives_the_other_side_of_an_arm_and_delete_frees_it() {
    let mut part = start();
    part.msg("addparam:reach=5");
    dimensioning(&mut part);
    let used = back_length(&part);
    hold_back(&mut part, "reach+2");
    assert!((resolved_back(&part) - 7.0).abs() < 1e-9);
    assert!(part.ui_text("fx: 7 mm").is_some(), "its value says so");

    part.msg("tool:select");
    delete_arm_length(&mut part);
    assert_eq!(arm_lengths(&part), [0.0; 0]);
    assert!(used > 0.0 && resolved_back(&part) > 0.0, "the arm stays");
}

/// Deletes the dimension on the other side of an arm.
fn delete_arm_length(part: &mut WorkspaceHarness) {
    let held = sketch(part)
        .constraints
        .iter()
        .position(|(_, c)| matches!(c, SketchConstraint::ArmLength { .. }))
        .expect("the other side is held");
    part.msg(&format!("selcon:{held}"));
    part.msg("delcon");
}

/// How long the other side of the arm at the second point is with the expressions of the step.
fn resolved_back(part: &WorkspaceHarness) -> f64 {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.clone().expect("the sketch is open");
    let step = data
        .persistent
        .resolve(&draft.item, &[])
        .expect("the expressions evaluate");
    let ModelingOperation::Sketch(sketch) = &step.operation else {
        panic!("the draft is a sketch");
    };
    let SketchEntity::Spline { through, .. } = &sketch.entities[0].1 else {
        panic!("the spline is drawn first");
    };
    through[1].back.expect("the arm is used")
}

/// How many degrees of freedom the sketch dialog says are left.
fn freedom_left(part: &mut WorkspaceHarness) -> usize {
    (2..40)
        .find(|n| {
            let line = format!("{n} sizes or places are still free");
            part.ui_text(&line).is_some()
        })
        .expect("the dialog says how free the sketch is")
}

#[test]
fn a_used_arm_counts_both_sides_and_marks_them_until_dimensions_hold_them() {
    let mut part = start();
    dimensioning(&mut part);
    part.msg("tool:select");
    part.msg("showfree");
    let free = line_of(&part, "debug dump free:");
    let (_, arms) = free.split_once(" arms=").expect("it lists the arms");
    assert_eq!(arms.matches("Arm of Point 2").count(), 2, "{free}");
    assert_eq!(arms.matches("other side").count(), 1, "{free}");
    part.msg("showfree");
    assert!(line_of(&part, "debug dump free:").ends_with(" arms=[]"));

    let left = freedom_left(&mut part);
    part.msg("constraint:dimension");
    hold_back(&mut part, "6.5");
    part.msg("tool:select");
    assert_eq!(freedom_left(&mut part), left - 1);
    delete_arm_length(&mut part);
    assert_eq!(freedom_left(&mut part), left);
}

#[test]
fn a_pull_on_a_held_side_leaves_its_length() {
    let mut part = start();
    dimensioning(&mut part);
    hold_back(&mut part, "6.5");
    part.msg("tool:select");
    let on = on_curve(&part);
    click(&mut part, on);
    let (ahead, back) = arm_ends(&part);
    let along = back + (back - ahead) * 0.8;
    part.move_to(back);
    part.wait(700);
    part.press();
    for step in 1..=10u8 {
        part.wait(40);
        part.move_to(back + (along - back) * (f32::from(step) / 10.0));
    }
    assert!(
        part.dump().iter().any(|line| line.contains("locked=true")),
        "the drag says so"
    );
    part.release();
    let (_, after) = arm_ends(&part);
    assert!(after.distance(back) < 0.1, "{after:?} is not {back:?}");
    assert!((back_length(&part) - 6.5).abs() < 1e-9);
}

#[test]
fn deleting_the_point_of_an_arm_names_the_dimension_of_its_other_side() {
    let mut part = start();
    dimensioning(&mut part);
    hold_back(&mut part, "6.5");
    part.msg("tool:select");
    assert_eq!(arm_lengths(&part), [6.5]);
    // The first dimension scaled the sketch.
    let at = sketch(&part).points[1].1.pos;
    click(&mut part, (at.x, at.y));
    press_tile(&mut part, "Remove point");
    assert_eq!(arm_lengths(&part), [0.0; 0]);
    let notice = part.notice().expect("it says what went");
    assert!(
        notice.starts_with("Deleting Point 2 removed Arm length"),
        "{notice}"
    );
}
