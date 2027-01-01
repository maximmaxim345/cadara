//! Body picks after a curve of the body's profile was deleted and drawn again, or the region picked again.

use modeling_module::body::{Body, BodyId, PartId, PieceMark};
use modeling_module::operation::combine::{Combine, CombineMode};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::scale::{Scale, ScaleCenter};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::split::{Split, SplitTool};
use modeling_module::operation::sweep::Sweep;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, ModelingTransaction, PersistentData, RenameBody,
};
use modeling_module::placement::Placement;
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::session_data::SessionData;
use modeling_module::step_error::{
    CombineError, MoveError, PatternError, ScaleError, SplitError, StepWarning, WalkError,
};
use module::DataSection;
use std::f64::consts::TAU;
use uuid::Uuid;

mod common;
use common::{add, assert_names_in_messages_follow, rect_sketch};

const PROFILE: u128 = 1;
const PATH: u128 = 2;
const MAKER: u128 = 20;
const COPIES: u128 = 25;
const PICKING: u128 = 30;
const REDRAWN: u128 = 9000;

type Corners = ((f64, f64), (f64, f64));

/// Off the Z axis on XZ, so its full revolve is a ring.
const RING: Corners = ((5.0, 0.0), (10.0, 3.0));
/// With one line on the Z axis, which sweeps no face.
const SHAFT: Corners = ((0.0, 0.0), (10.0, 3.0));

#[derive(Debug, Clone, Copy, PartialEq)]
enum Made {
    Extruded,
    Revolved(f64),
    /// Along a circle, so without caps.
    SweptAround,
}

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn profile(plane: Plane, (min, max): Corners) -> Sketch {
    rect_sketch(SketchPlane::World(plane), 100, min, max)
}

/// `sketch` with the curves at `lines` deleted and drawn again where they were, so they come last.
fn redraw(sketch: &Sketch, lines: &[usize]) -> Sketch {
    let mut again = sketch.clone();
    again.entities.clear();
    let (mut redrawn, mut kept) = (vec![], vec![]);
    for (line, (entity, curve)) in sketch.entities.iter().cloned().enumerate() {
        if lines.contains(&line) {
            redrawn.push((id(REDRAWN + line as u128), curve));
        } else {
            kept.push((entity, curve));
        }
    }
    again.entities.extend(kept.into_iter().chain(redrawn));
    again
}

/// Every region of `sketch`, each as a click on it stores it.
fn picks(sketch: &Sketch) -> Vec<RegionRef> {
    build_profile(id(PROFILE), sketch)
        .regions
        .iter()
        .map(|region| RegionRef::new(region.key.clone(), region.probe))
        .collect()
}

/// The bodies `made` of the regions `picked` in `sketch`.
fn part(made: Made, sketch: Sketch, picked: Vec<RegionRef>) -> PersistentData {
    let mut pd = PersistentData::default();
    let regions = RegionSelection::Regions(picked);
    add(&mut pd, PROFILE, ModelingOperation::Sketch(sketch));
    let operation = match made {
        Made::Extruded => ModelingOperation::Extrude(Extrude {
            sketch_id: id(PROFILE),
            extent: ExtrudeExtent::Blind { depth: 4.0 },
            picked_mode: Some(ExtrudeMode::NewBody),
            regions,
            ..Extrude::default()
        }),
        Made::Revolved(angle) => ModelingOperation::Revolve(Revolve {
            sketch_id: id(PROFILE),
            axis: Some(Axis::world(WorldAxis::Z)),
            angle,
            mode: ExtrudeMode::NewBody,
            regions,
            extent: RevolveExtent::OneSide,
            owns_faces: false,
        }),
        Made::SweptAround => {
            let mut path = rect_sketch(SketchPlane::World(Plane::XY), 300, (0.0, 0.0), (1.0, 1.0));
            let center = SketchPoint {
                pos: Point2D::new(30.0, 0.0),
                fixed: false,
            };
            path.points = vec![(id(390), center)];
            path.entities = vec![(
                id(391),
                SketchEntity::Circle {
                    center: id(390),
                    radius: 22.5,
                },
            )];
            add(&mut pd, PATH, ModelingOperation::Sketch(path));
            ModelingOperation::Sweep(Sweep {
                profile_sketch: id(PROFILE),
                regions,
                path_sketch: id(PATH),
                path: vec![id(391)],
                chain: false,
                mode: ExtrudeMode::NewBody,
                ..Sweep::default()
            })
        }
    };
    add(&mut pd, MAKER, operation);
    pd
}

fn ring(sketch: Sketch, picked: Vec<RegionRef>) -> PersistentData {
    part(Made::Revolved(TAU), sketch, picked)
}

/// The line whose side face named the ring before, so drawing it again loses the ring's id.
const SEED: usize = 0;

/// The ring and its id before its seed line is drawn again, and the ring after that.
fn redrawn_ring() -> (BodyId, PersistentData) {
    let sketch = profile(Plane::XZ, RING);
    let before = ring(sketch.clone(), picks(&sketch));
    let old = only_body(&before.build());
    let after = ring(redraw(&sketch, &[SEED]), picks(&sketch));
    let now = only_body(&after.build());
    assert_ne!(old, now, "the ring has another id");
    (old, after)
}

fn only_body(built: &BuiltModel) -> BodyId {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let [body] = &built.bodies[..] else {
        panic!("one body, not {}", built.bodies.len());
    };
    body.id.clone()
}

fn mirrored(body: BodyId) -> ModelingOperation {
    ModelingOperation::Pattern(Pattern::Mirror {
        source: PatternSource::Bodies {
            bodies: vec![body],
            new_body: true,
        },
        plane: SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::XY)),
            distance: -8.0,
        },
    })
}

fn moved(body: BodyId) -> ModelingOperation {
    ModelingOperation::Move(MoveBody {
        body: Some(body),
        pivot: [0.0; 3],
        placement: Placement {
            translation: [0.0, 0.0, 50.0],
            rotation_deg: [0.0; 3],
        },
        align: None,
    })
}

/// Cuts `body` lengthwise.
fn split(body: BodyId) -> ModelingOperation {
    ModelingOperation::Split(Split {
        bodies: vec![body],
        tool: Some(SplitTool::World(Plane::YZ)),
    })
}

fn scaled(body: BodyId) -> ModelingOperation {
    ModelingOperation::Scale(Scale {
        bodies: vec![body],
        center: ScaleCenter::Origin,
        factor: 3.0,
    })
}

/// A step that picks a body, with the failure that asks for the body again.
type Picking = (fn(BodyId) -> ModelingOperation, WalkError);

/// The steps that take one body.
fn picking_steps() -> [Picking; 4] {
    [
        (moved, MoveError::MissingBody.into()),
        (mirrored, PatternError::MissingBody.into()),
        (split, SplitError::MissingBody.into()),
        (scaled, ScaleError::MissingBody.into()),
    ]
}

