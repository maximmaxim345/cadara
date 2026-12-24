//! Steps adding to two bodies that touch each other.

mod common;

use common::{add, rect_sketch};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::{CurveChain, Sweep};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

const NEW: ExtrudeMode = ExtrudeMode::NewBody;
const ADD: ExtrudeMode = ExtrudeMode::Add;

fn plane(z: f64) -> SketchPlane {
    SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: z,
    }
}

/// `sketch` extruded `depth` with `mode`, as steps `base` and `base + 1`.
fn extrude(pd: &mut PersistentData, base: u128, sketch: Sketch, depth: f64, mode: ExtrudeMode) {
    add(pd, base, ModelingOperation::Sketch(sketch));
    add(
        pd,
        base + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(base),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(mode),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
}

/// A box from `min` to `max` between the two heights `z`, as steps `base` and `base + 1`.
fn block(
    pd: &mut PersistentData,
    base: u128,
    min: (f64, f64),
    max: (f64, f64),
    z: (f64, f64),
    mode: ExtrudeMode,
) {
    let sketch = rect_sketch(plane(z.0), base * 100, min, max);
    extrude(pd, base, sketch, z.1 - z.0, mode);
}

/// A pin of radius 1 around (`x`, 1), 2 tall.
fn pin(pd: &mut PersistentData, base: u128, x: f64) {
    let id = |i: u128| Uuid::from_u128(base * 100 + i);
    let center = SketchPoint {
        pos: Point2D::new(x, 1.0),
        fixed: false,
    };
    let sketch = Sketch {
        plane: plane(0.0),
        points: vec![(id(0), center)],
        entities: vec![(
            id(1),
            SketchEntity::Circle {
                center: id(0),
                radius: 1.0,
            },
        )],
        ..Sketch::default()
    };
    extrude(pd, base, sketch, 2.0, NEW);
}

/// Two boxes 2 mm wide, deep and tall that share the plane x = 2, the second moved back by `shift`.
fn two_boxes(shift: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (2.0, 2.0), (0.0, 2.0), NEW);
    let (front, back) = (shift, shift + 2.0);
    block(&mut pd, 3, (2.0, front), (4.0, back), (0.0, 2.0), NEW);
    pd
}

fn two_pins() -> PersistentData {
    let mut pd = PersistentData::default();
    pin(&mut pd, 1, 1.0);
    pin(&mut pd, 3, 3.0);
    pd
}

/// The upright plane at `y`, on which a point is an (x, z).
fn upright(y: f64) -> SketchPlane {
    SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XZ)),
        distance: -y,
    }
}

/// A line between two (x, z) at `y`, with its points as `ids` and `ids + 1` and itself as `ids + 2`.
fn line_sketch(y: f64, ids: u128, start: (f64, f64), end: (f64, f64)) -> Sketch {
    let id = |i: u128| Uuid::from_u128(ids + i);
    let point = |(x, z): (f64, f64)| SketchPoint {
        pos: Point2D::new(x, z),
        fixed: false,
    };
    Sketch {
        plane: upright(y),
        points: vec![(id(0), point(start)), (id(1), point(end))],
        entities: vec![(
            id(2),
            SketchEntity::Line {
                start: id(0),
                end: id(1),
            },
        )],
        ..Sketch::default()
    }
}

