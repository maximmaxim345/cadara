//! Real threads: their shape, how two halves fit and what the step says when it can't build one.
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::expression::{Expression, LengthUnit, Parameter, Units};
use modeling_module::inputs::ProjectInputs;
use modeling_module::number::{Input, Number};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::coil::Coil;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole_size::ISO_METRIC;
use modeling_module::operation::import::Import;
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::thread_step::{
    ByHand, RoundWall, ThreadChange, ThreadKind, ThreadLength, ThreadSize, ThreadStep,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::snap::{frame_at, FaceNormal, SnapGeometry};
use modeling_module::step_error::{FilletError, ThreadError, WalkError};
use modeling_module::topo::cut_thread::CutThread;
use modeling_module::topo::name::{CapSide, NameTag, SubshapeKind, ThreadFace, TopoName, TopoRef};
use module::DataSection;
use occara::geom::{Point, Vector};
use occara::shape::{Edge, Face, PointState, Shape, SurfaceType, Wire};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::threads::{
    circles, closed_together, extrude, headed_rod, hole_plate, rod, threaded, turned_together,
    turns_held, walls, Case, Lid, THREAD,
};
use common::{add, rect_sketch};

const M10: Case = Case {
    diameter: 10.0,
    pitch: 1.5,
    play: 0.15,
    left_handed: false,
};

fn ground() -> SketchPlane {
    SketchPlane::World(Plane::XY)
}

fn errors(built: &BuiltModel) -> Vec<WalkError> {
    built.errors.iter().map(|e| e.error.clone()).collect()
}

#[track_caller]
fn sound(built: &BuiltModel) {
    assert_eq!(errors(built), []);
    assert!(built.shape.is_valid());
}

/// Whether `built` has material at each of `points`.
fn material(built: &BuiltModel, points: &[[f64; 3]]) -> Vec<bool> {
    let states = built.shape.classify_points(points, 1e-7).expect("a solid");
    states
        .iter()
        .map(|state| *state == PointState::Inside)
        .collect()
}

/// How wide the ridges of `built` are along Z at `radius` around the axis, between `from` and `to`, in pitches.
fn ridge(built: &BuiltModel, radius: f64, [from, to]: [f64; 2], pitch: f64) -> f64 {
    const POINTS: u32 = 600;
    let points: Vec<_> = (0..POINTS)
        .map(|i| {
            let z = from + (to - from) * (f64::from(i) + 0.5) / f64::from(POINTS);
            [radius, 0.0, z]
        })
        .collect();
    let hit = material(built, &points).iter().filter(|m| **m).count();
    f64::from(u32::try_from(hit).expect("a few")) / f64::from(POINTS) * (to - from)
        / (((to - from) / pitch).round() * pitch)
}

#[test]
fn a_rod_gets_the_profile_of_its_screw() {
    let built = threaded(&mut rod(5.0, 15.0), M10.step());
    sound(&built);
    let sharp = 1.5 * (3f64.sqrt() / 2.0);
    let whole = [4.0, 10.0];
    let crest = 5.0 - 0.15;
    assert!((ridge(&built, crest - 1e-3, whole, 1.5) - 0.125).abs() < 0.01);
    assert!(ridge(&built, crest + 1e-3, whole, 1.5).abs() < f64::EPSILON);
    // The flanks lean 30 degrees, so the ridge widens by twice the tangent of it.
    let half = sharp * 17.0 / 48.0;
    let wider = 0.125 + 2.0 * half * 30f64.to_radians().tan() / 1.5;
    assert!((ridge(&built, crest - half, whole, 1.5) - wider).abs() < 0.01);
    let root = crest - sharp * 17.0 / 24.0;
    // The bottom of the groove is a sixth of the pitch wide.
    assert!((ridge(&built, root + 1e-3, whole, 1.5) - 5.0 / 6.0).abs() < 0.01);
    assert!((ridge(&built, root - 1e-3, whole, 1.5) - 1.0).abs() < 1e-9);
}

#[test]
fn a_hole_gets_the_profile_of_its_nut() {
    let built = threaded(&mut hole_plate(4.25, 15.0), M10.step());
    sound(&built);
    let sharp = 1.5 * (3f64.sqrt() / 2.0);
    let whole = [4.0, 10.0];
    let crest = 5.0 - sharp * 0.625 + 0.15;
    assert!((ridge(&built, crest + 1e-3, whole, 1.5) - 0.25).abs() < 0.01);
    assert!(ridge(&built, crest - 1e-3, whole, 1.5).abs() < f64::EPSILON);
    let root = 5.0 + 0.15;
    assert!(ridge(&built, root - 1e-3, whole, 1.5) < 0.9);
    assert!((ridge(&built, root + 1e-3, whole, 1.5) - 1.0).abs() < 1e-9);
}

#[test]
fn a_screw_and_its_nut_turn_together_with_the_play_asked_for() {
    turned_together(M10, 400).expect("they fit");
}

#[test]
fn a_left_handed_pair_fits_and_a_mixed_one_does_not() {
    let left = Case {
        left_handed: true,
        ..M10
    };
    turned_together(left, 300).expect("they fit");
    let screw = threaded(&mut headed_rod(5.0, 15.0), left.step());
    let nut = threaded(&mut hole_plate(4.25, 7.5), M10.step());
    let fit = common::threads::Fit {
        pitch: 1.5,
        play: 0.15,
        left_handed: false,
        screw_top: 20.0,
        nut_top: 7.5,
        down: 5.0,
    };
    fit.measure(&screw.shape, &nut.shape, 300)
        .expect_err("a right handed nut runs into a left handed screw");
}

/// What `check` finds wrong with `cases`, on up to eight threads.
fn in_parallel<T: Sync>(
    cases: &[T],
    check: impl Fn(&T) -> Result<(), String> + Sync,
) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get().min(8)) {
            scope.spawn(|| {
                while let Some(case) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = check(case) {
                        wrong.lock().expect("no check panics").push(e);
                    }
                }
            });
        }
    });
    wrong.into_inner().expect("no check panics")
}

/// Every size with every play from none to the most two halves hold with, both hands of the common ones.
/// `cargo make geometry-sweeps` runs it.
#[test]
fn every_size_turns_together_with_every_play() {
    let mut cases = Vec::new();
    for size in ISO_METRIC {
        let screw = size.thread();
        for play in [0.0, 0.05, 0.1, 0.15, 0.2, 0.3] {
            for left_handed in [false, true] {
                if play <= 0.2 * screw.pitch && (!left_handed || play == 0.15) {
                    cases.push((
                        size.designation,
                        Case {
                            diameter: screw.diameter,
                            pitch: screw.pitch,
                            play,
                            left_handed,
                        },
                    ));
                }
            }
        }
    }
    let wrong = in_parallel(&cases, |(name, case)| {
        turned_together(*case, 600).map_err(|e| format!("{name}, play {}: {e}", case.play))
    });
    assert!(
        wrong.is_empty(),
        "{} of {}: {wrong:#?}",
        wrong.len(),
        cases.len()
    );
}

#[test]
fn a_thread_leads_in_at_a_free_end_and_runs_out_at_a_head() {
    let built = threaded(&mut headed_rod(5.0, 15.0), M10.step());
    sound(&built);
    // The head is 5 mm thick and stays whole.
    let head = |z: f64| [[9.9, 0.0, z], [-7.0, 0.0, z], [4.9, 0.0, z]];
    assert_eq!(material(&built, &head(4.99)), [true; 3]);
    let ring = |radius: f64, z: f64| -> Vec<bool> {
        let around: Vec<_> = (0..24)
            .map(|i| {
                let (sin, cos) = (f64::from(i) * 15f64.to_radians()).sin_cos();
                [radius * cos, radius * sin, z]
            })
            .collect();
        material(&built, &around)
    };
    // Right above the head the groove has faded out, and at the free end the cone took the whole ridge.
    assert!(ring(4.8, 5.3).iter().all(|m| *m));
    assert!(ring(4.0, 19.99).iter().all(|m| !*m));
    assert!(ring(3.8, 19.99).iter().all(|m| *m));
}