#[test]
fn a_body_is_found_again_whichever_line_of_its_profile_is_redrawn() {
    let cases = [
        (Made::Extruded, Plane::XY, RING),
        (Made::Revolved(1.0), Plane::XZ, RING),
        (Made::Revolved(TAU), Plane::XZ, RING),
        (Made::Revolved(TAU), Plane::XZ, SHAFT),
        (Made::SweptAround, Plane::XZ, RING),
    ];
    for (made, plane, corners) in cases {
        let sketch = profile(plane, corners);
        let old = only_body(&part(made, sketch.clone(), picks(&sketch)).build());
        for line in 0..4 {
            let again = redraw(&sketch, &[line]);
            let built = part(made, again.clone(), picks(&sketch)).build();
            let found = built.body(&old).map(|body| body.id.clone());
            assert_eq!(found, Some(only_body(&built)), "{made:?} line {line}");
            // The cap a full turn lacks names the outline the region had.
            if matches!(made, Made::Extruded | Made::Revolved(1.0)) {
                let picked = picks(&again);
                let built = part(made, again, picked).build();
                let found = built.body(&old).map(|body| body.id.clone());
                assert_eq!(found, Some(only_body(&built)), "{made:?} repicked, {line}");
            }
        }
    }
}

#[test]
fn a_copy_of_a_redrawn_ring_is_found_again() {
    let (old, mut after) = redrawn_ring();
    let sketch = profile(Plane::XZ, RING);
    let mut before = ring(sketch.clone(), picks(&sketch));
    add(&mut before, COPIES, mirrored(old.clone()));
    let copy = before.build().bodies[1].id.clone();
    assert_eq!(copy.step, id(COPIES));
    add(&mut after, COPIES, mirrored(old));
    let built = after.build();
    assert_ne!(built.bodies[1].id, copy);
    let found = built.body(&copy).expect("the copy is found again");
    assert_eq!(found.id, built.bodies[1].id);
}

/// Adds `operation`, which picks the ring by the id it had, and asserts it builds what picking
/// the ring now does, warns once per field and stops warning once that is accepted.
fn assert_repaired(mut pd: PersistentData, operation: ModelingOperation, missing: &[WalkError]) {
    let mut picked_now = pd.clone();
    let ring = pd.build();
    let mut now = operation.clone();
    now.replace_bodies(|id| ring.body(id).map(|body| body.id.clone()));
    assert_ne!(now, operation);
    add(&mut picked_now, PICKING, now);
    add(&mut pd, PICKING, operation);

    let built = pd.build();
    let expected = picked_now.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), expected.bodies.len());
    assert_eq!(built.shape.bounding_box(), expected.shape.bounding_box());
    assert!((built.shape.volume() - expected.shape.volume()).abs() < 1e-6);

    let warnings = |built: &BuiltModel| -> Vec<StepWarning> {
        let of_step = built.warnings.iter().filter(|w| w.step == id(PICKING));
        of_step.cloned().collect()
    };
    let warned = warnings(&built);
    let again: Vec<_> = warned.iter().filter_map(|w| w.pick_again.clone()).collect();
    assert_eq!(again, missing);
    for warning in warned {
        assert_eq!(
            warning.message,
            "A picked body was repaired from its profile, check it."
        );
        assert!(!warning.accept.is_empty(), "Looks right keeps the body");
        warning.accept.into_iter().for_each(|tx| pd.apply(tx));
    }
    assert_eq!(pd, picked_now);
    assert!(warnings(&pd.build()).is_empty());
}

#[test]
fn a_pattern_of_a_redrawn_ring_copies_it_with_a_warning() {
    let (old, pd) = redrawn_ring();
    let operation = ModelingOperation::Pattern(Pattern::Linear {
        source: PatternSource::Bodies {
            bodies: vec![old],
            new_body: false,
        },
        direction: Axis::world(WorldAxis::Z),
        count: 3,
        spacing: 10.0,
        second: None,
    });
    assert_repaired(pd, operation, &[PatternError::MissingBody.into()]);
}

#[test]
fn a_mirror_of_a_redrawn_ring_copies_it_with_a_warning() {
    let (old, pd) = redrawn_ring();
    assert_repaired(pd, mirrored(old), &[PatternError::MissingBody.into()]);
}

#[test]
fn a_move_of_a_redrawn_ring_moves_it_with_a_warning() {
    let (old, pd) = redrawn_ring();
    assert_repaired(pd, moved(old), &[MoveError::MissingBody.into()]);
}

#[test]
fn a_split_of_a_redrawn_ring_cuts_it_with_a_warning() {
    let (old, pd) = redrawn_ring();
    assert_repaired(pd, split(old), &[SplitError::MissingBody.into()]);
}

#[test]
fn a_scale_of_a_redrawn_ring_scales_it_with_a_warning() {
    let (old, pd) = redrawn_ring();
    assert_repaired(pd, scaled(old), &[ScaleError::MissingBody.into()]);
}

#[test]
fn a_combine_finds_a_redrawn_target_and_tool() {
    let (old, mut pd) = redrawn_ring();
    // A block through the ring's inner wall.
    let square = rect_sketch(SketchPlane::World(Plane::XY), 500, (4.5, 0.0), (5.5, 1.0));
    add(&mut pd, 50, ModelingOperation::Sketch(square));
    let block = Extrude {
        sketch_id: id(50),
        extent: ExtrudeExtent::Blind { depth: 1.0 },
        picked_mode: Some(ExtrudeMode::NewBody),
        ..Extrude::default()
    };
    add(&mut pd, 51, ModelingOperation::Extrude(block));
    let block = pd.build().bodies[1].id.clone();
    let combine = |target: &BodyId, tool: &BodyId| {
        ModelingOperation::Combine(Combine {
            target: Some(target.clone()),
            tools: vec![tool.clone()],
            mode: CombineMode::Join,
            keep_tools: false,
            gap: 0.0,
        })
    };
    let (target, tool) = (combine(&old, &block), combine(&block, &old));
    assert_repaired(pd.clone(), target, &[CombineError::MissingTarget.into()]);
    assert_repaired(pd, tool, &[CombineError::MissingTool.into()]);
}

#[test]
fn a_redrawn_ring_keeps_its_name_its_number_and_its_eye() {
    let (old, mut pd) = redrawn_ring();
    pd.apply(ModelingTransaction::RenameBody(RenameBody {
        id: old.clone(),
        new_name: "Ring".into(),
    }));
    let mut session = SessionData::default();
    session.hidden_parts.insert(PartId::Body(old));
    let built = pd.build_session(&session);
    let now = &built.bodies[0];
    assert_eq!(pd.body_name_in(&built, &now.id), Some("Ring"));
    assert_eq!(now.number, 1);
    assert_eq!(built.parts_of(&session.hidden_parts, &now.id).count(), 1);
    assert!(built.shape.solids().is_empty(), "the ring stays hidden");
}

/// The profiles of two equal rings, one above the other, in one sketch.
fn two_rings() -> Sketch {
    let mut both = profile(Plane::XZ, RING);
    let upper = rect_sketch(both.plane.clone(), 200, (5.0, 20.0), (10.0, 23.0));
    both.points.extend(upper.points);
    both.entities.extend(upper.entities);
    both
}

/// The body of `built` whose lowest point is at the height `z`.
fn body_at(built: &BuiltModel, z: f64) -> BodyId {
    built
        .bodies
        .iter()
        .find(|b| {
            b.shape
                .bounding_box()
                .is_some_and(|(min, _)| (min[2] - z).abs() < 1e-3)
        })
        .expect("a body starts there")
        .id
        .clone()
}

#[test]
fn of_two_equal_rings_each_pick_finds_its_own() {
    let sketch = two_rings();
    let built = ring(sketch.clone(), picks(&sketch)).build();
    let (lower, upper) = (body_at(&built, 0.0), body_at(&built, 20.0));
    // The seed line of each ring.
    let built = ring(redraw(&sketch, &[0, 4]), picks(&sketch)).build();
    assert_eq!(built.bodies.len(), 2);
    let found = |old: &BodyId| built.body(old).expect("the ring is found again").id.clone();
    assert_ne!(found(&lower), lower);
    assert_ne!(found(&upper), upper);
    assert_eq!(found(&lower), body_at(&built, 0.0));
    assert_eq!(found(&upper), body_at(&built, 20.0));
}

