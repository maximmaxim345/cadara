//! Face and edge picks on a piece of a cut body, or on a wall of a tube, after a curve was drawn
//! again: the pieces and the walls trade names then, but a pick stays on what was picked.

mod common;

use common::{add, rect_sketch};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{Plane, Sketch, SketchEntity, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::step_error::StepWarning;
use modeling_module::topo::name::{Fingerprint, GeometryKey, NameTag, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

const PLATE: u128 = 1;
const SLOT: u128 = 10;
const FILLET: u128 = 50;
const REDRAWN: u128 = 9000;
/// The lines [`rect_sketch`] draws.
const RIGHT: usize = 1;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// `sketch` with the curve at `index` deleted and drawn again where it was, as `new`.
fn redrawn(sketch: &Sketch, index: usize, new: u128) -> Sketch {
    let mut again = sketch.clone();
    let (_, curve) = again.entities.remove(index);
    again.entities.push((id(new), curve));
    again
}

/// A plate from X -20 to 20 and Y 0 to `width`.
fn plate(width: f64) -> Sketch {
    let plane = SketchPlane::World(Plane::XY);
    rect_sketch(plane, 100, (-20.0, 0.0), (20.0, width))
}

/// The region of `sketch` bounded by `curves` curves, as a click on it stores it.
fn region(sketch: &Sketch, curves: usize) -> RegionSelection {
    let regions = build_profile(id(PLATE), sketch).regions;
    let region = regions
        .iter()
        .find(|region| region.key.boundary.len() == curves)
        .expect("the sketch has that region");
    RegionSelection::Regions(vec![RegionRef {
        key: region.key.clone(),
        probe: region.probe,
        boundary: region.key.boundary.clone(),
        pattern: None,
        accepted: vec![],
    }])
}

fn extrude(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        ..Extrude::default()
    })
}

/// `region` of the first sketch extruded by 5.
fn block(region: RegionSelection) -> ModelingOperation {
    let mut block = extrude(PLATE, 5.0, ExtrudeMode::NewBody);
    if let ModelingOperation::Extrude(extrude) = &mut block {
        extrude.regions = region;
    }
    block
}

/// The region picked in [`plate`] extruded by 5 from `sketch` and cut through by slots 1 wide around each X in `slots`.
fn cut_plate(sketch: Sketch, slots: &[f64]) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, PLATE, ModelingOperation::Sketch(sketch));
    add(&mut pd, PLATE + 1, block(region(&plate(10.0), 4)));
    for (n, x) in (0u128..).zip(slots) {
        let (min, max) = ((x - 0.5, -50.0), (x + 0.5, 50.0));
        let slot = rect_sketch(SketchPlane::World(Plane::XY), 400 + 100 * n, min, max);
        add(&mut pd, SLOT + 2 * n, ModelingOperation::Sketch(slot));
        let cut = extrude(SLOT + 2 * n, 9.0, ExtrudeMode::Subtract);
        add(&mut pd, SLOT + 2 * n + 1, cut);
    }
    pd
}

/// The faces and the edges of `built`, each with its geometry.
fn subshapes(built: &BuiltModel) -> Vec<(Shape, Fingerprint)> {
    let faces = built.shape.faces().map(|face| Shape::from_face(&face));
    let edges = built.shape.edges().map(|edge| Shape::from_edge(&edge));
    faces
        .chain(edges)
        .map(|shape| {
            let fingerprint = NameRegistry::fingerprint(&shape);
            (shape, fingerprint)
        })
        .collect()
}

/// A pick of every face and edge of `built`, with the geometry it was picked with.
fn picks(built: &BuiltModel) -> Vec<TopoRef> {
    let named = |(shape, _): &(Shape, Fingerprint)| built.names.reference(shape, &built.shape);
    let picks: Vec<TopoRef> = subshapes(built).iter().filter_map(named).collect();
    assert!(!picks.is_empty());
    picks
}

