// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;
use common::{add, assert_numbered_apart, bottle, rect_sketch};
use modeling_module::body::{Body, BodyId, PieceMark};
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::coil::{Coil, CoilSection, CoilSize};
use modeling_module::operation::datum::{DatumChange, DatumKind, DatumPlane};
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::import::Import;
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::scale::{Scale, ScaleCenter};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::split::{Split, SplitChange, SplitTool};
use modeling_module::operation::sweep::Sweep;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, Create, Delete, ModelingTransaction, PersistentData,
};
use modeling_module::placement::Placement;
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::step_error::{
    MoveError, PlaneError, ScaleError, SplitError, StepWarning, WalkError,
};
use modeling_module::topo::name::{NameTag, SplitSide, SubshapeKind, TopoRef};
use module::DataSection;
use occara::shape::Shape;
use occara::step::{Content, Product};
use std::f64::consts::PI;
use std::sync::Arc;
use uuid::Uuid;

const DATUM: u128 = 10;
const SPLIT: u128 = 20;
const LATER: u128 = 30;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn extrude(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    extrude_by(sketch, ExtrudeExtent::Blind { depth }, mode)
}

fn extrude_by(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent,
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// A box from `min` to `max` on XY extruded `depth` up as a new body, built from steps `base` and `base + 1`.
fn block(pd: &mut PersistentData, base: u128, min: (f64, f64), max: (f64, f64), depth: f64) {
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), base * 100, min, max);
    add(pd, base, ModelingOperation::Sketch(sketch));
    add(pd, base + 1, extrude(base, depth, ExtrudeMode::NewBody));
}

/// A cylinder of radius `radius` around (`x`, 0) from XY up to `depth` as a new body.
fn rod(pd: &mut PersistentData, base: u128, x: f64, radius: f64, depth: f64) {
    rod_on(pd, base, SketchPlane::World(Plane::XY), x, radius, depth);
}

fn rod_on(
    pd: &mut PersistentData,
    base: u128,
    plane: SketchPlane,
    x: f64,
    radius: f64,
    depth: f64,
) {
    circle(pd, base, plane, (x, 0.0), radius);
    add(pd, base + 1, extrude(base, depth, ExtrudeMode::NewBody));
}

/// A sketch of one circle as step `step`.
fn circle(pd: &mut PersistentData, step: u128, plane: SketchPlane, at: (f64, f64), radius: f64) {
    let center = id(step * 100);
    let pos = Point2D::new(at.0, at.1);
    let sketch = Sketch {
        plane,
        points: vec![(center, SketchPoint { pos, fixed: false })],
        entities: vec![(id(step * 100 + 1), SketchEntity::Circle { center, radius })],
        ..Sketch::default()
    };
    add(pd, step, ModelingOperation::Sketch(sketch));
}

fn datum(pd: &mut PersistentData, plane: Plane, offset: f64) {
    datum_as(pd, DATUM, plane, offset);
}

fn datum_as(pd: &mut PersistentData, step: u128, plane: Plane, offset: f64) {
    add(
        pd,
        step,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(plane),
            offset,
            ..DatumPlane::default()
        }),
    );
}

fn move_datum(pd: &mut PersistentData, offset: f64) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(DATUM),
        change: ModelingChange::Datum(DatumChange::SetOffset(offset)),
    });
}

fn split(pd: &mut PersistentData, bodies: Vec<BodyId>, tool: SplitTool) {
    let tool = Some(tool);
    add(pd, SPLIT, ModelingOperation::Split(Split { bodies, tool }));
}

/// A 10 by 4 by 4 block split 3 mm along x by a datum plane.
fn split_bar() -> (PersistentData, BodyId) {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (10.0, 4.0), 4.0);
    datum(&mut pd, Plane::YZ, 3.0);
    let bar = pd.build().bodies[0].id.clone();
    split(&mut pd, vec![bar.clone()], SplitTool::Datum(id(DATUM)));
    (pd, bar)
}

fn bounds(shape: &Shape) -> [f64; 6] {
    let (min, max) = shape.bounding_box().expect("the shape has bounds");
    [min[0], min[1], min[2], max[0], max[1], max[2]]
}

fn body<'a>(built: &'a BuiltModel, id: &BodyId) -> &'a Body {
    let found = built.bodies.iter().find(|b| b.id == *id);
    found.expect("the body is in the model")
}

/// The body of `built` other than `kept`.
fn other<'a>(built: &'a BuiltModel, kept: &BodyId) -> &'a Body {
    let [other] = built
        .bodies
        .iter()
        .filter(|b| b.id != *kept)
        .collect::<Vec<_>>()[..]
    else {
        panic!("{} bodies", built.bodies.len());
    };
    other
}

#[track_caller]
fn assert_sound(built: &BuiltModel, volumes: &[f64]) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let mut made: Vec<f64> = built.bodies.iter().map(|b| b.shape.volume()).collect();
    let mut expected = volumes.to_vec();
    made.sort_by(f64::total_cmp);
    expected.sort_by(f64::total_cmp);
    assert!(
        made.len() == expected.len()
            && made
                .iter()
                .zip(&expected)
                .all(|(a, b)| (a - b).abs() < 1e-3),
        "{made:?}, expected {expected:?}"
    );
    assert!(built.bodies.iter().all(|b| b.shape.is_valid()));
    assert_named_apart(built);
}

/// Every face, edge and vertex has a name no other one has.
#[track_caller]
fn assert_named_apart(built: &BuiltModel) {
    assert_numbered_apart(built);
    let subshapes = (built.shape.faces().map(|f| Shape::from_face(&f)))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .chain(built.shape.vertices().map(|v| Shape::from_vertex(&v)));
    for sub in subshapes {
        let name = built.names.name_of(&sub).expect("every subshape is named");
        assert_eq!(built.names.resolve(name).len(), 1, "{name:?}");
    }
}

/// A reference to the face or edge of `built` whose bounds are `at`.
fn reference_at(
    built: &BuiltModel,
    subshapes: impl IntoIterator<Item = Shape>,
    at: [f64; 6],
) -> TopoRef {
    let sub = subshapes
        .into_iter()
        .find(|sub| {
            let found = bounds(sub);
            found.iter().zip(&at).all(|(a, b)| (a - b).abs() < 1e-3)
        })
        .expect("a subshape lies there");
    let reference = built.names.reference(&sub, &built.shape);
    reference.expect("the subshape is named")
}

fn edge_at(built: &BuiltModel, at: [f64; 6]) -> TopoRef {
    let edges = built.shape.edges().map(|e| Shape::from_edge(&e));
    reference_at(built, edges, at)
}

fn face_at(built: &BuiltModel, at: [f64; 6]) -> TopoRef {
    let faces = built.shape.faces().map(|f| Shape::from_face(&f));
    reference_at(built, faces, at)
}

fn wall_of(built: &BuiltModel, id: &BodyId) -> TopoRef {
    let wall = body(built, id)
        .shape
        .faces()
        .find(|face| face.surface().as_plane().is_none())
        .expect("the body has a curved wall");
    let reference = (built.names).reference(&Shape::from_face(&wall), &built.shape);
    reference.expect("the wall is named")
}

#[test]
fn an_origin_plane_splits_a_body_into_two_parts() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (-3.0, 0.0), (7.0, 4.0), 4.0);
    let bar = pd.build().bodies[0].clone();
    split(&mut pd, vec![bar.id.clone()], SplitTool::World(Plane::YZ));
    let built = pd.build();
    assert_sound(&built, &[48.0, 112.0]);
    let kept = body(&built, &bar.id);
    assert_eq!(kept.number, bar.number);
    assert!(bounds(&kept.shape)[0].abs() < 1e-3, "front of the plane");
    let off = other(&built, &bar.id);
    assert_eq!(off.id.step, id(SPLIT));
    assert_eq!(off.number, bar.number + 1);
}

#[test]
fn the_piece_in_front_stays_the_body_whichever_piece_is_larger() {
    let (mut pd, bar) = split_bar();
    let off = other(&pd.build(), &bar).id.clone();
    for (offset, front) in [(3.0, 112.0), (8.0, 32.0), (1.0, 144.0)] {
        move_datum(&mut pd, offset);
        let built = pd.build();
        assert_sound(&built, &[front, 160.0 - front]);
        assert!((body(&built, &bar).shape.volume() - front).abs() < 1e-6);
        assert_eq!(other(&built, &bar).id, off);
    }
}

#[test]
fn another_tool_keeps_the_ids_of_the_pieces_with_the_same_ends() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (10.0, 4.0), 4.0);
    block(&mut pd, 3, (0.0, 20.0), (6.0, 21.0), 1.0);
    let built = pd.build();
    let [bar, small] = [0, 1].map(|n| built.bodies[n].id.clone());
    let end = face_at(&built, [6.0, 20.0, 0.0, 6.0, 21.0, 1.0]);
    datum(&mut pd, Plane::YZ, 3.0);
    split(&mut pd, vec![bar.clone()], SplitTool::Datum(id(DATUM)));
    let off = |pd: &PersistentData, volumes: [f64; 3]| {
        let built = pd.build();
        assert_sound(&built, &volumes);
        body(&built, &bar);
        let off = built.bodies.iter().find(|b| b.id != bar && b.id != small);
        off.expect("the bar is cut").id.clone()
    };
    let by_datum = off(&pd, [48.0, 112.0, 6.0]);
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SPLIT),
        change: ModelingChange::Split(SplitChange::SetTool(Some(SplitTool::Face(Box::new(end))))),
    });
    assert_eq!(off(&pd, [96.0, 64.0, 6.0]), by_datum);
}