/// Cuts a slab one unit high at the height `z` out of every body of `pd`.
fn cut_slab(pd: &mut PersistentData, z: f64) {
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: z,
    };
    let slab = rect_sketch(plane, 600, (-50.0, -50.0), (50.0, 50.0));
    add(pd, 40, ModelingOperation::Sketch(slab));
    let cut = Extrude {
        sketch_id: id(40),
        extent: ExtrudeExtent::Blind { depth: 1.0 },
        picked_mode: Some(ExtrudeMode::Subtract),
        ..Extrude::default()
    };
    add(pd, 41, ModelingOperation::Extrude(cut));
}

#[test]
fn a_ring_a_cut_split_is_lost_when_its_naming_line_is_redrawn() {
    let sketch = profile(Plane::XZ, RING);
    let halves = |profile: Sketch| {
        let mut pd = ring(profile, picks(&sketch));
        cut_slab(&mut pd, 1.0);
        pd
    };
    let before = halves(sketch.clone()).build();
    assert_eq!(before.bodies.len(), 2);
    let ring = before.bodies.iter().find(|b| b.id.step == id(MAKER));
    let lower = ring.expect("a half keeps the id of the ring").id.clone();
    assert_eq!(lower, body_at(&before, 0.0));

    let mut after = halves(redraw(&sketch, &[SEED]));
    after.apply(ModelingTransaction::RenameBody(RenameBody {
        id: lower.clone(),
        new_name: "Lower".into(),
    }));
    let built = after.build();
    assert_eq!(built.bodies.len(), 2);
    let named = |b: &Body| after.body_name_in(&built, &b.id) == Some("Lower");
    assert!(!built.bodies.iter().any(named));
    assert_lost(after, &lower);
}

#[test]
fn a_ring_moved_before_a_cut_split_it_is_found_again() {
    let (old, mut pd) = redrawn_ring();
    add(&mut pd, PICKING, moved(old));
    cut_slab(&mut pd, 51.0);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    let warned = built.warnings.iter().filter(|w| w.step == id(PICKING));
    assert_eq!(warned.count(), 1);
}

#[test]
fn a_pattern_of_a_ring_picked_by_its_old_and_its_new_id_copies_it_once() {
    let (old, mut pd) = redrawn_ring();
    let now = only_body(&pd.build());
    let copying = |bodies: Vec<BodyId>| {
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Bodies {
                bodies,
                new_body: true,
            },
            direction: Axis::world(WorldAxis::Z),
            count: 2,
            spacing: 10.0,
            second: None,
        })
    };
    add(&mut pd, COPIES, copying(vec![old, now.clone()]));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    let warning = built.warnings.iter().find(|w| w.step == id(COPIES));
    let accept = warning.expect("the old id is repaired").accept.clone();
    assert!(!accept.is_empty(), "Looks right keeps the ring");
    accept.into_iter().for_each(|tx| pd.apply(tx));
    let stored = pd.steps().iter().find(|step| step.id == id(COPIES));
    let stored = stored.expect("the pattern is there");
    assert_eq!(stored.operation, copying(vec![now]));
}

#[test]
fn a_ring_is_found_again_with_lines_ending_on_its_profile() {
    let mut sketch = profile(Plane::XZ, RING);
    for (tee, x) in (0u128..).zip([6.0, 7.0, 8.0, 9.0]) {
        let at = 700 + 10 * tee;
        for (point, y) in [(at, 3.0), (at + 1, 6.0)] {
            let pos = Point2D::new(x, y);
            sketch
                .points
                .push((id(point), SketchPoint { pos, fixed: false }));
        }
        let (start, end) = (id(at), id(at + 1));
        sketch
            .entities
            .push((id(at + 2), SketchEntity::Line { start, end }));
    }
    let picked = picks(&sketch);
    assert_eq!(picked[0].boundary.len(), 8);
    let old = only_body(&ring(sketch.clone(), picked.clone()).build());
    let built = ring(redraw(&sketch, &[SEED]), picked).build();
    let now = only_body(&built);
    assert_ne!(old, now);
    let found = built.body(&old).expect("the ring is found again");
    assert_eq!(found.id, now);
}

/// The ring cut in a lower and an upper half.
fn halved(sketch: Sketch, picked: Vec<RegionRef>) -> PersistentData {
    let mut pd = ring(sketch, picked);
    cut_slab(&mut pd, 1.0);
    pd
}

/// The profile of the ring with another line than the first one, the bottom, naming it.
fn unnamed_bottom() -> Sketch {
    let mut sketch = profile(Plane::XZ, RING);
    sketch.entities[0].0 = id(199);
    sketch
}

const REPAIRED: &str = "A picked body was repaired from its faces, check it.";
const UNTOLD: &str = "A picked body may be another piece of a cut, check it.";
const UNMARKED: &str =
    "A region of Step 20 changed, so a picked body may be the other half of a cut, check it.";

/// The warnings of the step that picks about what it picks.
fn warned(pd: &PersistentData) -> Vec<StepWarning> {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let of_picks = |w: &&StepWarning| w.step == id(PICKING) && w.pick_again.is_some();
    built.warnings.iter().filter(of_picks).cloned().collect()
}

/// Whether no body of `pd` has the id `half`, which fails the step that picks it.
fn is_lost(pd: &PersistentData, half: &BodyId) -> bool {
    let lost = pd.build().body(half).is_none();
    if lost {
        assert_lost(pd.clone(), half);
    }
    lost
}

fn messages(pd: &PersistentData) -> Vec<String> {
    warned(pd).into_iter().map(|w| w.message).collect()
}

/// Adds `operation` with the marks a pick in the model `before` gives it, or none like a project saved before marks.
fn pick(pd: &mut PersistentData, before: Option<&BuiltModel>, operation: ModelingOperation) {
    let marks: Vec<PieceMark> = before.map_or_default(|before| {
        let bodies = operation.bodies();
        bodies
            .iter()
            .filter_map(|id| before.piece_mark(id))
            .collect()
    });
    add(pd, PICKING, operation);
    let step_id = id(PICKING);
    pd.apply(ModelingTransaction::MarkPieces { step_id, marks });
}

/// The bodies of `pd` as bounding boxes, in a fixed order.
fn boxes(pd: &PersistentData) -> Vec<String> {
    let built = pd.build();
    let mut boxes: Vec<String> = built
        .bodies
        .iter()
        .map(|b| format!("{:.2?}", b.shape.bounding_box()))
        .collect();
    boxes.sort();
    boxes
}

/// Clicks Looks right on every warning of the step that picks, which changes no body and ends them.
fn looks_right(pd: &mut PersistentData) {
    let bodies = boxes(pd);
    for left in (0..warned(pd).len()).rev() {
        let warning = warned(pd).remove(0);
        assert!(!warning.accept.is_empty(), "{}", warning.message);
        warning.accept.into_iter().for_each(|tx| pd.apply(tx));
        assert_eq!(warned(pd).len(), left);
    }
    assert_eq!(boxes(pd), bodies);
}

#[test]
fn a_step_on_a_half_follows_it_when_a_line_of_the_ring_is_redrawn() {
    for (step, missing) in picking_steps() {
        assert_follows_a_half(step, &missing);
    }
}

