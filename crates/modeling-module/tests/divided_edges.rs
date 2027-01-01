//! What a fillet or chamfer does with a picked edge that an earlier step cuts into pieces.
mod common;

use common::twin_cases::circle;
use common::{add, rect_sketch};
use modeling_module::inputs::NoProject;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletChange, FilletTarget, RadiusSet};
use modeling_module::operation::sketch::{Plane, Sketch, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, Delete, ModelingTransaction, PersistentData, WalkCache,
};
use modeling_module::step_error::{FilletError, WalkError};
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::{FRAC_PI_4, PI};
use uuid::Uuid;

const XY: SketchPlane = SketchPlane::World(Plane::XY);
const RADIUS: f64 = 4.0;
/// What rounding or cutting off 1 mm of a right-angled edge takes away.
const PER_MM: f64 = RADIUS * RADIUS * (1.0 - FRAC_PI_4);
const CHAMFER_PER_MM: f64 = RADIUS * RADIUS / 2.0;
const EDGE_STEP: u128 = 90;

type Corner = (f64, f64);

fn extrude(pd: &mut PersistentData, id: u128, sketch: Sketch, depth: f64, mode: ExtrudeMode) {
    add(pd, id, ModelingOperation::Sketch(sketch));
    add(
        pd,
        id + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(id),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(mode),
            ..Extrude::default()
        }),
    );
}

/// A box 20 tall with a cut from top to bottom for each of `cuts`.
fn cut_box(min: Corner, max: Corner, cuts: &[(Corner, Corner)]) -> PersistentData {
    let mut pd = PersistentData::default();
    extrude(
        &mut pd,
        1,
        rect_sketch(XY, 100, min, max),
        20.0,
        ExtrudeMode::NewBody,
    );
    for (i, (min, max)) in (0u128..).zip(cuts) {
        let id = 10 + 10 * i;
        extrude(
            &mut pd,
            id,
            rect_sketch(XY, id * 100, *min, *max),
            50.0,
            ExtrudeMode::Subtract,
        );
    }
    pd
}

const MIN: Corner = (-30.0, -20.0);
const MAX: Corner = (30.0, 20.0);

/// The edge of `built` whose middle lies at `at`.
fn edge_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let near = |e: &Shape| {
        let c = NameRegistry::fingerprint(e).centroid;
        (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
    };
    let edge = (built.shape.edges())
        .map(|e| Shape::from_edge(&e))
        .find(near)
        .unwrap_or_else(|| panic!("no edge at {at:?}"));
    built.names.reference(&edge, &built.shape).expect("named")
}

/// The front top edge of the box, picked before anything was cut.
fn front_edge() -> TopoRef {
    edge_at(&cut_box(MIN, MAX, &[]).build(), [0.0, -20.0, 20.0])
}

fn fillet(pd: PersistentData, edges: Vec<TopoRef>) -> PersistentData {
    fillet_of(pd, EDGE_STEP, RADIUS, edges)
}

fn fillet_of(mut pd: PersistentData, id: u128, radius: f64, edges: Vec<TopoRef>) -> PersistentData {
    let fillet = Fillet::new(radius, FilletTarget::Edges(edges));
    add(&mut pd, id, ModelingOperation::Fillet(fillet));
    pd
}

fn chamfer(mut pd: PersistentData, edges: Vec<TopoRef>) -> PersistentData {
    let chamfer = Chamfer::new(RADIUS, ChamferTarget::Edges(edges));
    add(&mut pd, EDGE_STEP, ModelingOperation::Chamfer(chamfer));
    pd
}

fn volume(built: &BuiltModel) -> f64 {
    built.bodies.iter().map(|b| b.shape.volume()).sum()
}

/// How much `with` lacks of `without`.
fn removed(without: &PersistentData, with: &PersistentData) -> f64 {
    volume(&without.build()) - volume(&with.build())
}

fn messages(pd: &PersistentData) -> Vec<String> {
    let built = pd.build();
    let errors = built.errors.iter().map(|e| format!("error: {e}"));
    let warnings = built.warnings.iter().map(|w| w.message.clone());
    errors.chain(warnings).collect()
}