#[test]
fn a_boss_added_to_the_far_end_keeps_the_ids_of_the_pieces() {
    let (mut pd, bar) = split_bar();
    let off = other(&pd.build(), &bar).id.clone();
    let above = SketchPlane::World(Plane::XY).with_offset(1.0);
    let boss = rect_sketch(above, 500, (-2.0, 1.0), (1.0, 3.0));
    // The ids sort before and after those of the bar.
    for (n, operation) in [
        (5, ModelingOperation::Sketch(boss)),
        (0, extrude(5, 2.0, ExtrudeMode::Add)),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: id(n),
            before: Some(id(DATUM)),
            name: format!("Boss {n}"),
            operation,
            part_number: None,
            folder: None,
            joins_touching: true,
        }));
    }
    let built = pd.build();
    assert_sound(&built, &[56.0, 112.0]);
    assert_eq!(other(&built, &bar).id, off);
}

/// The volume the kernel gives at a fixed number of points per face is off by 8 % for these pieces.
#[test]
fn a_spring_splits_across_its_wire() {
    let mut pd = PersistentData::default();
    let spring = Coil {
        axis: Some(Axis::world(WorldAxis::Z)),
        diameter: 40.0,
        revolutions: 4.0,
        size: CoilSize::Pitch { pitch: 6.0 },
        section: CoilSection::Circle,
        section_size: 1.5,
        mode: ExtrudeMode::NewBody,
        profile: None,
    };
    add(&mut pd, 3, ModelingOperation::Coil(spring));
    let spring = pd.build().bodies[0].id.clone();
    datum(&mut pd, Plane::XY, 1.0);
    split(&mut pd, vec![spring.clone()], SplitTool::Datum(id(DATUM)));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.bodies.iter().all(|b| b.shape.is_valid()));
    assert!((bounds(&other(&built, &spring).shape)[5] - 1.0).abs() < 1e-3);
}

/// A round bar 2 mm thick swept 30 mm up from the origin, a quarter turn around (15, 0, 30) and
/// 20 mm along x, built from steps 1 to 3. The arc's center lies a little off, as drawing it leaves it, so the
/// kernel sweeps splines instead of cylinders and a torus.
fn bent_bar(pd: &mut PersistentData) {
    let sketch = |plane, points: &[(u128, f64, f64)], entities: Vec<(u128, SketchEntity)>| {
        let point = |&(n, x, y): &(u128, f64, f64)| {
            let pos = Point2D::new(x, y);
            (id(n), SketchPoint { pos, fixed: false })
        };
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(plane),
            points: points.iter().map(point).collect(),
            entities: entities.into_iter().map(|(n, e)| (id(n), e)).collect(),
            ..Sketch::default()
        })
    };
    let section = SketchEntity::Circle {
        center: id(100),
        radius: 1.0,
    };
    let section = sketch(Plane::XY, &[(100, 0.0, 0.0)], vec![(101, section)]);
    add(pd, 1, section);
    let line = |start, end| SketchEntity::Line {
        start: id(start),
        end: id(end),
    };
    let arc = SketchEntity::Arc {
        center: id(204),
        start: id(202),
        end: id(201),
    };
    let path = sketch(
        Plane::XZ,
        &[
            (200, 0.0, 0.0),
            (201, 0.0, 30.0),
            (202, 15.0, 45.0),
            (203, 35.0, 45.0),
            (204, 15.00001, 30.0),
        ],
        vec![(210, line(200, 201)), (211, arc), (212, line(202, 203))],
    );
    add(pd, 2, path);
    add(
        pd,
        3,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: id(1),
            regions: RegionSelection::All,
            path_sketch: id(2),
            path: vec![id(210), id(211), id(212)],
            mode: ExtrudeMode::Add,
            start_on_profile: true,
            ..Sweep::default()
        }),
    );
}

/// The kernel's own volumes of these pieces don't add up to that of the bar.
#[test]
fn a_bar_swept_along_a_drawn_bend_splits_everywhere() {
    let mut pd = PersistentData::default();
    bent_bar(&mut pd);
    let bar = pd.build().bodies[0].id.clone();
    let turn = PI / 2.0 * 15.0;
    // The length of the bar in front of each plane, half of it for the one it lies in lengthwise.
    for (plane, offset, front) in [
        (Plane::XY, 10.0, 20.0 + turn + 20.0),
        (Plane::YZ, 25.0, 10.0),
        (Plane::XZ, 0.0, (30.0 + turn + 20.0) / 2.0),
    ] {
        let mut pd = pd.clone();
        datum(&mut pd, plane, offset);
        split(&mut pd, vec![bar.clone()], SplitTool::Datum(id(DATUM)));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{plane:?}: {:?}", built.errors);
        assert_eq!(built.bodies.len(), 2);
        assert!(built.bodies.iter().all(|b| b.shape.is_valid()));
        let volume = body(&built, &bar).shape.measures().unwrap().volume;
        assert!((volume - PI * front).abs() < 1e-3, "{plane:?}: {volume}");
    }
}

#[test]
fn a_flat_face_of_another_body_splits_past_its_own_edges() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (10.0, 4.0), 4.0);
    block(&mut pd, 3, (0.0, 20.0), (1.0, 21.0), 1.0);
    let built = pd.build();
    let bar = built.bodies[0].id.clone();
    let top = face_at(&built, [0.0, 20.0, 1.0, 1.0, 21.0, 1.0]);
    split(&mut pd, vec![bar.clone()], SplitTool::Face(Box::new(top)));
    let built = pd.build();
    assert_sound(&built, &[40.0, 120.0, 1.0]);
    assert!((bounds(&body(&built, &bar).shape)[2] - 1.0).abs() < 1e-3);
}

#[test]
fn a_curved_face_of_another_body_splits_along_its_whole_surface() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (-5.0, -5.0), (5.0, 5.0), 4.0);
    rod(&mut pd, 3, 0.0, 2.0, 1.0);
    let built = pd.build();
    let (plate, rod) = (built.bodies[0].id.clone(), built.bodies[1].id.clone());
    let wall = wall_of(&built, &rod);
    split(
        &mut pd,
        vec![plate.clone()],
        SplitTool::Face(Box::new(wall)),
    );
    let built = pd.build();
    let core = PI * 4.0 * 4.0;
    assert_sound(&built, &[400.0 - core, core, PI * 4.0]);
    assert!((body(&built, &plate).shape.volume() - (400.0 - core)).abs() < 1e-3);
}

#[test]
fn a_face_of_the_body_itself_keeps_the_body_behind_it() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (10.0, 10.0), 2.0);
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), 300, (4.0, 4.0), (6.0, 6.0));
    add(&mut pd, 3, ModelingOperation::Sketch(sketch));
    add(&mut pd, 4, extrude(3, 5.0, ExtrudeMode::Add));
    let built = pd.build();
    let plate = built.bodies[0].id.clone();
    let top = face_at(&built, [0.0, 0.0, 2.0, 10.0, 10.0, 2.0]);
    split(&mut pd, vec![plate.clone()], SplitTool::Face(Box::new(top)));
    let built = pd.build();
    assert_sound(&built, &[200.0, 12.0]);
    assert!((body(&built, &plate).shape.volume() - 200.0).abs() < 1e-6);
    assert_eq!(
        built.bodies[0].shape.faces().count(),
        6,
        "the top is one face"
    );
}

#[test]
fn several_bodies_split_at_once_and_a_missed_one_stays_whole() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (10.0, 4.0), 4.0);
    block(&mut pd, 3, (2.0, 10.0), (6.0, 14.0), 1.0);
    block(&mut pd, 5, (20.0, 0.0), (22.0, 1.0), 1.0);
    datum(&mut pd, Plane::YZ, 3.0);
    let ids: Vec<BodyId> = pd.build().bodies.iter().map(|b| b.id.clone()).collect();
    let mut both = pd.clone();
    split(&mut both, ids[..2].to_vec(), SplitTool::Datum(id(DATUM)));
    assert_sound(&both.build(), &[48.0, 112.0, 4.0, 12.0, 2.0]);

    split(&mut pd, ids.clone(), SplitTool::Datum(id(DATUM)));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 5);
    assert_eq!(built.warnings.len(), 1);
    assert!((body(&built, &ids[2]).shape.volume() - 2.0).abs() < 1e-6);
}

#[test]
fn a_plane_past_every_body_fails_and_leaves_them_whole() {
    let (mut pd, bar) = split_bar();
    for offset in [30.0, 10.0] {
        move_datum(&mut pd, offset);
        let built = pd.build();
        assert_eq!(built.errors.len(), 1);
        assert_eq!(built.errors[0].error, WalkError::Split(SplitError::Misses));
        assert_eq!(built.bodies.len(), 1);
        assert!((body(&built, &bar).shape.volume() - 160.0).abs() < 1e-6);
    }
}