fn assert_follows_a_half(step: fn(BodyId) -> ModelingOperation, missing: &WalkError) {
    let sketch = unnamed_bottom();
    let before = halved(sketch.clone(), picks(&sketch));
    let built = before.build();
    let (lower, upper) = (body_at(&built, 0.0), body_at(&built, 2.0));
    let again = redraw(&sketch, &[0]);
    // With the region left as it was, and picked again, which ends the warning of the Revolve.
    for region in [picks(&sketch), picks(&again)] {
        for half in [&lower, &upper] {
            let mut picking = before.clone();
            pick(&mut picking, Some(&built), step(half.clone()));
            assert_eq!(messages(&picking), [""; 0], "{missing}");
        }
        let mut after = halved(again.clone(), region);
        let now = body_at(&after.build(), 0.0);
        assert_ne!(now, lower);
        assert_eq!(body_at(&after.build(), 2.0), lower);
        assert!(is_lost(&after, &upper));
        let mut right = after.clone();
        add(&mut right, PICKING, step(now.clone()));
        pick(&mut after, Some(&built), step(lower.clone()));
        assert_eq!(boxes(&after), boxes(&right), "{missing}");
        assert_eq!(messages(&after), [REPAIRED], "{missing}");
        assert_eq!(warned(&after)[0].pick_again.as_ref(), Some(missing));

        looks_right(&mut after);
        let stored = after.steps().last().expect("the step is there");
        assert_eq!(stored.operation, step(now.clone()));
        assert_eq!(stored.piece_marks[0].body, now);
    }
}

#[test]
fn a_pick_of_a_half_made_after_the_redraw_does_not_warn() {
    let sketch = unnamed_bottom();
    let after = halved(redraw(&sketch, &[0]), picks(&sketch));
    let built = after.build();
    for z in [0.0, 2.0] {
        let mut after = after.clone();
        pick(&mut after, Some(&built), moved(body_at(&built, z)));
        assert_eq!(messages(&after), [""; 0]);
    }
}

#[test]
fn a_step_on_a_half_saved_without_a_mark_warns_until_looks_right() {
    for (step, missing) in picking_steps() {
        assert_warns_without_a_mark(step, &missing);
    }
}

fn assert_warns_without_a_mark(step: fn(BodyId) -> ModelingOperation, missing: &WalkError) {
    let sketch = unnamed_bottom();
    let before = halved(sketch.clone(), picks(&sketch));
    let lower = body_at(&before.build(), 0.0);
    let picking = |mut pd: PersistentData| {
        pick(&mut pd, None, step(lower.clone()));
        pd
    };
    assert_eq!(messages(&picking(before)), [""; 0], "{missing}");

    let after = halved(redraw(&sketch, &[0]), picks(&sketch));
    // The upper half holds the first line left now, so it has the id the lower one had.
    assert_eq!(body_at(&after.build(), 2.0), lower);
    let mut after = picking(after);
    assert_eq!(messages(&after), [UNMARKED], "{missing}");
    assert_eq!(warned(&after)[0].pick_again.as_ref(), Some(missing));
    assert_names_in_messages_follow(&after);

    // Looks right on the Revolve says nothing about the half.
    let of_ring = |w: &StepWarning| w.step == id(MAKER);
    let warnings = after.build().warnings;
    let ring_warning = warnings.into_iter().find(of_ring);
    let accept = ring_warning.expect("the region changed").accept;
    assert!(!accept.is_empty(), "Looks right keeps the region");
    accept.into_iter().for_each(|tx| after.apply(tx));
    assert!(!after.build().warnings.iter().any(of_ring));
    assert_eq!(messages(&after), [UNMARKED], "{missing}");

    looks_right(&mut after);
    let stored = after.steps().last().expect("the step is there");
    assert_eq!(stored.operation, step(lower));
    assert_eq!(stored.piece_marks.len(), 1);
}

/// A cylinder of radius 10 cut lengthwise by a slot over X -1 to 1.
fn slotted(slot: Sketch, slot_pick: Vec<RegionRef>) -> PersistentData {
    let mut circle = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (1.0, 1.0));
    let pos = Point2D::new(0.0, 0.0);
    circle.points = vec![(id(100), SketchPoint { pos, fixed: false })];
    let round = SketchEntity::Circle {
        center: id(100),
        radius: 10.0,
    };
    circle.entities = vec![(id(110), round)];
    let picked = picks(&circle);
    let mut pd = part(Made::Extruded, circle, picked);
    add(&mut pd, 40, ModelingOperation::Sketch(slot));
    let cut = Extrude {
        sketch_id: id(40),
        extent: ExtrudeExtent::Blind { depth: 9.0 },
        picked_mode: Some(ExtrudeMode::Subtract),
        regions: RegionSelection::Regions(slot_pick),
        ..Extrude::default()
    };
    add(&mut pd, 41, ModelingOperation::Extrude(cut));
    pd
}

fn picks_in(sketch: u128, drawn: &Sketch) -> Vec<RegionRef> {
    let regions = build_profile(id(sketch), drawn).regions;
    regions
        .iter()
        .map(|region| RegionRef::new(region.key.clone(), region.probe))
        .collect()
}

/// The body of `built` on the side of X `side` points to.
fn body_beside(built: &BuiltModel, side: f64) -> BodyId {
    let on_side = |b: &&Body| {
        let (min, max) = b.shape.bounding_box().expect("the piece has a size");
        (min[0] + max[0]) * side > 0.0
    };
    let mut pieces = built.bodies.iter().filter(on_side);
    let piece = pieces.next().expect("a piece lies there");
    assert!(pieces.next().is_none(), "one piece lies there");
    piece.id.clone()
}

#[test]
fn a_half_of_a_cylinder_is_told_apart_when_a_line_of_the_slot_is_redrawn() {
    let slot = rect_sketch(
        SketchPlane::World(Plane::XY),
        400,
        (-1.0, -20.0),
        (1.0, 20.0),
    );
    let before = slotted(slot.clone(), picks_in(40, &slot)).build();
    assert_eq!(before.bodies.len(), 2);
    let mut traded = 0;
    for line in 0..4 {
        let after = slotted(redraw(&slot, &[line]), picks_in(40, &slot));
        let built = after.build();
        for side in [-1.0, 1.0] {
            let half = body_beside(&before, side);
            if is_lost(&after, &half) {
                continue;
            }
            let taken = built.body(&half).expect("it is not lost");
            let trades = body_beside(&built, side) != taken.id;
            traded += usize::from(trades);
            for marks in [Some(&before), None] {
                let mut after = after.clone();
                pick(&mut after, marks, moved(half.clone()));
                let said = messages(&after);
                if marks.is_some() {
                    // The wall the redrawn line made was all the half had to itself, but it is where it was.
                    let mark = before.piece_mark(&half).expect("a cut made it");
                    let found = built.marked_body(&half, &[mark]).map(|b| b.id.clone());
                    assert_eq!(
                        found,
                        Some(body_beside(&built, side)),
                        "line {line} side {side}"
                    );
                    assert_eq!(said, vec![REPAIRED; usize::from(trades)]);
                } else if trades {
                    assert_eq!(said, [UNMARKED.replace("Step 20", "Step 41")]);
                }
                looks_right(&mut after);
            }
        }
    }
    assert_eq!(
        traded, 1,
        "one line of the slot decides which half keeps the id"
    );
}