fn assert_removes(without: &PersistentData, with: &PersistentData, expected: f64, case: &str) {
    let removed = removed(without, with);
    assert!(
        (removed - expected).abs() < 1e-3 * expected,
        "{case}: removed {removed:.3} and not {expected:.3}, {:?}",
        messages(with)
    );
}

const ONE_LEFT: &str =
    "A picked edge was cut into pieces and not all of them are rounded, check it.";

/// Asserts the one warning that `with` leaves out pieces of an edge.
fn assert_warns(with: &PersistentData, case: &str) {
    assert_eq!(messages(with), [ONE_LEFT], "{case}");
    let built = with.build();
    let missing = WalkError::Fillet(FilletError::MissingTarget);
    assert_eq!(built.warnings[0].pick_again, Some(missing), "{case}");
}

/// `pd` as a project saved and opened again holds it.
fn reopened(pd: &PersistentData) -> PersistentData {
    let saved = serde_json::to_string(pd).expect("saves");
    serde_json::from_str(&saved).expect("opens")
}

#[test]
fn a_cut_edge_is_rounded_on_every_piece() {
    let pick = front_edge();
    let cuts = [
        ("in the middle", -5.0, 5.0, 50.0),
        ("off center", 5.0, 15.0, 50.0),
        ("near the end", 20.0, 28.0, 52.0),
    ];
    for (case, from, to, length) in cuts {
        let cut = cut_box(MIN, MAX, &[((from, -25.0), (to, -10.0))]);
        let rounded = fillet(cut.clone(), vec![pick.clone()]);
        assert_eq!(messages(&rounded), [""; 0], "{case}");
        assert_removes(&cut, &rounded, length * PER_MM, case);
        let flat = chamfer(cut.clone(), vec![pick.clone()]);
        assert_eq!(messages(&flat), [""; 0], "{case}");
        assert_removes(&cut, &flat, length * CHAMFER_PER_MM, case);
    }
}

#[test]
fn an_edge_cut_twice_is_rounded_on_every_piece() {
    let cuts = [
        ((-15.0, -25.0), (-5.0, -10.0)),
        ((5.0, -25.0), (15.0, -10.0)),
    ];
    let cut = cut_box(MIN, MAX, &cuts);
    let rounded = fillet(cut.clone(), vec![front_edge()]);
    assert_eq!(messages(&rounded), [""; 0]);
    assert_removes(&cut, &rounded, 40.0 * PER_MM, "three pieces");
}

/// Boxes whose edge was picked at 60 mm and which are longer or shorter now, cut in the middle.
#[test]
fn a_cut_edge_of_another_length_is_rounded_whole_or_warns() {
    let pick = front_edge();
    // The box from `from` to `to` around the middle of the picked edge, and what gets rounded.
    let cases = [
        ("grown both ways", -50.0, 50.0, 90.0, false),
        ("grown to the right", -30.0, 70.0, 45.0, true),
        ("grown to the left", -70.0, 30.0, 45.0, true),
        ("shrunk both ways", -20.0, 20.0, 30.0, false),
        ("shrunk from the right", -30.0, 10.0, 30.0, false),
        ("shrunk from the left", -10.0, 30.0, 30.0, false),
    ];
    for (case, from, to, length, warns) in cases {
        let middle = f64::midpoint(from, to);
        let notch = ((middle - 5.0, -25.0), (middle + 5.0, -10.0));
        let cut = cut_box((from, -20.0), (to, 20.0), &[notch]);
        let rounded = fillet(cut.clone(), vec![pick.clone()]);
        assert_removes(&cut, &rounded, length * PER_MM, case);
        if warns {
            assert_warns(&rounded, case);
        } else {
            assert_eq!(messages(&rounded), [""; 0], "{case}");
        }
    }
}

#[test]
fn a_middle_on_the_end_of_the_old_length_counts_as_within() {
    let pick = front_edge();
    let cases = [
        ("one way", 50.0, (0.0, 10.0), -30.0, 70.0),
        ("both ways", 50.0, (-10.0, 10.0), -50.0, 80.0),
    ];
    for (case, right, (from, to), left, length) in cases {
        let notch = ((from, -25.0), (to, -10.0));
        let cut = cut_box((left, -20.0), (right, 20.0), &[notch]);
        let rounded = fillet(cut.clone(), vec![pick.clone()]);
        assert_eq!(messages(&rounded), [""; 0], "{case}");
        assert_removes(&cut, &rounded, length * PER_MM, case);
    }
}

