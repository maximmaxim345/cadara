//! Mirror, Linear and Circular patterns copying a regular polygon: the copies stay a regular
//! polygon that follows the original, through side count changes, Take control, deletes, undo,
//! a save and load, an Extrude of a copied region and drags.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use uuid::Uuid;

/// A side of the hexagon, between its corners at 0 and 60 degrees.
const SIDE: (f64, f64) = (27.5, 14.33);
/// Inside the hexagon, away from its center point.
const INSIDE: (f64, f64) = (17.0, 12.0);
/// On the vertical line, away from its ends.
const LINE: (f64, f64) = (0.0, 20.0);

/// A Part sketching a hexagon of 10 mm radius around (20, 10) and a vertical line on x = 0
/// from y = -10 to 30, in Select.
fn hexagon() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:polygon");
    part.click_sketch(20.0, 10.0);
    part.click_sketch(30.0, 10.0);
    part.msg("tool:line");
    part.click_sketch(0.0, -10.0);
    part.click_sketch(0.0, 30.0);
    part.msg("tool:select");
    part
}

/// The hexagon mirrored about the vertical line, accepted.
fn mirrored() -> WorkspaceHarness {
    let mut part = hexagon();
    part.msg("spattern:mirror");
    part.click_sketch(SIDE.0, SIDE.1);
    part.msg("spfield:line");
    part.click_sketch(LINE.0, LINE.1);
    part.msg("accept");
    part
}

fn sketch_of(operation: &ModelingOperation) -> Sketch {
    match operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// The sketch the open draft edits.
fn sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    sketch_of(
        &data
            .session_data
            .draft
            .as_ref()
            .expect("the sketch is open")
            .item
            .operation,
    )
}

/// The first sketch step stored in the part.
fn stored_sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.persistent
        .steps()
        .iter()
        .find_map(|step| match &step.operation {
            ModelingOperation::Sketch(sketch) => Some(sketch.clone()),
            _ => None,
        })
        .expect("the part holds a sketch")
}

fn dump_line(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line"))
}

fn patterns(part: &WorkspaceHarness) -> String {
    dump_line(part, "debug dump patterns:")
}

/// Where `point` lies, `moved` overriding the stored positions.
fn at(sketch: &Sketch, moved: &[(Uuid, Point2D)], point: Uuid) -> Option<Point2D> {
    moved
        .iter()
        .find(|(id, _)| *id == point)
        .map(|(_, p)| *p)
        .or_else(|| sketch.point_position(point))
}

/// Every copied point lying off where its pattern puts its source, with `moved` overriding the
/// stored positions as a drag preview does.
fn misplaced(sketch: &Sketch, moved: &[(Uuid, Point2D)]) -> Vec<String> {
    let mut out = Vec::new();
    for (id, copy) in sketch.pattern_copies() {
        let Some(source) = at(sketch, moved, copy.source) else {
            continue;
        };
        let kind = &sketch
            .pattern(copy.pattern)
            .expect("a copy has a pattern")
            .kind;
        let want = sketch
            .pattern_place(kind, copy.index, source)
            .expect("the references have positions");
        let got = at(sketch, moved, id).expect("a copied point is stored");
        if (got.x - want.x).hypot(got.y - want.y) > 1e-6 {
            out.push(format!("copy {id} at {got:?}, want {want:?}"));
        }
    }
    out
}

/// The copied lines of every pattern.
fn copied_lines(sketch: &Sketch) -> usize {
    sketch
        .pattern_copies()
        .iter()
        .filter(|(id, _)| matches!(sketch.entity(*id), Some(SketchEntity::Line { .. })))
        .count()
}

/// Whether every copied line has the length of a side of a regular polygon with `sides` sides
/// and corner radius `radius`.
fn sides_of(sketch: &Sketch, sides: u32, radius: f64) -> bool {
    let side = 2.0 * radius * (std::f64::consts::PI / f64::from(sides)).sin();
    sketch.pattern_copies().iter().all(|(id, _)| {
        let Some(SketchEntity::Line { start, end }) = sketch.entity(*id) else {
            return true;
        };
        let (a, b) = (
            sketch.point_position(start).expect("stored"),
            sketch.point_position(end).expect("stored"),
        );
        ((a.x - b.x).hypot(a.y - b.y) - side).abs() < 1e-6
    })
}