/// How `pick` of an earlier build comes out in `now`: moved to another place, and whether it warns.
fn outcome(now: &BuiltModel, pick: &TopoRef) -> (bool, bool) {
    let found = now.names.resolve_single(pick);
    let stays = found.is_none_or(|found| {
        let at = NameRegistry::fingerprint(found);
        at.matches(&pick.fingerprint)
    });
    let warns = now.names.found_by_fingerprint(pick) || now.names.repaired_by_neighbors(pick);
    (!stays, warns)
}

/// The top of the piece of `built` over `x`.
fn top_over(built: &BuiltModel, x: f64) -> TopoRef {
    let piece = built
        .bodies
        .iter()
        .map(|body| &body.shape)
        .find(|shape| {
            let (min, max) = shape.bounding_box().expect("the piece has a size");
            min[0] < x && x < max[0]
        })
        .expect("a piece lies there");
    let top = piece
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(|face| {
            let (min, max) = face.bounding_box().expect("the face has a size");
            min[2] > 4.9 && max[2] < 5.1
        })
        .expect("the piece has a top");
    let pick = built.names.reference(&top, &built.shape);
    pick.expect("the top has a name")
}

/// The X of the middle of what `pick` resolves to in `built`.
fn middle(built: &BuiltModel, pick: &TopoRef) -> f64 {
    let found = built.names.resolve_single(pick).expect("the pick resolves");
    NameRegistry::fingerprint(found).centroid[0]
}

#[test]
fn picks_on_two_halves_stay_where_they_were() {
    let before = cut_plate(plate(10.0), &[0.0]).build();
    let (left, right) = (top_over(&before, -10.0), top_over(&before, 10.0));
    let after = cut_plate(redrawn(&plate(10.0), RIGHT, REDRAWN), &[0.0]).build();
    // The halves trade names, so each name is still there and on the other half.
    let shapes = |pick: &TopoRef| after.names.resolve_or_twins(&pick.name);
    let named_now = |pick: &TopoRef| shapes(pick)[0].fingerprint.centroid[0];
    assert!(named_now(&left) > 0.0 && named_now(&right) < 0.0);
    for (pick, x) in [(&left, -10.25), (&right, 10.25)] {
        assert!((middle(&after, pick) - x).abs() < 1e-6);
        assert!(after.names.found_by_fingerprint(pick));
    }
    for pick in picks(&before) {
        let (moved, warns) = outcome(&after, &pick);
        assert!(!moved || warns, "{pick:?}");
    }
}

#[test]
fn picks_on_three_pieces_stay_where_they_were() {
    let slots = [-7.0, 6.0];
    let before = cut_plate(plate(10.0), &slots).build();
    assert_eq!(before.bodies.len(), 3);
    for line in 0..4 {
        let after = cut_plate(redrawn(&plate(10.0), line, REDRAWN), &slots).build();
        for pick in picks(&before) {
            let (moved, warns) = outcome(&after, &pick);
            assert!(!moved || warns, "line {line}: {pick:?}");
        }
    }
}

#[test]
fn a_pick_on_a_half_stays_there_by_its_neighbors_when_the_plate_also_grew() {
    let before = cut_plate(plate(10.0), &[0.0]).build();
    let after = cut_plate(redrawn(&plate(12.0), RIGHT, REDRAWN), &[0.0]).build();
    for x in [-10.25, 10.25] {
        let pick = top_over(&before, x);
        assert!((middle(&after, &pick) - x).abs() < 1e-6);
        assert!(after.names.repaired_by_neighbors(&pick));
        assert!(!after.names.found_by_fingerprint(&pick));
    }
}

