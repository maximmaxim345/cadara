//! Align in the Move step (`docs/specs/align.md`).

use modeling_module::body::BodyId;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::inputs::ProjectInputs;
use modeling_module::number::{Input, Number};
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::import::Import;
use modeling_module::operation::move_body::{Align, AlignPick, AlignTo, MoveBody, MoveBodyChange};
use modeling_module::operation::sketch::{
    Plane, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};

use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::snap::{FaceNormal, SnapGeometry};
use modeling_module::step_error::{MoveError, WalkError};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use nalgebra::{Isometry3, Point3, Rotation3, Translation3, UnitQuaternion, Vector3};
use occara::geom::{Axis, Direction, PlaneAxis, Point, Transformation, Vector};
use occara::shape::{Edge, PointState, Shape, Wire};
use occara::step::{Content, Product};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{add, cube, rect_sketch};

const BOARD: u128 = 1;
const PLATE: u128 = 10;
const DRILL: u128 = 12;
const PEG: u128 = 20;
const DATUM: u128 = 30;
const TILT: u128 = 40;
const ALIGN: u128 = 90;

const BOARD_SIZE: [f64; 3] = [30.0, 20.0, 1.6];
/// The screw hole of the board, as x, y and radius.
const SCREW: [f64; 3] = [4.0, 5.0, 1.5];

struct Files(Option<Arc<project::Attachment>>);

impl ProjectInputs for Files {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        self.0.clone()
    }
}

/// A part under test with the file its import reads.
struct Part {
    data: PersistentData,
    files: Files,
}

impl Part {
    fn new() -> Self {
        Self {
            data: PersistentData::default(),
            files: Files(None),
        }
    }

    fn build(&self) -> BuiltModel {
        self.data.build_with(&self.files)
    }

    /// The part with an Align of `body` after its steps.
    fn aligned(&self, body: &BodyId, align: Align) -> BuiltModel {
        let mut data = self.data.clone();
        add(&mut data, ALIGN, move_step(Some(body.clone()), Some(align)));
        data.build_with(&self.files)
    }
}

/// A turn of `degrees` about the X axis through the origin.
fn tilt(body: BodyId, degrees: f64) -> ModelingOperation {
    ModelingOperation::Move(MoveBody {
        body: Some(body),
        placement: Placement {
            translation: [0.0; 3],
            rotation_deg: [degrees, 0.0, 0.0],
        },
        ..MoveBody::default()
    })
}

fn move_step(body: Option<BodyId>, align: Option<Align>) -> ModelingOperation {
    ModelingOperation::Move(MoveBody {
        body,
        pivot: [0.0; 3],
        placement: Placement::default(),
        align: align.map(Box::new),
    })
}

fn onto(from: AlignPick, to: AlignTo) -> Align {
    Align {
        from: Some(from),
        to: Some(to),
        ..Align::default()
    }
}

fn snap(pick: AlignPick) -> AlignTo {
    AlignTo::Snap(Box::new(pick))
}

const fn origin(plane: Plane) -> AlignTo {
    AlignTo::Plane(SketchPlane::World(plane))
}

/// A board with a screw hole near its corner, its bottom on XY and that corner at the origin.
fn board() -> Shape {
    let [x, y, z] = BOARD_SIZE;
    let p = |x: f64, y: f64| Point::new(x, y, 0.0);
    let (a, b, c, d) = (p(0.0, 0.0), p(x, 0.0), p(x, y), p(0.0, y));
    let block = Wire::new(&[
        &Edge::line(&a, &b).unwrap(),
        &Edge::line(&b, &c).unwrap(),
        &Edge::line(&c, &d).unwrap(),
        &Edge::line(&d, &a).unwrap(),
    ])
    .unwrap()
    .face()
    .unwrap()
    .extrude(&Vector::new(0.0, 0.0, z))
    .unwrap();
    let drill = Shape::cylinder(
        &PlaneAxis::new(
            &Point::new(SCREW[0], SCREW[1], -1.0),
            &Direction::new(0.0, 0.0, 1.0).unwrap(),
        ),
        SCREW[2],
        z + 2.0,
    )
    .unwrap();
    block.subtract(&drill).unwrap()
}

fn placed(shape: &Shape, pose: &Isometry3<f64>) -> Shape {
    let mut shape = shape.clone();
    if let Some((axis, angle)) = pose.rotation.axis_angle() {
        let axis = Axis::new(
            &Point::new(0.0, 0.0, 0.0),
            &Direction::new(axis.x, axis.y, axis.z).unwrap(),
        );
        shape = shape
            .transform_op(&Transformation::rotation(&axis, angle))
            .shape()
            .unwrap();
    }
    let shift = pose.translation.vector;
    let shift = Transformation::translation(&Vector::new(shift.x, shift.y, shift.z));
    shape.transform_op(&shift).shape().unwrap()
}