#[test]
fn mirror_linear_and_circular_copy_the_hexagon_as_a_hexagon() {
    for kind in ["mirror", "linear", "circular"] {
        let mut part = hexagon();
        part.msg(&format!("spattern:{kind}"));
        part.click_sketch(SIDE.0, SIDE.1);
        match kind {
            "mirror" => {
                part.msg("spfield:line");
                part.click_sketch(LINE.0, LINE.1);
            }
            "linear" => {
                part.msg("spfield:direction");
                part.click_sketch(LINE.0, LINE.1);
                part.msg("value:spacing=25");
            }
            _ => {
                part.msg("spfield:center");
                part.click_sketch(0.0, -10.0);
            }
        }
        part.msg("accept");
        let sketch = sketch(&part);
        assert_eq!(sketch.patterns.len(), 1, "{kind}: {}", patterns(&part));
        // Mirror copies once, Linear (count 3) twice, Circular (count 6) five times.
        let copies = match kind {
            "mirror" => 1,
            "linear" => 2,
            _ => 5,
        };
        assert_eq!(copied_lines(&sketch), 6 * copies, "{kind}");
        assert!(
            misplaced(&sketch, &[]).is_empty(),
            "{kind}: {:?}",
            misplaced(&sketch, &[])
        );
        assert!(sides_of(&sketch, 6, 10.0), "{kind}");
        assert_eq!(
            sketch.polygons.len(),
            1,
            "{kind}: the original stays a polygon"
        );
    }
}

#[test]
fn a_copy_follows_a_side_count_change_of_the_original() {
    let mut part = mirrored();
    assert_eq!(copied_lines(&sketch(&part)), 6);
    part.msg("editpoly:0");
    part.msg("value:sides=8");
    part.msg("accept");
    let sketch = sketch(&part);
    assert_eq!(copied_lines(&sketch), 8, "{}", patterns(&part));
    assert!(sides_of(&sketch, 8, 10.0));
    assert!(
        misplaced(&sketch, &[]).is_empty(),
        "{:?}",
        misplaced(&sketch, &[])
    );
    assert!(patterns(&part).contains("sources=9"), "{}", patterns(&part));
}

#[test]
fn take_control_keeps_the_mirror_on_the_plain_lines() {
    let mut part = mirrored();
    part.msg("editpoly:0");
    part.msg("polycontrol");
    let sketch = sketch(&part);
    assert!(sketch.polygons.is_empty(), "{:?}", sketch.polygons);
    assert_eq!(copied_lines(&sketch), 6, "{}", patterns(&part));
    assert!(
        misplaced(&sketch, &[]).is_empty(),
        "{:?}",
        misplaced(&sketch, &[])
    );
}

#[test]
fn deleting_the_hexagon_deletes_its_copies_and_the_mirror() {
    let mut part = mirrored();
    part.click_sketch(SIDE.0, SIDE.1);
    part.ui_key("Delete");
    let sketch = sketch(&part);
    assert!(sketch.polygons.is_empty(), "{:?}", sketch.polygons);
    assert!(sketch.patterns.is_empty(), "{}", patterns(&part));
    assert_eq!(copied_lines(&sketch), 0);
}

#[test]
fn deleting_the_mirror_keeps_the_hexagon() {
    let mut part = mirrored();
    part.msg("selpat:0");
    part.msg("delcon");
    let sketch = sketch(&part);
    assert!(sketch.patterns.is_empty(), "{}", patterns(&part));
    assert_eq!(copied_lines(&sketch), 0);
    assert_eq!(sketch.polygons.len(), 1);
    assert_eq!(
        sketch
            .entities
            .iter()
            .filter(|(_, e)| matches!(e, SketchEntity::Line { .. }))
            .count(),
        7,
        "the hexagon's sides and the line stay"
    );
}