#[test]
fn a_distance_leaves_the_rest_of_the_wall() {
    let step = ThreadStep {
        length: ThreadLength::Distance { length: 9.0 },
        ..M10.step()
    };
    let built = threaded(&mut rod(5.0, 30.0), step.clone());
    sound(&built);
    let on_wall = |built: &BuiltModel, z: f64| material(built, &[[4.99, 0.0, z], [0.0, -4.99, z]]);
    assert_eq!(on_wall(&built, 20.5), [true; 2]);
    assert_eq!(on_wall(&built, 21.5), [false; 2]);
    let flipped = threaded(
        &mut rod(5.0, 30.0),
        ThreadStep {
            flipped: true,
            ..step
        },
    );
    sound(&flipped);
    assert_eq!(on_wall(&flipped, 8.5), [false; 2]);
    assert_eq!(on_wall(&flipped, 9.5), [true; 2]);
}

#[test]
fn a_blind_hole_is_threaded_from_its_open_end() {
    let mut pd = PersistentData::default();
    extrude(
        &mut pd,
        200,
        circles(ground(), &[9.0]),
        14.0,
        ExtrudeMode::Add,
    );
    let floor = SketchPlane::Offset {
        base: Box::new(ground()),
        distance: 4.0,
    };
    extrude(
        &mut pd,
        220,
        circles(floor, &[4.25]),
        10.0,
        ExtrudeMode::Subtract,
    );
    let built = threaded(&mut pd, M10.step());
    sound(&built);
    assert_eq!(
        material(
            &built,
            &[[0.0, 0.0, 3.99], [4.9, 0.0, 3.99], [4.9, 0.0, 4.4]]
        ),
        [true; 3]
    );
}

#[test]
fn a_flat_side_keeps_the_thread() {
    let mut pd = headed_rod(5.0, 20.0);
    let side = rect_sketch(ground(), 40, (3.5, -6.0), (6.0, 6.0));
    let above = SketchPlane::Offset {
        base: Box::new(ground()),
        distance: 5.0,
    };
    let side = modeling_module::operation::sketch::Sketch {
        plane: above,
        ..side
    };
    extrude(&mut pd, 240, side, 30.0, ExtrudeMode::Subtract);
    let whole = threaded(&mut headed_rod(5.0, 20.0), M10.step());
    let built = threaded(&mut pd, M10.step());
    sound(&built);
    let points = [[-4.8, 0.0, 20.0], [-4.2, 0.0, 20.0], [0.0, -4.5, 17.0]];
    assert_eq!(material(&built, &points), material(&whole, &points));
}

#[test]
fn several_holes_share_one_step_and_another_body_keeps_its_shape() {
    let mut pd = PersistentData::default();
    let at = |x: f64| {
        let mut circle = circles(ground(), &[4.25]);
        circle.points[0].1.pos.x = x;
        circle
    };
    let plate = rect_sketch(ground(), 40, (-30.0, -10.0), (30.0, 10.0));
    extrude(&mut pd, 200, plate, 8.0, ExtrudeMode::Add);
    extrude(&mut pd, 220, at(-20.0), 8.0, ExtrudeMode::Subtract);
    extrude(&mut pd, 240, at(20.0), 8.0, ExtrudeMode::Subtract);
    // A pin of its own that reaches into the groove of the left hole.
    let mut pin = circles(ground(), &[4.2]);
    pin.points[0].1.pos.x = -20.0;
    extrude(&mut pd, 260, pin, 8.0, ExtrudeMode::NewBody);
    let before = pd.build();
    let faces: Vec<_> = walls(&before, false);
    assert_eq!(faces.len(), 2);
    let built = threaded(
        &mut pd,
        ThreadStep {
            faces,
            ..M10.step()
        },
    );
    sound(&built);
    let volumes = |built: &BuiltModel| -> Vec<f64> {
        built
            .bodies
            .iter()
            .map(|body| body.shape.volume())
            .collect()
    };
    let (old, new) = (volumes(&before), volumes(&built));
    assert_eq!(old.len(), 2);
    let one = threaded(&mut hole_plate(4.25, 8.0), M10.step());
    let removed = hole_plate(4.25, 8.0).build().shape.volume() - one.shape.volume();
    assert!((old[0] - new[0] - 2.0 * removed).abs() < 0.01);
    assert!((old[1] - new[1]).abs() < 1e-9);
}

#[test]
fn a_threaded_hole_repeats_in_a_pattern() {
    let mut pd = PersistentData::default();
    let plate = rect_sketch(ground(), 40, (-10.0, -10.0), (50.0, 10.0));
    extrude(&mut pd, 200, plate, 8.0, ExtrudeMode::Add);
    let hole = circles(ground(), &[4.25]);
    extrude(&mut pd, 220, hole, 8.0, ExtrudeMode::Subtract);
    let one = threaded(&mut pd, M10.step());
    sound(&one);
    let removed = 60.0 * 20.0 * 8.0 - one.shape.volume();
    let sources = vec![Uuid::from_u128(220), Uuid::from_u128(THREAD)];
    let row = Pattern::Linear {
        source: PatternSource::Features(sources.clone()),
        direction: Axis::world(WorldAxis::X),
        count: 2,
        spacing: 22.0,
        second: None,
    };
    let mirror = Pattern::Mirror {
        source: PatternSource::Features(sources),
        plane: SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::YZ)),
            distance: 11.0,
        },
    };
    for (pattern, mirrored) in [(row, false), (mirror, true)] {
        let mut repeated = pd.clone();
        add(&mut repeated, 1000, ModelingOperation::Pattern(pattern));
        let built = repeated.build();
        sound(&built);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        let both = 60.0 * 20.0 * 8.0 - built.shape.volume();
        assert!(
            (both - 2.0 * removed).abs() < 1e-3 * removed,
            "{both} for two, {removed} for one"
        );
        // Mirrored in X alone, the turns run the other way round, so the copy is left handed.
        let grooved = |x: f64, y: f64| {
            let points: Vec<_> = (0..30).map(|i| [x, y, 2.0 + f64::from(i) * 0.05]).collect();
            material(&built, &points)
        };
        let (right, left) = (grooved(4.7, 0.0), grooved(-4.7, 0.0));
        assert_ne!(right, left);
        assert_eq!(grooved(26.7, 0.0), if mirrored { left } else { right });
        assert_eq!(grooved(22.0, 4.7), grooved(0.0, 4.7));
    }
}

#[test]
fn a_thread_says_why_it_cannot_be_built() {
    let of = |pd: &mut PersistentData, step: ThreadStep| errors(&threaded(pd, step));
    let thread = |error| vec![WalkError::Thread(error)];
    let step = || M10.step();
    assert_eq!(
        of(&mut rod(4.0, 15.0), step()),
        thread(ThreadError::TooThin)
    );
    assert_eq!(
        of(&mut hole_plate(5.0, 15.0), step()),
        thread(ThreadError::TooWide)
    );
    assert_eq!(
        of(&mut rod(5.0, 2.0), step()),
        thread(ThreadError::TooShort)
    );
    let fine = ThreadStep {
        pitch: 0.2,
        play: 0.0,
        ..step()
    };
    assert_eq!(of(&mut rod(5.0, 30.0), fine), thread(ThreadError::TooLong));
    let coarse = ThreadStep {
        pitch: 8.0,
        ..step()
    };
    assert_eq!(
        of(&mut rod(5.0, 30.0), coarse),
        thread(ThreadError::TooCoarse)
    );
    let mut pd = rod(5.0, 15.0);
    let before = pd.build();
    let flat = before
        .shape
        .faces()
        .find(|face| face.cylinder_radius().is_none())
        .and_then(|face| {
            before
                .names
                .reference(&Shape::from_face(&face), &before.shape)
        });
    let on_flat = ThreadStep {
        faces: flat.into_iter().collect(),
        ..step()
    };
    assert_eq!(of(&mut pd, on_flat), thread(ThreadError::NotRound));
}