/// A part whose first step imports `shape` from a STEP file.
fn imported(shape: Shape) -> Part {
    let bytes = occara::step::write(&Product {
        name: "Board".into(),
        content: Content::Part(shape, None),
    })
    .unwrap();
    let reg = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut cb = project::ChangeBuilder::from(&project);
    let attachment = cb.add_attachment(bytes);
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut data = PersistentData::default();
    add(
        &mut data,
        BOARD,
        ModelingOperation::Import(Import {
            attachment,
            file_name: "board.step".into(),
            placed_as_written: true,
            part: None,
            names: None,
            format: modeling_module::operation::import::FileFormat::Step,
        }),
    );
    Part {
        data,
        files: Files(Some(Arc::clone(view.attachment(attachment).unwrap()))),
    }
}

/// How far the board of the acceptance test lies off, in no round numbers.
fn odd_pose() -> Isometry3<f64> {
    pose([12.3, -7.7, 41.9], [17.0, -23.0, 38.0])
}

fn pose(shift: [f64; 3], degrees: [f64; 3]) -> Isometry3<f64> {
    let [x, y, z] = degrees.map(f64::to_radians);
    Isometry3::from_parts(
        Translation3::from(Vector3::from(shift)),
        UnitQuaternion::from_euler_angles(x, y, z),
    )
}

fn circle(center: Point2D, radius: f64, plane: SketchPlane) -> Sketch {
    let id = Uuid::from_u128(PEG * 100);
    Sketch {
        plane,
        points: vec![(
            id,
            SketchPoint {
                pos: center,
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(PEG * 100 + 1),
            SketchEntity::Circle { center: id, radius },
        )],
        ..Sketch::default()
    }
}

fn extruded(sketch: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// A 20 x 20 plate `thick` high with a hole of `hole` at its middle (50, 50), and a peg beside
/// it, 8 long.
fn plate_and_peg(thick: f64, hole: f64, peg: f64) -> Part {
    let mut part = Part::new();
    let data = &mut part.data;
    add(
        data,
        PLATE,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            PLATE * 100,
            (40.0, 40.0),
            (60.0, 60.0),
        )),
    );
    add(data, PLATE + 1, extruded(PLATE, thick));
    add(
        data,
        DRILL,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(50.0, 50.0)],
            kind: HoleKind::Simple { diameter: hole },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            size: None,
            thread: None,
            concentric: None,
            along: None,
            cylinder: None,
        }),
    );
    add(
        data,
        PEG,
        ModelingOperation::Sketch(circle(
            Point2D::new(3.0, 90.0),
            peg / 2.0,
            SketchPlane::World(Plane::XZ),
        )),
    );
    add(data, PEG + 1, extruded(PEG, 8.0));
    part
}

fn reference(model: &BuiltModel, sub: &Shape) -> TopoRef {
    TopoRef {
        name: model.names.name_of(sub).unwrap().clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(sub),
        adjacency: vec![],
    }
}

fn point(p: &Point) -> Point3<f64> {
    Point3::new(p.x(), p.y(), p.z())
}

fn face_at(model: &BuiltModel, center: Point3<f64>) -> TopoRef {
    let face = model
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| (point(&f.as_face().unwrap().centroid().unwrap()) - center).norm() < 1e-6)
        .expect("the model has a face there");
    reference(model, &face)
}

fn edge_at(model: &BuiltModel, center: Point3<f64>) -> TopoRef {
    let edge = model
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| (point(&e.as_edge().unwrap().centroid().unwrap()) - center).norm() < 1e-6)
        .expect("the model has an edge there");
    reference(model, &edge)
}

fn vertex_at(model: &BuiltModel, at: Point3<f64>) -> TopoRef {
    let vertex = model
        .shape
        .vertices()
        .map(|v| Shape::from_vertex(&v))
        .find(|v| (point(&v.as_vertex().unwrap().point()) - at).norm() < 1e-6)
        .expect("the model has a vertex there");
    reference(model, &vertex)
}

/// The largest flat face of `model` that looks along `looks`.
fn planar_face(model: &BuiltModel, looks: Vector3<f64>) -> TopoRef {
    let face = model
        .shape
        .faces()
        .filter(|f| {
            FaceNormal::Outward
                .of(f)
                .is_some_and(|n| (n - looks).norm() < 1e-6)
        })
        .max_by(|a, b| a.area().unwrap().total_cmp(&b.area().unwrap()))
        .expect("the model has a face looking there");
    reference(model, &Shape::from_face(&face))
}