#[test]
fn undo_and_redo_take_the_mirror_away_and_back() {
    let mut part = mirrored();
    part.msg("undo");
    assert!(sketch(&part).patterns.is_empty(), "{}", patterns(&part));
    assert_eq!(copied_lines(&sketch(&part)), 0);
    part.msg("redo");
    let sketch = sketch(&part);
    assert_eq!(copied_lines(&sketch), 6, "{}", patterns(&part));
    assert!(
        misplaced(&sketch, &[]).is_empty(),
        "{:?}",
        misplaced(&sketch, &[])
    );
}

#[test]
fn a_mirrored_hexagon_loads_as_saved() {
    let mut part = mirrored();
    part.msg("finish");
    let before = stored_sketch(&part);
    let folder = std::env::temp_dir().join(format!("cadara-polygon-mirror-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("a scratch folder");
    part.save(&folder);
    let loaded = WorkspaceHarness::load(&folder, part.data());
    let after = stored_sketch(&loaded);
    std::fs::remove_dir_all(&folder).expect("the scratch folder goes");
    assert_eq!(after, before);
    assert_eq!(copied_lines(&after), 6);
    assert!(
        misplaced(&after, &[]).is_empty(),
        "{:?}",
        misplaced(&after, &[])
    );
}

#[test]
fn an_extrude_of_the_mirrored_region_follows_a_side_count_change() {
    let mut part = mirrored();
    part.msg("finish");
    part.msg("add:extrude");
    part.click_region(
        [-INSIDE.0, INSIDE.1, 0.0],
        Point2D::new(-INSIDE.0, INSIDE.1),
    );
    part.msg("accept");
    let errors = |part: &WorkspaceHarness| -> Vec<String> {
        part.dump()
            .into_iter()
            .filter(|l| l.starts_with("debug dump step:") && !l.contains("info:"))
            .collect()
    };
    assert!(errors(&part).is_empty(), "{:?}", errors(&part));
    let hexagon = volume(&part);
    part.msg("edit:0");
    part.msg("editpoly:0");
    part.msg("value:sides=5");
    part.msg("accept");
    part.msg("finish");
    assert!(errors(&part).is_empty(), "{:?}", errors(&part));
    // A pentagon of the hexagon's corner radius has 0.9151 of its area.
    let ratio = volume(&part) / hexagon;
    assert!((ratio - 0.9151).abs() < 1e-3, "volume ratio {ratio}");
}

/// The volume of the part's bodies.
fn volume(part: &WorkspaceHarness) -> f64 {
    let model = model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds");
    model.bodies.iter().map(|b| b.shape.volume()).sum()
}

/// Drags the sketch point at `from` to `to` in small steps, checking after each that the drawn
/// copies sit where their patterns put the drawn sources.
fn drag_checked(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    assert!(copied_lines(&sketch(part)) > 0, "{}", patterns(part));
    let start = part.sketch_on_screen(from.0, from.1);
    let end = part.sketch_on_screen(to.0, to.1);
    part.move_to(start);
    part.wait(400);
    part.press();
    let mut solved = 0;
    for step in 1..=12u8 {
        part.wait(30);
        part.move_to(start + (end - start) * (f32::from(step) / 12.0));
        let preview = part.view_state().tools.drag_preview.clone();
        solved += usize::from(!preview.is_empty());
        let wrong = misplaced(&sketch(part), &preview);
        assert!(wrong.is_empty(), "step {step}: {wrong:?}");
    }
    assert!(solved >= 10, "the drag solved {solved} of 12 steps");
    part.wait(400);
    part.release();
    let sketch = sketch(part);
    assert!(
        misplaced(&sketch, &[]).is_empty(),
        "{:?}",
        misplaced(&sketch, &[])
    );
}

/// Where the first corner of the hexagon lies.
fn first_corner(sketch: &Sketch) -> Point2D {
    let (id, _) = sketch.polygons[0];
    let corner = modeling_module::operation::sketch_polygon::polygon_part(
        id,
        modeling_module::operation::sketch_polygon::PolygonPart::Corner(0),
    );
    sketch.point_position(corner).expect("the corner is stored")
}

fn near(a: Point2D, b: (f64, f64), tolerance: f64) -> bool {
    (a.x - b.0).hypot(a.y - b.1) <= tolerance
}

#[test]
fn dragging_a_corner_of_the_original_moves_the_mirrored_copy_with_it() {
    let mut part = mirrored();
    drag_checked(&mut part, (30.0, 10.0), (33.0, 14.0));
    let corner = first_corner(&sketch(&part));
    assert!(
        near(corner, (33.0, 14.0), 0.5),
        "the corner lies at {corner:?}"
    );
}

#[test]
fn dragging_a_corner_of_the_copy_moves_the_original() {
    let mut part = mirrored();
    drag_checked(&mut part, (-30.0, 10.0), (-33.0, 14.0));
    let corner = first_corner(&sketch(&part));
    assert!(
        near(corner, (33.0, 14.0), 0.5),
        "the corner lies at {corner:?}"
    );
}

#[test]
fn dragging_a_corner_of_a_dimensioned_original_turns_both() {
    let mut part = mirrored();
    part.msg("constraint:dimension");
    part.click_sketch(SIDE.0, SIDE.1);
    part.click_sketch(36.0, 20.0);
    part.msg("dimval:10");
    part.msg("dimcommit");
    part.msg("tool:select");
    assert!(
        part.dump()
            .iter()
            .any(|l| l.starts_with("debug dump constraint:")
                && l.contains("Distance")
                && l.ends_with("user")),
        "the side holds a dimension"
    );
    drag_checked(&mut part, (30.0, 10.0), (20.0, 22.0));
    let sketch = sketch(&part);
    let corner = first_corner(&sketch);
    assert!(
        near(corner, (20.0, 22.0), 0.5),
        "the corner lies at {corner:?}"
    );
    let center = sketch
        .point_position(sketch.polygons[0].1.center)
        .expect("the center is stored");
    let radius = (corner.x - center.x).hypot(corner.y - center.y);
    assert!(
        (radius - 10.0).abs() < 1e-6,
        "the side keeps 10 mm, radius {radius}"
    );
    assert!(sides_of(&sketch, 6, 10.0));
}

#[test]
fn dragging_a_corner_of_six_turned_hexagons_moves_every_copy() {
    let mut part = hexagon();
    part.msg("spattern:circular");
    part.click_sketch(SIDE.0, SIDE.1);
    part.msg("spfield:center");
    part.click_sketch(0.0, -10.0);
    part.msg("value:count=6");
    part.msg("accept");
    assert_eq!(copied_lines(&sketch(&part)), 30, "{}", patterns(&part));
    drag_checked(&mut part, (30.0, 10.0), (33.0, 14.0));
    let corner = first_corner(&sketch(&part));
    assert!(
        near(corner, (33.0, 14.0), 0.5),
        "the corner lies at {corner:?}"
    );
}

#[test]
fn a_copied_hexagon_is_not_copied_again() {
    let mut part = mirrored();
    part.msg("spattern:linear");
    part.click_sketch(-SIDE.0, SIDE.1);
    assert!(patterns(&part).contains("sources=0"), "{}", patterns(&part));
    assert_eq!(
        part.notice().as_deref(),
        Some("A pattern's copies can't be copied again. Pick the curves they copy.")
    );
}

#[test]
fn a_dimension_on_a_copied_side_sizes_the_original() {
    let mut part = mirrored();
    part.msg("constraint:dimension");
    part.click_sketch(-SIDE.0, SIDE.1);
    part.click_sketch(-36.0, 20.0);
    part.msg("dimval:12");
    part.msg("dimcommit");
    let sketch = sketch(&part);
    let corner = first_corner(&sketch);
    let center = sketch
        .point_position(sketch.polygons[0].1.center)
        .expect("the center is stored");
    let radius = (corner.x - center.x).hypot(corner.y - center.y);
    assert!((radius - 12.0).abs() < 1e-6, "radius {radius}");
    assert!(sides_of(&sketch, 6, 12.0));
    assert!(
        misplaced(&sketch, &[]).is_empty(),
        "{:?}",
        misplaced(&sketch, &[])
    );
}

#[test]
fn a_copy_follows_a_fit_change_of_the_original() {
    let mut part = mirrored();
    part.msg("editpoly:0");
    part.msg("polyfit:out");
    part.msg("accept");
    let sketch = sketch(&part);
    // Fit keeps the corners and moves the circle onto the middle of the sides.
    let apothem = 10.0 * (std::f64::consts::PI / 6.0).cos();
    let radii: Vec<f64> = sketch
        .entities
        .iter()
        .filter_map(|(_, e)| match e {
            SketchEntity::Circle { radius, .. } => Some(*radius),
            _ => None,
        })
        .collect();
    assert_eq!(radii.len(), 2, "the circle and its copy");
    assert!(
        radii.iter().all(|r| (r - apothem).abs() < 1e-6),
        "{radii:?}"
    );
    assert_eq!(copied_lines(&sketch), 6);
    assert!(sides_of(&sketch, 6, 10.0));
    assert!(
        misplaced(&sketch, &[]).is_empty(),
        "{:?}",
        misplaced(&sketch, &[])
    );
}

/// Side 5 of the hexagon, between its corners at 300 and 0 degrees.
const LAST_SIDE: (f64, f64) = (27.5, 5.67);

/// The hexagon mirrored about its own side at `line`, picked by a click inside it.
fn mirrored_about_own_side(line: (f64, f64)) -> WorkspaceHarness {
    let mut part = hexagon();
    part.msg("spattern:mirror");
    part.msg("spfield:line");
    part.click_sketch(line.0, line.1);
    part.msg("spfield:curves");
    part.click_sketch(INSIDE.0, INSIDE.1);
    part.msg("accept");
    assert_eq!(copied_lines(&sketch(&part)), 5, "{}", patterns(&part));
    part
}

#[test]
fn a_hexagon_mirrored_about_its_own_side_follows_a_side_count_change() {
    let mut part = mirrored_about_own_side(SIDE);
    part.msg("editpoly:0");
    part.msg("value:sides=8");
    part.msg("accept");
    let sketch = sketch(&part);
    assert_eq!(copied_lines(&sketch), 7, "{}", patterns(&part));
    assert!(sides_of(&sketch, 8, 10.0));
    assert!(
        misplaced(&sketch, &[]).is_empty(),
        "{:?}",
        misplaced(&sketch, &[])
    );
}

#[test]
fn a_side_count_dropping_the_mirror_line_says_so_and_undo_brings_it_back() {
    let mut part = mirrored_about_own_side(LAST_SIDE);
    part.msg("editpoly:0");
    part.msg("value:sides=5");
    const DROPPED: &str =
        "Changing to 5 sides removes Mirror 1 because its mirror line disappears.";
    let polygons = dump_line(&part, "debug dump polygons:");
    assert!(
        polygons.contains(DROPPED),
        "the dialog warns before Accept: {polygons}"
    );
    part.msg("accept");
    assert_eq!(part.notice().as_deref(), Some(DROPPED));
    assert!(sketch(&part).patterns.is_empty(), "{}", patterns(&part));
    assert_eq!(copied_lines(&sketch(&part)), 0);

    part.msg("undo");
    let sketch = sketch(&part);
    assert_eq!(sketch.polygons[0].1.sides, 6);
    assert_eq!(copied_lines(&sketch), 5, "{}", patterns(&part));
    assert!(
        misplaced(&sketch, &[]).is_empty(),
        "{:?}",
        misplaced(&sketch, &[])
    );
}

/// A line mirrored about the vertical line, a hexagon of radius 6 centered on the copy of its
/// end at (-10, 0), and that hexagon mirrored about a horizontal line on y = -20.
fn hexagon_on_a_copy() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, -10.0);
    part.click_sketch(0.0, 30.0);
    part.msg("escape");
    part.msg("tool:line");
    part.click_sketch(10.0, 0.0);
    part.click_sketch(10.0, 5.0);
    part.msg("escape");
    part.msg("tool:line");
    part.click_sketch(-30.0, -20.0);
    part.click_sketch(10.0, -20.0);
    part.msg("escape");
    part.msg("tool:select");
    part.msg("spattern:mirror");
    part.click_sketch(10.0, 2.5);
    part.msg("spfield:line");
    part.click_sketch(0.0, 20.0);
    part.msg("accept");
    part.msg("tool:polygon");
    part.click_sketch(-10.0, 0.0);
    part.click_sketch(-16.0, 0.0);
    part.msg("tool:select");
    let center = sketch(&part).polygons[0].1.center;
    assert!(
        sketch(&part).pattern_copy(center).is_some(),
        "the hexagon is centered on the copy"
    );
    part.msg("spattern:mirror");
    part.click_sketch(-14.5, -2.6);
    part.msg("spfield:line");
    part.click_sketch(-25.0, -20.0);
    part.msg("accept");
    assert_eq!(copied_lines(&sketch(&part)), 7, "{}", patterns(&part));
    part
}