/// A housing lying along x, its front wall leaning 3 degrees, on a plate, with a round boss from 5 mm
/// in front of the wall back into it. The plane x = 0 mirrors all of it.
fn housing(pd: &mut PersistentData) -> BodyId {
    let top = 40.0_f64.mul_add(3.0_f64.to_radians().tan(), -35.0);
    let corners = [(-35.0, 0.0), (35.0, 0.0), (35.0, 40.0), (top, 40.0)];
    let outline = Sketch {
        plane: SketchPlane::World(Plane::YZ),
        points: (0..)
            .zip(corners)
            .map(|(n, (x, y))| {
                let pos = Point2D::new(x, y);
                (id(100 + n), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..4)
            .map(|n| {
                let (start, end) = (id(100 + n), id(100 + (n + 1) % 4));
                (id(110 + n), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    };
    add(pd, 1, ModelingOperation::Sketch(outline));
    let along = ExtrudeExtent::Symmetric { depth: 120.0 };
    add(pd, 2, extrude_by(1, along, ExtrudeMode::NewBody));
    let plate = rect_sketch(
        SketchPlane::World(Plane::XY),
        300,
        (-74.0, -49.0),
        (74.0, 49.0),
    );
    add(pd, 3, ModelingOperation::Sketch(plate));
    add(pd, 4, extrude(3, 6.0, ExtrudeMode::Add));
    datum_as(pd, 5, Plane::XZ, 40.0);
    circle(pd, 6, SketchPlane::Datum(id(5)), (0.0, 20.0), 15.0);
    add(pd, 7, extrude(6, -10.0, ExtrudeMode::Add));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 1);
    built.bodies[0].id.clone()
}

/// The kernel finds no whole cut line on the leaning wall for a plane exactly through the middle,
/// where the wall's edge around the boss ends in the plane.
#[test]
fn a_housing_with_a_boss_on_its_leaning_wall_splits_through_the_middle() {
    let mut pd = PersistentData::default();
    let housing = housing(&mut pd);
    let whole = pd.build().bodies[0].shape.measures().unwrap().volume;
    split(&mut pd, vec![housing], SplitTool::World(Plane::YZ));
    let built = pd.build();
    assert_sound(&built, &[whole / 2.0, whole / 2.0]);
}

#[test]
fn a_split_whose_plane_or_body_is_gone_says_so() {
    let error = |step: u128| {
        let (mut pd, _) = split_bar();
        pd.apply(ModelingTransaction::Delete(Delete {
            id: id(step),
            name: String::new(),
        }));
        let built = pd.build();
        built.errors.into_iter().find(|e| e.step == id(SPLIT))
    };
    assert_eq!(
        error(DATUM).map(|e| e.error),
        Some(WalkError::Split(SplitError::Tool(PlaneError::MissingDatum)))
    );
    assert_eq!(
        error(2).map(|e| e.error),
        Some(WalkError::Split(SplitError::MissingBody))
    );
}

/// A closed outline on XY through `corners`, each with the id its point and the line after it are made of, extruded 1 up.
fn prism(pd: &mut PersistentData, corners: &[(u128, (f64, f64))]) -> BodyId {
    let next = corners.iter().cycle().skip(1);
    let sketch = Sketch {
        points: corners
            .iter()
            .map(|&(n, (x, y))| {
                let pos = Point2D::new(x, y);
                (id(100 + n), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: corners
            .iter()
            .zip(next)
            .map(|((n, _), (m, _))| {
                let (start, end) = (id(100 + n), id(100 + m));
                (id(200 + n), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    };
    add(pd, 1, ModelingOperation::Sketch(sketch));
    add(pd, 2, extrude(1, 1.0, ExtrudeMode::NewBody));
    pd.build().bodies[0].id.clone()
}

/// The outline of a comb with its spine from y 6 to y 8 and three teeth, 2 mm wide with 2 mm between them, down to y `ends`.
fn comb_outline(ends: [f64; 3]) -> Vec<(u128, (f64, f64))> {
    let [a, b, c] = ends;
    let corners = [
        (0.0, a),
        (2.0, a),
        (2.0, 6.0),
        (4.0, 6.0),
        (4.0, b),
        (6.0, b),
        (6.0, 6.0),
        (8.0, 6.0),
        (8.0, c),
        (10.0, c),
        (10.0, 8.0),
        (0.0, 8.0),
    ];
    (0..).zip(corners).collect()
}

fn comb(pd: &mut PersistentData) -> BodyId {
    prism(pd, &comb_outline([0.0; 3]))
}

/// A comb of `ends` split at `y`, its teeth in front.
fn split_comb(ends: [f64; 3], y: f64) -> (PersistentData, BodyId) {
    let mut pd = PersistentData::default();
    let comb = prism(&mut pd, &comb_outline(ends));
    // XZ looks along -y.
    datum(&mut pd, Plane::XZ, -y);
    split(&mut pd, vec![comb.clone()], SplitTool::Datum(id(DATUM)));
    (pd, comb)
}

/// The body of `built` that starts at `x` and ends before `y`.
fn tooth(built: &BuiltModel, x: f64, y: f64) -> &Body {
    let tooth = built.bodies.iter().find(|b| {
        let at = bounds(&b.shape);
        (at[0] - x).abs() < 1e-3 && at[4] < y + 1e-3
    });
    tooth.expect("the tooth is a body")
}

/// The face `at` cut from the tooth at `x`, and its two upright edges.
fn cut_picks(built: &BuiltModel, x: f64, y: f64) -> (TopoRef, Vec<TopoRef>) {
    let solid = &tooth(built, x, y).shape;
    let reference = |sub: Shape| {
        let reference = built.names.reference(&sub, &built.shape);
        reference.expect("the subshape is named")
    };
    let flat = |sub: &Shape| {
        let at = bounds(sub);
        (at[1] - y).abs() < 1e-3 && (at[4] - y).abs() < 1e-3
    };
    let faces: Vec<Shape> = solid.faces().map(|f| Shape::from_face(&f)).collect();
    let edges: Vec<Shape> = solid.edges().map(|e| Shape::from_edge(&e)).collect();
    let face = faces
        .into_iter()
        .find(flat)
        .expect("the tooth has a cut face");
    let uprights = edges.into_iter().filter(|edge| {
        let at = bounds(edge);
        flat(edge) && at[5] - at[2] > 0.5
    });
    (reference(face), uprights.map(reference).collect())
}

/// What `pick` finds in `built`: where it starts along x, `None` when it finds nothing.
fn found_at(built: &BuiltModel, pick: &TopoRef) -> Option<f64> {
    Some(bounds(built.names.resolve_single(pick)?)[0])
}

/// `pick` finds nothing in `built` that lies outside of the tooth from `x`, or says that it was repaired.
#[track_caller]
fn assert_never_jumps(built: &BuiltModel, pick: &TopoRef, x: f64) {
    if let Some(at) = found_at(built, pick) {
        let warned =
            built.names.found_by_fingerprint(pick) || built.names.repaired_by_neighbors(pick);
        assert!(
            warned || (x - 1e-3..x + 2.0 + 1e-3).contains(&at),
            "the pick jumped from {x} to {at}: {:?}",
            pick.name
        );
    }
}

fn move_up(pd: &mut PersistentData, body: &BodyId) {
    add(
        pd,
        LATER,
        ModelingOperation::Move(MoveBody {
            body: Some(body.clone()),
            pivot: [0.0; 3],
            placement: Placement {
                translation: [0.0, 0.0, 5.0],
                rotation_deg: [0.0; 3],
            },
            align: None,
        }),
    );
}

#[test]
fn a_piece_that_disappears_hands_nothing_to_the_next_one() {
    // The plane first passes all three teeth, then the shorter middle one.
    let (mut pd, comb) = split_comb([0.0, 2.0, 0.0], 3.0);
    let built = pd.build();
    let ids = [0.0, 4.0, 8.0].map(|x| tooth(&built, x, 3.0).id.clone());
    assert_eq!(ids[0], comb);
    let picks = [0.0, 4.0, 8.0].map(|x| cut_picks(&built, x, 3.0));
    move_up(&mut pd, &ids[1]);
    let fillets: Vec<PersistentData> = picks
        .iter()
        .map(|(_, uprights)| {
            let mut pd = pd.clone();
            let fillet = Fillet {
                radius: 0.25,
                target: FilletTarget::Edges(uprights.clone()),
                more_sets: vec![],
                end: None,
            };
            add(&mut pd, LATER + 1, ModelingOperation::Fillet(fillet));
            pd
        })
        .collect();
    for pd in &fillets {
        assert!(pd.build().errors.is_empty(), "{:?}", pd.build().errors);
    }

    move_datum(&mut pd, -1.0);
    let built = pd.build();
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::Move(MoveError::MissingBody)]);
    assert_eq!(tooth(&built, 0.0, 1.0).id, comb);
    let last = tooth(&built, 8.0, 1.0);
    assert_eq!(last.id, ids[2]);
    assert!(bounds(&last.shape)[2].abs() < 1e-3, "it didn't move");
    assert_eq!(found_at(&built, &picks[0].0), Some(0.0));
    assert_eq!(found_at(&built, &picks[2].0).map(f64::round), Some(8.0));
    let middle = std::iter::once(&picks[1].0).chain(&picks[1].1);
    for pick in middle {
        assert_never_jumps(&built, pick, 4.0);
    }

    for (tooth, mut pd) in fillets.into_iter().enumerate() {
        move_datum(&mut pd, -1.0);
        let built = pd.build();
        let failed = built.errors.iter().any(|e| e.step == id(LATER + 1));
        assert_eq!(failed, tooth == 1, "tooth {tooth}: {:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    }
}

#[test]
fn when_the_part_disappears_the_next_piece_carries_it_on_and_no_cut_face_jumps() {
    let (mut pd, comb) = split_comb([2.0, 0.0, 0.0], 3.0);
    let built = pd.build();
    let last = tooth(&built, 8.0, 3.0).id.clone();
    let picks = [0.0, 4.0, 8.0].map(|x| cut_picks(&built, x, 3.0));
    move_datum(&mut pd, -1.0);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(tooth(&built, 4.0, 1.0).id, comb);
    assert_eq!(tooth(&built, 8.0, 1.0).id, last);
    assert_eq!(found_at(&built, &picks[1].0).map(f64::round), Some(4.0));
    assert_eq!(found_at(&built, &picks[2].0).map(f64::round), Some(8.0));
    for (x, (face, uprights)) in [0.0, 4.0, 8.0].iter().zip(&picks) {
        for pick in std::iter::once(face).chain(uprights) {
            assert_never_jumps(&built, pick, *x);
        }
    }
}

/// A comb whose spine lies in front of the plane at `y` and stays the part, its teeth up to y `ends` behind it.
fn teeth_behind(ends: [f64; 3], y: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let outline: Vec<_> = comb_outline(ends.map(|end| 8.0 - end))
        .into_iter()
        .map(|(n, (x, y))| (n, (x, 8.0 - y)))
        .collect();
    let comb = prism(&mut pd, &outline);
    datum(&mut pd, Plane::XZ, -y);
    split(&mut pd, vec![comb], SplitTool::Datum(id(DATUM)));
    pd
}

#[test]
fn a_piece_alone_on_its_side_is_not_taken_for_another_one() {
    // Only the first tooth reaches past the plane, then all, then only the last.
    let first = teeth_behind([7.0, 5.0, 5.0], 6.0).build();
    let all = teeth_behind([7.0, 7.0, 7.0], 6.0).build();
    let last = teeth_behind([5.0, 5.0, 7.0], 6.0).build();
    let behind = |built: &BuiltModel, x: f64| {
        let tooth = built.bodies.iter().find(|b| {
            let at = bounds(&b.shape);
            (at[0] - x).abs() < 1e-3 && (at[1] - 6.0).abs() < 1e-3
        });
        tooth.expect("the tooth is a body").id.clone()
    };
    assert_eq!(behind(&first, 0.0), behind(&all, 0.0));
    assert_eq!(behind(&last, 8.0), behind(&all, 8.0));
    assert_ne!(behind(&first, 0.0), behind(&last, 8.0));
    for face in first.bodies[1].shape.faces() {
        let pick = first
            .names
            .reference(&Shape::from_face(&face), &first.shape);
        assert_never_jumps(&last, &pick.expect("the face is named"), 0.0);
    }
}

#[test]
fn a_piece_keeps_its_id_and_picks_while_the_plane_passes_other_features() {
    // The outline comes first, then the holes, whose ids sort before and after it.
    for base in [50, 900] {
        let mut pd = PersistentData::default();
        let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (30.0, 4.0));
        for n in 0..5u32 {
            let (center, radius) = (id(base + 2 * u128::from(n)), 0.5);
            let pos = Point2D::new(f64::from(n).mul_add(-5.0, 25.0), 2.0);
            sketch
                .points
                .push((center, SketchPoint { pos, fixed: false }));
            let circle = SketchEntity::Circle { center, radius };
            sketch
                .entities
                .push((id(base + 2 * u128::from(n) + 1), circle));
        }
        let region = build_profile(id(1), &sketch)
            .region_containing(Point2D::new(0.1, 0.1))
            .expect("the plate is a region")
            .clone();
        add(&mut pd, 1, ModelingOperation::Sketch(sketch));
        let ModelingOperation::Extrude(mut plate) = extrude(1, 1.0, ExtrudeMode::NewBody) else {
            unreachable!("it is an extrude");
        };
        plate.regions = RegionSelection::Regions(vec![RegionRef {
            boundary: region.key.boundary.clone(),
            key: region.key,
            probe: region.probe,
            pattern: None,
            accepted: Vec::new(),
            must_keep_half: true,
            whole_sketch: false,
        }]);
        add(&mut pd, 2, ModelingOperation::Extrude(plate));
        let plate = pd.build().bodies[0].id.clone();
        datum(&mut pd, Plane::YZ, 2.0);
        split(&mut pd, vec![plate.clone()], SplitTool::Datum(id(DATUM)));
        let built = pd.build();
        let off = other(&built, &plate).id.clone();
        let edge = edge_at(&built, [0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        for x in [2.0, 7.5, 12.5, 17.5, 22.5, 28.0, 10.0, 1.0] {
            move_datum(&mut pd, x);
            let built = pd.build();
            assert!(built.errors.is_empty(), "{x}: {:?}", built.errors);
            assert_eq!(other(&built, &plate).id, off, "{x}");
            assert_eq!(found_at(&built, &edge), Some(0.0), "{x}");
        }
    }
}

#[test]
fn when_the_face_a_piece_is_known_by_goes_its_picks_find_no_other_piece() {
    let (pd, _) = split_comb([0.0, 2.0, 0.0], 3.0);
    let built = pd.build();
    let gone = tooth(&built, 4.0, 3.0).id.clone();
    let (face, uprights) = cut_picks(&built, 4.0, 3.0);
    // The middle tooth ends in a point now.
    let mut outline = comb_outline([0.0, 2.0, 0.0]);
    outline.splice(4..6, [(50, (4.0, 2.5)), (51, (5.0, 1.5)), (52, (6.0, 2.5))]);
    let mut pd = PersistentData::default();
    let comb = prism(&mut pd, &outline);
    datum(&mut pd, Plane::XZ, -3.0);
    split(&mut pd, vec![comb], SplitTool::Datum(id(DATUM)));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 4);
    assert!(built.bodies.iter().all(|b| b.id != gone));
    for pick in std::iter::once(&face).chain(&uprights) {
        assert_never_jumps(&built, pick, 4.0);
    }
}

#[test]
fn a_fillet_in_front_of_a_split_leaves_the_pieces_their_names() {
    let (mut pd, _) = split_comb([0.0, 2.0, 0.0], 3.0);
    let built = pd.build();
    let before: Vec<BodyId> = built.bodies.iter().map(|b| b.id.clone()).collect();
    let (face, _) = cut_picks(&built, 4.0, 3.0);
    let mut whole = PersistentData::default();
    prism(&mut whole, &comb_outline([0.0, 2.0, 0.0]));
    let whole = whole.build();
    let edges = vec![
        edge_at(&whole, [4.0, 2.0, 0.0, 4.0, 2.0, 1.0]),
        edge_at(&whole, [6.0, 2.0, 0.0, 6.0, 2.0, 1.0]),
    ];
    let radius = 0.5;
    let target = FilletTarget::Edges(edges);
    pd.apply(ModelingTransaction::Create(Create {
        // Sorts before every other step.
        id: id(0),
        before: Some(id(DATUM)),
        name: "Fillet 1".into(),
        operation: ModelingOperation::Fillet(Fillet {
            radius,
            target,
            more_sets: vec![],
            end: None,
        }),
        part_number: None,
        folder: None,
        joins_touching: true,
    }));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let after: Vec<BodyId> = built.bodies.iter().map(|b| b.id.clone()).collect();
    assert_eq!(after, before);
    assert_eq!(found_at(&built, &face).map(f64::round), Some(4.0));
}

struct Files(Arc<project::Attachment>);

impl ProjectInputs for Files {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Some(Arc::clone(&self.0))
    }
}

/// A part that imports the STEP file `text`.
fn imported(text: String) -> (PersistentData, Files) {
    let modules = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut change = project::ChangeBuilder::from(&project);
    let attachment = change.add_attachment(text.into_bytes());
    project
        .apply_changes(change, &modules)
        .expect("an attachment applies");
    let view = project.create_view(&modules).expect("the project opens");
    let file = view.attachment(attachment).expect("the file is attached");
    let mut pd = PersistentData::default();
    let file_name = "plate.step".into();
    let import = Import {
        attachment,
        file_name,
        placed_as_written: true,
        part: None,
        names: None,
        format: modeling_module::operation::import::FileFormat::Step,
    };
    add(&mut pd, 1, ModelingOperation::Import(import));
    (pd, Files(Arc::clone(file)))
}

#[test]
fn an_imported_body_that_is_unsound_already_splits() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (-10.0, -3.0), (10.0, 3.0), 1.0);
    rod(&mut pd, 3, 0.0, 2.0, 6.0);
    pd.apply(ModelingTransaction::Edit {
        step_id: id(4),
        change: ModelingChange::Extrude(ExtrudeChange::SetMode(Some(ExtrudeMode::Add))),
    });
    let plate = Product {
        name: "Plate".into(),
        content: Content::Part(pd.build().shape.clone(), None),
    };
    let file = occara::step::write(&plate).expect("the plate exports");
    let file = String::from_utf8(file).expect("a STEP file is text");
    // One circle turned around, as faulty exporters write it.
    let (mut pd, files, whole) = file
        .match_indices("EDGE_CURVE")
        .filter_map(|(at, _)| {
            let flag = at + file[at..].find(".T.")?;
            let mut turned = file.clone();
            turned.replace_range(flag..flag + 3, ".F.");
            let (pd, files) = imported(turned);
            let whole = pd.build_with(&files).bodies.first()?.clone();
            (!whole.shape.is_valid()).then_some((pd, files, whole))
        })
        .next()
        .expect("a turned edge makes the body unsound");
    datum(&mut pd, Plane::YZ, -7.0);
    split(&mut pd, vec![whole.id.clone()], SplitTool::Datum(id(DATUM)));
    let built = pd.build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    assert!((other(&built, &whole.id).shape.volume() - 18.0).abs() < 1e-3);
}

/// A half disc of radius `radius` around (0, 0, `z`) on XZ turned about Z as `mode`, built from steps `base` and `base + 1`.
fn ball(pd: &mut PersistentData, base: u128, z: f64, radius: f64, mode: ExtrudeMode) {
    let point = |n: u128, x: f64, y: f64| {
        let pos = Point2D::new(x, y);
        (id(base * 100 + n), SketchPoint { pos, fixed: false })
    };
    let line = id(base * 100 + 10);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: vec![
            point(0, 0.0, z),
            point(1, 0.0, z - radius),
            point(2, 0.0, z + radius),
        ],
        entities: vec![
            (
                line,
                SketchEntity::Line {
                    start: id(base * 100 + 2),
                    end: id(base * 100 + 1),
                },
            ),
            (
                id(base * 100 + 11),
                SketchEntity::Arc {
                    center: id(base * 100),
                    start: id(base * 100 + 1),
                    end: id(base * 100 + 2),
                },
            ),
        ],
        ..Sketch::default()
    };
    add(pd, base, ModelingOperation::Sketch(sketch));
    add(
        pd,
        base + 1,
        ModelingOperation::Revolve(Revolve {
            sketch_id: id(base),
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: id(base),
                    entity: line,
                },
                flip: false,
                oriented: false,
            }),
            angle: std::f64::consts::TAU,
            mode,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
}

#[test]
fn a_ball_cut_from_the_inside_of_a_block_stays_the_block_by_the_wall_facing_it() {
    let mut pd = PersistentData::default();
    // A half ball pocket in the top of one block, at (0, 0, 4).
    block(&mut pd, 1, (-5.0, -5.0), (5.0, 5.0), 4.0);
    ball(&mut pd, 3, 4.0, 2.0, ExtrudeMode::Subtract);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let pocket = built.bodies[0].id.clone();
    let wall = wall_of(&built, &pocket);
    block(&mut pd, 6, (-4.0, -4.0), (4.0, 4.0), 8.0);
    let around = other(&pd.build(), &pocket).clone();
    split(
        &mut pd,
        vec![around.id.clone()],
        SplitTool::Face(Box::new(wall)),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 3);
    let core = PI * 4.0 / 3.0 * 8.0;
    let kept = body(&built, &around.id);
    assert_eq!(kept.number, around.number);
    let volume = kept.shape.volume();
    assert!((volume - core).abs() < 1e-3, "{volume}, expected {core}");
}

#[test]
fn every_piece_of_a_comb_is_a_part_that_keeps_its_id() {
    let mut pd = PersistentData::default();
    let comb = comb(&mut pd);
    // XZ looks along -y, so this lies at y = 3.
    datum(&mut pd, Plane::XZ, -3.0);
    split(&mut pd, vec![comb.clone()], SplitTool::Datum(id(DATUM)));
    let built = pd.build();
    assert_sound(&built, &[6.0, 6.0, 6.0, 38.0]);
    let places = |built: &BuiltModel| -> Vec<(BodyId, i64)> {
        let mut places: Vec<(BodyId, i64)> = built
            .bodies
            .iter()
            .map(|b| {
                let at = bounds(&b.shape);
                #[allow(clippy::cast_possible_truncation)]
                (b.id.clone(), (at[0] + at[3]).round() as i64)
            })
            .collect();
        places.sort();
        places
    };
    let before = places(&built);
    move_datum(&mut pd, -5.0);
    let built = pd.build();
    assert_sound(&built, &[10.0, 10.0, 10.0, 26.0]);
    assert_eq!(places(&built), before);
}

#[test]
fn a_pick_made_before_a_split_is_put_in_front_of_it_still_resolves() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (10.0, 4.0), 4.0);
    datum(&mut pd, Plane::YZ, 3.0);
    let built = pd.build();
    let bar = built.bodies[0].id.clone();
    // One upright edge of either piece, and one the cut divides.
    let edges = vec![
        edge_at(&built, [0.0, 0.0, 0.0, 0.0, 0.0, 4.0]),
        edge_at(&built, [10.0, 0.0, 0.0, 10.0, 0.0, 4.0]),
        edge_at(&built, [0.0, 4.0, 4.0, 10.0, 4.0, 4.0]),
    ];
    let fillet = Fillet {
        radius: 0.5,
        target: FilletTarget::Edges(edges),
        more_sets: vec![],
        end: None,
    };
    add(&mut pd, LATER, ModelingOperation::Fillet(fillet));
    assert!(pd.build().errors.is_empty());
    pd.apply(ModelingTransaction::Create(Create {
        id: id(SPLIT),
        before: Some(id(LATER)),
        name: "Split 1".into(),
        operation: ModelingOperation::Split(Split {
            bodies: vec![bar.clone()],
            tool: Some(SplitTool::Datum(id(DATUM))),
        }),
        part_number: None,
        folder: None,
        joins_touching: true,
    }));
    let built = pd.build();
    let corner = (1.0 - PI / 4.0) * 0.25;
    // The divided edge stays with the piece in front.
    let back = corner.mul_add(-4.0, 48.0);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let volume = other(&built, &bar).shape.volume();
    assert!((volume - back).abs() < 1e-3, "{volume}, expected {back}");
    assert_eq!(body(&built, &bar).shape.faces().count(), 8);
}

#[test]
fn picks_on_both_pieces_survive_later_edits() {
    let (mut pd, bar) = split_bar();
    let built = pd.build();
    // An upright edge each piece had before, and one edge of each cut face.
    let edges = vec![
        edge_at(&built, [0.0, 0.0, 0.0, 0.0, 0.0, 4.0]),
        edge_at(&built, [10.0, 0.0, 0.0, 10.0, 0.0, 4.0]),
    ];
    let cut = |side: SplitSide| {
        let piece = match side {
            SplitSide::Front => body(&built, &bar),
            SplitSide::Back => other(&built, &bar),
        };
        let edge = piece
            .shape
            .edges()
            .map(|e| Shape::from_edge(&e))
            .find(|e| {
                let at = [3.0, 4.0, 0.0, 3.0, 4.0, 4.0];
                bounds(e).iter().zip(&at).all(|(a, b)| (a - b).abs() < 1e-3)
            })
            .expect("the cut has an upright edge");
        built
            .names
            .reference(&edge, &built.shape)
            .expect("the edge is named")
    };
    let edges = [edges, vec![cut(SplitSide::Front), cut(SplitSide::Back)]].concat();
    let fillet = Fillet {
        radius: 0.5,
        target: FilletTarget::Edges(edges),
        more_sets: vec![],
        end: None,
    };
    add(&mut pd, LATER, ModelingOperation::Fillet(fillet));
    let corner = (1.0 - PI / 4.0) * 0.25;
    let check = |pd: &PersistentData, front: f64, back: f64, height: f64| {
        let built = pd.build();
        let filleted = |area: f64| (2.0 * corner).mul_add(-height, area * height);
        assert_sound(&built, &[filleted(front), filleted(back)]);
        let volume = body(&built, &bar).shape.volume();
        assert!((volume - filleted(front)).abs() < 1e-3, "{volume}");
    };
    check(&pd, 28.0, 12.0, 4.0);
    move_datum(&mut pd, 8.0);
    check(&pd, 8.0, 32.0, 4.0);
    pd.apply(ModelingTransaction::Edit {
        step_id: id(2),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: 6.0,
        })),
    });
    check(&pd, 8.0, 32.0, 6.0);
}

#[test]
fn later_steps_reach_the_piece_split_off_and_fail_once_the_split_is_gone() {
    let (mut pd, bar) = split_bar();
    let off = other(&pd.build(), &bar).id.clone();
    add(
        &mut pd,
        LATER,
        ModelingOperation::Move(MoveBody {
            body: Some(off.clone()),
            pivot: [0.0; 3],
            placement: Placement {
                translation: [-5.0, 0.0, 0.0],
                rotation_deg: [0.0; 3],
            },
            align: None,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((bounds(&body(&built, &off).shape)[0] + 5.0).abs() < 1e-3);
    pd.apply(ModelingTransaction::Delete(Delete {
        id: id(SPLIT),
        name: String::new(),
    }));
    let errors = pd.build().errors;
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].error, WalkError::Move(MoveError::MissingBody));
}

#[test]
fn a_split_split_again_keeps_names_apart() {
    let (mut pd, bar) = split_bar();
    let ids: Vec<BodyId> = pd.build().bodies.iter().map(|b| b.id.clone()).collect();
    add(
        &mut pd,
        LATER,
        ModelingOperation::Split(Split {
            bodies: ids,
            tool: Some(SplitTool::Datum(id(LATER - 1))),
        }),
    );
    pd.apply(ModelingTransaction::Create(Create {
        id: id(LATER - 1),
        before: Some(id(LATER)),
        name: "Datum 2".into(),
        operation: ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 1.0,
            ..DatumPlane::default()
        }),
        part_number: None,
        folder: None,
        joins_touching: true,
    }));
    let built = pd.build();
    assert_sound(&built, &[12.0, 36.0, 28.0, 84.0]);
    assert!((body(&built, &bar).shape.volume() - 84.0).abs() < 1e-6);
}