#[test]
fn a_thread_that_may_not_print_or_hold_says_so() {
    let notes = |pd: &mut PersistentData, case: Case| -> Vec<String> {
        let built = threaded(pd, case.step());
        sound(&built);
        built.notes.into_iter().map(|n| n.message).collect()
    };
    assert_eq!(notes(&mut rod(5.0, 12.0), M10), [""; 0]);
    let m4 = Case {
        diameter: 4.0,
        pitch: 0.7,
        ..M10
    };
    assert_eq!(
        notes(&mut rod(2.0, 6.0), m4),
        [
            "Too fine for most printers. Use M6 or larger, or a heat-set insert.",
            "With this much play a screw and its nut barely hold. Enter less play.",
        ]
    );
    assert_eq!(
        notes(&mut rod(5.0, 60.0), M10),
        ["This thread has 40 turns, so every change takes some seconds."]
    );
}

fn face_names(built: &BuiltModel) -> BTreeSet<TopoName> {
    let faces = built.shape.faces().map(|face| Shape::from_face(&face));
    faces
        .map(|face| built.names.name_of(&face).expect("a name").clone())
        .collect()
}

fn change(pd: &mut PersistentData, change: ThreadChange) -> BuiltModel {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(THREAD),
        change: ModelingChange::Thread(change),
    });
    pd.build()
}

#[test]
fn a_change_keeps_the_names_of_a_thread() {
    // Free at both ends, so only the turned strips can keep the name of the wall.
    let mut pd = rod(5.0, 15.0);
    let wall = walls(&pd.build(), true)[0].name.clone();
    let built = threaded(&mut pd, M10.step());
    sound(&built);
    let names = face_names(&built);
    assert!(
        names.contains(&wall),
        "what is left of the wall keeps its name"
    );
    let threads = names
        .iter()
        .filter(|name| matches!(name.tag, NameTag::Thread { .. }));
    assert!(threads.clone().count() > 20);
    assert!(threads
        .clone()
        .all(|name| name.kind == SubshapeKind::Face && name.parents == [wall.clone()]));
    // Only slivers of the last turn may come or go with the play.
    let played = change(&mut pd, ThreadChange::SetPlay(0.25));
    sound(&played);
    let changed = face_names(&played);
    let mut others = changed.symmetric_difference(&names);
    assert!(others.all(|name| matches!(name.tag, NameTag::Thread { turn, .. } if turn >= 9)));
    let left = change(&mut pd, ThreadChange::SetLeftHanded(true));
    sound(&left);
    assert!(face_names(&left).contains(&wall));
    let shorter = change(
        &mut pd,
        ThreadChange::SetLength(ThreadLength::Distance { length: 9.0 }),
    );
    sound(&shorter);
    assert!(face_names(&shorter).contains(&wall));
}

/// Where an axis read from `wall` runs through and where a joint on it sits.
fn axis_of(built: &BuiltModel, wall: &TopoRef) -> Option<([f64; 3], [f64; 3])> {
    let axis = Axis {
        reference: AxisRef::Face(Box::new(wall.clone())),
        flip: false,
        oriented: false,
    };
    let (at, along) = built.axis_line(&axis)?;
    let snap = SnapGeometry::CylinderAxis(wall.clone());
    let frame = frame_at(&built.names, &built.shape, &snap, None, FaceNormal::Outward);
    assert!((frame.ok()?.translation.vector - nalgebra::Vector3::from(at)).norm() < 1e-9);
    Some((at, along))
}

#[test]
fn what_was_built_on_a_wall_finds_its_axis_under_the_thread() {
    // The lead in at one end moves the middle of a headed screw like a chamfer does.
    let cases = [
        (hole_plate(4.25, 8.0), false, 0.0),
        (rod(5.0, 15.0), true, 0.0),
        (headed_rod(5.0, 15.0), true, 0.5),
    ];
    for (mut pd, boss, moved) in cases {
        let before = pd.build();
        let wall = walls(&before, boss)[0].clone();
        let old = axis_of(&before, &wall).expect("the wall has an axis");
        sound(&threaded(&mut pd, M10.step()));
        for play in [0.15, 0.0] {
            let built = change(&mut pd, ThreadChange::SetPlay(play));
            let new = axis_of(&built, &wall).expect("the wall is still found");
            let off: f64 = (0..3).map(|i| (new.0[i] - old.0[i]).abs()).sum();
            assert!((off - moved).abs() < 0.01, "moved by {off} mm");
            assert!((new.1[2] - old.1[2]).abs() < 1e-9);
        }
    }
}

#[test]
fn a_thread_on_one_piece_of_a_wall_leaves_the_other_alone() {
    let mut pd = rod(5.0, 40.0);
    let above = SketchPlane::Offset {
        base: Box::new(ground()),
        distance: 15.0,
    };
    extrude(&mut pd, 220, circles(above, &[10.0]), 5.0, ExtrudeMode::Add);
    let before = pd.build();
    let mut pieces = walls(&before, true);
    pieces.truncate(2);
    assert_eq!(pieces[0].name, pieces[1].name);
    let height = |built: &BuiltModel, wall: &TopoRef| axis_of(built, wall).expect("an axis").0[2];
    pieces.sort_by(|a, b| height(&before, a).total_cmp(&height(&before, b)));
    let spring = |pd: &PersistentData| {
        let mut pd = pd.clone();
        let coil = Coil {
            axis: Some(Axis {
                reference: AxisRef::Face(Box::new(pieces[1].clone())),
                flip: false,
                oriented: false,
            }),
            mode: ExtrudeMode::NewBody,
            ..Coil::default()
        };
        add(&mut pd, 960, ModelingOperation::Coil(coil));
        let built = pd.build();
        assert_eq!(errors(&built), []);
        let coil = built.bodies.last().expect("the coil");
        coil.shape.bounding_box().expect("the coil has bounds").0[2]
    };
    let start = spring(&pd);
    for (threaded_piece, moved) in [(0, [0.5, 0.0]), (1, [0.0, 0.5])] {
        let mut pd = pd.clone();
        let step = ThreadStep {
            faces: vec![pieces[threaded_piece].clone()],
            ..M10.step()
        };
        let built = threaded(&mut pd, step);
        sound(&built);
        for (piece, moved) in pieces.iter().zip(moved) {
            let off = (height(&built, piece) - height(&before, piece)).abs();
            assert!((off - moved).abs() < 0.01, "moved by {off} mm");
        }
        if threaded_piece == 0 {
            assert!((spring(&pd) - start).abs() < 1e-6);
        }
    }
}

#[test]
fn a_wall_two_steps_made_keeps_both_names() {
    let mut pd = rod(5.0, 8.0);
    let longer = circles(ground(), &[5.0]);
    extrude(&mut pd, 220, longer, 15.0, ExtrudeMode::Add);
    let before = pd.build();
    let wall = before.shape.faces().find(|f| f.cylinder_radius().is_some());
    let wall = Shape::from_face(&wall.expect("the side of the rod"));
    let names = before.names.names_of(&wall);
    assert_eq!(names.len(), 2, "one per step");
    sound(&threaded(&mut pd, M10.step()));
    for play in [0.15, 0.0] {
        let built = change(&mut pd, ThreadChange::SetPlay(play));
        sound(&built);
        for name in &names {
            assert!(built.names.resolve(name).len() > 5, "{name:?} at {play} mm");
        }
    }
}

/// A rod whose side is two half faces, as many STEP files hold one.
struct HalvedRod(Arc<project::Attachment>);