#[test]
fn two_of_three_pieces_offer_no_looks_right() {
    let notches = [
        ((-10.0, -25.0), (0.0, -10.0)),
        ((10.0, -25.0), (20.0, -10.0)),
    ];
    let cut = cut_box(MIN, (130.0, 20.0), &notches);
    let rounded = fillet(cut.clone(), vec![front_edge()]);
    assert_removes(&cut, &rounded, 30.0 * PER_MM, "two pieces");
    assert_warns(&rounded, "two pieces");
    assert_eq!(rounded.build().warnings[0].accept, []);
}

/// Rounding both the whole back edge and the pieces fails, since the notch is less deep than the
/// radius.
#[test]
fn pieces_the_kernel_refuses_leave_the_other_edges_round() {
    let plain = cut_box(MIN, MAX, &[]).build();
    let back = edge_at(&plain, [0.0, 20.0, 20.0]);
    let cut = cut_box(MIN, MAX, &[((-5.0, -25.0), (5.0, -17.0))]);
    let rounded = fillet(cut.clone(), vec![front_edge(), back]);
    assert_removes(&cut, &rounded, 60.0 * PER_MM, "the back edge");
    assert_eq!(messages(&rounded), [LOST]);
}

const THROUGH: (Corner, Corner) = ((-5.0, -25.0), (5.0, 25.0));

#[test]
fn a_cut_through_the_body_warns_until_the_piece_is_kept() {
    let cut = cut_box(MIN, MAX, &[THROUGH]);
    let mut rounded = fillet(cut.clone(), vec![front_edge()]);
    assert_removes(&cut, &rounded, 25.0 * PER_MM, "one piece");
    assert_warns(&rounded, "one piece");
    let accept = rounded.build().warnings[0].accept.clone();
    let [accept] = &accept[..] else {
        panic!("Looks right keeps the piece");
    };
    rounded.apply(accept.clone());
    for pd in [&rounded, &reopened(&rounded)] {
        assert_eq!(messages(pd), [""; 0]);
        assert_removes(&cut, pd, 25.0 * PER_MM, "kept");
    }
}

#[test]
fn a_radius_too_large_for_every_edge_loses_none() {
    let back = edge_at(&cut_box(MIN, MAX, &[]).build(), [0.0, 20.0, 20.0]);
    let cut = cut_box(MIN, MAX, &[NOTCH]);
    let large = fillet_of(cut, EDGE_STEP, 45.0, vec![front_edge(), back]).build();
    assert_eq!(large.errors.len(), 1, "{:?}", large.errors);
    assert!(large.warnings.is_empty(), "{:?}", large.warnings);
}

const NOTCH: (Corner, Corner) = ((-5.0, -25.0), (5.0, -10.0));
const LATER: u128 = 95;
const LOST: &str = "1 of 2 picked edges was lost after an earlier step changed.";

/// The notched box, the back edge and the two halves of its front top edge.
fn halves() -> (PersistentData, TopoRef, Vec<TopoRef>) {
    let back = edge_at(&cut_box(MIN, MAX, &[]).build(), [0.0, 20.0, 20.0]);
    let cut = cut_box(MIN, MAX, &[NOTCH]);
    let built = cut.build();
    let halves = [-17.5, 17.5].map(|x| edge_at(&built, [x, -20.0, 20.0]));
    (cut, back, halves.to_vec())
}