#[test]
fn the_cut_faces_are_named_after_their_side() {
    let (pd, bar) = split_bar();
    let built = pd.build();
    let cut = |body: &Body| {
        let mut tags: Vec<NameTag> = body
            .shape
            .faces()
            .filter_map(|f| built.names.name_of(&Shape::from_face(&f)))
            .map(|name| name.untwined().tag)
            .filter(|tag| matches!(tag, NameTag::SplitCut { .. }))
            .collect();
        assert_eq!(tags.len(), 1);
        tags.remove(0)
    };
    let tag = |side| NameTag::SplitCut { side, index: None };
    assert_eq!(cut(body(&built, &bar)), tag(SplitSide::Front));
    assert_eq!(cut(other(&built, &bar)), tag(SplitSide::Back));
}

#[test]
fn a_revolved_body_splits_through_its_axis_and_seam_and_by_its_own_wall() {
    let whole = bottle(1, 2);
    let built = whole.build();
    let id_of = built.bodies[0].id.clone();
    let volume = built.bodies[0].shape.volume();
    for plane in [Plane::YZ, Plane::XZ] {
        let mut pd = whole.clone();
        split(&mut pd, vec![id_of.clone()], SplitTool::World(plane));
        assert_sound(&pd.build(), &[volume / 2.0, volume / 2.0]);
    }
    // The core behind the neck's wall runs down to the bottom.
    let core = PI * 64.0 * 80.0;
    let wall = built
        .shape
        .faces()
        .find(|face| face.cylinder_radius().is_some_and(|r| r < 10.0))
        .expect("the bottle has a neck");
    let wall = built
        .names
        .reference(&Shape::from_face(&wall), &built.shape)
        .expect("the wall is named");
    let mut pd = whole;
    split(
        &mut pd,
        vec![id_of.clone()],
        SplitTool::Face(Box::new(wall)),
    );
    let built = pd.build();
    assert_sound(&built, &[core, volume - core]);
    assert!((body(&built, &id_of).shape.volume() - core).abs() < 1e-3);
}

