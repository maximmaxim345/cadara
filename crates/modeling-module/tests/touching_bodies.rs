//! Steps adding to and cutting two bodies that touch each other.

mod common;

use common::{add, rect_sketch, saved_before_joining, saved_part};
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::coil::{Coil, CoilSection, CoilSize};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::import::Import;
use modeling_module::operation::loft::{Loft, LoftEnd};
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::{CurveChain, Sweep};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{ProfileError, StepError, WalkError};
use modeling_module::topo::name::{NameTag, TopoName};
use occara::shape::Shape;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;
use uuid::Uuid;

const NEW: ExtrudeMode = ExtrudeMode::NewBody;
const ADD: ExtrudeMode = ExtrudeMode::Add;
const CUT: ExtrudeMode = ExtrudeMode::Subtract;

/// How close two faces lie that count as one wall seen from both sides.
const FLUSH: f64 = 2.5e-5;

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
    pin_at(pd, base, (x, 1.0), (0.0, 2.0), 1.0);
}

/// A pin of `radius` around the (x, y) `center` between the two heights `z`.
fn pin_at(pd: &mut PersistentData, base: u128, center: (f64, f64), z: (f64, f64), radius: f64) {
    let id = |i: u128| Uuid::from_u128(base * 100 + i);
    let center = SketchPoint {
        pos: Point2D::new(center.0, center.1),
        fixed: false,
    };
    let sketch = Sketch {
        plane: plane(z.0),
        points: vec![(id(0), center)],
        entities: vec![(
            id(1),
            SketchEntity::Circle {
                center: id(0),
                radius,
            },
        )],
        ..Sketch::default()
    };
    extrude(pd, base, sketch, z.1 - z.0, NEW);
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

/// `pd` built, also as saved before `Step::joins_touching`, which both have to give one sound solid of
/// `volume` and nothing to warn of. Only new steps have to leave no wall inside it.
fn sound(pd: &PersistentData, volume: f64) {
    for (new, pd) in [(true, pd.clone()), (false, saved_before_joining(pd))] {
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        assert!(built.shape.is_valid());
        assert_eq!(built.shape.solids().len(), 1);
        let made = built.shape.measures().unwrap().volume;
        assert!((made - volume).abs() < 1e-5 * volume, "{made} vs {volume}");
        assert!(!new || !built.shape.has_two_sided_face(FLUSH));
    }
}

#[test]
fn a_slab_flush_with_the_sides_of_two_touching_boxes_makes_one_sound_solid() {
    let mut pd = two_boxes(0.0);
    block(&mut pd, 5, (1.0, 0.0), (3.0, 2.0), (2.0, 3.0), ADD);
    sound(&pd, 20.0);
}

#[test]
fn a_slab_on_two_touching_boxes_loses_none_of_them() {
    let mut pd = two_boxes(1.0);
    block(&mut pd, 5, (1.0, 0.0), (3.0, 2.0), (2.0, 3.0), ADD);
    sound(&pd, 20.0);
}

#[test]
fn a_slab_around_the_tops_of_two_tangent_pins_joins_them() {
    let mut pd = two_pins();
    block(&mut pd, 5, (0.0, -0.5), (4.0, 2.5), (1.0, 2.0), ADD);
    sound(&pd, 12.0 + 2.0 * PI);
}

#[test]
fn a_slab_on_touching_boxes_beside_overlapping_ones_is_sound() {
    let mut pd = two_boxes(0.0);
    for (base, x) in [(7, 6.0), (9, 7.0)] {
        block(&mut pd, base, (x, 0.0), (x + 2.0, 2.0), (0.0, 2.0), NEW);
    }
    block(&mut pd, 5, (1.0, 0.0), (8.5, 2.0), (2.0, 3.0), ADD);
    sound(&pd, 16.0 + 12.0 + 15.0);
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
            points: vec![],
            closed: false,
            follows_turns: true,
            makes_planes: true,
            start: LoftEnd::default(),
            end: LoftEnd::default(),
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
            second: None,
        }),
    );
    sound(&pd, 18.0);
}