impl HalvedRod {
    fn new() -> (Self, PersistentData) {
        let half = |side: f64| {
            let p = |x: f64, y: f64| Point::new(x, y, 0.0);
            let (a, b) = (p(5.0, 0.0), p(-5.0, 0.0));
            let arc = Edge::arc_of_circle(&a, &p(0.0, 5.0 * side), &b).unwrap();
            let wire = Wire::new(&[&arc, &Edge::line(&b, &a).unwrap()]).unwrap();
            let up = Vector::new(0.0, 0.0, 15.0);
            wire.face().unwrap().extrude(&up).unwrap()
        };
        let part = half(1.0).fuse(&half(-1.0)).unwrap();
        let bytes = occara::step::write(&occara::step::Product {
            name: "Rod".into(),
            content: occara::step::Content::Part(part, None),
        });
        let registry = project::ModuleRegistry::new();
        let mut project = project::Project::new();
        let mut changes = project::ChangeBuilder::from(&project);
        let attachment = changes.add_attachment(bytes.unwrap());
        project.apply_changes(changes, &registry).unwrap();
        let view = project.create_view(&registry).unwrap();
        let file = Arc::clone(view.attachment(attachment).unwrap());
        let mut pd = PersistentData::default();
        let file_name = "rod.step".into();
        let import = Import {
            attachment,
            file_name,
            placed_as_written: true,
            part: None,
            names: None,
            format: modeling_module::operation::import::FileFormat::Step,
        };
        add(&mut pd, 200, ModelingOperation::Import(import));
        (Self(file), pd)
    }
}

impl ProjectInputs for HalvedRod {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Some(Arc::clone(&self.0))
    }
}

#[test]
fn a_wall_of_two_faces_keeps_the_names_of_both() {
    let (file, pd) = HalvedRod::new();
    let before = pd.build_with(&file);
    let halves = walls(&before, true);
    assert_eq!(halves.len(), 2);
    for play in [0.15, 0.0] {
        let step = ThreadStep {
            faces: halves[..1].to_vec(),
            ..Case { play, ..M10 }.step()
        };
        let mut pd = pd.clone();
        add(&mut pd, THREAD, ModelingOperation::Thread(step));
        let built = pd.build_with(&file);
        sound(&built);
        for half in &halves {
            assert!(axis_of(&built, half).is_some(), "{half:?} at {play} mm");
        }
    }
}

fn cut_threads(built: &BuiltModel) -> Vec<CutThread> {
    CutThread::all(&built.names, &built.shape)
}

#[test]
fn a_thread_over_a_wall_of_two_faces_is_one() {
    let (file, pd) = HalvedRod::new();
    let halves = walls(&pd.build_with(&file), true);
    // The mesh asks for the name given first, the step was cut into the face named last.
    for half in &halves {
        let mut pd = pd.clone();
        let step = ThreadStep {
            faces: vec![half.clone()],
            ..M10.step()
        };
        add(&mut pd, THREAD, ModelingOperation::Thread(step));
        let built = pd.build_with(&file);
        let threads = cut_threads(&built);
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].step, Uuid::from_u128(THREAD));
        for face in built.shape.faces() {
            let flat = face.surface().as_plane().is_some();
            assert_eq!(threads[0].holds(&Shape::from_face(&face)), !flat);
        }
    }
}

#[test]
fn a_cut_across_a_thread_leaves_a_thread_on_each_piece() {
    let mut pd = rod(5.0, 20.0);
    let whole = ThreadStep {
        length: ThreadLength::WholeFace,
        ..M10.step()
    };
    threaded(&mut pd, whole);
    let slab = rect_sketch(ground(), 40, (-10.0, 9.0), (10.0, 11.0));
    let slab = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        ..slab
    };
    add(&mut pd, 140, ModelingOperation::Sketch(slab));
    let cut = Extrude {
        sketch_id: Uuid::from_u128(140),
        extent: ExtrudeExtent::Symmetric { depth: 20.0 },
        picked_mode: Some(ExtrudeMode::Subtract),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    add(&mut pd, 240, ModelingOperation::Extrude(cut));
    let built = pd.build();
    assert_eq!(built.bodies.len(), 2);
    let threads = cut_threads(&built);
    assert_eq!(threads.len(), 2);
    for face in built.shape.faces() {
        let sub = Shape::from_face(&face);
        let own = threads.iter().filter(|thread| thread.holds(&sub)).count();
        let flat = face.surface().as_plane().is_some();
        assert_eq!(own, usize::from(!flat), "{:?}", built.names.name_of(&sub));
    }
}

#[test]
fn two_threads_on_one_wall_stay_two() {
    let mut pd = rod(5.0, 20.0);
    let wall = walls(&pd.build(), true);
    let mut ids = [THREAD, THREAD + 1000];
    for (id, flipped) in ids.into_iter().zip([false, true]) {
        let step = ThreadStep {
            faces: wall.clone(),
            length: ThreadLength::Distance { length: 10.0 },
            flipped,
            ..M10.step()
        };
        add(&mut pd, id, ModelingOperation::Thread(step));
    }
    let built = pd.build();
    sound(&built);
    let mut steps: Vec<u128> = (cut_threads(&built).iter())
        .map(|thread| thread.step.as_u128())
        .collect();
    steps.sort_unstable();
    ids.sort_unstable();
    assert_eq!(steps, ids);
}

#[test]
fn a_rib_on_the_wall_is_never_cut_loose() {
    let ribbed = |long: f64| {
        let mut pd = rod(5.0, 15.0);
        let rib = rect_sketch(ground(), 40, (4.5, -1.0), (9.0, 1.0));
        extrude(&mut pd, 220, rib, long, ExtrudeMode::Add);
        pd
    };
    for long in [15.0, 6.0] {
        let before = ribbed(long).build().shape.volume();
        for play in [0.15, 0.0] {
            let built = threaded(&mut ribbed(long), Case { play, ..M10 }.step());
            assert_eq!(errors(&built), [WalkError::Thread(ThreadError::Blocked)]);
            assert!((built.shape.volume() - before).abs() < 1e-9);
        }
    }
    let above = ThreadStep {
        length: ThreadLength::Distance { length: 8.0 },
        ..M10.step()
    };
    sound(&threaded(&mut ribbed(6.0), above));
    // A key that sticks into a hole stands in the way as well.
    let mut keyed = hole_plate(4.25, 8.0);
    let key = rect_sketch(ground(), 40, (3.0, -1.0), (6.0, 1.0));
    extrude(&mut keyed, 240, key, 8.0, ExtrudeMode::Add);
    let built = threaded(&mut keyed, M10.step());
    assert_eq!(errors(&built), [WalkError::Thread(ThreadError::Blocked)]);
}

#[test]
fn a_screw_and_its_nut_in_one_step_are_cut_each_on_its_own() {
    let mut pd = hole_plate(4.25, 8.0);
    let screw = circles(ground(), &[5.0]);
    extrude(&mut pd, 260, screw, 20.0, ExtrudeMode::NewBody);
    let before = pd.build();
    let faces = [false, true].map(|boss| walls(&before, boss)[0].clone());
    let step = ThreadStep {
        faces: faces.to_vec(),
        ..M10.step()
    };
    let both = threaded(&mut pd, step);
    sound(&both);
    let alone = [
        threaded(&mut hole_plate(4.25, 8.0), M10.step()),
        threaded(&mut rod(5.0, 20.0), M10.step()),
    ];
    assert_eq!(both.bodies.len(), 2);
    for (body, alone) in both.bodies.iter().zip(alone) {
        assert!((body.shape.volume() - alone.shape.volume()).abs() < 1e-6);
    }
}