#[test]
fn a_split_depends_on_its_bodies_and_its_datum() {
    let (pd, _) = split_bar();
    for step in [1, 2, DATUM] {
        assert!(pd.dependents(&[id(step)]).contains(&id(SPLIT)), "{step}");
    }
    assert!(pd.order_blocker(3..4, 2).is_some());
}

#[test]
fn a_split_without_a_tool_or_bodies_changes_nothing() {
    let (mut pd, bar) = split_bar();
    for (change, back) in [
        (SplitChange::SetTool(None), {
            SplitChange::SetTool(Some(SplitTool::Datum(id(DATUM))))
        }),
        (
            SplitChange::SetBodies(vec![]),
            SplitChange::SetBodies(vec![bar]),
        ),
    ] {
        let edit = |change| ModelingTransaction::Edit {
            step_id: id(SPLIT),
            change: ModelingChange::Split(change),
        };
        pd.apply(edit(change));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert_eq!(built.bodies.len(), 1);
        pd.apply(edit(back));
        assert_eq!(pd.build().bodies.len(), 2);
    }
}

/// A split of `outline` at `y` by a datum on XZ, which looks along -y.
fn split_outline(outline: &[(u128, (f64, f64))], y: f64) -> (PersistentData, BodyId) {
    let mut pd = PersistentData::default();
    let whole = prism(&mut pd, outline);
    datum(&mut pd, Plane::XZ, -y);
    split(&mut pd, vec![whole.clone()], SplitTool::Datum(id(DATUM)));
    (pd, whole)
}