/// Saved when a divided edge was lost: a later step rounds its pieces and keeps them.
#[test]
fn pieces_a_later_step_picks_stay_with_it() {
    let (cut, back, halves) = halves();
    let small = PER_MM / 4.0;
    let missing = messages(&fillet(cut.clone(), vec![gone()]));
    let both = fillet(cut.clone(), vec![front_edge(), back.clone()]);
    let alone = fillet(cut.clone(), vec![front_edge()]);
    let cases = [
        (
            "beside another edge",
            &both,
            60.0 * PER_MM,
            vec![LOST.to_owned()],
        ),
        ("alone", &alone, 0.0, missing.clone()),
    ];
    for (case, first, taken, notes) in cases {
        let later = fillet_of(first.clone(), LATER, 2.0, halves.clone());
        assert_eq!(messages(&later), notes, "{case}");
        assert_removes(&cut, &later, taken + 50.0 * small, case);
        let one = fillet_of(first.clone(), LATER, 2.0, halves[..1].to_vec());
        assert_eq!(messages(&one), notes, "{case}, one piece");
        assert_removes(&cut, &one, taken + 25.0 * small, case);
        let mut suppressed = later;
        suppressed.apply(ModelingTransaction::Suppress {
            step_id: Uuid::from_u128(LATER),
            suppressed: true,
        });
        assert_eq!(messages(&suppressed), notes, "{case}, suppressed");
    }
    let mut chamfered = chamfer(cut.clone(), vec![front_edge(), back]);
    let small = Chamfer::new(2.0, ChamferTarget::Edges(halves));
    add(&mut chamfered, LATER, ModelingOperation::Chamfer(small));
    assert_eq!(messages(&chamfered), [LOST]);
    let expected = (60.0 + 50.0 / 4.0) * CHAMFER_PER_MM;
    assert_removes(&cut, &chamfered, expected, "chamfers");
}

#[test]
fn a_set_takes_every_piece_no_other_set_picks() {
    let (cut, back, halves) = halves();
    let small = PER_MM / 4.0;
    let sets = |first: Vec<TopoRef>, second: Vec<TopoRef>| {
        let mut fillet = Fillet::new(RADIUS, FilletTarget::Edges(first));
        fillet.more_sets.push(RadiusSet {
            id: Uuid::from_u128(70),
            radius: 2.0,
            edges: second,
            end: None,
        });
        let mut pd = cut.clone();
        add(&mut pd, EDGE_STEP, ModelingOperation::Fillet(fillet));
        pd
    };
    let apart = sets(vec![front_edge()], vec![back.clone()]);
    assert_eq!(messages(&apart), [""; 0]);
    let expected = 50.0 * PER_MM + 60.0 * small;
    assert_removes(&cut, &apart, expected, "another edge");
    let shared = sets(vec![front_edge(), back], halves);
    assert_eq!(messages(&shared), [format!("In set 1, {LOST}")]);
    let expected = 60.0 * PER_MM + 50.0 * small;
    assert_removes(&cut, &shared, expected, "the pieces");
}

/// A pick of an edge no step of the box made.
fn gone() -> TopoRef {
    let mut pick = front_edge();
    pick.name.step = Uuid::from_u128(7);
    pick
}

/// The step keeps the pieces it took when a later one rounds the piece it left out.
#[test]
fn a_piece_left_out_and_rounded_later_ends_the_warning() {
    let notches = [
        ((-10.0, -25.0), (0.0, -10.0)),
        ((10.0, -25.0), (20.0, -10.0)),
    ];
    let cut = cut_box(MIN, (130.0, 20.0), &notches);
    let left = edge_at(&cut.build(), [75.0, -20.0, 20.0]);
    let rounded = fillet_of(
        fillet(cut.clone(), vec![front_edge()]),
        LATER,
        RADIUS,
        vec![left],
    );
    assert_eq!(messages(&rounded), [""; 0]);
    assert_removes(&cut, &rounded, 140.0 * PER_MM, "all three pieces");
}

#[test]
fn a_cached_walk_sees_a_later_step_come_and_go() {
    let (cut, back, halves) = halves();
    let mut pd = fillet(cut.clone(), vec![front_edge(), back]);
    let cache = WalkCache::default();
    let assert_cached = |pd: &PersistentData, expected: f64, case: &str| {
        let cached = pd.build_cached(&NoProject, &cache.walk());
        let fresh = pd.build();
        assert!((volume(&cached) - volume(&fresh)).abs() < 1e-9, "{case}");
        assert_eq!(cached.errors, fresh.errors, "{case}");
        assert_eq!(cached.warnings, fresh.warnings, "{case}");
        assert_removes(&cut, pd, expected, case);
    };
    let small = PER_MM / 4.0;
    assert_cached(&pd, 110.0 * PER_MM, "before");
    let alone = pd.clone();
    pd = fillet_of(pd, LATER, 2.0, halves.clone());
    assert_cached(&pd, 60.0 * PER_MM + 50.0 * small, "added");
    let step_id = Uuid::from_u128(LATER);
    let one = FilletChange::SetTarget(FilletTarget::Edges(halves[..1].to_vec()));
    pd.apply(ModelingTransaction::Edit {
        step_id,
        change: ModelingChange::Fillet(one),
    });
    assert_cached(&pd, 60.0 * PER_MM + 25.0 * small, "one piece");
    pd.apply(ModelingTransaction::Delete(Delete {
        id: step_id,
        name: String::new(),
    }));
    assert_eq!(pd.steps(), alone.steps());
    assert_cached(&pd, 110.0 * PER_MM, "removed");
}

