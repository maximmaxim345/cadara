//! Fillets on the whole round rim of a drum that got another size before its circle was cut into
//! arcs.
#![allow(
    clippy::disallowed_methods,
    reason = "tests measure with the platform's math"
)]

mod common;

use common::add;
use common::datums::{circle, id, messages};
use common::drum::{
    change_drum, cut_down, disc, drawn, drum, edit, fillet, pick, polygon, resize, rim, says,
    sketch, CENTER, CIRCLE, DRUM, FILLET, HIGH, R, SKETCH,
};
use modeling_module::operation::extrude::{ExtrudeChange, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef};
use modeling_module::operation::revolve::Revolve;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::topo::name::{NameTag, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;

const FOUND: &str = "A pick was repaired from its neighbors, check it.";
const LOST: &str = "The picked edges are no longer in the model. Pick the edges again.";
const ROUND: f64 = 5.0;

/// The middles of the faces the fillet made, none twice.
fn rounded(built: &BuiltModel) -> Vec<[f64; 3]> {
    let faces = built
        .names
        .named()
        .filter(|(name, _)| name.step == id(FILLET) && matches!(name.tag, NameTag::FilletFace));
    let mut at: Vec<[f64; 3]> = faces
        .flat_map(|(_, live)| {
            live.iter()
                .map(|l| NameRegistry::fingerprint(&l.shape).centroid)
        })
        .collect();
    at.sort_by(|a, b| a[0].total_cmp(&b[0]));
    at.dedup();
    at
}

/// A pick as builds saved it that did not know whether it was a whole circle.
fn saved_before(mut pick: TopoRef) -> TopoRef {
    let RefSelector::Near(place) = &mut pick.selector else {
        panic!("a new pick knows its place");
    };
    assert!(place.whole_circle);
    place.whole_circle = false;
    pick
}

/// A drum with a round hole of `hole` in the middle.
fn ring(radius: f64, hole: f64) -> PersistentData {
    let mut both = circle(SketchPlane::World(Plane::XY), (0.0, 0.0), radius, CENTER);
    let inner = circle(SketchPlane::World(Plane::XY), (0.0, 0.0), hole, HOLE);
    both.points.extend(inner.points);
    both.entities.extend(inner.entities);
    let region = build_profile(id(SKETCH), &both);
    let region = region.regions.iter().find(|r| !r.holes.is_empty());
    let region = region.expect("the ring lies around the hole").clone();
    let mut pd = drawn(both, 0.0);
    let picked = RegionRef::new(region.key, region.probe);
    change_drum(
        &mut pd,
        ExtrudeChange::SetRegions(RegionSelection::Regions(vec![picked])),
    );
    pd
}

const HOLE: u128 = 300;

/// Lets the drum follow its outline however it is drawn again, as picks saved before
/// [`RegionRef::must_keep_half`] do, so the body and its top stay.
fn keeps_its_top(pd: &mut PersistentData) {
    let ModelingOperation::Extrude(extrude) = pd.steps()[1].operation.clone() else {
        panic!("the drum is an extrusion");
    };
    let RegionSelection::Regions(mut regions) = extrude.regions else {
        panic!("it picks a region");
    };
    regions[0].must_keep_half = false;
    let regions = RegionSelection::Regions(regions);
    change_drum(pd, ExtrudeChange::SetRegions(regions));
}

/// The outline with `corners`, the first and last on the axis, turned all the way around.
fn turned(corners: &[(f64, f64)]) -> PersistentData {
    let count = corners.len() as u128;
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        ..Sketch::default()
    };
    for (n, (x, y)) in (0..).zip(corners) {
        let pos = Point2D::new(*x, *y);
        sketch
            .points
            .push((id(100 + n), SketchPoint { pos, fixed: false }));
        let (start, end) = (id(100 + n), id(100 + (n + 1) % count));
        sketch
            .entities
            .push((id(200 + n), SketchEntity::Line { start, end }));
    }
    let revolve = Revolve {
        sketch_id: id(SKETCH),
        axis: Some(Axis::picked(AxisRef::SketchLine {
            sketch: id(SKETCH),
            entity: id(200 + count - 1),
        })),
        angle: std::f64::consts::TAU,
        ..Revolve::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(&mut pd, DRUM, ModelingOperation::Revolve(revolve));
    pd
}

#[test]
fn a_rim_resized_and_then_cut_into_arcs_stays_rounded_with_a_warning() {
    for was in [104.9, 100.0, 80.0] {
        for (count, off) in [(6, 93.0), (4, 80.0), (3, 72.0), (2, 60.0)] {
            let mut pd = drum(was, 0.0);
            let picked = rim(&pd.build(), HIGH, was);
            let mut old = pd.clone();
            fillet(&mut pd, picked.clone(), ROUND);
            fillet(&mut old, saved_before(picked), ROUND);
            for part in [&mut pd, &mut old] {
                resize(part, CIRCLE, R);
                assert_eq!(says(&part.build(), FILLET), [""; 0]);
                cut_down(part, R, count, off);
            }
            let built = pd.build();
            assert_eq!(says(&built, FILLET), [FOUND], "{count} cuts from {was}");
            let faces = rounded(&built);
            assert_eq!(faces.len(), count as usize);
            assert!(faces.iter().all(|at| at[2] > HIGH - ROUND), "{faces:?}");
            // A pick saved before stays lost, as in the build that saved it.
            assert_eq!(says(&old.build(), FILLET), [LOST]);
        }
    }
}

#[test]
fn looks_right_stores_the_arcs_of_a_resized_rim() {
    use module::DataSection;
    let mut pd = drum(80.0, 0.0);
    let picked = rim(&pd.build(), HIGH, 80.0);
    fillet(&mut pd, picked, ROUND);
    resize(&mut pd, CIRCLE, R);
    cut_down(&mut pd, R, 4, 80.0);
    let before = pd.build();
    let warning = before.warnings.iter().find(|w| w.step == id(FILLET));
    let accept = warning.and_then(|w| w.accept.first().cloned());
    pd.apply(accept.expect("Looks right is offered"));
    let after = pd.build();
    assert_eq!(says(&after, FILLET), [""; 0]);
    assert_eq!(rounded(&after), rounded(&before));
}

#[test]
fn a_rim_whose_sides_leaned_when_it_was_picked_stays_lost() {
    let slant = -30f64.to_radians();
    let mut pd = drum(R, slant);
    let picked = rim(&pd.build(), HIGH, HIGH.mul_add(slant.tan(), R));
    fillet(&mut pd, picked, ROUND);
    change_drum(&mut pd, ExtrudeChange::SetTaper(0.0));
    assert_eq!(says(&pd.build(), FILLET), [""; 0]);
    cut_down(&mut pd, R, 4, 80.0);
    assert_eq!(says(&pd.build(), FILLET), [LOST]);
}

/// The rims of a ring all have one axis, and those of its top or its walls one neighbor in common.
#[test]
fn the_other_rims_of_a_ring_never_stand_in_for_the_picked_one() {
    let radius = |at: &[f64; 3]| at[0].hypot(at[1]);
    for (outer, z) in [(true, HIGH), (true, 0.0), (false, HIGH), (false, 0.0)] {
        let (was, is, circle, off) = if outer {
            (90.0, R, CIRCLE, 80.0)
        } else {
            (40.0, 50.0, HOLE + 1, 40.0)
        };
        let mut pd = if outer { ring(was, 30.0) } else { ring(R, was) };
        let picked = rim(&pd.build(), z, was);
        fillet(&mut pd, picked, ROUND);
        resize(&mut pd, circle, is);
        cut_down(&mut pd, is, 4, off);
        let built = pd.build();
        let case = format!("outer {outer} at {z}");
        assert_eq!(says(&built, FILLET), [FOUND], "{case}");
        let faces = rounded(&built);
        assert_eq!(faces.len(), 4, "{case}");
        for at in faces {
            assert!((at[2] - z).abs() < ROUND, "{case}: {at:?}");
            assert!((radius(&at) - is).abs() < ROUND, "{case}: {at:?}");
        }
    }
}

/// The whole rim is gone, and the only arc left on that face rounds one corner of what was drawn.
#[test]
fn a_rounded_corner_never_stands_in_for_a_whole_rim() {
    let mut pd = drum(R, 0.0);
    keeps_its_top(&mut pd);
    let picked = rim(&pd.build(), HIGH, R);
    fillet(&mut pd, picked, ROUND);
    let whole = |turn: f64, center: (f64, f64)| {
        let mut pd = pd.clone();
        edit(&mut pd, SketchChange::DeleteEntity { id: id(CIRCLE) });
        let corners = [
            (80.0, 80.0 - turn),
            (80.0, -80.0),
            (-80.0, -80.0),
            (-80.0, 80.0),
            (80.0 - turn, 80.0),
        ];
        for (n, at) in (0..).zip(corners) {
            let pos = Point2D::new(at.0, at.1);
            let point = SketchPoint { pos, fixed: false };
            edit(
                &mut pd,
                SketchChange::AddPoint {
                    id: id(2000 + n),
                    point,
                },
            );
        }
        for n in 0..4 {
            let (start, end) = (id(2000 + n), id(2001 + n));
            let entity = SketchEntity::Line { start, end };
            let id = id(2100 + n);
            edit(&mut pd, SketchChange::AddEntity { id, entity });
        }
        let pos = Point2D::new(center.0, center.1);
        let point = SketchPoint { pos, fixed: false };
        edit(
            &mut pd,
            SketchChange::AddPoint {
                id: id(2200),
                point,
            },
        );
        let entity = SketchEntity::Arc {
            center: id(2200),
            start: id(2000),
            end: id(2004),
        };
        edit(
            &mut pd,
            SketchChange::AddEntity {
                id: id(2201),
                entity,
            },
        );
        assert_eq!(build_profile(id(SKETCH), &sketch(&pd)).regions.len(), 1);
        pd.build()
    };
    let corner = whole(20.0, (60.0, 60.0));
    assert!(corner.shape.volume() > 0.0, "{:?}", says(&corner, DRUM));
    assert_eq!(says(&corner, FILLET), [LOST]);
    // The same arc around the middle of the old rim could be a piece of it.
    let around = whole(20.0, (0.0, 0.0));
    assert_eq!(says(&around, FILLET), [FOUND]);
}

/// The outer wall of a ring is drawn as a square, so its rim is gone and that of the hole is the
/// only circle left on the top.
#[test]
fn the_rim_of_the_hole_never_stands_in_for_the_lost_outer_one() {
    let mut pd = ring(R, 30.0);
    keeps_its_top(&mut pd);
    let picked = rim(&pd.build(), HIGH, R);
    fillet(&mut pd, picked, ROUND);
    edit(&mut pd, SketchChange::DeleteEntity { id: id(CIRCLE) });
    polygon(&mut pd, 2000, 4, R, (0.0, 0.0));
    let built = pd.build();
    let volume = HIGH * 2f64.mul_add(R * R, -disc(30.0));
    assert!((built.shape.volume() - volume).abs() < 1.0);
    assert_eq!(says(&built, FILLET), [LOST]);
}

/// Both rims of a shoulder lie on it around one axis, below walls that face outward.
#[test]
fn the_inner_rim_of_a_shoulder_never_stands_in_for_its_outer_one() {
    let shaft = [
        (0.0, 0.0),
        (50.0, 0.0),
        (50.0, 30.0),
        (20.0, 30.0),
        (20.0, 60.0),
        (0.0, 60.0),
    ];
    for (wall, radius) in [(1, 50.0), (3, 20.0)] {
        let mut pd = turned(&shaft);
        let picked = rim(&pd.build(), 30.0, radius);
        fillet(&mut pd, picked, 2.0);
        assert_eq!(says(&pd.build(), FILLET), [""; 0]);
        edit(&mut pd, SketchChange::DeleteEntity { id: id(200 + wall) });
        // The new wall leans more than a repair allows, so only the other rim could be taken.
        let (from, to) = (shaft[wall as usize], shaft[wall as usize + 1]);
        let to_shoulder = if wall == 1 { to } else { from };
        let end = if wall == 1 { from } else { to };
        let id_of = |at: (f64, f64)| {
            let points = sketch(&pd).points;
            let at_it = |p: &SketchPoint| (p.pos.x, p.pos.y) == at;
            points.iter().find(|(_, p)| at_it(p)).expect("a corner").0
        };
        let (shoulder, end_id) = (id_of(to_shoulder), id_of(end));
        let moved = Point2D::new(radius + 6.0, 30.0);
        edit(
            &mut pd,
            SketchChange::MovePoint {
                id: shoulder,
                pos: moved,
            },
        );
        let entity = SketchEntity::Line {
            start: shoulder,
            end: end_id,
        };
        edit(
            &mut pd,
            SketchChange::AddEntity {
                id: id(900),
                entity,
            },
        );
        let built = pd.build();
        assert!(messages(&built, DRUM).is_empty(), "{:?}", built.errors);
        assert_eq!(says(&built, FILLET), [LOST], "wall {wall}");
    }
}

#[test]
fn only_a_whole_circle_is_saved_as_one() {
    let built = drum(R, 0.0).build();
    let top = pick(&built, true, [0.0, 0.0, HIGH], disc(R));
    let saved = |pick: &TopoRef| serde_json::to_string(pick).expect("it serializes");
    assert!(saved(&rim(&built, HIGH, R)).contains("\"whole_circle\":true"));
    assert!(!saved(&top).contains("whole_circle"));
    let old = saved_before(rim(&built, HIGH, R));
    assert!(!saved(&old).contains("whole_circle"));
    let read: TopoRef = serde_json::from_str(&saved(&old)).expect("it reads back");
    assert_eq!(read, old);
}