#[test]
fn dragging_a_hexagon_centered_on_a_copy_moves_its_own_copy_in_every_frame() {
    let mut part = hexagon_on_a_copy();
    drag_checked(&mut part, (-16.0, 0.0), (-20.0, 5.0));
}

#[test]
fn a_dimension_on_the_copy_of_a_hexagon_centered_on_a_copy_sizes_it() {
    let mut part = hexagon_on_a_copy();
    part.msg("constraint:dimension");
    // The copy of side 2, between the copies of corners 2 and 3.
    part.click_sketch(-5.5, -37.4);
    // Placed beside the Y axis, since a click on it upgrades the waiting dimension.
    part.click_sketch(3.0, -36.0);
    part.msg("dimval:8");
    part.msg("dimcommit");
    assert!(
        part.dump()
            .iter()
            .any(|l| l.starts_with("debug dump constraint:")
                && l.contains("Distance")
                && l.ends_with("user")),
        "{:?}",
        part.dump()
            .iter()
            .filter(|l| l.contains("constraint:"))
            .collect::<Vec<_>>()
    );
    // The first dimension scales the whole sketch, so the hexagon's sides and its copy's are 8.
    let sketch = sketch(&part);
    let hexagon_copy = sketch.patterns[1].0;
    let lengths: Vec<f64> = sketch
        .pattern_copies()
        .iter()
        .filter(|(_, copy)| copy.pattern == hexagon_copy)
        .filter_map(|(id, _)| match sketch.entity(*id) {
            Some(SketchEntity::Line { start, end }) => {
                let (a, b) = (sketch.point_position(start)?, sketch.point_position(end)?);
                Some((a.x - b.x).hypot(a.y - b.y))
            }
            _ => None,
        })
        .collect();
    assert_eq!(lengths.len(), 6);
    assert!(
        lengths.iter().all(|l| (l - 8.0).abs() < 1e-6),
        "{lengths:?}"
    );
    assert!(
        misplaced(&sketch, &[]).is_empty(),
        "{:?}",
        misplaced(&sketch, &[])
    );
}