#[test]
fn a_bar_revolved_into_one_of_two_tangent_pins_leaves_both_sound() {
    let mut pd = two_pins();
    add_bar(&mut pd, (1.5, 2.0));
    for pd in [pd.clone(), saved_before_joining(&pd)] {
        let built = pd.build();
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        assert!(built.shape.is_valid());
    }
}

#[test]
fn copies_of_a_pin_stacked_beside_a_tangent_one_are_sound() {
    let mut pd = two_pins();
    let first = pd.build().bodies[0].id.clone();
    add(
        &mut pd,
        5,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Bodies {
                bodies: vec![first],
                new_body: false,
            },
            direction: Axis::world(WorldAxis::Z),
            count: 3,
            spacing: 1.0,
            second: None,
        }),
    );
    for pd in [pd.clone(), saved_before_joining(&pd)] {
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        assert!(built.shape.is_valid());
        assert!((built.shape.volume() - 6.0 * PI).abs() < 1e-5);
    }
}

/// The coil touches one of the pins from inside along a curve, which no fuse gets right.
#[test]
fn a_new_coil_refused_on_two_tangent_pins_leaves_them_like_a_saved_one() {
    let mut pd = two_pins();
    let axis = line_sketch(1.0, 500, (1.0, 0.7), (1.0, 3.7));
    add(&mut pd, 5, ModelingOperation::Sketch(axis));
    add(
        &mut pd,
        6,
        ModelingOperation::Coil(Coil {
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: Uuid::from_u128(5),
                    entity: Uuid::from_u128(502),
                },
                flip: false,
                oriented: false,
            }),
            diameter: 1.7,
            revolutions: 1.0,
            size: CoilSize::Pitch { pitch: 0.7 },
            section: CoilSection::Circle,
            section_size: 0.3,
            mode: ADD,
            profile: None,
        }),
    );
    // The slab shows whether the refused coil left the pins fit for a later step.
    block(&mut pd, 7, (0.0, -0.5), (4.0, 2.5), (1.0, 2.0), ADD);
    let (new, saved) = (pd.build(), saved_before_joining(&pd).build());
    assert_eq!(new.errors.len(), 1);
    assert_eq!(new.errors, saved.errors);
    for built in [new, saved] {
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        assert!(built.shape.is_valid());
        let volume = built.shape.volume();
        assert!((volume - (12.0 + 2.0 * PI)).abs() < 1e-5, "{volume}");
    }
}

#[test]
fn an_add_no_fuse_gets_right_says_so() {
    let mut pd = two_pins();
    add_bar(&mut pd, (0.0, 4.0));
    for pd in [pd.clone(), saved_before_joining(&pd)] {
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(!built.shape.is_valid());
        let messages: Vec<&str> = built.warnings.iter().map(|w| &*w.message).collect();
        assert_eq!(
            messages,
            ["The result isn't a sound solid, so later steps and exports may fail."]
        );
    }
}

/// How many solids, faces and edges `built` has, and a hash of the names of its faces and edges.
/// Rounding decides whether an edge another only touches is split there, so of an edge in pieces only the first counts.
fn counts_and_names(built: &BuiltModel) -> (usize, usize, usize, u64) {
    let first_piece = |edge: &Shape| {
        let name = built.names.name_of(edge);
        !name.is_some_and(|name| matches!(name.tag, NameTag::EdgeBetween { index: 1.. }))
    };
    let edges = built.shape.edges().map(|edge| Shape::from_edge(&edge));
    let edges: Vec<Shape> = edges.filter(first_piece).collect();
    let edge_count = edges.len();
    let mut names: Vec<String> = built
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .chain(edges)
        .map(|sub| serde_json::to_string(&built.names.name_of(&sub)).expect("a name serializes"))
        .collect();
    names.sort();
    // FNV-1a, which stays the same on every platform and Rust version.
    let hash = names
        .iter()
        .flat_map(|name| name.bytes().chain(*b"\n"))
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    (
        built.shape.solids().len(),
        built.shape.faces().count(),
        edge_count,
        hash,
    )
}