#[test]
fn a_quarter_is_told_from_the_other_three() {
    let plate = profile(Plane::XY, ((-10.0, -10.0), (10.0, 10.0)));
    let quartered = |plate: Sketch, picked: Vec<RegionRef>| {
        let mut pd = part(Made::Extruded, plate, picked);
        let slots = [((-1.0, -50.0), (1.0, 50.0)), ((-50.0, -1.0), (50.0, 1.0))];
        for (n, (min, max)) in (0u128..).zip(slots) {
            let slot = rect_sketch(SketchPlane::World(Plane::XY), 400 + 100 * n, min, max);
            add(&mut pd, 40 + 2 * n, ModelingOperation::Sketch(slot));
            let cut = Extrude {
                sketch_id: id(40 + 2 * n),
                extent: ExtrudeExtent::Blind { depth: 9.0 },
                picked_mode: Some(ExtrudeMode::Subtract),
                ..Extrude::default()
            };
            add(&mut pd, 41 + 2 * n, ModelingOperation::Extrude(cut));
        }
        pd
    };
    let middle = |b: &Body| {
        let (min, max) = b.shape.bounding_box().expect("a quarter has a size");
        (min[0] + max[0] > 0.0, min[1] + max[1] > 0.0)
    };
    let before = quartered(plate.clone(), picks(&plate)).build();
    assert_eq!(before.bodies.len(), 4);
    let mut traded = 0;
    for line in 0..4 {
        let after = quartered(redraw(&plate, &[line]), picks(&plate));
        let built = after.build();
        for quarter in &before.bodies {
            let now = built.bodies.iter().find(|b| middle(b) == middle(quarter));
            let now = now.expect("the quarter is there").id.clone();
            if is_lost(&after, &quarter.id) {
                continue;
            }
            let mark = before.piece_mark(&quarter.id).expect("it can be told");
            if let Some(found) = built.marked_body(&quarter.id, &[mark]) {
                assert_eq!(found.id, now, "line {line}");
            }
            let mut picking = after.clone();
            pick(&mut picking, Some(&before), moved(quarter.id.clone()));
            if now != quarter.id {
                traded += 1;
                assert_eq!(messages(&picking).len(), 1, "line {line}");
            }
            looks_right(&mut picking);
        }
    }
    assert!(traded > 0, "some redraw trades ids");
}

#[test]
fn halves_without_marks_that_kept_their_ids_do_not_warn() {
    // Cut across its height, where the start cap decides before every side.
    let sketch = profile(Plane::XY, RING);
    let prism = |sketch: Sketch, picked: Vec<RegionRef>| {
        let mut pd = part(Made::Extruded, sketch, picked);
        cut_slab(&mut pd, 1.0);
        pd
    };
    let before = prism(sketch.clone(), picks(&sketch)).build();
    assert_eq!(before.bodies.len(), 2);
    // A ring whose inner or outer wall was drawn again, which both halves hold.
    let ringed = unnamed_bottom();
    let of_ring = halved(ringed.clone(), picks(&ringed)).build();
    let (mut prisms, mut rings) = (0, 0);
    for line in 0..4 {
        for z in [0.0, 2.0] {
            let quiet = |mut after: PersistentData, half: BodyId| {
                if is_lost(&after, &half) {
                    return 0;
                }
                assert_eq!(body_at(&after.build(), z), half);
                pick(&mut after, None, moved(half));
                assert_eq!(messages(&after), [""; 0], "line {line} at {z}");
                1
            };
            let after = prism(redraw(&sketch, &[line]), picks(&sketch));
            prisms += quiet(after, body_at(&before, z));
            if line % 2 == 1 {
                let after = halved(redraw(&ringed, &[line]), picks(&ringed));
                rings += quiet(after, body_at(&of_ring, z));
            }
        }
    }
    assert_eq!((prisms, rings), (8, 3));
}

/// Cuts away the slabs over `ys`, each from the first Y to the second, all the way through X and Z.
fn cut_across(pd: &mut PersistentData, ys: &[(f64, f64)]) {
    for (n, (from, to)) in (0u128..).zip(ys) {
        let slab = rect_sketch(
            SketchPlane::World(Plane::XY),
            400 + 100 * n,
            (-50.0, *from),
            (50.0, *to),
        );
        add(pd, 40 + 2 * n, ModelingOperation::Sketch(slab));
        let cut = Extrude {
            sketch_id: id(40 + 2 * n),
            extent: ExtrudeExtent::Blind { depth: 50.0 },
            picked_mode: Some(ExtrudeMode::Subtract),
            ..Extrude::default()
        };
        add(pd, 41 + 2 * n, ModelingOperation::Extrude(cut));
    }
}

#[test]
fn pieces_with_the_same_faces_are_told_apart_by_their_place() {
    // Between the slabs lie two equal pieces of the ring, one on each side of X.
    let twins = |sketch: Sketch, picked: Vec<RegionRef>| {
        let mut pd = ring(sketch, picked);
        cut_across(&mut pd, &[(-3.2, -2.8), (-1.5, -1.1)]);
        pd
    };
    let twin = |built: &BuiltModel, side: f64| {
        let there = |b: &&Body| {
            let (min, max) = b.shape.bounding_box().expect("the piece has a size");
            max[1] < -1.4 && min[1] > -2.9 && (min[0] + max[0]) * side > 0.0
        };
        built.bodies.iter().find(there).map(|b| b.id.clone())
    };
    let sketch = profile(Plane::XZ, ((5.0, 0.0), (8.0, 3.0)));
    let before = twins(sketch.clone(), picks(&sketch)).build();
    assert_eq!(before.bodies.len(), 4);
    let mut traded = 0;
    for side in [-1.0, 1.0] {
        let old = twin(&before, side).expect("the piece is there");
        let mark = before.piece_mark(&old).expect("a cut made it");
        assert!(mark.center.is_some());
        // Another height moves the centers of both, which trades nothing.
        let taller = profile(Plane::XZ, ((5.0, 0.0), (8.0, 5.0)));
        for sketch in [&sketch, &taller] {
            for marks in [Some(&before), None] {
                let mut pd = twins(sketch.clone(), picks(sketch));
                pick(&mut pd, marks, moved(old.clone()));
                assert_eq!(messages(&pd), [""; 0]);
            }
        }
        for line in 0..4 {
            let after = twins(redraw(&sketch, &[line]), picks(&sketch));
            let built = after.build();
            if is_lost(&after, &old) {
                continue;
            }
            let now = twin(&built, side).expect("the piece is there");
            let trades = now != old;
            traded += usize::from(trades);
            let found = built.marked_body(&old, std::slice::from_ref(&mark));
            assert_eq!(found.map(|b| b.id.clone()), Some(now), "line {line}");
            let mut marked = after.clone();
            pick(&mut marked, Some(&before), moved(old.clone()));
            let said: &[&str] = if trades { &[REPAIRED] } else { &[] };
            assert_eq!(messages(&marked), said, "line {line}");
            looks_right(&mut marked);
            // The kernel orders the two, so without a mark either may be the one picked.
            let mut unmarked = after.clone();
            pick(&mut unmarked, None, moved(old.clone()));
            assert_eq!(messages(&unmarked), [UNMARKED], "line {line}");
            looks_right(&mut unmarked);
        }
    }
    assert_eq!(traded, 2, "one line of the profile makes the two trade ids");
}