fn center(face: TopoRef) -> AlignPick {
    AlignPick {
        at: SnapGeometry::FaceCenter(face),
        on: None,
        toward: None,
    }
}

/// The bottom of the board that lies at `pose`.
fn bottom(model: &BuiltModel, pose: &Isometry3<f64>) -> TopoRef {
    planar_face(model, pose * -Vector3::z())
}

/// Where the board of `built` lies: the frame of its corner, read off its faces.
fn pose_of(built: &BuiltModel, body: usize) -> Isometry3<f64> {
    let shape = &built.bodies[body].shape;
    let wall = shape
        .faces()
        .find(|f| f.cylinder_radius().is_some())
        .expect("the board has its hole");
    let span = wall.cylinder_span().unwrap();
    let (a, b) = (Point3::from(span.start), Point3::from(span.end));
    let hole = a + (b - a) / 2.0;
    let near = |f: &occara::shape::Face, d: f64| {
        let normal = FaceNormal::Outward.of(f).unwrap();
        let on = point(&f.centroid().unwrap());
        ((on - hole).dot(&normal) - d).abs() < 1e-6
    };
    let flat: Vec<_> = shape
        .faces()
        .filter(|f| FaceNormal::Outward.of(f).is_some())
        .collect();
    let side = |d: f64| {
        let face = flat
            .iter()
            .find(|f| near(f, d))
            .expect("the board has this side");
        FaceNormal::Outward.of(face).unwrap()
    };
    let (x, y) = (-side(SCREW[0]), -side(SCREW[1]));
    let z = x.cross(&y);
    let turn = Rotation3::from_basis_unchecked(&[x, y, z]);
    let corner = hole - x * SCREW[0] - y * SCREW[1] - z * (BOARD_SIZE[2] / 2.0);
    Isometry3::from_parts(
        Translation3::from(corner.coords),
        UnitQuaternion::from_rotation_matrix(&turn),
    )
}

#[track_caller]
fn assert_near(a: Point3<f64>, b: [f64; 3]) {
    assert!((a - Point3::from(b)).norm() < 1e-7, "{a:?} is not {b:?}");
}

/// The angle between two directions, exact near 0 and half a turn.
fn angle(a: Vector3<f64>, b: Vector3<f64>) -> f64 {
    2.0 * sketch_solver::math::atan2((a - b).norm(), (a + b).norm())
}

#[test]
fn an_imported_board_at_an_odd_angle_lies_level_on_the_ground() {
    let start = odd_pose();
    let part = imported(placed(&board(), &start));
    let before = part.build();
    assert!(before.errors.is_empty(), "{:?}", before.errors);
    let id = before.bodies[0].id.clone();
    let after = part.aligned(
        &id,
        onto(center(bottom(&before, &start)), origin(Plane::XY)),
    );
    assert!(after.errors.is_empty(), "{:?}", after.errors);

    let end = pose_of(&after, 0);
    let middle = Point3::new(BOARD_SIZE[0] / 2.0, BOARD_SIZE[1] / 2.0, 0.0);
    assert_near(end * middle, [0.0; 3]);
    assert!((end * Vector3::z() - Vector3::z()).norm() < 1e-9);
    let (min, max) = after.bodies[0].shape.bounding_box().unwrap();
    assert!(
        min[2].abs() < 1e-6 && (max[2] - BOARD_SIZE[2]).abs() < 1e-6,
        "{min:?} {max:?}"
    );
    let turned = (end.rotation * start.rotation.inverse()).angle();
    let needed = angle(start * Vector3::z(), Vector3::z());
    assert!(
        (turned - needed).abs() < 1e-9,
        "turned {turned}, needed {needed}"
    );
    assert_eq!(after.bodies[0].id, id);
}

#[test]
fn the_point_picked_on_the_board_lands_on_the_origin() {
    let start = odd_pose();
    let part = imported(placed(&board(), &start));
    let before = part.build();
    let id = before.bodies[0].id.clone();
    let on = Some(Box::new(bottom(&before, &start)));
    let corner = AlignPick {
        at: SnapGeometry::Vertex {
            vertex: Box::new(vertex_at(&before, start * Point3::origin())),
            edge: edge_at(&before, start * Point3::new(BOARD_SIZE[0] / 2.0, 0.0, 0.0)),
        },
        on: on.clone(),
        toward: None,
    };
    let screw = Point3::new(SCREW[0], SCREW[1], 0.0);
    let hole = AlignPick {
        at: SnapGeometry::CircleCenter(edge_at(&before, start * screw)),
        on,
        toward: None,
    };
    for (pick, at) in [(corner, Point3::origin()), (hole, screw)] {
        let after = part.aligned(&id, onto(pick, origin(Plane::XY)));
        assert!(after.errors.is_empty(), "{:?}", after.errors);
        let end = pose_of(&after, 0);
        assert_near(end * at, [0.0; 3]);
        assert!((end * Vector3::z() - Vector3::z()).norm() < 1e-9);
    }
}

