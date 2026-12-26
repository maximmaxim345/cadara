//! Handles added so that they touch a round neck only along a line and reach past its rim.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::{add, rect_sketch};
use modeling_module::operation::combine::{Combine, CombineMode};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{CombineError, ProfileError, WalkError};
use occara::shape::Shape;
use std::f64::consts::{FRAC_PI_2, PI};
use uuid::Uuid;

const WARNING: &str =
    "This touches the body only along a line, so it isn't joined there. Move it into the body.";

/// Height of the block's top and of the neck's rim.
const TOP: f64 = 80.0;
const RIM: f64 = 95.0;
const NECK: f64 = 11.0;
const BODY: f64 = 80.0 * 80.0 * TOP + PI * NECK * NECK * (RIM - TOP);

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn offset(plane: Plane, distance: f64) -> SketchPlane {
    SketchPlane::Offset {
        base: Box::new(SketchPlane::World(plane)),
        distance,
    }
}

fn circle(plane: SketchPlane, ids: u128, (x, y): (f64, f64), radius: f64) -> Sketch {
    let point = SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    Sketch {
        plane,
        points: vec![(id(ids), point)],
        entities: vec![(
            id(ids + 1),
            SketchEntity::Circle {
                center: id(ids),
                radius,
            },
        )],
        ..Sketch::default()
    }
}

/// `sketch` extruded by `depth` and added, as steps `base` and `base + 1`.
fn extrude(pd: &mut PersistentData, base: u128, sketch: Sketch, depth: f64) {
    add(pd, base, ModelingOperation::Sketch(sketch));
    let op = Extrude {
        sketch_id: id(base),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        ..Extrude::default()
    };
    add(pd, base + 1, ModelingOperation::Extrude(op));
}

/// A block 80 deep whose sides lie at the two `x`, with a round neck around the Z axis on top.
fn necked(x: (f64, f64)) -> PersistentData {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    let block = rect_sketch(xy, 100, (x.0, -40.0), (x.1, 40.0));
    extrude(&mut pd, 1, block, TOP);
    let neck = circle(offset(Plane::XY, TOP), 300, (0.0, 0.0), NECK);
    extrude(&mut pd, 3, neck, RIM - TOP);
    pd
}

/// Adds a quarter ring of radius 17 from a circle of radius 4 around the rim at `x` down into the block.
fn add_hook(pd: &mut PersistentData, x: f64) {
    add_hook_at(pd, x, RIM);
}

/// The same with the circle at `height`.
fn add_hook_at(pd: &mut PersistentData, x: f64, height: f64) {
    let mut sketch = circle(offset(Plane::YZ, x), 500, (0.0, height), 4.0);
    let axis_height = height - 17.0;
    for (n, y) in [(510, -10.0), (511, 10.0)] {
        let pos = Point2D::new(y, axis_height);
        let point = SketchPoint { pos, fixed: false };
        sketch.points.push((id(n), point));
    }
    let (start, end) = (id(510), id(511));
    sketch
        .entities
        .push((id(512), SketchEntity::Line { start, end }));
    sketch.construction.push(id(512));
    add(pd, 5, ModelingOperation::Sketch(sketch));
    let reference = AxisRef::SketchLine {
        sketch: id(5),
        entity: id(512),
    };
    let flip = x < 0.0;
    let revolve = Revolve {
        sketch_id: id(5),
        axis: Some(Axis {
            reference,
            flip,
            oriented: false,
        }),
        angle: FRAC_PI_2,
        mode: ExtrudeMode::Add,
        regions: RegionSelection::All,
        extent: RevolveExtent::OneSide,
        owns_faces: false,
    };
    add(pd, 6, ModelingOperation::Revolve(revolve));
}

/// What the hook of [`add_hook`] adds, its volume over the block's top.
fn hook_volume() -> f64 {
    const PARTS: u32 = 20_000;
    let under = TOP - (RIM - 17.0);
    let turn = PI / f64::from(PARTS);
    let sunk: f64 = (0..PARTS)
        .map(|i| {
            let (sin, cos) = (f64::from(i) + 0.5).mul_add(turn, -FRAC_PI_2).sin_cos();
            let off = 4.0f64.mul_add(sin, 17.0);
            off * 8.0 * cos * (under / off).asin() * 4.0 * cos * turn
        })
        .sum();
    PI * 16.0 * 17.0 * FRAC_PI_2 - sunk
}