fn numbered(corners: &[(f64, f64)]) -> Vec<(u128, (f64, f64))> {
    (0..).zip(corners.iter().copied()).collect()
}

#[test]
fn the_part_stays_on_its_front_piece_when_the_cut_passes_one_of_its_faces() {
    // The shoulder of the left tooth at y 4 is the first line drawn.
    let teeth = [
        (2.0, 4.0),
        (3.0, 4.0),
        (3.0, 8.0),
        (5.0, 8.0),
        (5.0, 0.0),
        (7.0, 0.0),
        (7.0, 10.0),
        (0.0, 10.0),
        (0.0, 0.0),
        (2.0, 0.0),
    ];
    let (mut pd, part) = split_outline(&numbered(&teeth), 6.0);
    let kept = tooth(&pd.build(), 5.0, 6.0).id.clone();
    assert_eq!(kept, part, "the end of the right tooth was drawn first");
    let left = tooth(&pd.build(), 0.0, 6.0).id.clone();
    move_datum(&mut pd, -3.0);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(tooth(&built, 5.0, 3.0).id, part);
    assert_eq!(tooth(&built, 0.0, 3.0).id, left);
}

#[test]
fn the_part_stays_on_its_front_piece_when_a_step_before_the_split_takes_a_shared_face_off_it() {
    let (mut pd, comb) = split_comb([0.0; 3], 3.0);
    let ids = |built: &BuiltModel| [0.0, 4.0, 8.0].map(|x| tooth(built, x, 3.0).id.clone());
    let before = ids(&pd.build());
    assert_eq!(before[0], comb);
    // The whole top of the first tooth goes 0.5 down.
    let above = SketchPlane::World(Plane::XY).with_offset(0.5);
    let lower = rect_sketch(above, 500, (-1.0, -1.0), (2.0, 6.0));
    for (n, operation) in [
        (5, ModelingOperation::Sketch(lower)),
        (6, extrude(5, 2.0, ExtrudeMode::Subtract)),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: id(n),
            before: Some(id(DATUM)),
            name: format!("Lower {n}"),
            operation,
            part_number: None,
            folder: None,
            joins_touching: true,
        }));
    }
    let built = pd.build();
    assert_sound(&built, &[3.0, 6.0, 6.0, 35.0]);
    assert_eq!(ids(&built), before);
}

/// A bar from y 0 to y 2 with two pointed teeth up to y `tips`, split at y 6 in front of the tips.
fn pointed_teeth(tips: [f64; 2]) -> PersistentData {
    let [left, right] = tips;
    let outline = [
        (0.0, 0.0),
        (6.0, 0.0),
        (6.0, 2.0),
        (5.0, right),
        (4.0, 2.0),
        (2.0, 2.0),
        (1.0, left),
        (0.0, 2.0),
    ];
    split_outline(&numbered(&outline), 6.0).0
}

/// The body of `built` past y 6 whose tip lies at `x`.
fn tip(built: &BuiltModel, x: f64) -> &Body {
    let tip = built.bodies.iter().find(|b| {
        let at = bounds(&b.shape);
        at[1] > 6.0 - 1e-3 && (f64::midpoint(at[0], at[3]) - x).abs() < 1e-3
    });
    tip.expect("the tip is a body")
}

#[test]
fn the_tip_of_a_pointed_tooth_is_not_taken_for_another_one() {
    let left = pointed_teeth([7.0, 5.0]).build();
    let off = tip(&left, 1.0).id.clone();
    let mut right = pointed_teeth([5.0, 7.0]);
    assert_ne!(tip(&right.build(), 5.0).id, off);
    move_up(&mut right, &off);
    let errors: Vec<WalkError> = right.build().errors.into_iter().map(|e| e.error).collect();
    assert_eq!(errors, [WalkError::Move(MoveError::MissingBody)]);
    let both = pointed_teeth([7.0, 7.0]).build();
    assert_eq!(tip(&both, 1.0).id, off);
    assert_ne!(tip(&both, 5.0).id, off);
}

/// A 10 x 10 x 4 box split by a plane turned from XY by `slant` about the line at `along` degrees in
/// it, one past the corner farthest behind it, and the id of the corner.
fn corner_cut_off(along: f64, slant: f64) -> BodyId {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (10.0, 10.0), 4.0);
    let whole = pd.build().bodies[0].id.clone();
    let (y, x) = along.to_radians().sin_cos();
    let point = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    let (start, end) = (id(701), id(702));
    let line = Sketch {
        points: vec![(start, point(0.0, 0.0)), (end, point(x, y))],
        entities: vec![(id(710), SketchEntity::Line { start, end })],
        ..Sketch::default()
    };
    add(&mut pd, 7, ModelingOperation::Sketch(line));
    let axis = Axis {
        reference: AxisRef::SketchLine {
            sketch: id(7),
            entity: id(710),
        },
        flip: false,
        oriented: false,
    };
    let turned = DatumPlane {
        base: SketchPlane::World(Plane::XY),
        kind: DatumKind::Angle {
            axis: Some(axis),
            angle: slant.to_radians(),
        },
        ..DatumPlane::default()
    };
    add(&mut pd, 8, ModelingOperation::Datum(turned));
    let built = pd.build();
    let (_, frame) = (built.datum_frames.iter())
        .find(|(datum, _)| *datum == id(8))
        .expect("the datum builds");
    let behind = (0..8)
        .map(|n| {
            let at = |bit: u32, size: f64| if n >> bit & 1 == 0 { 0.0 } else { size };
            frame.normal.x * at(0, 10.0)
                + frame.normal.y * at(1, 10.0)
                + frame.normal.z * at(2, 4.0)
        })
        .fold(f64::INFINITY, f64::min);
    let from = frame.normal.x * frame.origin.x
        + frame.normal.y * frame.origin.y
        + frame.normal.z * frame.origin.z;
    let moved = DatumPlane {
        base: SketchPlane::Datum(id(8)),
        offset: behind + 1.0 - from,
        ..DatumPlane::default()
    };
    add(&mut pd, DATUM, ModelingOperation::Datum(moved));
    split(&mut pd, vec![whole.clone()], SplitTool::Datum(id(DATUM)));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let corner = other(&built, &whole);
    assert!(corner.shape.volume() < 10.0);
    assert_named_apart(&built);
    corner.id.clone()
}