/// The curves and the references of the pattern the open sketch holds once the dialog is
/// accepted, each named by the polygon part it is.
fn accepted_pattern(mut part: WorkspaceHarness) -> (Vec<String>, Vec<String>) {
    part.msg("accept");
    let sketch = sketch(&part);
    assert_eq!(sketch.patterns.len(), 1, "{}", patterns(&part));
    let pattern = &sketch.patterns[0].1;
    let part_of = |id: &Uuid| {
        sketch
            .polygon_of(*id)
            .map_or_else(|| format!("{id}"), |(_, part)| format!("{part:?}"))
    };
    (
        pattern.sources.iter().map(part_of).collect(),
        pattern.kind.references().iter().map(part_of).collect(),
    )
}

/// The hexagon mirrored about its own side at `line`, the side picked before the hexagon.
fn line_first(line: (f64, f64)) -> (Vec<String>, Vec<String>) {
    let mut part = hexagon();
    part.msg("spattern:mirror");
    part.msg("spfield:line");
    part.click_sketch(line.0, line.1);
    part.msg("spfield:curves");
    part.click_sketch(INSIDE.0, INSIDE.1);
    accepted_pattern(part)
}

/// Drags a box from `from` to `to` in sketch millimeters.
fn box_select(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    let from = part.sketch_on_screen(from.0, from.1);
    let to = part.sketch_on_screen(to.0, to.1);
    part.msg("boxselect");
    part.move_to(from);
    part.press();
    for step in 1..=6u8 {
        part.wait(30);
        part.move_to(from + (to - from) * (f32::from(step) / 6.0));
    }
    part.wait(30);
    part.release();
}