/// `pd` built, which has to give sound `solids` of `volume` altogether and nothing to warn of.
fn gives(pd: &PersistentData, solids: usize, volume: f64) {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!(built.shape.is_valid());
    assert_eq!(built.shape.solids().len(), solids);
    let made = built.shape.volume();
    assert!((made - volume).abs() < 1e-6 * volume, "{made} vs {volume}");
}

#[test]
fn a_cut_across_two_touching_boxes_of_unlike_height_lowers_both() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (2.0, 2.0), (0.0, 2.0), NEW);
    block(&mut pd, 3, (2.0, 0.0), (4.0, 2.0), (0.0, 3.0), NEW);
    block(&mut pd, 5, (-1.0, 0.0), (5.0, 2.0), (1.0, 3.0), CUT);
    gives(&pd, 2, 8.0);
}

#[test]
fn a_cut_across_the_tops_of_two_tangent_pins_lowers_both() {
    let mut pd = two_pins();
    block(&mut pd, 5, (0.0, -0.5), (4.0, 2.5), (1.0, 2.0), CUT);
    gives(&pd, 2, 2.0 * PI);
}

#[test]
fn a_cut_around_two_tangent_pins_fails_as_it_leaves_nothing() {
    let mut pd = two_pins();
    block(&mut pd, 5, (0.0, -0.5), (4.0, 2.5), (0.0, 2.0), CUT);
    let errors = pd.build().errors;
    assert!(
        matches!(
            errors.as_slice(),
            [StepError {
                error: WalkError::Profile(ProfileError::RemovesBody),
                ..
            }]
        ),
        "{errors:?}"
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
fn a_hole_on_the_seam_of_two_touching_boxes_drills_both() {
    let mut pd = two_boxes(0.0);
    add(
        &mut pd,
        5,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(2.0, 1.0)],
            kind: HoleKind::Simple { diameter: 0.4 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            size: None,
            thread: None,
            concentric: None,
            cylinder: None,
            along: None,
        }),
    );
    gives(&pd, 2, 16.0 - 0.08 * PI);
}

/// `Shape::volume` is off by 1% on what this cut leaves, which once passed for a wrong cut.
#[test]
fn a_twisted_cut_into_two_tangent_pins_keeps_the_names_it_had() {
    let mut pd = two_pins();
    let profile = rect_sketch(plane(1.0), 500, (1.2, 0.2), (2.0, 1.1));
    add(&mut pd, 5, ModelingOperation::Sketch(profile));
    let mut path = line_sketch(1.0, 600, (2.0, 1.0), (5.0, 1.0));
    let (sin, cos) = sketch_solver::math::sin_cos(0.5);
    let start = SketchPoint {
        pos: Point2D::new(5.0 - 3.0 * cos, 1.0 + 3.0 * sin),
        fixed: false,
    };
    path.points.push((Uuid::from_u128(603), start));
    path.entities = vec![(
        Uuid::from_u128(602),
        SketchEntity::Arc {
            center: Uuid::from_u128(601),
            start: Uuid::from_u128(603),
            end: Uuid::from_u128(600),
        },
    )];
    add(&mut pd, 6, ModelingOperation::Sketch(path));
    add(
        &mut pd,
        7,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: Uuid::from_u128(5),
            path_sketch: Uuid::from_u128(6),
            path: vec![Uuid::from_u128(602)],
            chain: true,
            mode: CUT,
            start_on_profile: true,
            twist: 0.6,
            ..Sweep::default()
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(counts_and_names(&built), (2, 13, 26, 0x1983_c4a8_7e68_ca9a));
}

#[test]
fn a_pattern_of_a_block_beside_a_pin_on_a_box_cuts_nothing_away() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (4.0, 2.0), (0.0, 2.0), NEW);
    pin_at(&mut pd, 3, (2.0, 1.0), (2.0, 4.0), 0.8);
    block(&mut pd, 5, (0.3, 0.5), (1.3, 1.5), (2.0, 4.5), ADD);
    add(
        &mut pd,
        7,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(6)]),
            direction: Axis::world(WorldAxis::X),
            count: 2,
            spacing: 1.2,
            second: None,
        }),
    );
    // The block reaches a segment of the pin, and below the pin's top its copy lies inside the pin.
    let segment = 0.64 * sketch_solver::math::acos(0.7 / 0.8) - 0.7 * (0.64_f64 - 0.49).sqrt();
    let blocks = 2.5 - 2.0 * segment + 0.5;
    gives(&pd, 1, 16.0 + 2.0 * 0.64 * PI + blocks);
}