#[test]
fn offset_lifts_off_the_target_and_flip_turns_the_body_over() {
    let start = odd_pose();
    let part = imported(placed(&board(), &start));
    let before = part.build();
    let id = before.bodies[0].id.clone();
    let align = onto(center(bottom(&before, &start)), origin(Plane::XY));
    for (offset, flip, z) in [
        (3.0, false, [3.0, 4.6]),
        (-3.0, false, [-3.0, -1.4]),
        (0.0, true, [-1.6, 0.0]),
        (3.0, true, [1.4, 3.0]),
    ] {
        let after = part.aligned(
            &id,
            Align {
                offset,
                flip,
                ..align.clone()
            },
        );
        let (min, max) = after.bodies[0].shape.bounding_box().unwrap();
        assert!(
            (min[2] - z[0]).abs() < 1e-6 && (max[2] - z[1]).abs() < 1e-6,
            "offset {offset} flip {flip}: {min:?} {max:?}"
        );
    }
}

#[test]
fn half_a_turn_goes_about_the_x_direction_of_the_target() {
    let start = pose([5.0, 6.0, 7.0], [0.0; 3]);
    let part = imported(placed(&board(), &start));
    let before = part.build();
    let id = before.bodies[0].id.clone();
    let top = planar_face(&before, Vector3::z());
    let after = part.aligned(&id, onto(center(top), origin(Plane::XY)));
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    let end = pose_of(&after, 0);
    assert!((end * Vector3::x() - Vector3::x()).norm() < 1e-9);
    assert!((end * Vector3::y() + Vector3::y()).norm() < 1e-9);
    assert_near(
        end * Point3::new(BOARD_SIZE[0] / 2.0, BOARD_SIZE[1] / 2.0, BOARD_SIZE[2]),
        [0.0; 3],
    );
}

/// The peg's end at y `end` picked by its wall.
fn peg_end(model: &BuiltModel, end: f64) -> AlignPick {
    AlignPick {
        at: SnapGeometry::CylinderEnd {
            face: Box::new(cylinder_through(model, Point3::new(3.0, end / 2.0, 90.0))),
            rim: edge_at(model, Point3::new(3.0, end, 90.0)),
        },
        on: None,
        toward: None,
    }
}

fn hole_end(model: &BuiltModel, z: f64) -> AlignTo {
    snap(AlignPick {
        at: SnapGeometry::CylinderEnd {
            face: Box::new(cylinder_through(model, Point3::new(50.0, 50.0, 1.0))),
            rim: edge_at(model, Point3::new(50.0, 50.0, z)),
        },
        on: None,
        toward: None,
    })
}

/// The cylindrical face whose axis runs through `at`.
fn cylinder_through(model: &BuiltModel, at: Point3<f64>) -> TopoRef {
    let face = model
        .shape
        .faces()
        .find(|f| {
            f.cylinder_radius().is_some()
                && f.cylinder_span().is_some_and(|s| {
                    let (a, b) = (Point3::from(s.start), Point3::from(s.end));
                    ((a - at).norm() + (b - at).norm() - (a - b).norm()).abs() < 1e-6
                })
        })
        .expect("a cylinder runs through there");
    reference(model, &Shape::from_face(&face))
}

/// The y of the peg's free end, away from the plane it was drawn on.
fn free_end(model: &BuiltModel) -> f64 {
    let (min, max) = model.bodies[1].shape.bounding_box().unwrap();
    if max[1] > 1.0 { max[1] } else { min[1] }.round()
}

/// The middle and the outward normal of the flat face `reference` names in `model`.
fn flat(model: &BuiltModel, reference: &TopoRef) -> (Point3<f64>, Vector3<f64>) {
    let face = model.names.resolve_single(reference).unwrap();
    let face = model
        .shape
        .faces()
        .find(|f| Shape::from_face(f).is_same(face))
        .unwrap();
    let center = point(&face.centroid().unwrap());
    (center, FaceNormal::Outward.of(&face).unwrap())
}

fn axis_pick(model: &BuiltModel, face: TopoRef) -> AlignPick {
    let at = SnapGeometry::CylinderAxis(face);
    AlignPick::new(at, None, &model.names, &model.shape)
}

/// A part of two bodies with a round one lying along Y as the second, the pick of its axis and a
/// flat end.
struct Lying {
    part: Part,
    axis: AlignPick,
    end: TopoRef,
}