/// A bar of radius 0.5 between two `x` along the top of [`two_pins`], revolved around its own axis.
fn add_bar(pd: &mut PersistentData, x: (f64, f64)) {
    let mut sketch = rect_sketch(upright(1.0), 500, (x.0, 2.0), (x.1, 2.5));
    let line = line_sketch(1.0, 600, (-1.0, 2.0), (5.0, 2.0));
    sketch.points.extend(line.points);
    sketch.entities.extend(line.entities);
    let line = Uuid::from_u128(602);
    sketch.construction.push(line);
    add(pd, 5, ModelingOperation::Sketch(sketch));
    add(
        pd,
        6,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(5),
            axis: Some(Axis::picked(AxisRef::SketchLine {
                sketch: Uuid::from_u128(5),
                entity: line,
            })),
            angle: TAU,
            mode: ADD,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
}

/// `pd` built, which has to give sound solids of `volume` altogether and nothing to warn of.
fn sound(pd: &PersistentData, volume: f64) -> BuiltModel {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!(built.shape.is_valid());
    let made = built.shape.accurate_volume().unwrap();
    assert!((made - volume).abs() < 1e-5 * volume, "{made} vs {volume}");
    built
}

#[test]
fn a_slab_flush_with_the_sides_of_two_touching_boxes_makes_one_sound_solid() {
    let mut pd = two_boxes(0.0);
    block(&mut pd, 5, (1.0, 0.0), (3.0, 2.0), (2.0, 3.0), ADD);
    assert_eq!(sound(&pd, 20.0).shape.solids().len(), 1);
}

#[test]
fn a_slab_on_two_touching_boxes_loses_none_of_them() {
    let mut pd = two_boxes(1.0);
    block(&mut pd, 5, (1.0, 0.0), (3.0, 2.0), (2.0, 3.0), ADD);
    assert_eq!(sound(&pd, 20.0).shape.solids().len(), 1);
}

#[test]
fn a_slab_around_the_tops_of_two_tangent_pins_joins_them() {
    let mut pd = two_pins();
    block(&mut pd, 5, (0.0, -0.5), (4.0, 2.5), (1.0, 2.0), ADD);
    let built = sound(&pd, 12.0 + 2.0 * PI);
    assert_eq!(built.shape.solids().len(), 1);
}

#[test]
fn a_slab_on_touching_boxes_beside_overlapping_ones_is_sound() {
    let mut pd = two_boxes(0.0);
    for (base, x) in [(7, 6.0), (9, 7.0)] {
        block(&mut pd, base, (x, 0.0), (x + 2.0, 2.0), (0.0, 2.0), NEW);
    }
    block(&mut pd, 5, (1.0, 0.0), (8.5, 2.0), (2.0, 3.0), ADD);
    assert_eq!(sound(&pd, 16.0 + 12.0 + 15.0).shape.solids().len(), 1);
}

#[test]
fn a_twisted_sweep_and_a_loft_on_two_touching_boxes_are_sound() {
    let profile = |z: f64, ids: u128, half: f64| {
        let (min, max) = ((2.0 - half, 1.0 - half), (2.0 + half, 1.0 + half));
        ModelingOperation::Sketch(rect_sketch(plane(z), ids, min, max))
    };
    let mut swept = two_boxes(1.0);
    add(&mut swept, 5, profile(2.0, 500, 0.6));
    let path = line_sketch(1.0, 600, (2.0, 2.0), (2.0, 3.0));
    add(&mut swept, 6, ModelingOperation::Sketch(path));
    add(
        &mut swept,
        7,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: Uuid::from_u128(5),
            path_sketch: Uuid::from_u128(6),
            path: vec![Uuid::from_u128(602)],
            mode: ADD,
            twist: 0.6,
            ..Sweep::default()
        }),
    );
    sound(&swept, 16.0 + 1.44);

    let mut lofted = two_boxes(1.0);
    add(&mut lofted, 5, profile(2.0, 500, 1.0));
    add(&mut lofted, 6, profile(3.0, 600, 0.5));
    add(
        &mut lofted,
        7,
        ModelingOperation::Loft(Loft {
            sections: vec![Uuid::from_u128(5), Uuid::from_u128(6)],
            mode: ADD,
            owns_faces: false,
            centerline: CurveChain::default(),
        }),
    );
    sound(&lofted, 16.0 + 7.0 / 3.0);
}