/// Three columns by two rows of regions between lines that cross, drawn in an order that names the
/// regions differently once the last line is drawn again.
fn crossing_lines() -> Sketch {
    let mut sketch = profile(Plane::XZ, RING);
    sketch.points.clear();
    sketch.entities.clear();
    let along = |y: f64| ((4.0, y), (12.0, y));
    let up = |x: f64| ((x, -1.0), (x, 10.0));
    let lines = [
        (520, along(0.0)),
        (510, along(9.0)),
        (530, up(11.0)),
        (525, along(3.0)),
        (505, along(6.0)),
        (515, up(8.0)),
        (500, up(5.0)),
    ];
    for (line, (from, to)) in lines {
        let ends = [(line + 200, from), (line + 201, to)];
        for (end, (x, y)) in ends {
            let pos = Point2D::new(x, y);
            let point = SketchPoint { pos, fixed: false };
            sketch.points.push((id(end), point));
        }
        let [(start, _), (end, _)] = ends.map(|(end, at)| (id(end), at));
        let entity = SketchEntity::Line { start, end };
        sketch.entities.push((id(line), entity));
    }
    sketch
}

#[test]
fn pieces_one_slab_cut_from_two_bodies_are_told_apart() {
    let sketch = crossing_lines();
    let probes = [(6.5, 7.5), (9.5, 4.5), (9.5, 1.5)];
    let near = |region: &RegionRef| {
        let at = region.probe;
        let mut probes = probes.iter();
        probes.any(|(x, y)| (at.x - x).abs() + (at.y - y).abs() < 1.0)
    };
    let mut picked: Vec<RegionRef> = picks(&sketch).into_iter().filter(near).collect();
    assert_eq!(picked.len(), 3);
    // Only picks saved before this flag still find the region whose wall is drawn again.
    picked.iter_mut().for_each(|r| r.must_keep_half = false);
    let cut = |sketch: Sketch| {
        let mut pd = ring(sketch, picked.clone());
        cut_across(&mut pd, &[(1.0, 2.0)]);
        pd
    };
    let before = cut(sketch.clone()).build();
    let mut again = redraw(&sketch, &[6]);
    again.entities[6].0 = id(537);
    let after = cut(again);
    let built = after.build();
    let mut traded = 0;
    for old in &before.bodies {
        if is_lost(&after, &old.id) {
            continue;
        }
        let same = |b: &&Body| {
            let (a, b) = (b.shape.bounding_box(), old.shape.bounding_box());
            let (a, b) = (a.expect("it has a size"), b.expect("it has a size"));
            (0..3).all(|i| (a.0[i] - b.0[i]).abs() < 1e-3 && (a.1[i] - b.1[i]).abs() < 1e-3)
        };
        let now = built.bodies.iter().find(same).expect("the piece is there");
        let taken = built.body(&old.id).expect("it is not lost");
        if now.id == taken.id {
            continue;
        }
        traded += 1;
        for (marks, said) in [(Some(&before), REPAIRED), (None, UNMARKED)] {
            let mut after = after.clone();
            pick(&mut after, marks, moved(old.id.clone()));
            assert_eq!(messages(&after), [said]);
            looks_right(&mut after);
        }
    }
    assert!(traded > 0, "the pieces trade ids");
}

/// A bar along X cut in two by a round hole wider than the bar, by a step whose id sorts before the bar's.
fn holed_bar(bar: Sketch, picked: Vec<RegionRef>) -> PersistentData {
    let mut pd = part(Made::Extruded, bar, picked);
    let mut hole = rect_sketch(SketchPlane::World(Plane::XY), 400, (0.0, 0.0), (1.0, 1.0));
    let pos = Point2D::new(0.0, 0.0);
    hole.points = vec![(id(400), SketchPoint { pos, fixed: false })];
    let round = SketchEntity::Circle {
        center: id(400),
        radius: 6.0,
    };
    hole.entities = vec![(id(410), round)];
    add(&mut pd, 10, ModelingOperation::Sketch(hole));
    let cut = Extrude {
        sketch_id: id(10),
        extent: ExtrudeExtent::Blind { depth: 9.0 },
        picked_mode: Some(ExtrudeMode::Subtract),
        ..Extrude::default()
    };
    add(&mut pd, 11, ModelingOperation::Extrude(cut));
    pd
}

#[test]
fn looks_right_on_one_field_keeps_the_half_of_the_other() {
    let bar = profile(Plane::XY, ((-20.0, -4.0), (20.0, 4.0)));
    let before = holed_bar(bar.clone(), picks(&bar)).build();
    assert_eq!(before.bodies.len(), 2);
    let halves = [-1.0, 1.0].map(|side| body_beside(&before, side));
    let mut traded = 0;
    for line in 0..4 {
        let after = holed_bar(redraw(&bar, &[line]), picks(&bar));
        let built = after.build();
        let now = [-1.0, 1.0].map(|side| body_beside(&built, side));
        if now[0] != halves[1] || now[1] != halves[0] {
            continue;
        }
        traded += 1;
        let combine = |[target, tool]: [&BodyId; 2]| {
            ModelingOperation::Combine(Combine {
                target: Some(target.clone()),
                tools: vec![tool.clone()],
                mode: CombineMode::Join,
                keep_tools: true,
                gap: 0.0,
            })
        };
        for [target, tool] in [[0, 1], [1, 0]] {
            for field in 0..2 {
                let mut pd = after.clone();
                let picked = combine([&halves[target], &halves[tool]]);
                pick(&mut pd, Some(&before), picked);
                assert_eq!(messages(&pd), [REPAIRED; 2]);
                let bodies = boxes(&pd);
                let accept = warned(&pd).remove(field).accept;
                accept.into_iter().for_each(|tx| pd.apply(tx));
                let stored = pd.steps().last().expect("the Combine is there");
                assert_eq!(stored.operation, combine([&now[target], &now[tool]]));
                assert_eq!(boxes(&pd), bodies);
                looks_right(&mut pd);
            }
        }
    }
    assert!(traded > 0, "some line makes the halves trade both ids");
}

#[test]
fn a_half_whose_boss_moved_to_the_other_half_does_not_warn() {
    let plate = profile(Plane::XY, ((-20.0, -4.0), (20.0, 4.0)));
    let bossed = |plate: Sketch, x: f64| {
        let mut pd = part(Made::Extruded, plate.clone(), picks(&plate));
        let slot = rect_sketch(
            SketchPlane::World(Plane::XY),
            400,
            (-1.0, -20.0),
            (1.0, 20.0),
        );
        let boss = rect_sketch(
            SketchPlane::World(Plane::XY),
            500,
            (x - 2.0, -2.0),
            (x + 2.0, 2.0),
        );
        let modes = [ExtrudeMode::Subtract, ExtrudeMode::Add];
        for (n, (sketch, mode)) in (0u128..).zip([slot, boss].into_iter().zip(modes)) {
            add(&mut pd, 40 + 2 * n, ModelingOperation::Sketch(sketch));
            let extrude = Extrude {
                sketch_id: id(40 + 2 * n),
                extent: ExtrudeExtent::Blind { depth: 12.0 },
                picked_mode: Some(mode),
                ..Extrude::default()
            };
            add(&mut pd, 41 + 2 * n, ModelingOperation::Extrude(extrude));
        }
        pd
    };
    for side in [-1.0, 1.0] {
        let before = bossed(plate.clone(), side * 10.0).build();
        assert_eq!(before.bodies.len(), 2);
        let half = body_beside(&before, side);
        let mut pd = bossed(plate.clone(), side * -10.0);
        assert_eq!(body_beside(&pd.build(), side), half);
        pick(&mut pd, Some(&before), moved(half));
        assert_eq!(messages(&pd), [""; 0], "side {side}");
    }
}