#[test]
fn a_corner_cut_off_a_box_is_not_taken_for_another_one() {
    // Upright cuts leave the corner its upright edge, slanted ones only its vertex.
    for (slants, kind) in [
        (&[90.0][..], SubshapeKind::Edge),
        (&[55.0, 125.0], SubshapeKind::Vertex),
    ] {
        let turns = slants.iter().flat_map(|&slant| {
            [45.0, 135.0, 225.0, 315.0].map(|along| corner_cut_off(along, slant))
        });
        let corners: Vec<BodyId> = turns.collect();
        for (n, corner) in corners.iter().enumerate() {
            let known_by = corner.seed.as_ref().and_then(|seed| seed.parents.last());
            assert_eq!(known_by.map(|name| name.kind), Some(kind));
            assert!(!corners[..n].contains(corner), "{n}: {corner:?}");
        }
        assert_eq!(
            corner_cut_off(40.0, slants[0]),
            corners[0],
            "turned a little"
        );
    }
}

/// The cut faces of the spine of a comb split at y `y`, by the teeth they lie on.
fn spine_picks(built: &BuiltModel, y: f64) -> Vec<TopoRef> {
    let spine = built.bodies.iter().find(|b| bounds(&b.shape)[4] > 7.0);
    let mut cut: Vec<Shape> = (spine.expect("the spine is a body").shape.faces())
        .map(|f| Shape::from_face(&f))
        .filter(|face| {
            let at = bounds(face);
            (at[1] - y).abs() < 1e-3 && (at[4] - y).abs() < 1e-3
        })
        .collect();
    cut.sort_by(|a, b| bounds(a)[0].total_cmp(&bounds(b)[0]));
    let reference = |face| built.names.reference(face, &built.shape);
    let picks = cut.iter().map(|face| reference(face).expect("it is named"));
    picks.collect()
}

#[test]
fn a_pick_on_a_cut_face_never_jumps_to_the_next_one_of_its_piece() {
    let (pd, _) = split_comb([0.0, 2.0, 0.0], 3.0);
    let picks = spine_picks(&pd.build(), 3.0);
    assert_eq!(picks.len(), 3);
    let mut shorter = pd.clone();
    move_datum(&mut shorter, -1.0);
    // The first tooth is gone, then all but one.
    let two = split_comb([4.0, 2.0, 0.0], 3.0).0;
    let one = split_comb([4.0, 4.0, 0.0], 3.0).0;
    for (pd, here) in [
        (&shorter, [true, false, true]),
        (&two, [false, true, true]),
        (&one, [false, false, true]),
    ] {
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        for ((pick, x), here) in picks.iter().zip([0.0, 4.0, 8.0]).zip(here) {
            if here {
                assert_eq!(found_at(&built, pick).map(f64::round), Some(x));
                assert!(!built.names.found_by_fingerprint(pick), "{x}");
            } else {
                assert_never_jumps(&built, pick, x);
            }
        }
    }
    // Both ways round, with one cut face each time.
    let last = spine_picks(&one.build(), 3.0);
    let first = split_comb([0.0, 4.0, 4.0], 3.0).0.build();
    assert_never_jumps(&first, &last[0], 8.0);
}

#[test]
fn a_tenon_on_a_cut_face_fails_or_warns_when_the_cut_leaves_its_tooth() {
    let (mut pd, comb) = split_comb([0.0, 2.0, 0.0], 3.0);
    let picks = spine_picks(&pd.build(), 3.0);
    let tenon = Extrude {
        sketch_id: Uuid::nil(),
        faces: vec![picks[1].clone()],
        extent: ExtrudeExtent::Blind { depth: 0.5 },
        picked_mode: Some(ExtrudeMode::Add),
        faces_oriented: true,
        ends_on_plane: true,
        ..Extrude::default()
    };
    add(&mut pd, LATER, ModelingOperation::Extrude(tenon));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_ne!(tooth(&built, 0.0, 3.0).id, tooth(&built, 8.0, 3.0).id);
    move_datum(&mut pd, -1.0);
    let built = pd.build();
    let at_tenon = |step: Uuid| step == id(LATER);
    assert!(
        built.errors.iter().any(|e| at_tenon(e.step))
            || built.warnings.iter().any(|w| at_tenon(w.step)),
        "{comb:?}"
    );
}

/// A bar up to y 10, stepped at its upper end from y `ends`, split at y 5 with the upper piece behind.
fn stepped_bar(ends: [f64; 2]) -> (PersistentData, BodyId) {
    let [left, right] = ends;
    let outline = [
        (0.0, 0.0),
        (4.0, 0.0),
        (4.0, right),
        (2.0, right),
        (2.0, left),
        (0.0, left),
    ];
    split_outline(&numbered(&outline), 5.0)
}

#[test]
fn a_piece_is_found_by_any_face_of_its_own_when_another_one_is_farther_from_the_cut() {
    let (pd, bar) = stepped_bar([10.0, 8.0]);
    let before = pd.build();
    let off = other(&before, &bar);
    let picks: Vec<(TopoRef, Shape)> = [SubshapeKind::Face, SubshapeKind::Edge]
        .into_iter()
        .flat_map(|kind| subshapes(&off.shape, kind))
        .map(|sub| (before.names.reference(&sub, &before.shape).unwrap(), sub))
        .collect();
    let (mut pd, _) = stepped_bar([10.0, 11.0]);
    let after = pd.build();
    let now = other(&after, &bar).id.clone();
    assert_ne!(now, off.id, "the other end is farther now");
    assert_eq!(after.body(&off.id).map(|b| &b.id), Some(&now));
    for (pick, sub) in &picks {
        let live = after.names.resolve_or_twins(&pick.name);
        assert_eq!(live.len(), 1, "{:?}", pick.name);
        // Only the ends moved, along y.
        for i in [0, 2, 3, 5] {
            let (was, is) = (bounds(sub)[i], bounds(&live[0].shape)[i]);
            assert!((was - is).abs() < 1e-3, "{i}: {was} {is} {:?}", pick.name);
        }
        let found = subshapes(&other(&after, &bar).shape, pick.name.kind);
        assert!(found.iter().any(|sub| sub.is_same(&live[0].shape)));
    }
    move_up(&mut pd, &off.id);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((bounds(&other(&built, &bar).shape)[2] - 5.0).abs() < 1e-3);
}

fn subshapes(shape: &Shape, kind: SubshapeKind) -> Vec<Shape> {
    match kind {
        SubshapeKind::Face => shape.faces().map(|f| Shape::from_face(&f)).collect(),
        SubshapeKind::Edge => shape.edges().map(|e| Shape::from_edge(&e)).collect(),
        SubshapeKind::Vertex => shape.vertices().map(|v| Shape::from_vertex(&v)).collect(),
    }
}

/// A ring of wire radius 1 around the X axis, 10 from it.
fn ring(pd: &mut PersistentData, base: u128) {
    let point = |n: u128, x: f64, y: f64| {
        let pos = Point2D::new(x, y);
        (id(base * 100 + n), SketchPoint { pos, fixed: false })
    };
    let center = id(base * 100);
    let sketch = Sketch {
        points: vec![point(0, 0.0, 10.0)],
        entities: vec![(
            id(base * 100 + 10),
            SketchEntity::Circle {
                center,
                radius: 1.0,
            },
        )],
        ..Sketch::default()
    };
    add(pd, base, ModelingOperation::Sketch(sketch));
    let revolve = Revolve {
        sketch_id: id(base),
        axis: Some(Axis::world(WorldAxis::X)),
        angle: std::f64::consts::TAU,
        mode: ExtrudeMode::NewBody,
        owns_faces: false,
        regions: RegionSelection::All,
        extent: RevolveExtent::OneSide,
    };
    add(pd, base + 1, ModelingOperation::Revolve(revolve));
}

#[test]
fn a_pick_on_a_numbered_piece_warns_when_the_number_moves_to_another_piece() {
    let mut pd = PersistentData::default();
    ring(&mut pd, 1);
    let whole = pd.build().bodies[0].id.clone();
    // The wall of either rod cuts two pieces off the ring that have nothing of their own.
    rod(&mut pd, 3, 0.0, 3.0, 1.0);
    let turned = DatumPlane {
        base: SketchPlane::World(Plane::XY),
        kind: DatumKind::Angle {
            axis: Some(Axis::world(WorldAxis::X)),
            angle: PI / 4.0,
        },
        ..DatumPlane::default()
    };
    add(&mut pd, 5, ModelingOperation::Datum(turned));
    rod_on(&mut pd, 6, SketchPlane::Datum(id(5)), 0.0, 3.0, 1.0);
    let built = pd.build();
    let walls = [1, 2].map(|n| wall_of(&built, &built.bodies[n].id.clone()));
    let [upright, slanted] = walls.map(|wall| SplitTool::Face(Box::new(wall)));
    split(&mut pd, vec![whole], upright);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let numbered = |built: &BuiltModel| {
        let inside = |b: &&Body| {
            let tag = b.id.seed.as_ref().map(|seed| &seed.tag);
            matches!(
                tag,
                Some(NameTag::SplitCut {
                    side: SplitSide::Back,
                    index: Some(_)
                })
            )
        };
        let numbered = built.bodies.iter().filter(inside);
        numbered.cloned().collect::<Vec<Body>>()
    };
    let pieces = numbered(&built);
    assert_eq!(pieces.len(), 2);
    let picks: Vec<TopoRef> = pieces
        .iter()
        .flat_map(|piece| subshapes(&piece.shape, SubshapeKind::Face))
        .map(|face| built.names.reference(&face, &built.shape).unwrap())
        .collect();
    for pick in &picks {
        assert!(built.names.resolve_single(pick).is_some());
        assert!(!built.names.found_by_fingerprint(pick), "{:?}", pick.name);
    }
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SPLIT),
        change: ModelingChange::Split(SplitChange::SetTool(Some(slanted))),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(numbered(&built).len(), 2);
    for pick in &picks {
        assert!(built.names.resolve_single(pick).is_some());
        assert!(built.names.found_by_fingerprint(pick), "{:?}", pick.name);
    }
}