#[test]
fn a_side_of_the_picked_hexagon_becomes_the_mirror_line_like_in_the_other_order() {
    let want = line_first(SIDE);
    assert_eq!(want.0.len(), 6, "five sides and the circle");

    let mut clicked = hexagon();
    clicked.msg("spattern:mirror");
    clicked.click_sketch(INSIDE.0, INSIDE.1);
    clicked.click_sketch(SIDE.0, SIDE.1);
    assert_eq!(clicked.notice(), None);

    let mut boxed = hexagon();
    boxed.msg("spattern:mirror");
    box_select(&mut boxed, (5.0, -5.0), (35.0, 25.0));
    boxed.click_sketch(SIDE.0, SIDE.1);
    assert_eq!(boxed.notice(), None);

    let mut selected = hexagon();
    selected.click_sketch(LAST_SIDE.0, LAST_SIDE.1);
    selected.msg("spattern:mirror");
    selected.wait(600);
    selected.click_sketch(SIDE.0, SIDE.1);
    assert_eq!(selected.notice(), None);

    for (how, part) in [
        ("click", clicked),
        ("box", boxed),
        ("selected first", selected),
    ] {
        assert_eq!(accepted_pattern(part), want, "{how}");
    }
}

#[test]
fn a_side_of_the_picked_hexagon_becomes_a_linear_direction_like_in_the_other_order() {
    let mut first = hexagon();
    first.msg("spattern:linear");
    first.msg("spfield:direction");
    first.click_sketch(SIDE.0, SIDE.1);
    first.msg("spsecond");
    first.msg("spfield:direction2");
    first.click_sketch(LAST_SIDE.0, LAST_SIDE.1);
    first.msg("spfield:curves");
    first.click_sketch(INSIDE.0, INSIDE.1);
    let want = accepted_pattern(first);
    assert_eq!(want.0.len(), 5, "four sides and the circle");

    let mut part = hexagon();
    part.msg("spattern:linear");
    part.click_sketch(INSIDE.0, INSIDE.1);
    part.msg("spfield:direction");
    part.click_sketch(SIDE.0, SIDE.1);
    part.msg("spsecond");
    part.msg("spfield:direction2");
    part.click_sketch(LAST_SIDE.0, LAST_SIDE.1);
    assert_eq!(part.notice(), None);
    assert_eq!(accepted_pattern(part), want);
}

#[test]
fn a_side_no_longer_the_mirror_line_goes_back_into_the_copy() {
    let mut part = hexagon();
    part.msg("spattern:mirror");
    part.msg("spfield:line");
    part.click_sketch(SIDE.0, SIDE.1);
    part.msg("spfield:curves");
    part.click_sketch(INSIDE.0, INSIDE.1);
    part.msg("spattern:linear");
    assert!(
        patterns(&part).contains("sources=7 "),
        "a Linear pattern without a direction copies all six sides: {}",
        patterns(&part)
    );
    part.msg("spattern:mirror");
    assert!(
        patterns(&part).contains("sources=6 "),
        "{}",
        patterns(&part)
    );

    part.msg("spfield:line");
    part.click_sketch(LAST_SIDE.0, LAST_SIDE.1);
    assert_eq!(part.notice(), None);
    assert_eq!(accepted_pattern(part), line_first(LAST_SIDE));
}