fn warnings(built: &BuiltModel) -> Vec<&str> {
    built.warnings.iter().map(|w| w.message.as_str()).collect()
}

/// Asserts that `built` has `count` sound bodies of `volume` together.
fn assert_sound(built: &BuiltModel, count: usize, volume: f64) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), count);
    let mut sum = 0.0;
    for body in &built.bodies {
        assert!(body.shape.is_valid());
        assert!(!body.shape.self_intersects());
        sum += body.shape.measures().expect("a sound body").volume;
    }
    assert!((sum - volume).abs() < 0.01, "{sum} instead of {volume}");
}

/// Asserts that `built` has `count` sound bodies of `volume` together and says why the tool isn't joined.
fn assert_stepped_aside(built: &BuiltModel, count: usize, volume: f64) {
    assert_sound(built, count, volume);
    assert_eq!(warnings(built), [WARNING]);
    assert!(built.notes.is_empty(), "{:?}", built.notes);
}

/// Asserts that the last step fails where it touches the body along a line and leaves the model as `before`.
fn assert_refused(before: &BuiltModel, built: &BuiltModel) {
    let [error] = built.errors.as_slice() else {
        panic!("one step fails: {:?}", built.errors);
    };
    assert_eq!(error.error, WalkError::Profile(ProfileError::LineContact));
    assert!(warnings(built).is_empty(), "{:?}", built.warnings);
    assert_eq!(built.bodies.len(), 1);
    assert!((volume(built) - volume(before)).abs() < 1e-6);
}

/// The plain fuse turns the whole model inside out.
#[test]
fn a_straight_handle_on_the_rim_stays_its_own_part() {
    for (plane, distance) in [(Plane::YZ, -NECK), (Plane::XZ, NECK)] {
        let mut pd = necked((-40.0, 40.0));
        let end = circle(offset(plane, distance), 500, (0.0, RIM), 4.0);
        extrude(&mut pd, 5, end, 30.0 * distance.signum());
        assert_stepped_aside(&pd.build(), 2, BODY + PI * 16.0 * 30.0);
    }
}

/// The plain fuse loses a piece of the model.
#[test]
fn a_hook_from_the_rim_to_the_block_keeps_the_neck() {
    let mut pd = necked((-40.0, 40.0));
    add_hook(&mut pd, -NECK);
    assert_stepped_aside(&pd.build(), 1, BODY + hook_volume());
}

/// Where the neck has its seam, the plain fuse has the right volume but crosses itself.
#[test]
fn a_hook_on_the_seam_of_the_neck_does_not_cross_it() {
    let mut pd = necked((-40.0, 40.0));
    add_hook(&mut pd, NECK);
    assert_stepped_aside(&pd.build(), 1, BODY + hook_volume());
}

/// A hair inside the seam of the neck neither the plain fuse nor the one a step aside is sound.
#[test]
fn a_hook_that_stays_wrong_after_the_step_is_refused() {
    let mut pd = necked((-40.0, 40.0));
    let before = pd.build();
    add_hook(&mut pd, NECK - 1e-7);
    assert_refused(&before, &pd.build());
}

/// The plain fuse shown during the drag loses the handle, which must not read as adding nothing.
#[test]
fn a_handle_drag_says_nothing_before_the_release() {
    let end = circle(offset(Plane::YZ, -NECK), 500, (0.0, RIM), 4.0);
    let mut handle = necked((-40.0, 40.0));
    extrude(&mut handle, 5, end, -30.0);
    let [steps @ .., step] = handle.steps() else {
        panic!("the handle is the last step");
    };
    let mut model = PersistentData::default();
    for step in steps {
        add(&mut model, step.id.as_u128(), step.operation.clone());
    }
    let shown = |handle_drag| {
        let draft = Draft {
            item: step.clone(),
            origin: DraftOrigin::New(None),
            preview: true,
            history: Vec::new(),
            redo: Vec::new(),
        };
        model.build_session(&SessionData {
            handle_drag,
            draft: Some(draft),
            ..SessionData::default()
        })
    };
    let dragged = shown(true);
    assert!(warnings(&dragged).is_empty(), "{:?}", dragged.warnings);
    assert!(dragged.notes.is_empty(), "{:?}", dragged.notes);
    assert_eq!(warnings(&shown(false)), [WARNING]);
}