#[test]
fn a_pick_on_a_quarter_never_moves_without_a_warning_when_the_plate_also_grew() {
    // Cut lengthwise and across the height.
    let quarters = |sketch: Sketch| {
        let mut pd = cut_plate(sketch, &[0.0]);
        let plane = SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::XY)),
            distance: 2.0,
        };
        let slab = rect_sketch(plane, 800, (-50.0, -50.0), (50.0, 50.0));
        add(&mut pd, SLOT + 8, ModelingOperation::Sketch(slab));
        let cut = extrude(SLOT + 8, 1.0, ExtrudeMode::Subtract);
        add(&mut pd, SLOT + 9, cut);
        let built = pd.build();
        assert_eq!(built.bodies.len(), 4);
        built
    };
    let place = |shape: &Shape| shape.bounding_box().expect("it has a size");
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4);
    let before = quarters(plate(10.0));
    // Grown alone, every name stays on its piece.
    let grown = quarters(plate(12.0));
    let mut moved = 0;
    for line in 0..4 {
        let after = quarters(redrawn(&plate(12.0), line, REDRAWN));
        for pick in picks(&before) {
            let there = grown.names.resolve_single(&pick);
            let (Some(there), Some(found)) = (there, after.names.resolve_single(&pick)) else {
                continue;
            };
            let (there, found) = (place(there), place(found));
            if !near(there.0, found.0) || !near(there.1, found.1) {
                moved += 1;
                assert!(outcome(&after, &pick).1, "line {line}: {pick:?}");
            }
        }
    }
    assert!(
        moved > 0,
        "one redraw leaves an edge no quarter can be told by"
    );
}

#[test]
fn picks_on_halves_that_kept_their_names_do_not_warn() {
    let before = cut_plate(plate(10.0), &[0.0]).build();
    // As it was, grown, and cut elsewhere.
    for (width, slot) in [(10.0, 0.0), (12.0, 0.0), (10.0, 3.0)] {
        let after = cut_plate(plate(width), &[slot]).build();
        for pick in picks(&before) {
            assert!(!outcome(&after, &pick).1, "{width} {slot}: {pick:?}");
        }
    }
}

#[test]
fn a_boss_moved_to_the_other_half_does_not_take_a_pick_of_a_top_with_it() {
    let with_boss = |x: f64| {
        let mut pd = cut_plate(plate(10.0), &[0.0]);
        let plane = SketchPlane::World(Plane::XY);
        let boss = rect_sketch(plane, 800, (x - 2.0, 3.0), (x + 2.0, 7.0));
        add(&mut pd, SLOT + 8, ModelingOperation::Sketch(boss));
        add(&mut pd, SLOT + 9, extrude(SLOT + 8, 8.0, ExtrudeMode::Add));
        let built = pd.build();
        assert_eq!(built.bodies.len(), 2);
        built
    };
    let before = with_boss(10.0);
    let after = with_boss(-10.0);
    for x in [-10.0, 10.0] {
        let top = top_over(&before, x);
        assert!(middle(&after, &top) * x > 0.0);
        assert!(!outcome(&after, &top).1);
    }
}

#[test]
fn a_fillet_all_around_a_half_does_not_move_a_pick_of_its_top_to_the_other_half() {
    let mut pd = cut_plate(plate(10.0), &[0.0]);
    let before = pd.build();
    let top = top_over(&before, 10.0);
    let around: Vec<TopoRef> = before.face_edge_refs(&top);
    assert_eq!(around.len(), 4);
    let fillet = ModelingOperation::Fillet(Fillet {
        radius: 0.5,
        target: FilletTarget::Edges(around),
        more_sets: vec![],
        end: None,
    });
    add(&mut pd, FILLET, fillet);
    let after = pd.build();
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert!((middle(&after, &top) - 10.25).abs() < 1e-6);
    assert!(!outcome(&after, &top).1);
}