#[test]
fn a_marked_half_that_moved_and_lost_its_faces_warns() {
    let sketch = unnamed_bottom();
    let before = halved(sketch.clone(), picks(&sketch)).build();
    let lower = body_at(&before, 0.0);
    let mut mark = before.piece_mark(&lower).expect("it can be told");
    // As if the step that made them was deleted.
    for face in &mut mark.faces {
        face.step = id(77);
    }
    // A mark on this half alone, by its place, needs no face.
    let built = before.marked_body(&lower, std::slice::from_ref(&mark));
    assert_eq!(built.map(|b| b.id.clone()), Some(lower.clone()));
    mark.center.as_mut().expect("a half has one").centroid[2] += 0.5;
    let mut pd = halved(sketch.clone(), picks(&sketch));
    add(&mut pd, PICKING, moved(lower));
    pd.apply(ModelingTransaction::MarkPieces {
        step_id: id(PICKING),
        marks: vec![mark],
    });
    assert_eq!(messages(&pd), [UNTOLD]);
    looks_right(&mut pd);
}

#[test]
fn each_field_holding_only_some_halves_of_a_redrawn_ring_warns() {
    let sketch = unnamed_bottom();
    let after = halved(redraw(&sketch, &[0]), picks(&sketch));
    let built = after.build();
    let (lower, upper) = (body_at(&built, 0.0), body_at(&built, 2.0));
    let warned = |operation: ModelingOperation| -> Vec<Option<WalkError>> {
        let mut pd = after.clone();
        add(&mut pd, PICKING, operation);
        let again = warned(&pd).into_iter().map(|w| w.pick_again).collect();
        looks_right(&mut pd);
        again
    };
    let copying = |bodies: Vec<BodyId>| {
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Bodies {
                bodies,
                new_body: true,
            },
            direction: Axis::world(WorldAxis::Z),
            count: 2,
            spacing: 10.0,
            second: None,
        })
    };
    for half in [&lower, &upper] {
        assert_eq!(
            warned(copying(vec![half.clone()])),
            [Some(PatternError::MissingBody.into())]
        );
    }
    assert_eq!(warned(copying(vec![lower.clone(), upper.clone()])), []);
    let combined = warned(ModelingOperation::Combine(Combine {
        target: Some(lower),
        tools: vec![upper],
        mode: CombineMode::Join,
        keep_tools: true,
        gap: 0.0,
    }));
    assert_eq!(
        combined,
        [
            Some(CombineError::MissingTarget.into()),
            Some(CombineError::MissingTool.into())
        ]
    );
}

#[test]
fn a_half_warns_when_a_line_around_any_of_the_joined_regions_is_redrawn() {
    let mut sketch = unnamed_bottom();
    for (point, y) in [(700, 0.0), (701, 3.0)] {
        let pos = Point2D::new(7.0, y);
        sketch
            .points
            .push((id(point), SketchPoint { pos, fixed: false }));
    }
    let (start, end) = (id(700), id(701));
    sketch
        .entities
        .push((id(702), SketchEntity::Line { start, end }));
    let both = picks(&sketch);
    assert_eq!(both.len(), 2);
    // Both halves hold the walls lines 1 and 3 make, and line 4 lies between the regions.
    for (line, warns) in [(0, 1), (1, 0), (3, 0), (4, 0)] {
        let mut pd = halved(redraw(&sketch, &[line]), both.clone());
        let lower = body_at(&pd.build(), 0.0);
        add(&mut pd, PICKING, moved(lower));
        assert_eq!(warned(&pd).len(), warns, "line {line}");
    }
}

#[test]
fn a_half_of_another_ring_than_the_redrawn_one_does_not_warn() {
    let sketch = two_rings();
    // The top line of the upper ring, while the cut splits the lower one.
    let pd = halved(redraw(&sketch, &[6]), picks(&sketch));
    let built = pd.build();
    assert_eq!(built.bodies.len(), 3);
    for z in [0.0, 20.0] {
        let mut pd = pd.clone();
        add(&mut pd, PICKING, moved(body_at(&built, z)));
        assert_eq!(messages(&pd), [""; 0]);
    }
    // Also not a whole ring whose own line was redrawn.
    let mut pd = ring(redraw(&sketch, &[6]), picks(&sketch));
    add(&mut pd, PICKING, moved(body_at(&built, 20.0)));
    assert_eq!(messages(&pd), [""; 0]);
}

/// Asserts that no body of `pd` stands for `old`, and that a Move of it says so.
fn assert_lost(mut pd: PersistentData, old: &BodyId) {
    let built = pd.build();
    assert!(!built.bodies.is_empty());
    assert!(built.body(old).is_none());
    add(&mut pd, PICKING, moved(old.clone()));
    let built = pd.build();
    assert!(built
        .errors
        .iter()
        .any(|e| e.step == id(PICKING) && e.error == MoveError::MissingBody.into()));
}

#[test]
fn a_ring_deleted_beside_an_equal_one_is_lost() {
    let sketch = two_rings();
    let built = ring(sketch.clone(), picks(&sketch)).build();
    let upper = body_at(&built, 20.0);
    let mut lower = sketch.clone();
    lower.entities.truncate(4);
    // Its region is gone while the Revolve still picks it, or no longer picked.
    for picked in [picks(&sketch), picks(&lower)] {
        assert_lost(ring(lower.clone(), picked), &upper);
    }
}

#[test]
fn a_body_whose_whole_outline_is_drawn_again_is_lost() {
    for (made, plane) in [
        (Made::Extruded, Plane::XY),
        (Made::Revolved(TAU), Plane::XZ),
    ] {
        let sketch = profile(plane, RING);
        let old = only_body(&part(made, sketch.clone(), picks(&sketch)).build());
        for lines in [&[0, 1][..], &[0, 1, 2, 3]] {
            let again = redraw(&sketch, lines);
            assert_lost(part(made, again.clone(), picks(&again)), &old);
        }
    }
}

#[test]
fn a_ring_of_two_adjoining_regions_is_lost_when_its_naming_line_is_redrawn() {
    let mut sketch = profile(Plane::XZ, RING);
    for (point, y) in [(700, 0.0), (701, 3.0)] {
        let pos = Point2D::new(7.0, y);
        let fixed = false;
        sketch.points.push((id(point), SketchPoint { pos, fixed }));
    }
    let divider = SketchEntity::Line {
        start: id(700),
        end: id(701),
    };
    sketch.entities.push((id(702), divider));
    let picked = picks(&sketch);
    assert_eq!(picked.len(), 2);
    let old = only_body(&ring(sketch.clone(), picked.clone()).build());
    let mut lost = 0;
    for line in 0..4 {
        let after = ring(redraw(&sketch, &[line]), picked.clone());
        if only_body(&after.build()) != old {
            assert_lost(after, &old);
            lost += 1;
        }
    }
    assert_eq!(lost, 1, "one line names the ring");
}

#[test]
fn a_ring_with_half_its_outline_drawn_again_is_lost() {
    let sketch = profile(Plane::XZ, RING);
    let old = only_body(&ring(sketch.clone(), picks(&sketch)).build());
    assert_lost(ring(redraw(&sketch, &[0, 1]), picks(&sketch)), &old);
}

