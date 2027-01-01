//! Ellipses and elliptical arcs in a sketch of the Part workspace, drawn, sized, dragged and refused through the tools of the view.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchConstraint, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::oval::OvalPart;
use modeling_module::ModelingModule;

/// Clicks of a level ellipse 30 long and 16 wide around (20, 12), its right end second.
const LEVEL: [(f64, f64); 3] = [(20.0, 12.0), (35.0, 12.0), (20.0, 20.0)];

fn start() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

fn click(part: &mut WorkspaceHarness, (x, y): (f64, f64)) {
    part.wait(600);
    part.click_sketch(x, y);
}

/// Clicks `clicks` with the tool `name` and goes back to Select.
fn draw(name: &str, clicks: &[(f64, f64)]) -> WorkspaceHarness {
    let mut part = start();
    part.msg(&format!("tool:{name}"));
    for at in clicks {
        click(&mut part, *at);
    }
    part.msg("tool:select");
    part
}

fn drag(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    let (from, to) = (
        part.sketch_on_screen(from.0, from.1),
        part.sketch_on_screen(to.0, to.1),
    );
    part.wait(600);
    part.move_to(from);
    part.press();
    for step in 1..=10u8 {
        part.wait(40);
        part.move_to(from + (to - from) * (f32::from(step) / 10.0));
    }
    part.release();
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

fn line_of(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("the dump has no {start}"))
}

/// The ellipses and elliptical arcs of the sketch.
fn ovals(part: &WorkspaceHarness) -> Vec<OvalPart> {
    let sketch = sketch(part);
    sketch
        .entities
        .iter()
        .filter_map(|(_, entity)| OvalPart::of(&sketch, entity))
        .collect()
}

fn assert_radii(part: &WorkspaceHarness, expected: [f64; 2]) {
    let radii = ovals(part)[0].oval.radii();
    let close = (0..2).all(|i| (radii[i] - expected[i]).abs() < 0.1);
    assert!(close, "{radii:?} is not {expected:?}");
}

#[test]
fn three_clicks_draw_an_ellipse_in_one_undo_step() {
    let mut part = draw("ellipse", &LEVEL);
    assert_radii(&part, [15.0, 8.0]);
    let bar = line_of(&part, "debug dump suggestions:");
    assert!(bar.contains("Finish and extrude"), "{bar}");
    part.msg("undo");
    assert!(sketch(&part).entities.is_empty());
    assert!(sketch(&part).points.is_empty());
}

#[test]
fn both_sizes_take_typing_and_become_dimensions() {
    let mut part = start();
    part.msg("tool:ellipse");
    part.click_sketch(0.0, 0.0);
    part.ui_move(Point::new(700.0, 300.0));
    part.ui_type("40");
    part.ui_key("Tab");
    part.ui_type("18");
    let sizes = line_of(&part, "debug dump drawsize:");
    assert!(
        sizes.contains("Length=40.000 typed, Width=18.000 typed"),
        "{sizes}"
    );
    part.ui_key("Enter");
    assert_radii(&part, [20.0, 9.0]);
    let sketch = sketch(&part);
    let dimensions = sketch
        .constraints
        .iter()
        .filter(|(_, c)| {
            matches!(
                c,
                SketchConstraint::Distance { .. } | SketchConstraint::Radius { .. }
            )
        })
        .count();
    assert_eq!(dimensions, 2);
}

#[test]
fn five_clicks_draw_an_elliptical_arc() {
    let clicks = [LEVEL[0], LEVEL[1], LEVEL[2], (36.0, 13.0), (4.0, 13.0)];
    let part = draw("ellipse-arc", &clicks);
    let sketch = sketch(&part);
    let [(_, entity @ SketchEntity::EllipticalArc { .. })] = sketch.entities.as_slice() else {
        panic!("expected one elliptical arc, got {:?}", sketch.entities);
    };
    let arc = OvalPart::of(&sketch, entity).expect("it draws");
    assert!(arc.sweep > 2.5 && arc.sweep < 3.5, "{}", arc.sweep);
}