#[test]
fn a_pattern_of_a_small_block_beside_a_large_pin_cuts_nothing_away() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (40.0, 20.0), (0.0, 20.0), NEW);
    pin_at(&mut pd, 3, (20.0, 10.0), (20.0, 22.0), 8.0);
    block(&mut pd, 5, (11.0, 9.0), (13.0, 11.0), (20.0, 22.5), ADD);
    let before = pd.build().shape.volume();
    add(
        &mut pd,
        7,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(6)]),
            direction: Axis::world(WorldAxis::X),
            count: 2,
            spacing: 1.2,
            second: None,
        }),
    );
    // Below the pin's top the copy lies inside the pin.
    gives(&pd, 1, before + 1.2);
}

/// A pin apart on a 40 x 20 x 20 box, both around the z axis, and a small block across the pin's side.
fn block_at_a_pin_on_a_box() -> PersistentData {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (-20.0, -10.0), (20.0, 10.0), (0.0, 20.0), NEW);
    pin_at(&mut pd, 3, (0.0, 0.0), (20.0, 40.0), 8.0);
    block(&mut pd, 5, (-8.5, -0.5), (-7.5, 0.5), (20.0, 22.5), ADD);
    pd
}

fn linear(steps: &[u128], count: u32, spacing: f64) -> Pattern {
    Pattern::Linear {
        source: PatternSource::Features(steps.iter().copied().map(Uuid::from_u128).collect()),
        direction: Axis::world(WorldAxis::X),
        count,
        spacing,
        second: None,
    }
}

fn circular(steps: &[u128], axis: WorldAxis, count: u32, angle: f64) -> Pattern {
    Pattern::Circular {
        source: PatternSource::Features(steps.iter().copied().map(Uuid::from_u128).collect()),
        axis: Axis::world(axis),
        count,
        angle,
    }
}

/// A mirror about the plane `x` along the x axis.
fn mirror(steps: &[u128], x: f64) -> Pattern {
    Pattern::Mirror {
        source: PatternSource::Features(steps.iter().copied().map(Uuid::from_u128).collect()),
        plane: SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::YZ)),
            distance: x,
        },
    }
}

/// `pd` with `pattern` as step 9, which has to leave everything as it is without a word.
fn changes_nothing(pd: &PersistentData, pattern: Pattern) {
    let one = pd.build();
    let mut pd = pd.clone();
    add(&mut pd, 9, ModelingOperation::Pattern(pattern));
    gives(&pd, 1, one.shape.volume());
    let built = pd.build();
    assert!(built.notes.is_empty(), "{:?}", built.notes);
    assert_eq!(counts_and_names(&built), counts_and_names(&one));
}

#[test]
fn a_pattern_copy_inside_a_pin_joined_to_a_box_changes_nothing() {
    let pd = block_at_a_pin_on_a_box();
    let mut bored = pd.clone();
    block(&mut bored, 7, (-8.4, -0.1), (-8.2, 0.1), (20.0, 22.5), CUT);
    for (pd, steps) in [(&pd, &[6][..]), (&bored, &[6, 8])] {
        changes_nothing(pd, linear(steps, 2, 1.2));
        changes_nothing(pd, linear(steps, 3, 5.0));
        changes_nothing(pd, mirror(steps, -7.0));
        // The turn about the y axis at the bottom lifts the copy over the middle of the pin's foot.
        changes_nothing(pd, circular(steps, WorldAxis::Y, 2, 0.37));
    }
    let volume = pd.build().shape.volume();
    let mut saved = pd;
    add(
        &mut saved,
        7,
        ModelingOperation::Pattern(linear(&[6], 2, 1.2)),
    );
    gives(&saved_before_joining(&saved), 1, volume);
}