/// The copy that lands on the rim warns once, not a second time that it doesn't touch the body.
#[test]
fn a_pattern_copy_on_the_rim_stays_its_own_part() {
    let mut pd = necked((-40.0, 40.0));
    let end = circle(offset(Plane::YZ, -NECK - 50.0), 500, (0.0, RIM), 4.0);
    extrude(&mut pd, 5, end, -30.0);
    let pattern = Pattern::Linear {
        source: PatternSource::Features(vec![id(6)]),
        direction: Axis::world(WorldAxis::X),
        count: 2,
        spacing: 50.0,
        second: None,
    };
    add(&mut pd, 7, ModelingOperation::Pattern(pattern));
    let built = pd.build();
    assert_sound(&built, 3, 2.0f64.mul_add(PI * 16.0 * 30.0, BODY));
    assert_eq!(warnings(&built), [WARNING]);
}

/// A boss that reaches over a rounded edge touches the fillet along a line as well, which the kernel joins right.
#[test]
fn a_boss_over_a_rounded_edge_is_joined() {
    let top = || offset(Plane::XY, 20.0);
    let round = circle(top(), 500, (14.0, 0.0), 8.0);
    let square = rect_sketch(top(), 500, (5.0, -8.0), (30.0, 8.0));
    for (boss, volume) in [(round, PI * 64.0 * 10.0), (square, 25.0 * 16.0 * 10.0)] {
        let mut pd = PersistentData::default();
        let xy = SketchPlane::World(Plane::XY);
        let block = rect_sketch(xy, 100, (-20.0, -20.0), (20.0, 20.0));
        extrude(&mut pd, 1, block, 20.0);
        let built = pd.build();
        let edge = built.shape.edges().find(|edge| {
            edge.centroid()
                .is_some_and(|c| (c.x() - 20.0).abs() < 1e-6 && (c.z() - 20.0).abs() < 1e-6)
        });
        let edge = Shape::from_edge(&edge.expect("the block has that edge"));
        let edge = built.names.reference(&edge, &built.shape);
        let fillet = Fillet {
            radius: 4.0,
            target: FilletTarget::Edges(vec![edge.expect("the edge is named")]),
            end: None,
            more_sets: Vec::new(),
        };
        add(&mut pd, 3, ModelingOperation::Fillet(fillet));
        let rounded = self::volume(&pd.build());
        extrude(&mut pd, 5, boss, 10.0);
        let built = pd.build();
        assert_sound(&built, 1, rounded + volume);
        assert!(warnings(&built).is_empty(), "{:?}", built.warnings);
    }
}

/// The rounding of the block's volume is larger than the whole handle.
#[test]
fn a_tiny_handle_on_the_rim_is_not_lost() {
    let mut pd = necked((-40.0, 40.0));
    let end = circle(offset(Plane::YZ, -NECK), 500, (0.0, RIM), 0.1);
    extrude(&mut pd, 5, end, -0.5);
    let built = pd.build();
    assert_stepped_aside(&built, 2, 0.01f64.mul_add(PI * 0.5, BODY));
    let least = |model: &BuiltModel| {
        let volumes = model.bodies.iter().map(|body| body.shape.volume());
        volumes.fold(f64::INFINITY, f64::min)
    };
    assert!((least(&built) - 0.01 * PI * 0.5).abs() < 1e-6);
}

/// The block's side the plate lies on, and the neck it touches as well, both at `side`.
fn plate_on(side: f64) -> (BuiltModel, BuiltModel) {
    let mut pd = necked(if side > 0.0 {
        (-40.0, side)
    } else {
        (side, 40.0)
    });
    let before = pd.build();
    let face = rect_sketch(offset(Plane::YZ, side), 500, (-6.0, 60.0), (6.0, 100.0));
    extrude(&mut pd, 5, face, 10.0 * side.signum());
    (before, pd.build())
}