fn lying_pin() -> Lying {
    let part = plate_and_peg(5.0, 4.0, 4.0);
    let model = part.build();
    let end = free_end(&model);
    Lying {
        axis: axis_pick(
            &model,
            cylinder_through(&model, Point3::new(3.0, end / 2.0, 90.0)),
        ),
        end: face_at(&model, Point3::new(3.0, end, 90.0)),
        part,
    }
}

/// A cone frustum lying along Y, imported beside a unit cube.
fn lying_cone() -> Lying {
    let along = PlaneAxis::new(
        &Point::new(20.0, 3.0, 9.0),
        &Direction::new(0.0, 1.0, 0.0).unwrap(),
    );
    let mut part = imported(Shape::cone(&along, 3.0, 1.0, 5.0).unwrap());
    cube(&mut part.data, 0.0, 3);
    let model = part.build();
    let wall = model
        .shape
        .faces()
        .find(|f| f.revolution_axis().is_some())
        .unwrap();
    Lying {
        axis: axis_pick(&model, reference(&model, &Shape::from_face(&wall))),
        end: planar_face(&model, Vector3::y()),
        part,
    }
}

impl Lying {
    /// The part with the round body turned `degrees` out of level by a Free move.
    fn tilted(&self, degrees: f64) -> Part {
        let model = self.part.build();
        let mut part = Part {
            data: self.part.data.clone(),
            files: Files(self.part.files.0.clone()),
        };
        add(&mut part.data, TILT, tilt(self.round(&model), degrees));
        part
    }

    /// The round body.
    fn round(&self, model: &BuiltModel) -> BodyId {
        let pick = center(self.end.clone());
        model.body_of_align_pick(&pick).unwrap().id.clone()
    }
}

#[test]
fn a_lying_round_body_stands_on_the_same_end_when_it_tilts_past_level() {
    for (what, lying) in [("pin", lying_pin()), ("cone", lying_cone())] {
        for flip in [false, true] {
            let up = [0.1, -0.1, 0.0, 30.0, -30.0].map(|degrees| {
                let part = lying.tilted(degrees);
                let before = part.build();
                let align = Align {
                    flip,
                    ..onto(lying.axis.clone(), origin(Plane::XY))
                };
                let after = part.aligned(&lying.round(&before), align);
                assert!(after.errors.is_empty(), "{:?}", after.errors);
                let (_, looks) = flat(&after, &lying.end);
                assert!(looks.z.abs() > 1.0 - 1e-9, "{what} {degrees}: {looks:?}");
                looks.z.signum()
            });
            assert_eq!(up, [up[0]; 5], "{what}, flip {flip}");
        }
    }
}

#[test]
fn a_body_lands_on_the_same_side_of_a_lying_axis_when_that_tilts_past_level() {
    for (what, lying) in [("pin", lying_pin()), ("cone", lying_cone())] {
        for flip in [false, true] {
            let side = [0.1, -0.1, 0.0, 30.0, -30.0].map(|degrees| {
                let part = lying.tilted(degrees);
                let before = part.build();
                let round = lying.round(&before);
                let moved = before.bodies.iter().find(|b| b.id != round).unwrap();
                let top = before
                    .shape
                    .faces()
                    .filter(|f| {
                        let normal = FaceNormal::Outward.of(f);
                        normal.is_some_and(|n| (n - Vector3::z()).norm() < 1e-9)
                    })
                    .map(|f| reference(&before, &Shape::from_face(&f)))
                    .find(|f| {
                        let body = before.body_of_align_pick(&center(f.clone()));
                        body.is_some_and(|b| b.id == moved.id)
                    })
                    .unwrap();
                let align = Align {
                    flip,
                    ..onto(center(top.clone()), snap(lying.axis.clone()))
                };
                let after = part.aligned(&moved.id, align);
                assert!(after.errors.is_empty(), "{:?}", after.errors);
                let along = flat(&after, &top).1.dot(&flat(&after, &lying.end).1);
                assert!(along.abs() > 1.0 - 1e-9, "{what} {degrees}: {along}");
                along.signum()
            });
            assert_eq!(side, [side[0]; 5], "{what}, flip {flip}");
        }
    }
}