#[test]
fn a_groove_never_cuts_through_what_lies_behind_the_wall() {
    // The groove of the screw goes down to 3.93 mm.
    let bored = |sketch: Sketch| {
        let mut pd = rod(5.0, 15.0);
        extrude(&mut pd, 220, sketch, 15.0, ExtrudeMode::Subtract);
        let wall = walls(&pd.build(), true)[0].clone();
        let faces = vec![wall];
        threaded(
            &mut pd,
            ThreadStep {
                faces,
                ..M10.step()
            },
        )
    };
    let through = [WalkError::Thread(ThreadError::CutThrough)];
    for bore in [3.95, 4.3] {
        assert_eq!(errors(&bored(circles(ground(), &[bore]))), through);
    }
    sound(&bored(circles(ground(), &[3.85])));
    let square = |half: f64| rect_sketch(ground(), 40, (-half, -half), (half, half));
    assert_eq!(errors(&bored(square(2.9))), through);
    sound(&bored(square(2.7)));
    // The side of a plate 0.05 mm beside the groove of a nut, and one it breaks into.
    let near = |side: f64| {
        let mut pd = PersistentData::default();
        let plate = rect_sketch(ground(), 40, (-side, -9.0), (9.0, 9.0));
        extrude(&mut pd, 200, plate, 8.0, ExtrudeMode::Add);
        let hole = circles(ground(), &[4.25]);
        extrude(&mut pd, 220, hole, 8.0, ExtrudeMode::Subtract);
        threaded(&mut pd, M10.step())
    };
    sound(&near(5.2));
    assert_eq!(errors(&near(5.1)), through);
}

/// A circle of `radius` whose middle lies `off` from the axis, away from every seam.
fn beside(off: f64, radius: f64) -> Sketch {
    let (sin, cos) = 120f64.to_radians().sin_cos();
    let mut circle = circles(ground(), &[radius]);
    circle.points[0].1.pos = Point2D::new(off * cos, off * sin);
    circle
}

/// A triangle around the axis whose corners lie `radius` from it.
fn triangle(radius: f64) -> Sketch {
    let id = |i: u32| Uuid::from_u128(30 + u128::from(i));
    let point = |i: u32| {
        let (sin, cos) = (f64::from(i) * 120.0 + 10.0).to_radians().sin_cos();
        let pos = Point2D::new(radius * cos, radius * sin);
        (id(i), SketchPoint { pos, fixed: false })
    };
    let line = |i: u32| {
        let (start, end) = (id(i), id((i + 1) % 3));
        (id(i + 10), SketchEntity::Line { start, end })
    };
    Sketch {
        points: (0..3).map(point).collect(),
        entities: (0..3).map(line).collect(),
        ..circles(ground(), &[])
    }
}

#[test]
fn a_groove_never_opens_into_a_hole_beside_it_or_a_sharp_corner() {
    let through = [WalkError::Thread(ThreadError::CutThrough)];
    let rod_with = |bore: Sketch| {
        let mut pd = rod(5.0, 15.0);
        let wall = walls(&pd.build(), true)[0].clone();
        extrude(&mut pd, 220, bore, 15.0, ExtrudeMode::Subtract);
        let step = ThreadStep {
            faces: vec![wall],
            ..M10.step()
        };
        threaded(&mut pd, step)
    };
    // The groove of the screw goes down to 3.93 mm, that of the nut out to 5.15 mm.
    assert_eq!(errors(&rod_with(beside(3.5, 1.0))), through);
    sound(&rod_with(beside(2.8, 1.0)));
    assert_eq!(errors(&rod_with(triangle(4.3))), through);
    sound(&rod_with(triangle(3.8)));
    let nut_beside = |off: f64| {
        let mut pd = hole_plate(4.25, 8.5);
        let wall = walls(&pd.build(), false)[0].clone();
        extrude(&mut pd, 240, beside(off, 1.5), 8.5, ExtrudeMode::Subtract);
        let step = ThreadStep {
            faces: vec![wall],
            ..M10.step()
        };
        threaded(&mut pd, step)
    };
    assert_eq!(errors(&nut_beside(6.1)), through);
    sound(&nut_beside(6.8));
}

#[test]
fn a_groove_may_run_into_what_crosses_the_wall() {
    let cut = |sketch: Sketch, depth: f64| {
        let mut pd = rod(5.0, 15.0);
        extrude(&mut pd, 220, sketch, depth, ExtrudeMode::Subtract);
        let before = pd.build();
        let whole = std::f64::consts::PI * 25.0 * 15.0;
        assert!(
            before.shape.volume() < 0.97 * whole,
            "the cut misses the rod"
        );
        let of_rod = |wall: &&TopoRef| wall.name.step == Uuid::from_u128(200);
        let wall = walls(&before, true).iter().find(of_rod).cloned();
        let step = ThreadStep {
            faces: vec![wall.expect("the side of the rod")],
            ..M10.step()
        };
        sound(&threaded(&mut pd, step));
    };
    // Holes across the rod, the wider one leaving little of it.
    for radius in [1.5, 3.2] {
        let side = SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::XZ)),
            distance: -10.0,
        };
        let mut across = circles(side, &[radius]);
        across.points[0].1.pos.y = 7.5;
        cut(across, 20.0);
    }
    let keyway = rect_sketch(ground(), 40, (3.0, -1.0), (6.0, 1.0));
    cut(keyway, 15.0);
}

#[test]
fn a_countersunk_hole_runs_out_through_its_cone() {
    let mut pd = hole_plate(4.25, 10.0);
    let before = pd.build();
    let rim = before.shape.edges().find(|edge| {
        let top = edge.circle_axis().is_some_and(|a| a.location().z() > 9.9);
        top && edge.circle_radius().is_some_and(|r| r < 5.0)
    });
    let rim = Shape::from_edge(&rim.expect("the rim of the hole"));
    let rim = before.names.reference(&rim, &before.shape);
    add(
        &mut pd,
        300,
        ModelingOperation::Chamfer(Chamfer {
            target: ChamferTarget::Edges(vec![rim.expect("the rim has a name")]),
            distance: 1.6,
            uneven: None,
        }),
    );
    let sunk = pd.build();
    let built = threaded(&mut pd, M10.step());
    sound(&built);
    let cones = |built: &BuiltModel| {
        let faces = built.shape.faces();
        faces
            .filter(|f| matches!(f.surface_type(), Some(SurfaceType::Cone { .. })))
            .count()
    };
    // Only the free end gets a cone of its own.
    assert!(cones(&built) > cones(&sunk));
    assert!(!face_names(&built).iter().any(|name| matches!(
        name.tag,
        NameTag::Thread {
            face: ThreadFace::LeadIn {
                side: CapSide::Start
            },
            ..
        }
    )));
    // The groove opens into the cone, which keeps its rim.
    let rim = |built: &BuiltModel, radius: f64| {
        let around: Vec<_> = (0..24)
            .map(|i| {
                let (sin, cos) = (f64::from(i) * 15f64.to_radians()).sin_cos();
                [radius * cos, radius * sin, 9.7]
            })
            .collect();
        material(built, &around)
    };
    assert_eq!(rim(&built, 5.6), rim(&sunk, 5.6));
}

#[test]
fn half_a_rod_takes_no_thread() {
    let mut pd = rod(5.0, 15.0);
    let side = rect_sketch(ground(), 40, (0.0, -6.0), (6.0, 6.0));
    extrude(&mut pd, 220, side, 15.0, ExtrudeMode::Subtract);
    assert_eq!(
        errors(&threaded(&mut pd, M10.step())),
        [WalkError::Thread(ThreadError::PartOfTurn)]
    );
}

#[test]
fn a_stud_takes_a_thread_at_each_end() {
    let mut pd = rod(5.0, 40.0);
    let wall = walls(&pd.build(), true)[0].clone();
    let end = ThreadStep {
        faces: vec![wall],
        length: ThreadLength::Distance { length: 12.0 },
        ..M10.step()
    };
    let one = threaded(&mut pd, end.clone());
    sound(&one);
    // The first thread leaves one free end, where the second starts without a Flip.
    add(&mut pd, 950, ModelingOperation::Thread(end));
    let both = pd.build();
    sound(&both);
    assert_eq!([&one, &both].map(|built| cut_threads(built).len()), [1, 2]);
    let whole = std::f64::consts::PI * 25.0 * 40.0;
    let removed = whole - one.shape.volume();
    assert!((whole - both.shape.volume() - 2.0 * removed).abs() < 1e-2 * removed);
    assert_eq!(material(&both, &[[4.99, 0.0, 20.0]]), [true]);
}