/// Two touching boxes under two overlapping ones, with a block added through all of them.
fn block_through_four_boxes() -> PersistentData {
    let mut pd = two_boxes(1.0);
    block(&mut pd, 5, (1.0, 0.0), (3.0, 2.0), (2.0, 3.0), NEW);
    block(&mut pd, 7, (1.2, 0.2), (2.8, 1.8), (2.5, 4.0), NEW);
    block(&mut pd, 9, (1.5, 1.2), (2.5, 1.8), (2.0, 5.0), ADD);
    pd
}

#[test]
fn a_block_through_touching_and_overlapping_boxes_is_sound() {
    sound(&block_through_four_boxes(), 23.16);
}

#[test]
fn a_pattern_copy_flush_with_two_touching_boxes_makes_one_sound_solid() {
    let mut pd = two_boxes(0.0);
    block(&mut pd, 5, (0.3, 0.0), (1.3, 1.0), (2.0, 3.0), ADD);
    add(
        &mut pd,
        7,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(6)]),
            direction: Axis::world(WorldAxis::X),
            count: 2,
            spacing: 1.2,
        }),
    );
    assert_eq!(sound(&pd, 18.0).shape.solids().len(), 1);
}

#[test]
fn a_bar_revolved_into_one_of_two_tangent_pins_leaves_both_sound() {
    let mut pd = two_pins();
    add_bar(&mut pd, (1.5, 2.0));
    let built = pd.build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!(built.shape.is_valid());
}

#[test]
fn an_add_no_fuse_gets_right_says_so() {
    let mut pd = two_pins();
    add_bar(&mut pd, (0.0, 4.0));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(!built.shape.is_valid());
    let messages: Vec<&str> = built.warnings.iter().map(|w| &*w.message).collect();
    assert_eq!(
        messages,
        ["The result isn't a sound solid, so later steps and exports may fail."]
    );
}

/// How many warnings the last step of `pd` gives as a draft added to `bodies`, with a handle of it dragged or not.
fn draft_warnings(mut bodies: PersistentData, pd: &PersistentData, handle_drag: bool) -> usize {
    let [.., sketch, step] = pd.steps() else {
        panic!("the draft follows its sketch");
    };
    add(&mut bodies, sketch.id.as_u128(), sketch.operation.clone());
    let draft = Draft {
        item: step.clone(),
        origin: DraftOrigin::New(None),
        preview: true,
        history: Vec::new(),
        redo: Vec::new(),
    };
    let session = SessionData {
        handle_drag,
        draft: Some(draft),
        ..SessionData::default()
    };
    bodies.build_session(&session).warnings.len()
}

#[test]
fn a_handle_drag_leaves_the_check_to_the_release() {
    let mut unsound = two_pins();
    add_bar(&mut unsound, (0.0, 4.0));
    assert_eq!(draft_warnings(two_pins(), &unsound, true), 0);
    assert_eq!(draft_warnings(two_pins(), &unsound, false), 1);

    // The fuse shown during the drag loses a box, which must not read as adding nothing.
    let mut lost = two_boxes(1.0);
    block(&mut lost, 5, (1.0, 0.0), (3.0, 2.0), (2.0, 3.0), ADD);
    assert_eq!(draft_warnings(two_boxes(1.0), &lost, true), 0);
    assert_eq!(draft_warnings(two_boxes(1.0), &lost, false), 0);
}

#[test]
fn an_add_to_a_body_that_was_unsound_before_warns_of_nothing_new() {
    let mut pd = two_pins();
    add_bar(&mut pd, (0.0, 4.0));
    block(&mut pd, 7, (4.0, 0.0), (6.0, 2.0), (0.0, 2.0), NEW);
    block(&mut pd, 9, (3.0, 0.5), (5.0, 1.5), (-1.0, 0.0), ADD);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let steps: Vec<Uuid> = built.warnings.iter().map(|w| w.step).collect();
    assert_eq!(steps, [Uuid::from_u128(6)]);
}