#[test]
fn the_warning_names_the_step_and_counts_the_edges() {
    let plain = cut_box(MIN, MAX, &[]).build();
    let back = edge_at(&plain, [0.0, 20.0, 20.0]);
    let cut = cut_box(MIN, MAX, &[THROUGH]);
    let one = chamfer(cut.clone(), vec![front_edge()]);
    let text = "A picked edge was cut into pieces and not all of them are chamfered, check it.";
    assert_eq!(messages(&one), [text]);
    let both = [front_edge(), back];
    let text = "2 picked edges were cut into pieces and not all of them are rounded, check them.";
    assert_eq!(messages(&fillet(cut.clone(), both.to_vec())), [text]);
    let text = "2 picked edges were cut into pieces and not all of them are chamfered, check them.";
    assert_eq!(messages(&chamfer(cut, both.to_vec())), [text]);
}

#[test]
fn picking_the_other_piece_too_ends_the_warning() {
    let cut = cut_box(MIN, MAX, &[THROUGH]);
    let built = cut.build();
    let pieces = [-17.5, 17.5].map(|x| edge_at(&built, [x, -20.0, 20.0]));
    for piece in &pieces {
        let one = fillet(cut.clone(), vec![piece.clone()]);
        for pd in [&one, &reopened(&one)] {
            assert_eq!(messages(pd), [""; 0]);
            assert_removes(&cut, pd, 25.0 * PER_MM, "a piece alone");
        }
    }
    let both = fillet(cut.clone(), pieces.to_vec());
    assert_eq!(messages(&both), [""; 0]);
    assert_removes(&cut, &both, 50.0 * PER_MM, "both pieces");
    let other = pieces.into_iter().find(|piece| {
        let with = fillet(cut.clone(), vec![front_edge(), piece.clone()]);
        messages(&with).is_empty()
    });
    let with = fillet(cut.clone(), vec![front_edge(), other.expect("one is left")]);
    assert_removes(
        &cut,
        &with,
        50.0 * PER_MM,
        "the old pick and the other piece",
    );
}

#[test]
fn a_pick_of_one_piece_stays_on_it() {
    let notch = |from: f64, to: f64| ((from, -25.0), (to, -10.0));
    let cut = cut_box(MIN, MAX, &[notch(-5.0, 5.0)]);
    let piece = edge_at(&cut.build(), [-17.5, -20.0, 20.0]);
    let boxes = [
        ("as picked", -30.0, 30.0, (-5.0, 5.0), 25.0),
        ("grown at the other end", -30.0, 70.0, (-5.0, 5.0), 25.0),
        ("grown at its end", -50.0, 30.0, (-5.0, 5.0), 45.0),
        ("the notch moved", -30.0, 30.0, (1.0, 11.0), 31.0),
        (
            "the other piece where it was",
            -30.0,
            30.0,
            (-26.0, -24.0),
            4.0,
        ),
    ];
    for (case, left, right, (from, to), length) in boxes {
        let cut = cut_box((left, -20.0), (right, 20.0), &[notch(from, to)]);
        let rounded = fillet(cut.clone(), vec![piece.clone()]);
        assert_eq!(messages(&rounded), [""; 0], "{case}");
        assert_removes(&cut, &rounded, length * PER_MM, case);
    }
    // The pick finds no piece by itself in these.
    let right = edge_at(
        &cut_box(MIN, MAX, &[notch(-5.0, 5.0)]).build(),
        [17.5, -20.0, 20.0],
    );
    let twice = [
        ("cut again", [notch(-5.0, 5.0), notch(15.0, 20.0)], 20.0),
        (
            "cut again, the notch moved",
            [notch(19.0, 21.0), notch(23.0, 26.0)],
            6.0,
        ),
    ];
    for (case, notches, length) in twice {
        let cut = cut_box(MIN, MAX, &notches);
        let rounded = fillet(cut.clone(), vec![right.clone()]);
        assert_eq!(messages(&rounded), [""; 0], "{case}");
        assert_removes(&cut, &rounded, length * PER_MM, case);
    }
}