/// How many picks of `before` lie in `after` on another piece than in `there`, which holds each
/// on the piece picked. Each of those warns.
fn warned_moves(before: &BuiltModel, there: &BuiltModel, after: &BuiltModel) -> usize {
    let place = |shape: &Shape| shape.bounding_box().expect("it has a size");
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4);
    let mut moved = 0;
    for pick in picks(before) {
        let found = after.names.resolve_single(&pick);
        let (Some(there), Some(found)) = (there.names.resolve_single(&pick), found) else {
            continue;
        };
        let (there, found) = (place(there), place(found));
        if !near(there.0, found.0) || !near(there.1, found.1) {
            moved += 1;
            assert!(outcome(after, &pick).1, "{pick:?}");
        }
    }
    moved
}

#[test]
fn a_pick_warns_when_the_wall_that_told_its_half_apart_is_redrawn_after_a_resize() {
    let slot = rect_sketch(
        SketchPlane::World(Plane::XY),
        400,
        (-0.5, -50.0),
        (0.5, 50.0),
    );
    let halves = |radius: f64, slot: Sketch| {
        let mut round = plate(10.0);
        round.points.truncate(1);
        let center = round.points[0].0;
        round.entities = vec![(id(500), SketchEntity::Circle { center, radius })];
        // Around the slot.
        round.points[0].1.pos.x = 0.0;
        let mut pd = PersistentData::default();
        add(&mut pd, PLATE, ModelingOperation::Sketch(round));
        add(&mut pd, PLATE + 1, block(RegionSelection::All));
        add(&mut pd, SLOT, ModelingOperation::Sketch(slot));
        let cut = extrude(SLOT, 9.0, ExtrudeMode::Subtract);
        add(&mut pd, SLOT + 1, cut);
        let built = pd.build();
        assert_eq!(built.bodies.len(), 2);
        built
    };
    let before = halves(10.0, slot.clone());
    let grown = halves(12.0, slot.clone());
    let mut moved = 0;
    for line in 0..4 {
        let after = halves(12.0, redrawn(&slot, line, REDRAWN));
        moved += warned_moves(&before, &grown, &after);
    }
    assert!(moved > 0, "one line of the slot names both halves");
}

#[test]
fn a_pick_on_a_strip_stays_on_it_when_the_next_one_moves_to_its_place() {
    let slots = [-12.0, -4.0, 4.0, 12.0];
    let before = cut_plate(plate(10.0), &slots).build();
    let after = cut_plate(plate(10.0), &slots.map(|x| x + 8.0)).build();
    // The strip between the second and the third slot, where the one before it lies now.
    let top = top_over(&before, 0.0);
    assert!((middle(&after, &top) - 8.0).abs() < 1e-6);
    assert!(outcome(&after, &top).1);
}

#[test]
fn a_resized_tube_moves_only_a_wall_pick_to_the_other_wall_with_a_warning() {
    let before = tube(&[(500, 5.0), (600, 4.0)]).build();
    // The inner wall now lies where the outer one was.
    let after = tube(&[(500, 6.0), (600, 5.0)]).build();
    let (mut walls, mut rims) = (0, 0);
    for pick in picks(&before) {
        let now = |pick: &TopoRef| {
            let found = after.names.resolve_single(pick);
            NameRegistry::fingerprint(found.expect("the pick resolves")).geometry
        };
        match pick.fingerprint.geometry {
            // Nothing stored tells this from an outer circle drawn again.
            GeometryKey::Cylinder { radius, .. } if (radius - 5.0).abs() < 1e-6 => {
                assert_eq!(outcome(&after, &pick), (false, true));
                walls += 1;
            }
            // The two rims of a cap run in opposite directions.
            GeometryKey::Circle { radius, .. } if (radius - 5.0).abs() < 1e-6 => {
                assert!(!outcome(&after, &pick).1);
                let GeometryKey::Circle { radius, .. } = now(&pick) else {
                    panic!("a rim stays a rim");
                };
                assert!((radius - 6.0).abs() < 1e-6);
                rims += 1;
            }
            _ => {}
        }
    }
    assert_eq!((walls, rims), (1, 2));
}