#[test]
fn the_axis_of_a_round_face_turns_with_its_body_through_moves_booleans_and_sizes() {
    for (what, lying) in [("pin", lying_pin()), ("cone", lying_cone())] {
        let along = |model: &BuiltModel| {
            let frame = lying
                .axis
                .clone()
                .frame(&model.names, &model.shape)
                .unwrap();
            (frame * Vector3::z()).dot(&flat(model, &lying.end).1)
        };
        let start = along(&lying.part.build());
        assert!(start.abs() > 1.0 - 1e-9, "{what}: {start}");
        for degrees in [0.1, -0.1, 45.0, 89.9, 90.1, 180.0, 269.0] {
            let mut part = lying.tilted(degrees);
            assert!((along(&part.build()) - start).abs() < 1e-9, "{what}");
            add(
                &mut part.data,
                TILT + 1,
                ModelingOperation::Sketch(rect_sketch(
                    SketchPlane::World(Plane::XY),
                    4100,
                    (-90.0, 4.0),
                    (90.0, 5.0),
                )),
            );
            let cut = ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(TILT + 1),
                extent: ExtrudeExtent::Blind { depth: 9.0 },
                picked_mode: Some(ExtrudeMode::Subtract),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            });
            add(&mut part.data, TILT + 2, cut);
            assert!((along(&part.build()) - start).abs() < 1e-9, "{what} cut");
        }
    }
    for (thick, hole, peg) in [(5.0, 4.0, 1.0), (9.0, 8.0, 7.5), (50.0, 0.5, 30.0)] {
        let model = plate_and_peg(thick, hole, peg).build();
        let lying = lying_pin();
        let axis = |model: &BuiltModel| {
            let pick = lying.axis.clone();
            pick.frame(&model.names, &model.shape).unwrap() * Vector3::z()
        };
        assert!((axis(&model) - axis(&lying.part.build())).norm() < 1e-9);
    }
}

#[test]
fn flip_starts_where_a_round_body_turns_least() {
    let lying = lying_pin();
    for degrees in [30.0, -30.0, 100.0, 170.0, 260.0] {
        let part = lying.tilted(degrees);
        let before = part.build();
        let start = flat(&before, &lying.end).1;
        let align = onto(lying.axis.clone(), origin(Plane::XY));
        let turned = |flip| {
            let after = part.aligned(
                &lying.round(&before),
                Align {
                    flip,
                    ..align.clone()
                },
            );
            angle(start, flat(&after, &lying.end).1)
        };
        let less = align.turns_less_flipped(&before);
        assert!(turned(less) < turned(!less), "{degrees}");
    }
}

#[test]
fn a_hair_off_half_a_turn_keeps_the_heading() {
    let top = |start: &Isometry3<f64>| {
        let part = imported(placed(&board(), start));
        let before = part.build();
        let id = before.bodies[0].id.clone();
        let face = planar_face(&before, start * Vector3::z());
        let after = part.aligned(&id, onto(center(face), origin(Plane::XY)));
        assert!(after.errors.is_empty(), "{:?}", after.errors);
        pose_of(&after, 0)
    };
    let shift = [5.0, 6.0, 7.0];
    let heading = top(&pose(shift, [0.0; 3])) * Vector3::x();
    for off in [2e-6_f64, 5e-6, 4e-5, 9e-4] {
        for (x, y) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.6, -0.8)] {
            let off = off.to_degrees();
            let end = top(&pose(shift, [off * x, off * y, 0.0]));
            let turned = angle(end * Vector3::x(), heading);
            assert!(turned < 1e-3, "{off} along {x} {y}: {turned}");
            assert!((end * Vector3::z() + Vector3::z()).norm() < 1e-9);
        }
    }
}

fn states(shape: &Shape, points: &[[f64; 3]]) -> Vec<PointState> {
    shape.classify_points(points, 1e-6).unwrap()
}

/// What the build says about the Align.
fn notes(model: &BuiltModel) -> Vec<&str> {
    model
        .notes
        .iter()
        .filter(|n| n.step == Uuid::from_u128(ALIGN))
        .map(|n| n.message.as_str())
        .collect()
}

#[test]
fn a_peg_seats_in_a_hole_it_fits_and_stands_on_one_it_does_not() {
    let thick = 5.0;
    for (peg, seats) in [(4.0, true), (3.9, true), (4.1, false)] {
        let part = plate_and_peg(thick, 4.0, peg);
        let before = part.build();
        assert!(before.errors.is_empty(), "{:?}", before.errors);
        let id = before.bodies[1].id.clone();
        let from = peg_end(&before, free_end(&before));
        let align = onto(from, hole_end(&before, 0.0));
        let after = part.aligned(&id, align.clone());
        assert!(after.errors.is_empty(), "{:?}", after.errors);
        let note = if seats {
            "Seated in the hole"
        } else {
            "Not seated in a hole"
        };
        assert_eq!(notes(&after), [note]);
        let peg = &after.bodies[1].shape;
        let up = [[50.0, 50.0, 0.1], [50.0, 50.0, 7.9]];
        let down = [[50.0, 50.0, -0.1], [50.0, 50.0, -7.9]];
        let (inside, outside) = if seats { (up, down) } else { (down, up) };
        assert_eq!(states(peg, &inside), [PointState::Inside; 2]);
        assert_eq!(states(peg, &outside), [PointState::Outside; 2]);

        let flipped = part.aligned(
            &id,
            Align {
                flip: true,
                ..align
            },
        );
        assert_eq!(
            states(&flipped.bodies[1].shape, &outside),
            [PointState::Inside; 2]
        );
        assert_eq!(notes(&flipped), ["Not seated in a hole"]);
    }
}