#[test]
fn a_short_piece_left_sharp_warns() {
    let cut = cut_box(MIN, MAX, &[((27.0, -25.0), (29.0, -10.0))]);
    let rounded = fillet(cut.clone(), vec![front_edge()]);
    assert_removes(&cut, &rounded, 57.0 * PER_MM, "the long piece");
    assert_warns(&rounded, "the long piece");
}

/// A disk of radius 20 with a slot cut from it, seen from above.
fn cut_disk(slot: Option<(Corner, Corner)>) -> PersistentData {
    let mut pd = PersistentData::default();
    let disk = circle(XY, 100, (0.0, 0.0), 20.0);
    extrude(&mut pd, 1, disk, 20.0, ExtrudeMode::NewBody);
    if let Some((min, max)) = slot {
        let slot = rect_sketch(XY.with_offset(10.0), 1000, min, max);
        extrude(&mut pd, 10, slot, 50.0, ExtrudeMode::Subtract);
    }
    pd
}

#[test]
fn a_cut_circle_is_rounded_on_every_arc() {
    let pick = edge_at(&cut_disk(None).build(), [0.0, 0.0, 20.0]);
    let whole = cut_disk(None);
    let round = fillet(whole.clone(), vec![pick.clone()]);
    let all = removed(&whole, &round);
    let half_angle = PI / 2.0 - sketch_solver::math::acos(5.0 / 20.0);
    let slots = [
        ("across", (-25.0, -5.0), (25.0, 5.0), 2.0),
        ("across the other way", (-5.0, -25.0), (5.0, 25.0), 2.0),
        ("notched on the right", (10.0, -5.0), (25.0, 5.0), 1.0),
        ("notched on the left", (-25.0, -5.0), (-10.0, 5.0), 1.0),
        ("notched at the front", (-5.0, -25.0), (5.0, -10.0), 1.0),
    ];
    for (case, min, max, ends) in slots {
        let cut = cut_disk(Some((min, max)));
        let rounded = fillet(cut.clone(), vec![pick.clone()]);
        assert_eq!(messages(&rounded), [""; 0], "{case}");
        // The slot's straight walls take a little less or more than the arc's angle.
        let expected = all * (1.0 - ends * half_angle / PI);
        let removed = removed(&cut, &rounded);
        assert!(
            (removed - expected).abs() < 0.01 * expected,
            "{case}: removed {removed:.2} and not {expected:.2}"
        );
    }
}

#[test]
fn a_cut_arc_is_rounded_on_every_piece() {
    let half = cut_disk(Some(((0.0, -25.0), (25.0, 25.0))));
    let at = -2.0 * 20.0 / PI;
    let pick = edge_at(&half.build(), [at, 0.0, 20.0]);
    let all = removed(&half, &fillet(half.clone(), vec![pick.clone()]));
    let mut cut = half;
    let notch = rect_sketch(XY.with_offset(10.0), 2000, (-25.0, -5.0), (-10.0, 5.0));
    extrude(&mut cut, 20, notch, 50.0, ExtrudeMode::Subtract);
    let rounded = fillet(cut.clone(), vec![pick]);
    assert_eq!(messages(&rounded), [""; 0]);
    let notched = PI - 2.0 * sketch_solver::math::acos(5.0 / 20.0);
    let expected = all * (1.0 - notched / PI);
    let removed = removed(&cut, &rounded);
    assert!(
        (removed - expected).abs() < 0.02 * expected,
        "removed {removed:.2} and not {expected:.2}"
    );
}