#[test]
fn drags_of_the_outline_and_the_center_change_and_move_an_ellipse() {
    let mut part = draw("ellipse", &LEVEL);
    drag(&mut part, (20.0, 4.0), (20.0, 1.0));
    assert_radii(&part, [15.0, 11.0]);
    part.msg("undo");
    assert_radii(&part, [15.0, 8.0]);
    drag(&mut part, LEVEL[0], (27.0, 15.0));
    assert_radii(&part, [15.0, 8.0]);
    let center = ovals(&part)[0].oval.center;
    assert!(
        (center.x - 27.0).abs() < 0.2 && (center.y - 15.0).abs() < 0.2,
        "{center:?}"
    );
}

#[test]
fn delete_takes_an_ellipse_with_its_points() {
    let mut part = draw("ellipse", &LEVEL);
    click(&mut part, (20.0, 20.0));
    let bar = line_of(&part, "debug dump suggestions:");
    assert!(bar.contains("1 ellipse"), "{bar}");
    part.ui_key("Delete");
    assert!(sketch(&part).entities.is_empty());
    assert!(sketch(&part).points.is_empty());
}

#[test]
fn a_line_becomes_tangent_to_an_ellipse() {
    let mut part = draw("ellipse", &LEVEL);
    part.msg("tool:line");
    click(&mut part, (2.0, 27.0));
    click(&mut part, (44.0, 24.0));
    part.msg("tool:select");
    click(&mut part, (20.0, 20.0));
    click(&mut part, (9.0, 26.5));
    press_tile(&mut part, "Tangent");
    assert!(sketch(&part)
        .constraints
        .iter()
        .any(|(_, c)| matches!(c, SketchConstraint::Tangent { .. })));
}

#[test]
fn trim_makes_an_elliptical_arc_of_an_ellipse() {
    let mut part = draw("ellipse", &LEVEL);
    let whole = ovals(&part)[0];
    part.msg("tool:line");
    let c = whole.oval.center;
    click(&mut part, (c.x - 40.0, c.y + 3.0));
    click(&mut part, (c.x + 40.0, c.y + 4.0));
    part.msg("tool:trim");
    let top = whole.at(std::f64::consts::FRAC_PI_2);
    click(&mut part, (top.x, top.y));
    let after = ovals(&part);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].oval, whole.oval, "the rest stays where it was");
    assert!(after[0].sweep < std::f64::consts::TAU - 1.0);
}

#[test]
fn a_fillet_at_an_ellipse_says_why_not_at_the_bottom() {
    let mut part = draw("ellipse", &LEVEL);
    let before = sketch(&part);
    part.take_notices();
    part.msg("sfillet");
    click(&mut part, (20.0, 20.0));
    let notice = part.notice().unwrap_or_default();
    let says = "This doesn't work with an ellipse. Extrude it, then use Fillet or Chamfer on the edge of the solid.";
    assert!(notice.starts_with(says), "{notice}");
    assert_eq!(sketch(&part), before);
}

#[test]
fn an_offset_ellipse_and_its_wall_extrude() {
    let mut part = draw("ellipse", &LEVEL);
    part.msg("tool:select");
    part.msg("spattern:offset");
    click(&mut part, (20.0, 20.0));
    part.msg("value:distance=3");
    part.msg("accept");
    // Between the end of its long axis and the copy.
    let oval = ovals(&part)[0].oval;
    let share = 1.5 / oval.radii()[0] + 1.0;
    let (x, y) = (
        oval.first.x.mul_add(share, oval.center.x),
        oval.first.y.mul_add(share, oval.center.y),
    );
    part.msg("finish");
    part.msg("add:extrude");
    part.click_region([x, y, 0.0], Point2D::new(x, y));
    part.msg("accept");
    let steps = part.dump();
    let trouble = |line: &&String| line.contains(" error: ") || line.contains(" warning: ");
    assert_eq!(steps.iter().find(trouble), None);
}