#[test]
fn the_body_follows_a_size_change_of_the_steps_before() {
    let before = plate_and_peg(5.0, 4.0, 4.0).build();
    let id = before.bodies[1].id.clone();
    let align = onto(
        peg_end(&before, free_end(&before)),
        snap(center(face_at(&before, Point3::new(50.0, 50.0, 5.0)))),
    );
    for thick in [5.0, 9.0, 2.5] {
        let after = plate_and_peg(thick, 4.0, 4.0).aligned(&id, align.clone());
        assert!(after.errors.is_empty(), "{:?}", after.errors);
        let peg = &after.bodies[1].shape;
        assert_eq!(
            states(peg, &[[50.0, 50.0, thick + 0.1], [50.0, 50.0, thick - 0.1]]),
            [PointState::Inside, PointState::Outside]
        );
    }
}

/// Two unit cubes at x 0 and 3 and the pick on top of each.
fn cubes() -> (Part, BodyId, [AlignPick; 2]) {
    let mut part = Part::new();
    cube(&mut part.data, 0.0, 1);
    cube(&mut part.data, 3.0, 3);
    let model = part.build();
    let id = model.bodies[1].id.clone();
    let tops = [3.5, 0.5].map(|x| center(face_at(&model, Point3::new(x, 0.5, 1.0))));
    (part, id, tops)
}

fn failure(model: &BuiltModel) -> Option<MoveError> {
    model.errors.iter().find_map(|e| match &e.error {
        WalkError::Move(e) => Some(*e),
        _ => None,
    })
}

#[test]
fn a_wrong_or_missing_pick_is_named_and_leaves_the_body() {
    let (part, id, [own, other]) = cubes();
    let gone = |pick: &AlignPick| {
        let SnapGeometry::FaceCenter(mut face) = pick.at.clone() else {
            unreachable!("the tops are picked by their middle");
        };
        face.name.step = Uuid::from_u128(77);
        face.fingerprint.centroid = [900.0; 3];
        center(face)
    };
    let own_to = snap(own.clone());
    let missing_datum = AlignTo::Plane(SketchPlane::Datum(Uuid::from_u128(77)));
    let xy = origin(Plane::XY);
    for (align, error) in [
        (onto(other.clone(), xy.clone()), MoveError::FromElsewhere),
        (onto(own.clone(), own_to), MoveError::ToOnBody),
        (onto(gone(&own), xy), MoveError::MissingFrom),
        (onto(own.clone(), snap(gone(&other))), MoveError::MissingTo),
        (onto(own.clone(), missing_datum), MoveError::MissingToPlane),
    ] {
        let after = part.aligned(&id, align);
        assert_eq!(failure(&after), Some(error));
        let (min, _) = after.bodies[1].shape.bounding_box().unwrap();
        assert!((min[0] - 3.0).abs() < 1e-6, "{error:?}: {min:?}");
    }
}

#[test]
fn a_from_on_another_body_fails_before_to_is_picked() {
    let (part, id, [own, other]) = cubes();
    let only = |from| Align {
        from: Some(from),
        ..Align::default()
    };
    assert_eq!(
        failure(&part.aligned(&id, only(other))),
        Some(MoveError::FromElsewhere)
    );
    let waiting = part.aligned(&id, only(own));
    assert!(waiting.errors.is_empty(), "{:?}", waiting.errors);
    let (min, _) = waiting.bodies[1].shape.bounding_box().unwrap();
    assert!((min[0] - 3.0).abs() < 1e-6);
}

#[test]
fn a_datum_plane_takes_the_body_where_it_lies() {
    let (mut part, id, [own, _]) = cubes();
    add(
        &mut part.data,
        DATUM,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 7.0,
            kind: DatumKind::Offset,
        }),
    );
    let datum = AlignTo::Plane(SketchPlane::Datum(Uuid::from_u128(DATUM)));
    let after = part.aligned(&id, onto(own, datum));
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert_eq!(
        states(
            &after.bodies[1].shape,
            &[[0.4, 0.4, 7.1], [-0.4, -0.4, 7.9], [0.0, 0.0, 6.9]]
        ),
        [PointState::Inside, PointState::Inside, PointState::Outside]
    );
}