/// The one case of the full sweep the kernel built wrong while the turned ring closed where the groove starts.
#[test]
fn a_large_left_handed_screw_on_a_head_builds() {
    let m36 = Case {
        diameter: 36.0,
        pitch: 4.0,
        left_handed: true,
        ..M10
    };
    sound(&threaded(&mut headed_rod(18.0, 40.0), m36.step()));
}

#[test]
fn a_wall_far_from_its_thread_says_how_much_goes() {
    let notes = |pd: &mut PersistentData| -> Vec<String> {
        let step = ThreadStep {
            size: Some(ThreadSize::metric("M10")),
            ..M10.step()
        };
        let built = threaded(pd, step);
        sound(&built);
        built.notes.into_iter().map(|n| n.message).collect()
    };
    assert_eq!(notes(&mut rod(5.4, 12.0)), [""; 0]);
    assert_eq!(
        notes(&mut rod(8.0, 12.0)),
        ["This face is 16 mm wide, so 6.3 mm is turned off for M10."]
    );
    assert_eq!(
        notes(&mut hole_plate(2.0, 8.0)),
        ["This hole is 4 mm wide, so it is widened by 4.68 mm for M10."]
    );
}

#[test]
fn the_edges_of_a_thread_and_of_its_copy_take_no_fillet() {
    let mut pd = hole_plate(4.25, 8.0);
    sound(&threaded(&mut pd, M10.step()));
    let sources = [200, 220, THREAD].map(Uuid::from_u128).to_vec();
    let row = Pattern::Linear {
        source: PatternSource::Features(sources),
        direction: Axis::world(WorldAxis::X),
        count: 2,
        spacing: 30.0,
        second: None,
    };
    add(&mut pd, 940, ModelingOperation::Pattern(row));
    let built = pd.build();
    sound(&built);
    for copied in [false, true] {
        let in_groove = |face: &Face| {
            let name = built.names.name_of(&Shape::from_face(face));
            name.is_some_and(|name| {
                let copy = matches!(name.tag, NameTag::PatternInstance { .. });
                copy == copied && name.thread_face().is_some_and(ThreadFace::in_groove)
            })
        };
        let groove = built.shape.faces().find(in_groove).expect("a groove");
        let edge = Shape::from_edge(&groove.edges().next().expect("a face has edges"));
        let edge = built.names.reference(&edge, &built.shape);
        let mut pd = pd.clone();
        add(
            &mut pd,
            950,
            ModelingOperation::Fillet(Fillet {
                target: FilletTarget::Edges(vec![edge.expect("the edge has a name")]),
                more_sets: vec![],
                end: None,
                radius: 0.1,
            }),
        );
        assert_eq!(
            errors(&pd.build()),
            [WalkError::Fillet(FilletError::OnThread)]
        );
    }
}

#[test]
fn a_hole_as_wide_as_a_screw_says_what_that_screw_needs() {
    let hint = |diameter, boss, size: Option<&str>| {
        let wall = RoundWall {
            diameter,
            length: 12.0,
            boss,
            marked: None,
        };
        let mut step = ThreadStep::default();
        step.fit_wall(&wall, ByHand::default());
        if let Some(size) = size {
            step.pick_size(Some(ThreadSize::metric(size)));
        }
        step.wide_hole_hint(&wall, Units::default())
            .unwrap_or_default()
    };
    let m12 = "A 10 mm hole fits M12. M10 needs 8.5 mm.";
    assert_eq!(hint(10.0, false, None), m12);
    assert_eq!(
        hint(8.0, false, None),
        "An 8 mm hole fits no size in the list. M8 needs 6.8 mm."
    );
    // It goes once another size is chosen, and a rod or a tap drill needs none.
    assert_eq!(hint(10.0, false, Some("M8")), "");
    assert_eq!(hint(10.0, true, None), "");
    assert_eq!(hint(8.5, false, None), "");
}

#[test]
fn a_new_thread_fits_the_wall_it_is_put_on() {
    let fitted = |wall: RoundWall| {
        let mut step = ThreadStep::default();
        step.fit_wall(&wall, ByHand::default());
        let size = step.size.map(|size| size.designation);
        (
            size.unwrap_or_default(),
            step.diameter,
            step.pitch,
            step.length,
        )
    };
    let wall = |diameter, length, boss| RoundWall {
        diameter,
        length,
        boss,
        marked: None,
    };
    let whole = ThreadLength::WholeFace;
    let m10 = |length| ("M10".to_string(), 10.0, 1.5, length);
    assert_eq!(fitted(wall(10.0, 15.0, true)), m10(whole));
    assert_eq!(fitted(wall(8.5, 15.0, false)), m10(whole));
    assert_eq!(
        fitted(wall(10.0, 50.0, true)),
        m10(ThreadLength::Distance { length: 20.0 })
    );
    let custom = |diameter, pitch| (String::new(), diameter, pitch, whole);
    assert_eq!(fitted(wall(34.6, 15.0, true)), custom(34.6, 4.0));
    assert_eq!(fitted(wall(9.4, 10.0, true)), custom(9.4, 1.5));
    let marked = RoundWall {
        marked: Some([8.0, 1.25]),
        ..wall(7.2, 10.0, false)
    };
    assert_eq!(fitted(marked), ("M8".to_string(), 8.0, 1.25, whole));
}

#[test]
fn a_size_replaces_the_expression_of_the_pitch() {
    let mut pd = rod(5.0, 15.0);
    sound(&threaded(&mut pd, M10.step()));
    let step_id = Uuid::from_u128(THREAD);
    change(&mut pd, ThreadChange::SetSize(None));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "p", "2 mm",
    )));
    pd.apply(ModelingTransaction::SetExpression {
        step_id,
        input: Input::Number(Number::Pitch),
        expression: Some(Expression::new("p", Units::default())),
        settled: None,
    });
    assert_eq!(pd.steps().last().expect("the thread").expressions.len(), 1);
    change(
        &mut pd,
        ThreadChange::SetSize(Some(ThreadSize::metric("M10"))),
    );
    assert!(pd
        .steps()
        .last()
        .expect("the thread")
        .expressions
        .is_empty());
}

const LID: Lid = Lid {
    neck: 45.0,
    pitch: 4.0,
    play: 0.2,
    left_handed: false,
};

#[test]
fn a_neck_gets_the_ridge_of_a_jar_lid() {
    let mut pd = rod(22.5, 14.0);
    let plain = pd.build().shape.volume();
    let built = threaded(&mut pd, LID.step(2.0));
    sound(&built);
    assert_eq!(built.shape.solids().len(), 1);
    assert!(built.shape.volume() > plain);
    // One whole turn, away from both ends.
    let half = |above: f64| ridge(&built, 22.5 + above, [8.0, 12.0], 4.0) * 2.0;
    let foot = 0.4 * 4.0 - 0.2;
    assert!((half(0.05) - (foot - 0.05)).abs() < 0.02, "{}", half(0.05));
    assert!((half(0.6) - (foot - 0.6)).abs() < 0.02, "{}", half(0.6));
    // The tip has rounded corners and stands 0.3 pitches high, less the play.
    assert!(half(0.99) < 0.35, "{}", half(0.99));
    assert!(half(1.01).abs() < f64::EPSILON);
}