#[test]
fn a_pattern_of_a_cut_through_a_pin_on_a_box_cuts_both() {
    let mut bodies = PersistentData::default();
    block(&mut bodies, 1, (-2.0, -2.0), (2.0, 2.0), (0.0, 2.0), NEW);
    pin_at(&mut bodies, 3, (0.0, 0.0), (2.0, 4.0), 0.8);
    let mut pd = bodies.clone();
    block(&mut pd, 5, (-0.9, -0.1), (-0.7, 0.1), (0.0, 4.0), CUT);
    let volume = |pd: &PersistentData| pd.build().shape.measures().unwrap().volume;
    let (before, one) = (volume(&bodies), volume(&pd));
    for (copies, pattern) in [
        (1.0, linear(&[6], 2, 0.5)),
        (3.0, circular(&[6], WorldAxis::Z, 4, TAU)),
    ] {
        let mut pd = pd.clone();
        add(&mut pd, 7, ModelingOperation::Pattern(pattern));
        gives(&pd, 2, one - copies * (before - one));
    }
}

#[test]
fn a_pattern_of_a_small_cut_through_two_large_bodies_cuts_both() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, -200.0), (400.0, 0.0), (-380.0, 20.0), NEW);
    block(&mut pd, 3, (0.0, 0.0), (400.0, 200.0), (-380.0, 20.0), NEW);
    block(&mut pd, 5, (-1.0, -1.0), (3.0, 1.0), (5.0, 24.0), CUT);
    add(&mut pd, 7, ModelingOperation::Pattern(linear(&[6], 2, 5.0)));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.measures().unwrap().volume;
    assert!((volume - 63_999_820.0).abs() < 0.1, "{volume}");
}

/// Two boxes of 40 x 40 x 10 side by side with a tab on one and a slot of the same size in the other.
fn tab_and_slot() -> PersistentData {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (40.0, 40.0), (0.0, 10.0), NEW);
    block(&mut pd, 3, (0.0, 40.0), (40.0, 80.0), (0.0, 10.0), NEW);
    block(&mut pd, 5, (5.0, 5.0), (10.0, 15.0), (10.0, 15.0), ADD);
    block(&mut pd, 7, (5.0, 45.0), (10.0, 55.0), (5.0, 10.0), CUT);
    pd
}

#[test]
fn a_pattern_of_a_tab_and_a_slot_of_one_size_copies_both() {
    let mut pd = tab_and_slot();
    let pattern = linear(&[6, 8], 2, 15.0);
    add(&mut pd, 9, ModelingOperation::Pattern(pattern));
    for pd in [&pd, &saved_before_joining(&pd)] {
        gives(pd, 2, 32_000.0);
        let mut volumes: Vec<f64> = pd
            .build()
            .shape
            .solids()
            .iter()
            .map(Shape::volume)
            .collect();
        volumes.sort_by(f64::total_cmp);
        assert!((volumes[0] - 15_500.0).abs() < 1e-3, "{volumes:?}");
    }
}

#[test]
fn a_pattern_of_a_block_far_smaller_than_the_plates_it_joins_copies_it() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (200.0, 200.0), (0.0, 25.0), NEW);
    block(&mut pd, 3, (0.0, 200.0), (200.0, 400.0), (0.0, 25.0), NEW);
    block(&mut pd, 5, (50.0, 198.0), (53.0, 201.0), (25.0, 29.0), ADD);
    let pattern = linear(&[6], 3, 20.0);
    add(&mut pd, 7, ModelingOperation::Pattern(pattern));
    for pd in [&pd, &saved_before_joining(&pd)] {
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let volume = built.shape.measures().unwrap().volume;
        assert!((volume - 2_000_108.0).abs() < 1e-3, "{volume}");
    }
}