/// A tube of radii 4 and 5, its circles drawn in the order and with the ids of `circles`.
fn tube(circles: &[(u128, f64)]) -> PersistentData {
    let mut sketch = plate(10.0);
    sketch.points.truncate(1);
    let center = sketch.points[0].0;
    let circle = |&(n, radius): &(u128, f64)| (id(n), SketchEntity::Circle { center, radius });
    sketch.entities = circles.iter().map(circle).collect();
    let ring = block(region(&sketch, 2));
    let mut pd = PersistentData::default();
    add(&mut pd, PLATE, ModelingOperation::Sketch(sketch));
    add(&mut pd, PLATE + 1, ring);
    pd
}

#[test]
fn picks_on_a_tube_stay_on_their_wall_when_a_circle_is_drawn_again() {
    let before = tube(&[(500, 5.0), (600, 4.0)]).build();
    let twins = |pick: &&TopoRef| matches!(pick.name.tag, NameTag::Twin { .. });
    let picked = picks(&before);
    assert!(
        picked.iter().filter(twins).count() >= 4,
        "two walls, four rims"
    );
    // The new id sorts before or after the one of the circle that stays.
    for (inner, outer) in [(400, 500), (700, 500), (600, 550), (600, 650)] {
        let circles = if outer == 500 {
            [(outer, 5.0), (inner, 4.0)]
        } else {
            [(inner, 4.0), (outer, 5.0)]
        };
        let after = tube(&circles).build();
        let mut warned = 0;
        for pick in &picked {
            let (moved, warns) = outcome(&after, pick);
            assert!(!moved, "inner {inner} outer {outer}: {pick:?}");
            warned += usize::from(warns);
        }
        assert!(warned > 0, "the redrawn wall lost its name");
    }
}

#[test]
fn a_fillet_on_a_half_warns_and_looks_right_keeps_its_edge() {
    let mut pd = cut_plate(plate(10.0), &[0.0]);
    let before = pd.build();
    let edge = before
        .face_edge_refs(&top_over(&before, 10.0))
        .into_iter()
        .find(|edge| (edge.fingerprint.centroid[1]).abs() < 1e-6)
        .expect("the front edge of the top");
    let fillet = ModelingOperation::Fillet(Fillet {
        radius: 0.5,
        target: FilletTarget::Edges(vec![edge]),
        more_sets: vec![],
        end: None,
    });
    add(&mut pd, FILLET, fillet.clone());
    let right = |built: &BuiltModel| {
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let whole = 19.5 * 10.0 * 5.0;
        let lost = |b: &&modeling_module::body::Body| b.shape.volume() < whole - 1e-3;
        let filleted: Vec<_> = built.bodies.iter().filter(lost).collect();
        assert_eq!(filleted.len(), 1);
        let (min, _) = filleted[0].shape.bounding_box().expect("it has a size");
        min[0] > 0.0
    };
    assert!(right(&pd.build()));

    let mut pd = cut_plate(redrawn(&plate(10.0), RIGHT, REDRAWN), &[0.0]);
    add(&mut pd, FILLET, fillet);
    let built = pd.build();
    assert!(right(&built), "the fillet stays on the right half");
    let of_fillet = |w: &&StepWarning| w.step == id(FILLET);
    let warned: Vec<_> = built.warnings.iter().filter(of_fillet).collect();
    assert_eq!(warned.len(), 1);
    assert_eq!(
        warned[0].message,
        "A pick was repaired from its position, check it."
    );
    let accept: Vec<ModelingTransaction> = warned[0].accept.clone();
    assert!(!accept.is_empty(), "Looks right keeps the edge");
    accept.into_iter().for_each(|tx| pd.apply(tx));
    let kept = pd.build();
    assert!(right(&kept));
    assert_eq!(kept.warnings.iter().filter(of_fillet).count(), 0);
}