fn volume(model: &BuiltModel) -> f64 {
    model.shape.measures().expect("a sound body").volume
}

/// A step off the neck would open a gap between the plate and the block it lies flat against.
#[test]
fn a_plate_that_would_lose_its_flat_contact_is_refused() {
    let (before, built) = plate_on(NECK);
    assert_refused(&before, &built);
}

/// Where the kernel's first result is right, it stays, with the plate joined to the block.
#[test]
fn a_plate_the_kernel_joins_right_stays_joined() {
    let (before, built) = plate_on(-NECK);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(warnings(&built).is_empty(), "{:?}", built.warnings);
    assert_eq!(built.bodies.len(), 1);
    assert!(built.shape.is_valid() && !built.shape.self_intersects());
    assert!((volume(&built) - volume(&before) - 12.0 * 40.0 * 10.0).abs() < 0.01);
}

/// A handle that starts inside the neck is joined to it without a word.
#[test]
fn a_handle_that_starts_inside_the_neck_is_joined() {
    let mut pd = necked((-40.0, 40.0));
    let end = circle(offset(Plane::YZ, -10.0), 500, (0.0, RIM), 4.0);
    extrude(&mut pd, 5, end, -30.0);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 1);
    assert!(warnings(&built).is_empty(), "{:?}", built.warnings);
    assert!(!built.shape.self_intersects());
}

const COMBINE_WARNING: &str =
    "The bodies touch only along a line, so they aren't joined there. Move one into the other.";