#[test]
fn a_ridge_keeps_its_wall_and_rises_from_it_at_both_ends() {
    let built = threaded(&mut rod(22.5, 20.0), LID.step(2.0));
    sound(&built);
    let around = |radius: f64, z: f64| {
        let points: Vec<_> = (0..90)
            .map(|k| {
                let (sin, cos) = (f64::from(k) * 4.0).to_radians().sin_cos();
                [radius * cos, radius * sin, z]
            })
            .collect();
        material(&built, &points).iter().filter(|m| **m).count()
    };
    // The thread runs from the top at 20 down to 12, and starts 0.4 from each end.
    assert_eq!(around(22.5 - 1e-3, 5.0), 90, "the wall stays as wide");
    assert_eq!(around(22.5 + 0.02, 19.7), 0);
    assert_eq!(around(22.5 + 0.02, 12.3), 0);
    assert!(around(22.5 + 0.02, 19.5) > 0);
    assert!(around(22.5 + 0.02, 12.5) > 0);
    // At 45 degrees the ridge reaches 0.8 up only 1.2 from the end.
    assert_eq!(around(22.5 + 0.8, 18.9), 0);
    assert!(around(22.5 + 0.8, 18.7) > 0);
    assert_eq!(around(22.5 + 0.8, 13.1), 0);
    assert!(around(22.5 + 0.8, 13.3) > 0);
}

#[test]
fn a_lid_turns_onto_its_neck_with_the_play_asked_for() {
    closed_together(LID, 300).expect("they fit");
    let left_handed = Lid {
        left_handed: true,
        ..LID
    };
    closed_together(left_handed, 300).expect("they fit");
}

#[test]
fn a_left_handed_lid_fits_without_play() {
    let lid = Lid {
        neck: 28.0,
        pitch: 3.0,
        play: 0.0,
        left_handed: true,
    };
    closed_together(lid, 300).expect("they fit");
}