/// A twisted column under a plate as a body of its own, with a block on its side up to the joint.
fn block_at_a_twisted_column_under_a_plate() -> PersistentData {
    let mut pd = PersistentData::default();
    let profile = rect_sketch(plane(0.0), 500, (-4.0, -4.0), (4.0, 4.0));
    add(&mut pd, 1, ModelingOperation::Sketch(profile));
    let path = line_sketch(0.0, 600, (0.0, 0.0), (0.0, 10.0));
    add(&mut pd, 2, ModelingOperation::Sketch(path));
    let column = Sweep {
        profile_sketch: Uuid::from_u128(1),
        path_sketch: Uuid::from_u128(2),
        path: vec![Uuid::from_u128(602)],
        mode: NEW,
        twist: 0.6,
        ..Sweep::default()
    };
    add(&mut pd, 3, ModelingOperation::Sweep(column));
    block(&mut pd, 4, (-6.0, -6.0), (6.0, 6.0), (10.0, 14.0), NEW);
    block(&mut pd, 6, (-7.0, -1.0), (-3.0, 1.0), (8.0, 10.0), ADD);
    pd
}

/// The counts and names are those main gave at 1b8a3654a.
#[test]
fn a_saved_pattern_at_a_twisted_sweep_keeps_its_names() {
    let mut pd = block_at_a_twisted_column_under_a_plate();
    add(
        &mut pd,
        9,
        ModelingOperation::Pattern(circular(&[7], WorldAxis::Z, 2, TAU)),
    );
    let built = saved_before_joining(&pd).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(counts_and_names(&built), (1, 22, 56, 0x32cc_6170_7ba3_bf01));
}

/// The counts and names are those main gave at 1b8a3654a.
#[test]
fn a_saved_pattern_of_a_boss_around_a_pin_keeps_its_names() {
    let around = circular(&[6], WorldAxis::Z, 4, TAU);
    let tilted = circular(&[6], WorldAxis::Y, 3, -TAU / 4.0);
    for (pattern, wanted) in [
        (around, (1, 25, 73, 0xb25e_fc16_a619_4fdb)),
        (tilted, (3, 27, 58, 0xb34a_4619_88f4_a892)),
    ] {
        let mut pd = PersistentData::default();
        block(&mut pd, 1, (-10.0, -10.0), (10.0, 10.0), (0.0, 20.0), NEW);
        pin_at(&mut pd, 3, (0.0, 0.0), (20.0, 40.0), 6.0);
        block(&mut pd, 5, (-9.0, -2.0), (-4.0, 2.0), (18.0, 24.0), ADD);
        add(&mut pd, 7, ModelingOperation::Pattern(pattern));
        let built = saved_before_joining(&pd).build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert_eq!(counts_and_names(&built), wanted);
    }
}

/// `data/touching-bodies.log` holds two boxes side by side and a narrower slab across their seam, written by
/// main at 1b8a3654a, which built the counts and names below.
#[test]
fn a_part_saved_before_joining_builds_and_names_as_before() {
    let pd = saved_part(include_bytes!("data/touching-bodies.log"));
    let built = pd.build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!(built.shape.has_two_sided_face(FLUSH));
    assert_eq!(counts_and_names(&built), (1, 17, 41, 0xc80c_46c2_bce7_ffae));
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

#[test]
fn a_copy_outside_a_pin_on_a_box_is_named_after_the_block() {
    let mut pd = block_at_a_pin_on_a_box();
    add(&mut pd, 9, ModelingOperation::Pattern(mirror(&[6], 0.0)));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let named = |step: u128| -> Vec<TopoName> {
        let faces = built.shape.faces().map(|face| Shape::from_face(&face));
        faces
            .filter_map(|face| built.names.name_of(&face).cloned())
            .filter(|name| name.step == Uuid::from_u128(step))
            .collect()
    };
    let (block, copy) = (named(6), named(9));
    assert_eq!((block.len(), copy.len()), (4, 4));
    for name in &copy {
        assert!(
            matches!(name.parents.as_slice(), [face] if block.contains(face)),
            "{name:?}"
        );
    }
}

/// A project with one attached file.
struct Attached(Arc<project::Attachment>);

impl ProjectInputs for Attached {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Some(Arc::clone(&self.0))
    }
}