#[test]
fn a_piece_off_the_line_of_the_pick_is_not_taken() {
    let pick = TopoRef {
        adjacency: Vec::new(),
        ..front_edge()
    };
    let cut = cut_box(MIN, MAX, &[((-5.0, -25.0), (5.0, -10.0))]).build();
    let edge = |at| {
        let edge = edge_at(&cut, at);
        cut.names.resolve_all(&edge)[0].clone()
    };
    let halves = [-17.5, 17.5].map(|x| edge([x, -20.0, 20.0]));
    let mut names = NameRegistry::default();
    let beside = edge([0.0, 20.0, 20.0]);
    for piece in halves.iter().chain([&beside]) {
        names.insert(pick.name.clone(), piece.clone());
    }
    let pieces = names.pick_pieces(&pick, &[]);
    assert_eq!(pieces.taken.len(), 2);
    let is_half = |p: &&Shape| halves.iter().any(|half| half.is_same(p));
    assert!(pieces.taken.iter().all(is_half));
    assert!(pieces.left.is_empty() && !pieces.found);
}

/// An angle bracket 60 wide and 4 thick whose bend has notches cut into it.
fn bracket(notches: &[(Corner, Corner)]) -> PersistentData {
    let mut pd = PersistentData::default();
    let plate = |id, min, max| rect_sketch(XY, id, min, max);
    extrude(
        &mut pd,
        1,
        plate(100, (-30.0, 0.0), (30.0, 40.0)),
        4.0,
        ExtrudeMode::NewBody,
    );
    extrude(
        &mut pd,
        5,
        plate(500, (-30.0, 0.0), (30.0, 4.0)),
        40.0,
        ExtrudeMode::Add,
    );
    for (i, (min, max)) in (0u128..).zip(notches) {
        let id = 10 + 10 * i;
        extrude(
            &mut pd,
            id,
            plate(id * 100, *min, *max),
            20.0,
            ExtrudeMode::Subtract,
        );
    }
    pd
}

#[test]
fn both_edges_of_a_cut_bend_are_rounded() {
    let plain = bracket(&[]).build();
    let outer = edge_at(&plain, [0.0, 0.0, 0.0]);
    let inner = edge_at(&plain, [0.0, 4.0, 4.0]);
    let cut = bracket(&[((-5.0, -5.0), (5.0, 10.0))]);
    let mut rounded = cut.clone();
    for (id, radius, edge) in [(90, 2.0, inner), (91, 6.0, outer)] {
        let fillet = Fillet::new(radius, FilletTarget::Edges(vec![edge]));
        add(&mut rounded, id, ModelingOperation::Fillet(fillet));
    }
    assert_eq!(messages(&rounded), [""; 0]);
    let per_mm = (1.0 - FRAC_PI_4) * (6.0 * 6.0 - 2.0 * 2.0);
    assert_removes(&cut, &rounded, 50.0 * per_mm, "both bend edges");
}

#[test]
fn taking_one_half_into_a_fillet_set_leaves_the_other_half_alone() {
    use modeling_module::tool::fillet::{self, FilletInput};
    let (cut, _, halves) = halves();
    let model = cut.build();
    assert_eq!(halves[0].name, halves[1].name);
    let id = Uuid::from_u128(70);
    let input = FilletInput::SetEdges(id);
    for ready in [Some(&model), None] {
        let mut sets = Fillet::new(RADIUS, FilletTarget::Edges(halves[..1].to_vec()));
        sets.more_sets.push(RadiusSet {
            id,
            radius: 2.0,
            edges: Vec::new(),
            end: None,
        });
        let before = sets.clone();
        fillet::take_edges(&mut sets, input, halves[1..].to_vec());
        fillet::take_from_others(&mut sets, &before, input, ready);
        assert_eq!(sets.edges_of_set(0), Some(&halves[..1]));
        assert_eq!(sets.edges_of_set(1), Some(&halves[1..]));
        let mut pd = cut.clone();
        add(&mut pd, EDGE_STEP, ModelingOperation::Fillet(sets.clone()));
        assert_removes(&cut, &pd, 25.0 * PER_MM * 1.25, "two radii");

        // Adding the other half to the same set must still transfer that half.
        let before = sets.clone();
        fillet::take_edges(&mut sets, input, halves.clone());
        fillet::take_from_others(&mut sets, &before, input, ready);
        assert_eq!(sets.edges_of_set(0), Some(&halves[..0]));
    }
}