#[test]
fn leaving_align_drops_the_expression_of_its_offset_and_keeps_those_of_the_free_move() {
    let mut data = Part::new().data;
    data.apply(ModelingTransaction::SetParameter(Parameter::new(
        "gap", "7 mm",
    )));
    add(&mut data, ALIGN, move_step(None, None));
    let id = Uuid::from_u128(ALIGN);
    let bind = |data: &mut PersistentData, number| {
        data.apply(ModelingTransaction::SetExpression {
            step_id: id,
            input: Input::Number(number),
            expression: Some(Expression::new("gap", Units::default())),
            settled: None,
        });
    };
    let switch = |data: &mut PersistentData, align: Option<Align>| {
        data.apply(ModelingTransaction::Edit {
            step_id: id,
            change: ModelingChange::Move(MoveBodyChange::SetAlign(align.map(Box::new))),
        });
    };
    let bound = |data: &PersistentData| -> Vec<Input> {
        let step = &data.steps()[0];
        step.expressions.iter().map(|(input, _)| *input).collect()
    };
    bind(&mut data, Number::X);
    switch(&mut data, Some(Align::default()));
    bind(&mut data, Number::Offset);
    assert_eq!(bound(&data).len(), 2);
    switch(&mut data, None);
    assert_eq!(bound(&data), [Input::Number(Number::X)]);
    switch(&mut data, Some(Align::default()));
    assert_eq!(bound(&data), [Input::Number(Number::X)]);
}

#[test]
fn a_free_move_saves_as_it_did_before_align() {
    let old = r#"{"body":null,"pivot":[1.0,2.0,3.0],"placement":{"translation":[0.0,0.0,2.0],"rotation_deg":[0.0,0.0,0.0]}}"#;
    let read: MoveBody = serde_json::from_str(old).unwrap();
    assert_eq!(read.align, None);
    assert_eq!(serde_json::to_string(&read).unwrap(), old);
}

/// Every pose of a scan: level, square, upside down, a hair off those, and spread ones.
fn poses() -> Vec<Isometry3<f64>> {
    let mut poses = Vec::new();
    for x in [
        0.0,
        1e-7,
        1e-5,
        0.3,
        90.0,
        179.9,
        179.99,
        180.0 - 2e-4,
        180.0 - 1e-7,
        180.0,
    ] {
        for z in [0.0, 45.0] {
            poses.push(pose([11.0, -3.0, 2.0], [x, 0.0, z]));
        }
    }
    for i in 0..12 {
        let i = f64::from(i);
        let shift = [i * 37.1 % 200.0 - 100.0, i * 53.7 % 90.0, i * 11.3 % 70.0];
        poses.push(pose(
            shift,
            [i * 47.3 % 360.0, i * 71.9 % 180.0 - 90.0, i * 101.7 % 360.0],
        ));
    }
    poses
}

#[test]
fn every_pose_lands_level_by_the_smallest_turn() {
    let targets = [
        (Plane::XY, Vector3::z()),
        (Plane::XZ, plane_normal(Plane::XZ)),
        (Plane::YZ, plane_normal(Plane::YZ)),
    ];
    let shape = board();
    let volume = shape.volume();
    let middle = Point3::new(BOARD_SIZE[0] / 2.0, BOARD_SIZE[1] / 2.0, 0.0);
    for start in poses() {
        let part = imported(placed(&shape, &start));
        let before = part.build();
        let id = before.bodies[0].id.clone();
        let from = center(bottom(&before, &start));
        for (plane, normal) in targets {
            let after = part.aligned(&id, onto(from.clone(), origin(plane)));
            assert!(after.errors.is_empty(), "{start:?}: {:?}", after.errors);
            let moved = &after.bodies[0].shape;
            assert!((moved.volume() - volume).abs() < 1e-6 * volume);
            let end = pose_of(&after, 0);
            assert_near(end * middle, [0.0; 3]);
            assert!(
                (end * Vector3::z() - normal).norm() < 1e-9,
                "{start:?} on {plane:?}"
            );
            let turned = (end.rotation * start.rotation.inverse()).angle();
            let needed = angle(start * Vector3::z(), normal);
            // Within a thousandth of half a turn the body turns about the X direction of To instead.
            let slack = if needed > std::f64::consts::PI - 1e-3 {
                1e-3
            } else {
                2e-6
            };
            assert!(
                (turned - needed).abs() < slack,
                "{start:?} on {plane:?}: turned {turned}, needed {needed}"
            );
            let inside = end * Point3::new(BOARD_SIZE[0] - 0.1, 0.1, 0.1);
            let in_hole = end * Point3::new(SCREW[0], SCREW[1], 0.8);
            assert_eq!(
                states(moved, &[inside.into(), in_hole.into()]),
                [PointState::Inside, PointState::Outside]
            );
        }
    }
}

fn plane_normal(plane: Plane) -> Vector3<f64> {
    ResolvedFrame::world(plane).normal
}