/// `added` with the steps from number 5 on making bodies of their own, and those bodies.
fn apart(added: &PersistentData) -> (PersistentData, BuiltModel) {
    let mut pd = PersistentData::default();
    for step in added.steps() {
        let mut operation = step.operation.clone();
        if step.id.as_u128() >= 5 {
            match &mut operation {
                ModelingOperation::Extrude(e) => e.picked_mode = Some(ExtrudeMode::NewBody),
                ModelingOperation::Revolve(r) => r.mode = ExtrudeMode::NewBody,
                _ => {}
            }
        }
        add(&mut pd, step.id.as_u128(), operation);
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    (pd, built)
}

/// What a Combine makes of `added`, its handles bodies of their own joined to the block in the `picked` order.
fn joined(added: &PersistentData, keep_tools: bool, picked: &[usize]) -> BuiltModel {
    joined_to(0, added, keep_tools, picked)
}

/// The same with the body number `target` as the target.
fn joined_to(
    target: usize,
    added: &PersistentData,
    keep_tools: bool,
    picked: &[usize],
) -> BuiltModel {
    let (mut pd, built) = apart(added);
    let body = |i: usize| built.bodies[i].id.clone();
    let combine = Combine {
        target: Some(body(target)),
        tools: picked.iter().map(|i| body(*i)).collect(),
        mode: CombineMode::Join,
        keep_tools,
        gap: 0.0,
    };
    add(&mut pd, 50, ModelingOperation::Combine(combine));
    pd.build()
}

/// Adds a handle that starts on the rim at `distance` along the normal of `plane`.
fn add_handle(pd: &mut PersistentData, base: u128, plane: Plane, distance: f64) {
    let end = circle(offset(plane, distance), 500, (0.0, RIM), 4.0);
    extrude(pd, base, end, 30.0 * distance.signum());
}

const HANDLE: f64 = PI * 16.0 * 30.0;

#[test]
fn a_combine_leaves_a_straight_handle_on_the_rim_its_own_part() {
    for (plane, distance) in [(Plane::YZ, -NECK), (Plane::XZ, NECK)] {
        let mut pd = necked((-40.0, 40.0));
        add_handle(&mut pd, 5, plane, distance);
        for keep_tools in [false, true] {
            let built = joined(&pd, keep_tools, &[1]);
            assert_sound(&built, 2, BODY + HANDLE);
            assert_eq!(
                warnings(&built),
                [COMBINE_WARNING],
                "keeps tools: {keep_tools}"
            );
        }
    }
}

/// The kernel joins the hook right into the block, but not the block into the hook.
#[test]
fn a_combine_joins_a_hook_and_the_block_either_way() {
    for side in [-NECK, NECK, NECK - 1e-7] {
        let mut pd = necked((-40.0, 40.0));
        add_hook(&mut pd, side);
        for (target, tool) in [(0, 1), (1, 0)] {
            let built = joined_to(target, &pd, false, &[tool]);
            assert_sound(&built, 1, BODY + hook_volume());
            for sub in built.shape.faces().map(|face| Shape::from_face(&face)) {
                assert!(built.names.name_of(&sub).is_some(), "every face is named");
            }
        }
        assert!(warnings(&joined(&pd, false, &[1])).is_empty());
        let kept = joined(&pd, true, &[1]);
        let hook = PI * 16.0 * 17.0 * FRAC_PI_2;
        assert_sound(&kept, 2, BODY + hook_volume() + hook);
    }
}

#[test]
fn a_combine_takes_tools_on_the_rim_in_any_order() {
    let mut pd = necked((-40.0, 40.0));
    add_hook(&mut pd, -NECK);
    add_handle(&mut pd, 7, Plane::XZ, NECK);
    let volume = BODY + hook_volume() + HANDLE;
    let faces = |built: &BuiltModel| {
        let mut names: Vec<_> = (built.shape.faces())
            .map(|face| built.names.name_of(&Shape::from_face(&face)).cloned())
            .collect();
        names.sort();
        names
    };
    let [one, other] = [[1, 2], [2, 1]].map(|picked| joined(&pd, false, &picked));
    for built in [&one, &other] {
        assert_sound(built, 2, volume);
        assert_eq!(warnings(built), [COMBINE_WARNING]);
    }
    assert_eq!(faces(&one), faces(&other));
}

/// Either body one step away opens the flat contact of the plate with the block, so neither may move.
#[test]
fn a_combine_that_would_lose_its_flat_contact_is_refused() {
    let mut pd = necked((-40.0, NECK));
    let face = rect_sketch(offset(Plane::YZ, NECK), 500, (-6.0, 60.0), (6.0, 100.0));
    extrude(&mut pd, 5, face, 10.0);
    let (_, before) = apart(&pd);
    let built = joined(&pd, false, &[1]);
    let [error] = built.errors.as_slice() else {
        panic!("one step fails: {:?}", built.errors);
    };
    assert_eq!(error.error, WalkError::Combine(CombineError::LineContact));
    assert!(warnings(&built).is_empty(), "{:?}", built.warnings);
    assert_eq!(built.bodies.len(), 2);
    assert!((volume(&built) - volume(&before)).abs() < 1e-6);
}

/// The first fuse of these bodies is wrong, and the one with a tolerance is right.
#[test]
fn a_combine_joins_a_hook_just_inside_the_neck() {
    let mut pd = necked((-40.0, 40.0));
    add_hook_at(&mut pd, NECK - 1e-6, RIM - 4.0);
    let (_, before) = apart(&pd);
    for target in [0, 1] {
        let built = joined_to(target, &pd, false, &[1 - target]);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(warnings(&built).is_empty(), "{:?}", built.warnings);
        assert_eq!(built.bodies.len(), 1);
        assert!(built.shape.is_valid() && !built.shape.self_intersects());
        let shared = volume(&before) - volume(&built);
        assert!((shared - 308.571).abs() < 0.01, "{shared}");
    }
}

/// Where the kernel's own result is right it stays, touching along a line or not.
#[test]
fn a_combine_the_kernel_joins_right_says_nothing() {
    let mut plate = necked((-NECK, 40.0));
    let face = rect_sketch(offset(Plane::YZ, -NECK), 500, (-6.0, 60.0), (6.0, 100.0));
    extrude(&mut plate, 5, face, -10.0);
    let mut inside = necked((-40.0, 40.0));
    add_handle(&mut inside, 5, Plane::YZ, -10.0);
    for pd in [plate, inside] {
        let built = joined(&pd, false, &[1]);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(warnings(&built).is_empty(), "{:?}", built.warnings);
        assert_eq!(built.bodies.len(), 1);
        assert!(built.shape.is_valid() && !built.shape.self_intersects());
    }
}