/// Every pitch the dialog starts with, on the necks around it, with every play a lid holds with.
/// `cargo make geometry-sweeps` runs it.
#[test]
fn every_lid_turns_onto_its_neck_with_every_play() {
    let mut cases = Vec::new();
    for (neck, pitch) in [
        (20.0, 3.0),
        (30.0, 3.0),
        (38.0, 4.0),
        (60.0, 4.0),
        (70.0, 5.0),
        (110.0, 5.0),
    ] {
        for (play, left_handed) in [(0.0, false), (0.1, true), (0.2, false), (0.3, false)] {
            cases.push(Lid {
                neck,
                pitch,
                play,
                left_handed,
            });
        }
    }
    let wrong = in_parallel(&cases, |lid| {
        closed_together(*lid, 600).map_err(|e| format!("{lid:?}: {e}"))
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_neck_and_its_lid_in_one_step_stay_apart() {
    let mut pd = hole_plate(21.2, 14.0);
    extrude(
        &mut pd,
        260,
        circles(ground(), &[20.0]),
        20.0,
        ExtrudeMode::NewBody,
    );
    let before = pd.build();
    let faces = [false, true]
        .map(|boss| walls(&before, boss)[0].clone())
        .to_vec();
    let built = threaded(
        &mut pd,
        ThreadStep {
            faces,
            ..LID.step(2.0)
        },
    );
    sound(&built);
    assert_eq!(built.bodies.len(), 2);
    let alone = [
        threaded(&mut hole_plate(21.2, 14.0), LID.step(2.0)),
        threaded(&mut rod(20.0, 20.0), LID.step(2.0)),
    ];
    for (body, alone) in built.bodies.iter().zip(alone) {
        assert!((body.shape.volume() - alone.shape.volume()).abs() < 1e-6);
    }
}

#[test]
fn a_jar_lid_says_why_it_cannot_be_built() {
    let error = |pd: &mut PersistentData, step: ThreadStep| {
        let before = pd.build().shape.volume();
        let built = threaded(pd, step);
        assert!(
            (built.shape.volume() - before).abs() < 1e-6,
            "the part stays"
        );
        match errors(&built).as_slice() {
            [WalkError::Thread(error)] => *error,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        error(&mut rod(22.5, 14.0), LID.step(0.9)),
        ThreadError::TooShort
    );
    assert_eq!(
        error(&mut rod(3.9, 14.0), LID.step(2.0)),
        ThreadError::TooCoarse
    );
    let loose = Lid {
        pitch: 3.0,
        play: 0.8,
        ..LID
    };
    assert_eq!(
        error(&mut rod(22.5, 14.0), loose.step(2.0)),
        ThreadError::NoRidge
    );
    // A flat takes the wall from under the ridge.
    let mut flat = rod(22.5, 14.0);
    let side = rect_sketch(ground(), 1, (21.5, -20.0), (30.0, 20.0));
    extrude(&mut flat, 220, side, 14.0, ExtrudeMode::Subtract);
    assert_eq!(error(&mut flat, LID.step(2.0)), ThreadError::NoWall);
    // So does a hole across the neck.
    let mut crossed = rod(22.5, 14.0);
    let axis = SketchPlane::World(Plane::XZ);
    let hole = Sketch {
        points: vec![(
            Uuid::from_u128(1),
            SketchPoint {
                pos: Point2D::new(0.0, 10.0),
                fixed: false,
            },
        )],
        ..circles(axis, &[1.5])
    };
    extrude(&mut crossed, 220, hole, 40.0, ExtrudeMode::Subtract);
    let side = walls(&crossed.build(), true);
    let wide = ThreadStep {
        faces: side,
        ..LID.step(2.0)
    };
    assert_eq!(error(&mut crossed, wide), ThreadError::NoWall);
    // So does a tube thinner than the ridge reaches below its wall.
    let mut hollow = rod(22.5, 14.0);
    extrude(
        &mut hollow,
        220,
        circles(ground(), &[22.4]),
        14.0,
        ExtrudeMode::Subtract,
    );
    let outside = walls(&hollow.build(), true);
    let thin = ThreadStep {
        faces: outside,
        ..LID.step(2.0)
    };
    assert_eq!(error(&mut hollow, thin), ThreadError::NoWall);
}

#[test]
fn a_change_keeps_the_names_of_a_ridge() {
    let mut pd = rod(22.5, 30.0);
    let wall = walls(&pd.build(), true)[0].clone();
    let before = face_names(&threaded(&mut pd, LID.step(2.0)));
    assert!(before.contains(&wall.name), "the wall keeps its name");
    let made = |names: &BTreeSet<TopoName>| -> BTreeSet<TopoName> {
        let made = names.iter().filter(|name| name.thread_face().is_some());
        made.cloned().collect()
    };
    let play = face_names(&change(&mut pd, ThreadChange::SetPlay(0.1)));
    assert_eq!(made(&before), made(&play));
    let longer = ThreadLength::Distance { length: 16.0 };
    let longer = face_names(&change(&mut pd, ThreadChange::SetLength(longer)));
    let gone: Vec<_> = made(&before).difference(&made(&longer)).cloned().collect();
    assert_eq!(gone, []);
}

#[test]
fn the_edges_of_a_ridge_take_no_fillet() {
    let mut pd = rod(22.5, 14.0);
    let built = threaded(&mut pd, LID.step(2.0));
    let ridge = built
        .shape
        .faces()
        .filter(|face| {
            let name = built.names.name_of(&Shape::from_face(face));
            name.is_some_and(|name| name.step == Uuid::from_u128(THREAD))
        })
        .collect::<Vec<_>>();
    assert!(ridge.len() > 10);
    for face in [ridge.first(), ridge.last()].into_iter().flatten() {
        let edge = face.edges().next().expect("an edge");
        let edge = built
            .names
            .reference(&Shape::from_edge(&edge), &built.shape)
            .expect("a name");
        let mut pd = pd.clone();
        let fillet = Fillet {
            radius: 0.1,
            target: FilletTarget::Edges(vec![edge]),
            more_sets: vec![],
            end: None,
        };
        add(&mut pd, 950, ModelingOperation::Fillet(fillet));
        assert_eq!(
            errors(&pd.build()),
            [WalkError::Fillet(FilletError::OnThread)]
        );
    }
}

#[test]
fn a_wide_wall_starts_with_a_jar_lid() {
    let fitted = |diameter: f64, length: f64, boss: bool, by_hand: ByHand| {
        let mut step = ThreadStep::default();
        let wall = RoundWall {
            diameter,
            length,
            boss,
            marked: None,
        };
        step.fit_wall(&wall, by_hand);
        (step.label(), step.length)
    };
    let two = |pitch: f64| ThreadLength::Distance {
        length: 2.0 * pitch,
    };
    let none = ByHand::default();
    let label = |pitch: f64| format!("Jar lid, {pitch} mm pitch");
    assert_eq!(fitted(45.0, 15.0, true, none), (label(4.0), two(4.0)));
    let deep = ThreadLength::Distance { length: 13.0 };
    assert_eq!(fitted(47.4, 15.0, false, none), (label(4.0), deep));
    assert_eq!(fitted(80.0, 15.0, true, none), (label(5.0), two(5.0)));
    assert_eq!(
        fitted(80.0, 9.0, true, none),
        (label(5.0), ThreadLength::WholeFace)
    );
    // A size chosen by hand is one of a screw.
    let sized = ByHand { size: true, ..none };
    assert_eq!(fitted(45.0, 15.0, true, sized).0, "10 x 1.5");
    assert_eq!(fitted(36.2, 15.0, true, none).0, "M36 x 4");
    assert_eq!(fitted(36.0, 15.0, false, none).0, "40 x 4");
}

#[test]
fn a_lid_takes_the_pitch_of_the_neck_it_goes_on() {
    let fitted = |diameter: f64, boss: bool| {
        let wall = RoundWall {
            diameter,
            length: 12.0,
            boss,
            marked: None,
        };
        let mut step = ThreadStep {
            kind: ThreadKind::JarLid,
            ..ThreadStep::default()
        };
        let by_hand = ByHand {
            kind: true,
            ..ByHand::default()
        };
        step.fit_wall(&wall, by_hand);
        step.pitch
    };
    for tenths in 200..=1200 {
        let neck = f64::from(tenths) / 10.0;
        let pitch = fitted(neck, true);
        let hole = 0.6_f64.mul_add(pitch, neck);
        assert!(
            (fitted(hole, false) - pitch).abs() < f64::EPSILON,
            "a neck of {neck} mm has a pitch of {pitch} mm, its {hole} mm hole {}",
            fitted(hole, false)
        );
    }
}

#[test]
fn a_deep_lid_reaches_the_thread_of_its_neck_when_closed() {
    let pitch = LID.pitch;
    let fitted = |depth: f64| {
        let mut step = LID.step(2.0);
        let wall = RoundWall {
            diameter: 0.6_f64.mul_add(pitch, LID.neck),
            length: depth,
            boss: false,
            marked: None,
        };
        step.fit_wall(&wall, ByHand::default());
        step
    };
    for (pitches, turns) in [(2.25, 2.0), (3.0, 2.5), (5.0, 4.5)] {
        let length = ThreadLength::Distance {
            length: turns * pitch,
        };
        assert_eq!(fitted(pitches * pitch).length, length, "{pitches}");
    }
    let depth = 5.0 * pitch;
    // Two turns at the opening of so deep a lid have passed the thread of the neck.
    let threads = [(fitted(depth), 1.0), (LID.step(2.0), 0.0)];
    let wrong = in_parallel(&threads, |(thread, expected)| {
        let held = turns_held(LID, thread, depth);
        if held.is_some_and(|held| (held - expected).abs() < 1e-9) {
            Ok(())
        } else {
            Err(format!("{held:?} turns hold instead of {expected}"))
        }
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn the_last_line_names_the_other_half() {
    let other = |kind: ThreadKind, diameter: f64, boss: bool| {
        let wall = RoundWall {
            diameter,
            length: 12.0,
            boss,
            marked: None,
        };
        let mut step = ThreadStep {
            kind,
            ..ThreadStep::default()
        };
        let by_hand = ByHand {
            kind: true,
            ..ByHand::default()
        };
        step.fit_wall(&wall, by_hand);
        step.other_half(&wall, Units::default())
    };
    let (screw, lid) = (ThreadKind::Screw, ThreadKind::JarLid);
    assert_eq!(
        other(screw, 10.0, true),
        "The other half: an 8.5 mm hole with an inside thread, M10."
    );
    assert_eq!(
        other(screw, 8.5, false),
        "The other half: a 10 mm rod with an outside thread, M10."
    );
    assert_eq!(
        other(screw, 9.4, true),
        "The other half: a 7.9 mm hole with an inside thread, 9.4 x 1.5."
    );
    assert_eq!(
        other(lid, 45.0, true),
        "The other half: a 47.4 mm hole in the lid with the same pitch and play."
    );
    assert_eq!(
        other(lid, 47.4, false),
        "The other half: a 45 mm neck with the same pitch and play."
    );
}

#[test]
fn the_last_line_says_left_hand_and_follows_the_units() {
    let neck = |diameter| RoundWall {
        diameter,
        length: 12.0,
        boss: true,
        marked: None,
    };
    let inches = Units {
        length: LengthUnit::Inch,
        ..Units::default()
    };
    let left = |mut step: ThreadStep, wall: &RoundWall| {
        step.fit_wall(wall, ByHand::default());
        step.left_handed = true;
        step
    };
    let lid = left(ThreadStep::default(), &neck(45.0));
    assert_eq!(
        lid.other_half(&neck(45.0), Units::default()),
        "The other half: a 47.4 mm hole in the lid with the same pitch and play, left hand."
    );
    assert_eq!(
        lid.other_half(&neck(45.0), inches),
        "The other half: a 1.866 in hole in the lid with the same pitch and play, left hand."
    );
    let screw = left(ThreadStep::default(), &neck(10.0));
    assert_eq!(
        screw.other_half(&neck(10.0), Units::default()),
        "The other half: an 8.5 mm hole with an inside thread, M10, left hand."
    );
    assert_eq!(
        screw.other_half(&neck(10.0), inches),
        "The other half: a 0.335 in hole with an inside thread, M10, left hand."
    );
    let wide = RoundWall {
        boss: false,
        ..neck(10.0)
    };
    let mut nut = ThreadStep::default();
    nut.fit_wall(&wide, ByHand::default());
    assert_eq!(
        nut.wide_hole_hint(&wide, inches).as_deref(),
        Some("A 0.394 in hole fits M12. M10 needs 0.335 in.")
    );
}

/// A rod with a jar lid's thread on its round side, hollowed from its top with walls of `wall`.
fn hollowed_after_its_thread(wall: f64) -> BuiltModel {
    const SHELL: u128 = THREAD + 1;
    let mut pd = rod(24.0, 20.0);
    let thread = ThreadStep {
        kind: ThreadKind::JarLid,
        pitch: 4.0,
        length: ThreadLength::Distance { length: 8.0 },
        play: ThreadKind::JarLid.usual_play(),
        ..ThreadStep::default()
    };
    let built = threaded(&mut pd, thread);
    sound(&built);
    let top = built.shape.faces().find(|face| {
        let up = face.centroid().is_some_and(|c| (c.z() - 20.0).abs() < 1e-6);
        up && face.surface().as_plane().is_some()
    });
    let top = Shape::from_face(&top.expect("the rod has a top"));
    let shell = Shell {
        thickness: -wall,
        faces: vec![built.names.reference(&top, &built.shape).unwrap()],
    };
    add(&mut pd, SHELL, ModelingOperation::Shell(shell));
    pd.build()
}

#[test]
fn a_shell_after_a_thread_says_what_helps() {
    let built = hollowed_after_its_thread(2.0);
    let [error] = &errors(&built)[..] else {
        panic!("{:?}", built.errors)
    };
    assert_eq!(
        error.to_string(),
        "The shell can't hollow this threaded body. Put the Thread after the Shell."
    );
}