/// The volume of [`wavy_disc`], from the area inside the cubic pieces of its spline.
const DISC: f64 = 12_566.860_7;

/// `data/wavy-disc.step`, 10 mm tall with a side along one closed spline of 24 pieces, 20 mm around the z axis
/// on average.
fn wavy_disc() -> (Attached, PersistentData) {
    let reg = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut changes = project::ChangeBuilder::from(&project);
    let attachment = changes.add_attachment(include_bytes!("data/wavy-disc.step").to_vec());
    project.apply_changes(changes, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let files = Attached(Arc::clone(view.attachment(attachment).unwrap()));
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Import(Import {
            attachment,
            file_name: "wavy-disc.step".into(),
            placed_as_written: true,
            part: None,
            names: None,
            format: modeling_module::operation::import::FileFormat::Step,
        }),
    );
    (files, pd)
}

/// [`wavy_disc`] and a box of 4000 mm³ on it as a body of its own.
fn wavy_disc_under_a_box() -> (Attached, PersistentData) {
    let (files, mut pd) = wavy_disc();
    block(&mut pd, 2, (-10.0, -10.0), (10.0, 10.0), (10.0, 20.0), NEW);
    (files, pd)
}

/// `pd` built, also as saved before `Step::joins_touching`, which both have to give `solids` of `volume` and
/// nothing to warn of. The new one is returned.
fn measured(files: &Attached, pd: &PersistentData, solids: usize, volume: f64) -> BuiltModel {
    let [new, _] = [pd.clone(), saved_before_joining(pd)].map(|pd| {
        let built = pd.build_with(files);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        assert!(built.shape.is_valid());
        assert_eq!(built.shape.solids().len(), solids);
        let made = built.shape.measures().unwrap().volume;
        assert!((made - volume).abs() < 1e-6 * volume, "{made} vs {volume}");
        built
    });
    new
}

#[test]
fn a_cut_through_a_body_with_a_spline_side_warns_of_nothing() {
    let (files, mut pd) = wavy_disc_under_a_box();
    block(&mut pd, 4, (-4.0, -4.0), (4.0, 4.0), (5.0, 22.0), CUT);
    measured(&files, &pd, 2, DISC + 4000.0 - 64.0 * 15.0);
}

#[test]
fn an_add_across_a_body_with_a_spline_side_leaves_no_wall() {
    let (files, mut pd) = wavy_disc_under_a_box();
    block(&mut pd, 4, (-26.0, -2.0), (26.0, 2.0), (9.0, 11.0), ADD);
    // The bar lies 1 mm deep in the disc and 1 mm deep in the box.
    let shared = 170.658_460 + 80.0;
    let built = measured(&files, &pd, 1, DISC + 4000.0 + 416.0 - shared);
    assert!(!built.shape.has_two_sided_face(FLUSH));
}

#[test]
fn a_pattern_across_two_bodies_with_spline_sides_keeps_them() {
    let (files, mut pd) = wavy_disc();
    let disc = pd.build_with(&files).bodies[0].id.clone();
    let stacked = Pattern::Linear {
        source: PatternSource::Bodies {
            bodies: vec![disc],
            new_body: true,
        },
        direction: Axis::world(WorldAxis::Z),
        count: 2,
        spacing: 10.0,
        second: None,
    };
    add(&mut pd, 2, ModelingOperation::Pattern(stacked));
    block(&mut pd, 4, (12.0, -3.0), (22.0, 3.0), (6.0, 14.0), ADD);
    let copies = circular(&[5], WorldAxis::Z, 3, TAU);
    add(&mut pd, 6, ModelingOperation::Pattern(copies));
    // What the block and its two copies have outside the discs, each 8 mm tall.
    let added = 8.0 * (5.522_360 + 5.493_605 + 5.433_886);
    measured(&files, &pd, 1, 2.0 * DISC + added);
}