const REJOINED: &str = "A picked piece is no longer cut off from the rest of its body, check it.";

/// Adds `operation` as step [`LATER`] with the marks a click in the model as it is gives its bodies.
fn pick(pd: &mut PersistentData, operation: ModelingOperation) {
    let built = pd.build();
    let bodies = operation.bodies();
    let marks: Vec<PieceMark> = bodies
        .iter()
        .filter_map(|id| built.piece_mark(id))
        .collect();
    add(pd, LATER, operation);
    let step_id = id(LATER);
    pd.apply(ModelingTransaction::MarkPieces { step_id, marks });
}

fn scaled(body: BodyId) -> ModelingOperation {
    ModelingOperation::Scale(Scale {
        bodies: vec![body],
        center: ScaleCenter::Origin,
        factor: 2.0,
    })
}

fn moved(body: BodyId) -> ModelingOperation {
    ModelingOperation::Move(MoveBody {
        body: Some(body),
        pivot: [0.0; 3],
        placement: Placement {
            translation: [0.0, 30.0, 0.0],
            rotation_deg: [0.0; 3],
        },
        align: None,
    })
}

/// The warnings of step [`LATER`].
fn warned(pd: &PersistentData) -> Vec<StepWarning> {
    let warnings = pd.build().warnings;
    warnings
        .into_iter()
        .filter(|w| w.step == id(LATER))
        .collect()
}

fn messages(pd: &PersistentData) -> Vec<String> {
    warned(pd).into_iter().map(|w| w.message).collect()
}

fn suppress(pd: &mut PersistentData, step: u128, suppressed: bool) {
    pd.apply(ModelingTransaction::Suppress {
        step_id: id(step),
        suppressed,
    });
}

fn volumes(pd: &PersistentData) -> Vec<f64> {
    let bodies = pd.build().bodies;
    bodies.iter().map(|b| b.shape.volume().round()).collect()
}

/// A step that picks a body, with the failure that asks for the body again.
type Picking = (fn(BodyId) -> ModelingOperation, WalkError);

#[test]
fn a_step_on_the_front_piece_warns_when_its_split_is_gone() {
    let steps: [Picking; 2] = [
        (scaled, ScaleError::MissingBody.into()),
        (moved, MoveError::MissingBody.into()),
    ];
    let gone: [fn(&mut PersistentData); 3] = [
        |pd| suppress(pd, SPLIT, true),
        // Past the end of the bar, so the Split fails.
        |pd| move_datum(pd, 90.0),
        |pd| {
            pd.apply(ModelingTransaction::Delete(Delete {
                id: id(SPLIT),
                name: String::new(),
            }));
        },
    ];
    for (step, missing) in steps {
        for go in gone {
            let (mut pd, bar) = split_bar();
            pick(&mut pd, step(bar.clone()));
            assert_eq!(messages(&pd), [""; 0]);
            go(&mut pd);
            // The whole bar as before, now with a word.
            let mut unmarked = pd.clone();
            let step_id = id(LATER);
            unmarked.apply(ModelingTransaction::MarkPieces {
                step_id,
                marks: Vec::new(),
            });
            assert_eq!(messages(&unmarked), [""; 0]);
            assert_eq!(volumes(&pd), volumes(&unmarked));
            assert_eq!(pd.build().bodies.len(), 1);
            assert_eq!(messages(&pd), [REJOINED]);
            let warning = warned(&pd).remove(0);
            assert_eq!(warning.pick_again.as_ref(), Some(&missing));

            assert!(!warning.accept.is_empty(), "Looks right keeps the body");
            warning.accept.into_iter().for_each(|tx| pd.apply(tx));
            assert_eq!(pd, unmarked);
        }
    }
}

#[test]
fn a_step_on_a_piece_is_quiet_again_once_its_split_is_back() {
    let (mut pd, bar) = split_bar();
    pick(&mut pd, scaled(bar));
    let before = volumes(&pd);
    move_datum(&mut pd, 5.0);
    assert_eq!(messages(&pd), [""; 0]);
    move_datum(&mut pd, 3.0);
    suppress(&mut pd, SPLIT, true);
    assert_eq!(messages(&pd), [REJOINED]);
    suppress(&mut pd, SPLIT, false);
    assert_eq!(messages(&pd), [""; 0]);
    assert_eq!(volumes(&pd), before);
}

/// A bar split at 3 and again by a datum on `plane` at `offset`, with its front piece scaled.
fn scaled_front_of_two_splits(plane: Plane, offset: f64) -> PersistentData {
    let (mut pd, bar) = split_bar();
    datum_as(&mut pd, DATUM + 1, plane, offset);
    let again = Split {
        bodies: vec![bar.clone()],
        tool: Some(SplitTool::Datum(id(DATUM + 1))),
    };
    add(&mut pd, SPLIT + 1, ModelingOperation::Split(again));
    assert_eq!(pd.build().bodies.len(), 3);
    pick(&mut pd, scaled(bar));
    assert_eq!(messages(&pd), [""; 0]);
    pd
}

#[test]
fn a_step_on_a_piece_of_two_splits_warns_when_either_is_gone() {
    // Lengthwise, so the front piece has a cut face of both.
    let both = scaled_front_of_two_splits(Plane::XY, 2.0);
    for gone in [SPLIT, SPLIT + 1] {
        let mut pd = both.clone();
        suppress(&mut pd, gone, true);
        assert_eq!(pd.build().bodies.len(), 2);
        assert_eq!(messages(&pd), [REJOINED], "without {gone}");
    }
}

#[test]
fn a_split_that_does_not_touch_the_picked_piece_may_go_without_a_word() {
    // The front piece is what lies past 6, whether or not the rest is split at 3.
    let both = scaled_front_of_two_splits(Plane::YZ, 6.0);
    let front = |pd: &PersistentData| {
        let built = pd.build();
        built.bodies[0].shape.volume().round()
    };
    let mut pd = both.clone();
    suppress(&mut pd, SPLIT, true);
    assert_eq!(messages(&pd), [""; 0]);
    assert_eq!(front(&pd), front(&both));

    let mut pd = both;
    suppress(&mut pd, SPLIT + 1, true);
    assert_eq!(messages(&pd), [REJOINED]);
}

#[test]
fn a_split_after_the_step_says_nothing_about_its_pick() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (10.0, 4.0), 4.0);
    let bar = pd.build().bodies[0].id.clone();
    add(&mut pd, LATER, scaled(bar.clone()));
    datum(&mut pd, Plane::YZ, 3.0);
    split(&mut pd, vec![bar.clone()], SplitTool::Datum(id(DATUM)));
    // Picked again with the pieces of the later Split in view.
    let marks = Vec::from_iter(pd.build().piece_mark(&bar));
    assert_eq!(marks.len(), 1);
    let step_id = id(LATER);
    pd.apply(ModelingTransaction::MarkPieces { step_id, marks });
    assert_eq!(messages(&pd), [""; 0]);
}

#[test]
fn deleting_a_later_split_refreshes_the_cached_piece_warning() {
    use modeling_module::inputs::NoProject;
    use modeling_module::persistent_data::{Reorder, WalkCache};

    let mut pd = PersistentData::default();
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (10.0, 4.0));
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    pd.apply(ModelingTransaction::Create(Create {
        id: id(2),
        before: None,
        name: "Bar".into(),
        operation: extrude(1, 4.0, ExtrudeMode::NewBody),
        part_number: Some(1),
        folder: None,
        joins_touching: true,
    }));
    datum(&mut pd, Plane::YZ, 3.0);
    let bar = pd.build().bodies[0].id.clone();
    split(&mut pd, vec![bar.clone()], SplitTool::Datum(id(DATUM)));
    pick(&mut pd, scaled(bar));
    pd.apply(ModelingTransaction::Reorder(Reorder {
        id: id(SPLIT),
        before: None,
        folder: None,
    }));
    let mut deleted = pd.clone();
    deleted.apply(ModelingTransaction::Delete(Delete {
        id: id(SPLIT),
        name: String::new(),
    }));
    assert_eq!(messages(&pd), [""; 0]);
    assert_eq!(messages(&deleted), [REJOINED]);
    assert!(
        !warned(&deleted)[0].accept.is_empty(),
        "Looks right keeps the bar"
    );
    let cache = WalkCache::default();
    for part in [&pd, &deleted, &pd] {
        let fresh = part.build();
        let cached = part.build_cached(&NoProject, &cache.walk());
        assert_eq!(cached.warnings, fresh.warnings);
        assert_eq!(cached.errors, fresh.errors);
    }
    common::assert_cached_edits_build_afresh(&pd);
}