/// A plate over X 0 to 40 cut by [`fork`], which leaves a piece between each two prongs and one after them.
fn forked(fork: &Sketch) -> PersistentData {
    let plate = profile(Plane::XY, ((0.0, 0.0), (40.0, 10.0)));
    let mut pd = part(Made::Extruded, plate.clone(), picks(&plate));
    add(&mut pd, 40, ModelingOperation::Sketch(fork.clone()));
    add(
        &mut pd,
        41,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(40),
            extent: ExtrudeExtent::Blind { depth: 9.0 },
            picked_mode: Some(ExtrudeMode::Subtract),
            regions: RegionSelection::Regions(vec![fork_pick()]),
            ..Extrude::default()
        }),
    );
    pd
}

/// Three prongs across the plate, the first over its near end, with the notch between the last two up to `notch`.
fn fork(notch: f64) -> Sketch {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 400, (0.0, 0.0), (1.0, 1.0));
    let corners = [
        (-5.0, 20.0),
        (-5.0, -5.0),
        (5.0, -5.0),
        (5.0, 15.0),
        (20.0, 15.0),
        (20.0, -5.0),
        (22.0, -5.0),
        (22.0, notch),
        (30.0, notch),
        (30.0, -5.0),
        (32.0, -5.0),
        (32.0, 20.0),
    ];
    let point = |i: u128| id(400 + i % 12);
    sketch.points = (0..)
        .zip(corners)
        .map(|(i, (x, y))| {
            let pos = Point2D::new(x, y);
            (point(i), SketchPoint { pos, fixed: false })
        })
        .collect();
    sketch.entities = (0..12)
        .map(|i| {
            let (start, end) = (point(i), point(i + 1));
            (id(420 + i), SketchEntity::Line { start, end })
        })
        .collect();
    sketch
}

fn fork_pick() -> RegionRef {
    let regions = build_profile(id(40), &fork(15.0)).regions;
    RegionRef::new(regions[0].key.clone(), Point2D::new(0.0, 0.0))
}

#[test]
fn a_piece_a_cut_left_is_not_found_in_the_piece_beside_it() {
    let built = forked(&fork(15.0)).build();
    assert_eq!(built.bodies.len(), 3, "{:?}", built.errors);
    let last = built.bodies.iter().find(|b| {
        b.shape
            .bounding_box()
            .is_some_and(|(min, _)| (min[0] - 22.0).abs() < 1e-3)
    });
    let last = last.expect("a piece lies in the second notch").id.clone();
    assert_eq!(last.step, id(41));
    // The notch ends before the plate now, so nothing is left between the last two prongs.
    let after = forked(&redraw(&fork(-2.0), &[6]));
    let pieces = after.build().bodies;
    assert_eq!(pieces.len(), 2);
    assert!(pieces.iter().any(|piece| piece.id.step == id(41)));
    assert_lost(after, &last);
}

#[test]
fn a_ring_whose_region_is_picked_again_is_lost() {
    let sketch = profile(Plane::XZ, RING);
    let old = only_body(&ring(sketch.clone(), picks(&sketch)).build());
    let again = redraw(&sketch, &[SEED]);
    assert_lost(ring(again.clone(), picks(&again)), &old);
}

/// Two regions sharing the three lines of a stepped divider, each closed by one arc of its own.
fn stepped_divider() -> Sketch {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (1.0, 1.0));
    let at = [
        (-10.0, 0.0),
        (0.0, 0.0),
        (0.0, 2.0),
        (10.0, 2.0),
        (0.0, 1.0),
    ];
    sketch.points = (0..)
        .zip(at)
        .map(|(i, (x, y))| {
            let pos = Point2D::new(x, y);
            (id(100 + i), SketchPoint { pos, fixed: false })
        })
        .collect();
    let line = |from: u128, to: u128| SketchEntity::Line {
        start: id(from),
        end: id(to),
    };
    // Two halves of one circle.
    let arc = |start: u128, end: u128| SketchEntity::Arc {
        center: id(104),
        start: id(start),
        end: id(end),
    };
    sketch.entities = vec![
        (id(110), line(100, 101)),
        (id(111), line(101, 102)),
        (id(112), line(102, 103)),
        (id(113), arc(103, 100)),
        (id(114), arc(100, 103)),
    ];
    sketch
}

/// The divider with five lines across the arc of its upper region, which cut that arc in pieces.
fn ticked_divider() -> Sketch {
    let mut sketch = stepped_divider();
    let radius = 101f64.sqrt();
    for tick in 0u32..5 {
        let (sin, cos) = sketch_solver::math::sin_cos(0.35 * f64::from(tick) + 0.6);
        let at = 200 + 10 * u128::from(tick);
        for (point, r) in [(at, radius - 1.0), (at + 1, radius + 3.0)] {
            let pos = Point2D::new(r * cos, r * sin + 1.0);
            sketch
                .points
                .push((id(point), SketchPoint { pos, fixed: false }));
        }
        let (start, end) = (id(at), id(at + 1));
        sketch
            .entities
            .push((id(at + 2), SketchEntity::Line { start, end }));
    }
    sketch
}

#[test]
fn lines_across_the_arc_of_one_region_do_not_make_it_the_one_beside_it() {
    let (sketch, ticked) = (stepped_divider(), ticked_divider());
    let mut outlines: Vec<usize> = picks(&ticked).iter().map(|r| r.boundary.len()).collect();
    outlines.sort_unstable();
    assert_eq!(outlines, [4, 9]);
    let beside = |sketch: &Sketch, arc: u128| -> Vec<RegionRef> {
        let mut regions = picks(sketch);
        regions.retain(|r| r.boundary.iter().any(|curve| curve.entity == id(arc)));
        assert_eq!(regions.len(), 1);
        regions
    };
    for (first, then) in [(113, 114), (114, 113)] {
        let picked = beside(&sketch, first);
        let old = only_body(&part(Made::Extruded, sketch.clone(), picked).build());
        let picked = beside(&ticked, then);
        assert_lost(part(Made::Extruded, ticked.clone(), picked), &old);
    }
}

#[test]
fn a_body_of_a_region_is_not_found_in_the_region_beside_it() {
    let sketch = stepped_divider();
    let both = picks(&sketch);
    let [a, b] = &both[..] else {
        panic!("two regions, not {}", both.len());
    };
    let shared = a.boundary.iter().filter(|c| b.boundary.contains(c)).count();
    assert_eq!((shared, a.boundary.len(), b.boundary.len()), (3, 4, 4));
    for (first, then) in [(a, b), (b, a)] {
        let old = only_body(&part(Made::Extruded, sketch.clone(), vec![first.clone()]).build());
        assert_lost(
            part(Made::Extruded, sketch.clone(), vec![then.clone()]),
            &old,
        );
    }
}

#[test]
fn a_step_on_a_half_warns_when_the_cut_is_suppressed() {
    let sketch = profile(Plane::XZ, RING);
    for (step, missing) in picking_steps() {
        let mut pd = halved(sketch.clone(), picks(&sketch));
        let built = pd.build();
        // The half that keeps the id of the ring.
        let ring = built.bodies.iter().find(|b| b.id.step == id(MAKER));
        let half = ring.expect("a half keeps the id").id.clone();
        pick(&mut pd, Some(&built), step(half));
        assert_eq!(messages(&pd), [""; 0], "{missing}");
        pd.apply(ModelingTransaction::Suppress {
            step_id: id(41),
            suppressed: true,
        });
        let gone = "A picked piece is no longer cut off from the rest of its body, check it.";
        assert_eq!(messages(&pd), [gone], "{missing}");
        assert_eq!(warned(&pd)[0].pick_again.as_ref(), Some(&missing));
        looks_right(&mut pd);
    }
}
