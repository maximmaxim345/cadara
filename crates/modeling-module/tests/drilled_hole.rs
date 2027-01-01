use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::datum::DatumPlane;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{
    Drill, EdgeDistance, Hole, HoleChange, HoleKind, HoleTip, SketchPoints,
};
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchChange, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{HoleError, WalkError};
use modeling_module::topo::name::{hole_section, NameTag, SubshapeKind, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const SKETCH: u128 = 1;
const EXTRUDE: u128 = 2;
const HOLE: u128 = 3;
const DATUM: u128 = 4;
/// A free point of the plate's sketch, off its rectangle.
const FREE_POINT: u128 = 150;
const VOLUME: f64 = 10.0 * 10.0 * 5.0;

/// A 10 x 10 x 5 plate on XY, its sketch holding a free point at (5, 5).
fn plate() -> PersistentData {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (10.0, 10.0));
    sketch.points.push((
        Uuid::from_u128(FREE_POINT),
        SketchPoint {
            pos: Point2D::new(5.0, 5.0),
            fixed: false,
        },
    ));
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::Blind { depth: 5.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

/// A reference to the subshape of `built` whose centroid lies at `at`.
fn reference_at(built: &BuiltModel, shapes: Vec<Shape>, at: [f64; 3]) -> TopoRef {
    let sub = shapes
        .into_iter()
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the plate has a subshape there");
    built
        .names
        .reference(&sub, &built.shape)
        .expect("every subshape is named")
}

fn top_face(pd: &PersistentData) -> SketchPlane {
    face_plane(pd, [5.0, 5.0, 5.0])
}

fn face_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let faces = built.shape.faces().map(|f| Shape::from_face(&f)).collect();
    reference_at(&built, faces, at)
}

/// The face whose centroid lies at `at`, framed around it.
fn face_plane(pd: &PersistentData, at: [f64; 3]) -> SketchPlane {
    SketchPlane::Face {
        reference: Box::new(face_at(pd, at)),
        frame_hint: PlaneFrame::new(at, [1.0, 0.0, 0.0]),
    }
}

fn top_edge(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let edges = built.shape.edges().map(|e| Shape::from_edge(&e)).collect();
    reference_at(&built, edges, at)
}

/// A hole of `diameter` on the top face at its center.
fn top_hole(pd: &PersistentData, diameter: f64) -> Hole {
    Hole {
        plane: top_face(pd),
        centers: vec![Point2D::new(0.0, 0.0)],
        ..Hole::new(diameter)
    }
}

fn drill(tip: HoleTip, flipped: bool) -> Option<Drill> {
    Some(Drill {
        tip,
        flipped,
        oriented: true,
        both_ways: false,
    })
}

fn removed(pd: &mut PersistentData, hole: Hole) -> f64 {
    add(pd, HOLE, ModelingOperation::Hole(hole));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    VOLUME - pd.shape().volume()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3 * b.max(1.0)
}

/// The middle of the hole walls along X and Y.
fn wall_center(pd: &PersistentData) -> [f64; 2] {
    let built = pd.build();
    let walls: Vec<[f64; 3]> = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .filter(|s| {
            built
                .names
                .name_of(s)
                .is_some_and(|n| matches!(n.tag, NameTag::HoleWall { .. }))
        })
        .map(|s| NameRegistry::fingerprint(&s).centroid)
        .collect();
    assert!(!walls.is_empty(), "the hole has walls");
    let n = walls.len() as f64;
    [
        walls.iter().map(|c| c[0]).sum::<f64>() / n,
        walls.iter().map(|c| c[1]).sum::<f64>() / n,
    ]
}

#[test]
fn face_hole_drills_into_the_face_to_its_depth() {
    let mut pd = plate();
    let hole = Hole {
        extent: ExtrudeExtent::Blind { depth: 3.0 },
        drill: drill(HoleTip::Flat, false),
        ..top_hole(&pd, 2.0)
    };
    assert!(close(removed(&mut pd, hole), PI * 3.0));
}

#[test]
fn through_all_cuts_the_whole_thickness() {
    let mut pd = plate();
    let hole = Hole {
        extent: ExtrudeExtent::ThroughAll,
        ..top_hole(&pd, 2.0)
    };
    assert!(close(removed(&mut pd, hole), PI * 5.0));
}

#[test]
fn angled_tip_adds_its_cone_below_the_depth() {
    let mut pd = plate();
    let hole = Hole {
        extent: ExtrudeExtent::Blind { depth: 3.0 },
        drill: drill(
            HoleTip::Angle {
                angle: std::f64::consts::FRAC_PI_2,
            },
            false,
        ),
        ..top_hole(&pd, 2.0)
    };
    // A 90 degree tip on a radius 1 hole is a cone 1 deep.
    assert!(close(removed(&mut pd, hole), PI * 3.0 + PI / 3.0));
}

#[test]
fn counterbore_widens_the_top() {
    let mut pd = plate();
    let hole = Hole {
        kind: HoleKind::Counterbore {
            diameter: 2.0,
            bore_diameter: 4.0,
            bore_depth: 1.0,
        },
        extent: ExtrudeExtent::ThroughAll,
        ..top_hole(&pd, 2.0)
    };
    assert!(close(removed(&mut pd, hole), PI * 4.0 + PI * 4.0));
}

#[test]
fn countersink_cone_narrows_to_the_hole() {
    let mut pd = plate();
    let hole = Hole {
        kind: HoleKind::Countersink {
            diameter: 2.0,
            sink_diameter: 4.0,
            angle: std::f64::consts::FRAC_PI_2,
        },
        extent: ExtrudeExtent::ThroughAll,
        ..top_hole(&pd, 2.0)
    };
    // A frustum from radius 2 to 1 over 1 deep, then the bore below it.
    let frustum = PI / 3.0 * (4.0 + 2.0 + 1.0);
    assert!(close(removed(&mut pd, hole), frustum + PI * 4.0));
}

#[test]
fn reference_edges_hold_the_center_at_their_distances() {
    let mut pd = plate();
    let references = vec![
        EdgeDistance {
            edge: top_edge(&pd, [5.0, 0.0, 5.0]),
            distance: 2.0,
        },
        EdgeDistance {
            edge: top_edge(&pd, [0.0, 5.0, 5.0]),
            distance: 3.0,
        },
    ];
    let hole = Hole {
        plane: top_face(&pd),
        centers: vec![Point2D::new(0.0, 0.0)],
        references,
        extent: ExtrudeExtent::ThroughAll,
        ..Hole::new(1.0)
    };
    removed(&mut pd, hole);
    let [x, y] = wall_center(&pd);
    assert!(close(x, 3.0) && close(y, 2.0), "center at {x}, {y}");
}

#[test]
fn parallel_reference_edges_fail_on_the_references() {
    let mut pd = plate();
    let references = vec![
        EdgeDistance {
            edge: top_edge(&pd, [5.0, 0.0, 5.0]),
            distance: 2.0,
        },
        EdgeDistance {
            edge: top_edge(&pd, [5.0, 10.0, 5.0]),
            distance: 3.0,
        },
    ];
    let hole = Hole {
        plane: top_face(&pd),
        centers: vec![Point2D::new(0.0, 0.0)],
        references,
        ..Hole::new(1.0)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    assert!(pd
        .build()
        .errors
        .iter()
        .any(|e| e.error == WalkError::Hole(HoleError::ParallelEdges)));
}

#[test]
fn sketch_point_hole_follows_its_point() {
    let mut pd = plate();
    let hole = Hole {
        points: Some(SketchPoints {
            sketch: Uuid::from_u128(SKETCH),
            points: vec![Uuid::from_u128(FREE_POINT)],
        }),
        extent: ExtrudeExtent::ThroughAll,
        drill: drill(Hole::new(1.0).tip(), true),
        ..Hole::new(1.0)
    };
    removed(&mut pd, hole);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(FREE_POINT),
            pos: Point2D::new(7.0, 4.0),
        }),
    });
    let [x, y] = wall_center(&pd);
    assert!(close(x, 7.0) && close(y, 4.0), "center at {x}, {y}");
}

#[test]
fn a_deleted_sketch_point_loses_only_its_hole() {
    const SECOND: u128 = 151;
    let mut pd = plate();
    let edit = |change| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH),
        change: ModelingChange::Sketch(change),
    };
    pd.apply(edit(SketchChange::AddPoint {
        id: Uuid::from_u128(SECOND),
        point: SketchPoint {
            pos: Point2D::new(2.0, 2.0),
            fixed: false,
        },
    }));
    let hole = Hole {
        points: Some(SketchPoints {
            sketch: Uuid::from_u128(SKETCH),
            points: vec![Uuid::from_u128(FREE_POINT), Uuid::from_u128(SECOND)],
        }),
        extent: ExtrudeExtent::ThroughAll,
        drill: drill(Hole::new(1.0).tip(), true),
        ..Hole::new(1.0)
    };
    let both = removed(&mut pd, hole);
    pd.apply(edit(SketchChange::DeletePoint {
        id: Uuid::from_u128(SECOND),
    }));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(close(VOLUME - pd.shape().volume(), both / 2.0));
    let warning = built
        .warnings
        .iter()
        .find(|w| w.step == Uuid::from_u128(HOLE))
        .expect("the hole warns");
    assert_eq!(warning.message, "1 hole lost its sketch point.");
    assert_eq!(
        warning.pick_again,
        Some(WalkError::Hole(HoleError::MissingPoint))
    );
    pd.apply(edit(SketchChange::DeletePoint {
        id: Uuid::from_u128(FREE_POINT),
    }));
    assert!(pd
        .build()
        .errors
        .iter()
        .any(|e| e.error == WalkError::Hole(HoleError::MissingPoint)));
}

#[test]
fn hole_against_the_sketch_normal_warns_it_removes_nothing() {
    let mut pd = plate();
    let hole = Hole {
        points: Some(SketchPoints {
            sketch: Uuid::from_u128(SKETCH),
            points: vec![Uuid::from_u128(FREE_POINT)],
        }),
        ..Hole::new(1.0)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built
        .warnings
        .iter()
        .any(|w| w.step == Uuid::from_u128(HOLE) && w.message.contains("Flip")));
}

#[test]
fn hole_inside_a_hole_warns_without_naming_flip() {
    let mut pd = plate();
    let wide = Hole {
        extent: ExtrudeExtent::ThroughAll,
        ..top_hole(&pd, 4.0)
    };
    add(&mut pd, 30, ModelingOperation::Hole(wide));
    let inside = Hole {
        extent: ExtrudeExtent::ThroughAll,
        ..top_hole(&pd, 2.0)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(inside));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let warnings: Vec<_> = built
        .warnings
        .iter()
        .filter(|w| w.step == Uuid::from_u128(HOLE))
        .map(|w| w.message.as_str())
        .collect();
    assert!(
        matches!(warnings.as_slice(), [one] if one.contains("removes nothing") && !one.contains("Flip")),
        "{warnings:?}"
    );
}

#[test]
fn narrow_counterbore_fails() {
    let mut pd = plate();
    let hole = Hole {
        kind: HoleKind::Counterbore {
            diameter: 2.0,
            bore_diameter: 1.0,
            bore_depth: 1.0,
        },
        ..top_hole(&pd, 2.0)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    assert!(pd
        .build()
        .errors
        .iter()
        .any(|e| e.error == WalkError::Hole(HoleError::BoreTooNarrow)));
}

#[test]
fn countersink_deeper_than_the_hole_fails() {
    let mut pd = plate();
    let hole = Hole {
        kind: HoleKind::Countersink {
            diameter: 2.0,
            sink_diameter: 4.0,
            angle: std::f64::consts::FRAC_PI_2,
        },
        extent: ExtrudeExtent::Blind { depth: 0.5 },
        ..top_hole(&pd, 2.0)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    assert!(pd
        .build()
        .errors
        .iter()
        .any(|e| e.error == WalkError::Hole(HoleError::SinkTooDeep)));
}

#[test]
fn a_from_edge_expression_follows_its_edge() {
    let mut pd = plate();
    let first = EdgeDistance {
        edge: top_edge(&pd, [5.0, 0.0, 5.0]),
        distance: 2.0,
    };
    let second = EdgeDistance {
        edge: top_edge(&pd, [0.0, 5.0, 5.0]),
        distance: 3.0,
    };
    let hole = Hole {
        references: vec![first, second.clone()],
        ..top_hole(&pd, 1.0)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let bound = |name: &str| Some(Expression::new(name, Units::default()));
    for (number, name) in [(Number::FromEdge1, "a"), (Number::FromEdge2, "b")] {
        pd.apply(ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(HOLE),
            input: Input::Number(number),
            expression: bound(name),
            settled: None,
        });
    }
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(HOLE),
        change: ModelingChange::Hole(HoleChange::SetReferences(vec![second])),
    });
    let step = &pd.steps()[2];
    assert_eq!(
        step.expressions,
        vec![(Input::Number(Number::FromEdge1), bound("b").unwrap())]
    );
}

/// A counterbore 4 across and 1 deep over a bore 2 across and 3 deep, with a flat floor.
fn counterbore_hole(pd: &PersistentData) -> Hole {
    Hole {
        kind: HoleKind::Counterbore {
            diameter: 2.0,
            bore_diameter: 4.0,
            bore_depth: 1.0,
        },
        extent: ExtrudeExtent::Blind { depth: 3.0 },
        drill: drill(HoleTip::Flat, false),
        ..top_hole(pd, 2.0)
    }
}

/// The hole faces of `built` by name, each with the height of its centroid.
fn hole_faces(built: &BuiltModel) -> Vec<(NameTag, f64)> {
    let mut faces: Vec<(NameTag, f64)> = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .filter_map(|s| {
            let tag = built.names.name_of(&s)?.tag.clone();
            matches!(tag, NameTag::HoleWall { .. } | NameTag::HoleFloor { .. })
                .then(|| (tag, NameRegistry::fingerprint(&s).centroid[2]))
        })
        .collect();
    faces.sort_by(|a, b| a.0.cmp(&b.0));
    faces
}

#[test]
fn blind_counterbore_names_its_walls_and_floors() {
    let mut pd = plate();
    let hole = counterbore_hole(&pd);
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let faces = hole_faces(&pd.build());
    let wall = |section| NameTag::HoleWall { center: 0, section };
    let floor = |section| NameTag::HoleFloor { center: 0, section };
    let expected = [
        (wall(hole_section::BORE), 3.0),
        (wall(hole_section::COUNTER), 4.5),
        (floor(hole_section::BORE), 2.0),
        (floor(hole_section::COUNTER), 4.0),
    ];
    assert_eq!(faces.len(), expected.len(), "{faces:?}");
    for ((tag, z), (want, want_z)) in faces.iter().zip(&expected) {
        assert_eq!(tag, want);
        assert!((z - want_z).abs() < 1e-6, "{tag:?} at {z}");
    }
}

#[test]
fn a_picked_shoulder_survives_a_tip_change() {
    let mut pd = plate();
    let hole = counterbore_hole(&pd);
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let built = pd.build();
    let faces = built.shape.faces().map(|f| Shape::from_face(&f)).collect();
    let shoulder = reference_at(&built, faces, [5.0, 5.0, 4.0]);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(HOLE),
        change: ModelingChange::Hole(HoleChange::SetDrill(drill(
            HoleTip::Angle {
                angle: Hole::DRILL_TIP_ANGLE,
            },
            false,
        ))),
    });
    let built = pd.build();
    let face = built
        .names
        .resolve_single(&shoulder)
        .expect("the shoulder keeps its name");
    assert!((NameRegistry::fingerprint(face).centroid[2] - 4.0).abs() < 1e-6);
}

const HIGH_TOP: [f64; 3] = [2.5, 5.0, 8.0];
const LOW_TOP: [f64; 3] = [7.5, 5.0, 5.0];

/// The plate with its half below x = 5 raised to 8 high.
fn stepped_plate() -> PersistentData {
    let mut pd = plate();
    add(
        &mut pd,
        10,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            200,
            (0.0, 0.0),
            (5.0, 10.0),
        )),
    );
    add(
        &mut pd,
        11,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(10),
            extent: ExtrudeExtent::Blind { depth: 8.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

/// A hole 2 across at the centroid of the face at `on`, drilled to the face at `to`.
fn to_face_hole(pd: &PersistentData, on: [f64; 3], to: [f64; 3]) -> Hole {
    Hole {
        plane: face_plane(pd, on),
        centers: vec![Point2D::new(0.0, 0.0)],
        extent: ExtrudeExtent::UpToFace(Box::new(face_at(pd, to))),
        ..Hole::new(2.0)
    }
}

#[test]
fn to_face_hole_ends_flat_on_the_face_plane() {
    let mut pd = stepped_plate();
    let volume = pd.shape().volume();
    let hole = to_face_hole(&pd, HIGH_TOP, LOW_TOP);
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // From 8 down to the low top's plane at 5, without the new hole's default tip.
    assert!(close(volume - pd.shape().volume(), PI * 3.0));
    let floor = hole_faces(&built)
        .into_iter()
        .find(|(tag, _)| matches!(tag, NameTag::HoleFloor { .. }))
        .expect("the hole has a floor");
    assert!((floor.1 - 5.0).abs() < 1e-6);
}

#[test]
fn to_face_behind_the_hole_fails_on_the_end_face() {
    let mut pd = stepped_plate();
    let hole = to_face_hole(&pd, LOW_TOP, HIGH_TOP);
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    assert!(pd
        .build()
        .errors
        .iter()
        .any(|e| e.error == WalkError::Hole(HoleError::EndFaceBehind)));
}

/// A plate with a datum plane `offset` above XY.
fn plate_with_datum(mut pd: PersistentData, offset: f64) -> PersistentData {
    add(
        &mut pd,
        DATUM,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset,
            ..Default::default()
        }),
    );
    pd
}

#[test]
fn drilling_an_old_hole_keeps_its_cut_and_walls() {
    let datum = SketchPlane::Datum(Uuid::from_u128(DATUM));
    let under_low_top = vec![Point2D::new(7.5, 5.0)];
    let old_holes = {
        let pd = plate();
        let on_top = top_hole(&pd, 2.0);
        let stepped = stepped_plate();
        let below = plate_with_datum(stepped_plate(), -1.0);
        let to_low_top = ExtrudeExtent::UpToFace(Box::new(face_at(&below, LOW_TOP)));
        vec![
            // Saved by the 2026-11-30 build: through all from a face.
            (
                plate(),
                Hole {
                    extent: ExtrudeExtent::ThroughAll,
                    ..on_top.clone()
                },
                None,
            ),
            // A blind hole into its face, its depth read from a parameter.
            (
                plate(),
                Hole {
                    extent: ExtrudeExtent::Blind { depth: -3.0 },
                    ..on_top.clone()
                },
                Some("-d"),
            ),
            // A blind counterbore along the normal of an origin plane.
            (
                plate(),
                Hole {
                    plane: SketchPlane::World(Plane::XY),
                    centers: vec![Point2D::new(5.0, 5.0)],
                    kind: HoleKind::Counterbore {
                        diameter: 2.0,
                        bore_diameter: 4.0,
                        bore_depth: 1.0,
                    },
                    extent: ExtrudeExtent::Blind { depth: 3.0 },
                    ..Hole::new(2.0)
                },
                None,
            ),
            // Through all from a datum plane on the plate's top.
            (
                plate_with_datum(plate(), 5.0),
                Hole {
                    plane: datum.clone(),
                    centers: vec![Point2D::new(5.0, 5.0)],
                    extent: ExtrudeExtent::ThroughAll,
                    ..Hole::new(2.0)
                },
                None,
            ),
            // To a face along the normal of a datum plane below the plate.
            (
                below,
                Hole {
                    plane: datum,
                    centers: under_low_top.clone(),
                    extent: to_low_top,
                    ..Hole::new(2.0)
                },
                None,
            ),
            // To a face along the normal of an offset origin plane.
            (
                stepped_plate(),
                Hole {
                    plane: SketchPlane::Offset {
                        base: Box::new(SketchPlane::World(Plane::XY)),
                        distance: -1.0,
                    },
                    centers: under_low_top,
                    extent: ExtrudeExtent::UpToFace(Box::new(face_at(&stepped, LOW_TOP))),
                    ..Hole::new(2.0)
                },
                None,
            ),
            // To a face against the normal of the face it starts on.
            (
                stepped_plate(),
                to_face_hole(&stepped, HIGH_TOP, LOW_TOP),
                None,
            ),
        ]
    };
    for (mut pd, hole, depth) in old_holes {
        let old = Hole {
            drill: None,
            ..hole
        };
        add(&mut pd, HOLE, ModelingOperation::Hole(old.clone()));
        if let Some(depth) = depth {
            pd.apply(ModelingTransaction::SetParameter(Parameter::new("d", "3")));
            pd.apply(ModelingTransaction::SetExpression {
                step_id: Uuid::from_u128(HOLE),
                input: Input::Number(Number::Depth),
                expression: Some(Expression::new(depth, Units::default())),
                settled: None,
            });
        }
        let walls = |built: &BuiltModel| {
            hole_faces(built)
                .into_iter()
                .filter(|(tag, _)| matches!(tag, NameTag::HoleWall { .. }))
                .collect::<Vec<_>>()
        };
        let before = pd.build();
        assert!(before.errors.is_empty(), "{old:?}: {:?}", before.errors);
        let (mass, faces) = (before.shape.volume(), walls(&before));
        for change in old.changes_to(&old.drilled(&before.datum_frames)) {
            pd.apply(ModelingTransaction::Edit {
                step_id: Uuid::from_u128(HOLE),
                change: ModelingChange::Hole(change),
            });
        }
        let built = pd.build();
        assert!(built.errors.is_empty(), "{old:?}: {:?}", built.errors);
        assert!(
            close(built.shape.volume(), mass),
            "{old:?}: {} after {mass}",
            built.shape.volume()
        );
        // The old walk left the bore wall under a counterbore unnamed, the drilled one names it.
        let now = walls(&built);
        for (was, was_z) in &faces {
            assert!(
                now.iter().any(|(tag, z)| tag == was && close(*z, *was_z)),
                "{now:?} after {faces:?}"
            );
        }
    }
}

#[test]
fn a_previewed_hole_failing_its_sizes_keeps_its_drag_handles() {
    let pd = plate();
    let hole = Hole {
        kind: HoleKind::Countersink {
            diameter: 4.0,
            sink_diameter: 3.0,
            angle: Hole::SINK_ANGLE,
        },
        ..top_hole(&pd, 4.0)
    };
    let session = SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(9),
                name: String::new(),
                operation: ModelingOperation::Hole(hole),
                part_number: None,
                expressions: vec![],
                suppressed: false,
                merged: false,
                joins_touching: true,
                piece_marks: vec![],
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let built = pd.build_session(&session);
    assert!(
        built
            .errors
            .iter()
            .any(|e| e.error == WalkError::Hole(HoleError::SinkTooNarrow)),
        "{:?}",
        built.errors
    );
    let preview = built.preview.expect("the session previews its draft");
    assert!(
        preview.handle.is_some(),
        "the diameter handle stays to drag back"
    );
    assert!(!preview.number_handles.is_empty());
}

/// A 2 wide, 3 deep hole at the center of the bottle's bottom, its face framed by `frame_hint`.
fn bottom_hole(pd: &PersistentData, frame_hint: PlaneFrame, drill: Drill) -> Hole {
    Hole {
        plane: SketchPlane::Face {
            reference: Box::new(face_at(pd, [0.0, 0.0, 0.0])),
            frame_hint,
        },
        centers: vec![Point2D::new(0.0, 0.0)],
        extent: ExtrudeExtent::Blind { depth: 3.0 },
        drill: Some(drill),
        ..Hole::new(2.0)
    }
}

const fn flat(flipped: bool, oriented: bool) -> Drill {
    Drill {
        tip: HoleTip::Flat,
        flipped,
        oriented,
        both_ways: false,
    }
}

/// The volume `hole` removes from the bottle.
fn removed_from_bottle(mut pd: PersistentData, hole: Hole) -> f64 {
    let before = pd.build().shape.volume();
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    before - built.shape.volume()
}

fn saved_bottom_frame() -> PlaneFrame {
    PlaneFrame {
        oriented: false,
        ..PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0])
    }
}

#[test]
fn a_new_hole_on_a_revolved_bottom_drills_into_the_body() {
    let pd = common::bottle(SKETCH, EXTRUDE);
    let drill = Hole::new(2.0).drill.expect("a new hole drills");
    let hole = bottom_hole(
        &pd,
        PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0]),
        Drill {
            tip: HoleTip::Flat,
            ..drill
        },
    );
    let removed = removed_from_bottle(pd, hole);
    assert!(close(removed, PI * 3.0), "{removed}");
}

#[test]
fn a_saved_flipped_hole_on_a_revolved_bottom_still_drills_into_the_body() {
    let pd = common::bottle(SKETCH, EXTRUDE);
    let hole = bottom_hole(&pd, saved_bottom_frame(), flat(true, false));
    let removed = removed_from_bottle(pd, hole);
    assert!(close(removed, PI * 3.0), "{removed}");
}

#[test]
fn a_hole_saved_oriented_on_a_revolved_bottom_builds_and_saves_as_before() {
    let pd = common::bottle(SKETCH, EXTRUDE);
    let hole = bottom_hole(&pd, saved_bottom_frame(), flat(false, true));
    let saved = serde_json::to_string(&ModelingOperation::Hole(hole.clone())).unwrap();
    assert!(saved.contains(r#""oriented":true"#), "{saved}");
    assert_eq!(
        serde_json::from_str::<ModelingOperation>(&saved).unwrap(),
        ModelingOperation::Hole(hole.clone())
    );
    let removed = removed_from_bottle(pd, hole);
    assert!(close(removed, PI * 3.0), "{removed}");
}

#[test]
fn a_new_hole_on_a_saved_sketch_on_a_revolved_bottom_drills_into_the_body() {
    const SKETCH_2: u128 = 5;
    const POINT: u128 = 500;
    let mut pd = common::bottle(SKETCH, EXTRUDE);
    let sketch = Sketch {
        plane: SketchPlane::Face {
            reference: Box::new(face_at(&pd, [0.0, 0.0, 0.0])),
            frame_hint: saved_bottom_frame(),
        },
        points: vec![(
            Uuid::from_u128(POINT),
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )]
        .into_iter()
        .collect(),
        ..Sketch::default()
    };
    add(&mut pd, SKETCH_2, ModelingOperation::Sketch(sketch));
    let drill = Hole::new(2.0).drill.expect("a new hole drills");
    let hole = Hole {
        points: Some(SketchPoints {
            sketch: Uuid::from_u128(SKETCH_2),
            points: vec![Uuid::from_u128(POINT)],
        }),
        extent: ExtrudeExtent::Blind { depth: 3.0 },
        drill: Some(Drill {
            tip: HoleTip::Flat,
            ..drill
        }),
        ..Hole::new(2.0)
    };
    let removed = removed_from_bottle(pd, hole);
    assert!(close(removed, PI * 3.0), "{removed}");
}

#[test]
fn a_saved_hole_picked_again_on_its_face_drills_into_the_body() {
    let pd = common::bottle(SKETCH, EXTRUDE);
    let built = pd.build();
    let frame = |hole: &Hole| {
        let SketchPlane::Face {
            reference,
            frame_hint,
        } = &hole.plane
        else {
            unreachable!("the hole sits on the bottom face")
        };
        built
            .face_frame(reference, frame_hint)
            .expect("the bottom is flat")
    };
    for (saved, expected) in [
        (flat(false, false), PI * 3.0),
        (flat(true, false), PI * 3.0),
        (flat(false, true), PI * 3.0),
        (flat(true, true), 0.0),
    ] {
        let mut hole = bottom_hole(&pd, saved_bottom_frame(), saved);
        let before = frame(&hole);
        if let SketchPlane::Face { frame_hint, .. } = &mut hole.plane {
            *frame_hint = PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0]);
        }
        hole.orient(&before, &frame(&hole));
        let removed = removed_from_bottle(pd.clone(), hole);
        assert!(close(removed, expected), "{saved:?} removes {removed}");
    }
}

#[test]
fn to_face_along_the_hole_says_it_never_reaches_the_face() {
    let mut pd = plate();
    let hole = to_face_hole(&pd, [5.0, 5.0, 5.0], [10.0, 5.0, 2.5]);
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let errors: Vec<(WalkError, String)> = pd
        .build()
        .errors
        .iter()
        .map(|e| (e.error.clone(), e.to_string()))
        .collect();
    assert_eq!(
        errors,
        vec![(
            WalkError::Hole(HoleError::EndFaceParallel),
            "The hole runs parallel to the end face and never reaches it. Pick a face it drills toward."
                .into()
        )]
    );
}

/// Through holes of `diameter` in the top of the plate, `centers` from its middle.
fn holes(diameter: f64, extent: ExtrudeExtent, centers: &[[f64; 2]]) -> BuiltModel {
    let mut pd = plate();
    let hole = Hole {
        centers: centers.iter().map(|[x, y]| Point2D::new(*x, *y)).collect(),
        extent,
        drill: drill(HoleTip::Flat, false),
        ..top_hole(&pd, diameter)
    };
    removed(&mut pd, hole);
    pd.build()
}

#[test]
fn an_axis_stays_while_its_hole_changes_and_others_go() {
    let axes = |built: &BuiltModel| {
        let axes = built.names.holes(Uuid::from_u128(HOLE)).unwrap();
        let round = |at: &[f64; 3]| at.map(|at| (at * 1e6).round() / 1e6 + 0.0);
        axes.iter()
            .map(|(n, at)| (*n, round(at)))
            .collect::<Vec<_>>()
    };
    let at = [[-3.0, 0.0], [0.0, 0.0], [3.0, 0.0]];
    let three = holes(1.0, ExtrudeExtent::ThroughAll, &at);
    let stand = [
        (0, [2.0, 5.0, 0.0]),
        (1, [5.0, 5.0, 0.0]),
        (2, [8.0, 5.0, 0.0]),
    ];
    assert_eq!(axes(&three), stand);
    let blind = ExtrudeExtent::Blind { depth: 2.0 };
    assert_eq!(axes(&holes(1.5, blind, &at)), stand);
    let two = holes(1.0, ExtrudeExtent::ThroughAll, &at[1..]);
    assert_eq!(axes(&two), [(0, stand[1].1), (1, stand[2].1)]);
    assert!(two.names.holes(Uuid::from_u128(EXTRUDE)).is_none());
}

#[test]
fn a_name_tells_the_holes_it_counts_and_takes_others() {
    let step = Uuid::from_u128(HOLE);
    let wall = |center| TopoName {
        step,
        kind: SubshapeKind::Face,
        tag: NameTag::HoleWall { center, section: 0 },
        parents: vec![],
    };
    let between = |a, b| TopoName {
        step,
        kind: SubshapeKind::Edge,
        tag: NameTag::EdgeBetween { index: 0 },
        parents: vec![wall(a), wall(b)],
    };
    assert_eq!(between(1, 4).holes(), [(step, 1), (step, 4)]);
    let shifted = between(1, 4).with_holes(&|_, center| if center == 1 { 5 } else { 4 });
    assert_eq!(shifted, between(4, 5), "the parents stay in order");
    assert_ne!(between(1, 4).without_order(), shifted.without_order());
}

#[test]
fn errors_and_undo_call_the_edges_as_the_dialog_does() {
    let errors = [
        HoleError::MissingEdge,
        HoleError::CurvedEdge,
        HoleError::EdgeIntoFace,
        HoleError::ParallelEdges,
    ];
    for error in errors {
        let text = error.to_string();
        assert!(text.contains("the hole is placed from"), "{text}");
        assert!(!text.to_lowercase().contains("reference"), "{text}");
    }
    let edges = HoleChange::SetReferences(Vec::new());
    assert_eq!(edges.undo_name(), "Set from edges");
}

/// A plate 6 high between `min` and `max`, with a cutout from `x` to `x + 20` through it when given.
fn plate_between(min: (f64, f64), max: (f64, f64), cutout: Option<f64>) -> PersistentData {
    const CUTOUT_SKETCH: u128 = 20;
    const CUTOUT: u128 = 21;
    let raised = |sketch: u128, mode| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent: ExtrudeExtent::Blind { depth: 6.0 },
            picked_mode: Some(mode),
            ..Extrude::default()
        })
    };
    let xy = || SketchPlane::World(Plane::XY);
    let mut pd = PersistentData::default();
    let outline = rect_sketch(xy(), 100, min, max);
    add(&mut pd, SKETCH, ModelingOperation::Sketch(outline));
    add(&mut pd, EXTRUDE, raised(SKETCH, ExtrudeMode::Add));
    if let Some(x) = cutout {
        let square = rect_sketch(xy(), 300, (x, 10.0), (x + 20.0, 30.0));
        add(&mut pd, CUTOUT_SKETCH, ModelingOperation::Sketch(square));
        add(
            &mut pd,
            CUTOUT,
            raised(CUTOUT_SKETCH, ExtrudeMode::Subtract),
        );
    }
    pd
}

/// A hole of 4 through `pd` clicked at `at`, held by the edges of the top with their middles at
/// the given points at the distances the click has.
fn held_hole(pd: &PersistentData, at: [f64; 2], edges: &[([f64; 2], f64)]) -> Hole {
    let built = pd.build();
    let top = built.shape.faces().find(|face| {
        let up = face.centroid().is_some_and(|c| (c.z() - 6.0).abs() < 1e-6);
        up && face.surface().as_plane().is_some()
    });
    let top = Shape::from_face(&top.expect("the plate has a top"));
    let references = edges
        .iter()
        .map(|([x, y], distance)| EdgeDistance {
            edge: top_edge(pd, [*x, *y, 6.0]),
            distance: *distance,
        })
        .collect();
    Hole {
        plane: SketchPlane::Face {
            reference: Box::new(built.names.reference(&top, &built.shape).unwrap()),
            frame_hint: PlaneFrame::new([at[0], at[1], 6.0], [1.0, 0.0, 0.0]),
        },
        centers: vec![Point2D::new(0.0, 0.0)],
        references,
        extent: ExtrudeExtent::ThroughAll,
        ..Hole::new(4.0)
    }
}

/// Where `hole` drills in `pd`, which the dialog has to show too, and whether it removes anything.
#[track_caller]
fn drilled_at(mut pd: PersistentData, hole: &Hole) -> ([f64; 2], bool) {
    let shown = |built: &BuiltModel| {
        let SketchPlane::Face {
            reference,
            frame_hint,
        } = &hole.plane
        else {
            panic!("the hole is on a face")
        };
        let frame = built.face_frame(reference, frame_hint).unwrap();
        let at = frame.lift(built.hole_center(hole, &frame, &[]).unwrap());
        [at.x(), at.y()]
    };
    let before = shown(&pd.build());
    add(&mut pd, HOLE, ModelingOperation::Hole(hole.clone()));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let after = shown(&built);
    let same = |a: [f64; 2], b: [f64; 2]| (0..2).all(|i| (a[i] - b[i]).abs() < 1e-6);
    assert!(same(before, after), "{before:?} before, {after:?} after");
    let idle = built
        .warnings
        .iter()
        .any(|w| w.message.contains("removes nothing"));
    if !idle {
        let wall = wall_center(&pd);
        assert!(same(wall, after), "drilled {wall:?}, shown {after:?}");
    }
    (after, !idle)
}

#[test]
fn a_hole_stays_inside_the_edge_it_is_measured_from() {
    let start = plate_between((0.0, 0.0), (80.0, 40.0), None);
    let from = [([80.0, 20.0], 15.0), ([40.0, 0.0], 12.0)];
    let hole = held_hole(&start, [65.0, 12.0], &from);
    for length in [80.0, 120.0, 66.0, 64.0, 60.0, 50.0] {
        let plate = plate_between((0.0, 0.0), (length, 40.0), None);
        let ([x, y], drills) = drilled_at(plate, &hole);
        assert!(
            close(x, length - 15.0) && close(y, 12.0),
            "{length}: {x}, {y}"
        );
        assert!(drills, "{length}");
    }
    // Both edges pass the spot, and one alone keeps the place along it.
    let from = [([80.0, 20.0], 15.0), ([40.0, 40.0], 12.0)];
    let hole = held_hole(&start, [65.0, 28.0], &from);
    let small = plate_between((0.0, 0.0), (60.0, 26.0), None);
    assert_eq!(drilled_at(small, &hole), ([45.0, 14.0], true));
    let hole = held_hole(&start, [65.0, 12.0], &from[..1]);
    let small = plate_between((0.0, 0.0), (60.0, 40.0), None);
    assert_eq!(drilled_at(small, &hole), ([45.0, 12.0], true));
}

#[test]
fn a_hole_across_a_cutout_never_jumps_to_its_other_side() {
    let start = plate_between((0.0, 0.0), (80.0, 40.0), Some(20.0));
    // Measured from the far edge of the cutout, whose own side of the face is the other one.
    let hole = held_hole(&start, [60.0, 20.0], &[([20.0, 20.0], 40.0)]);
    assert_eq!(drilled_at(start, &hole), ([60.0, 20.0], true));
    let short = plate_between((-40.0, 0.0), (55.0, 40.0), Some(20.0));
    assert_eq!(drilled_at(short, &hole), ([60.0, 20.0], false));
}

#[test]
fn a_hole_that_drills_where_it_is_stays_there() {
    let start = plate_between((0.0, 0.0), (120.0, 40.0), Some(20.0));
    let hole = held_hole(&start, [60.0, 20.0], &[([20.0, 20.0], 40.0)]);
    // The edge passed the spot, and the hole has drilled on the other side of it since.
    let moved = plate_between((0.0, 0.0), (120.0, 40.0), Some(65.0));
    assert_eq!(drilled_at(moved, &hole), ([25.0, 20.0], true));
}

#[test]
fn a_hole_wholly_inside_the_material_stays_there() {
    // A bar around the XY plane with a cutout from `x` on.
    let bar = |x: f64| {
        let through = |sketch: u128, mode| {
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(sketch),
                extent: ExtrudeExtent::TwoSides {
                    start: 20.0,
                    end: 20.0,
                },
                picked_mode: Some(mode),
                ..Extrude::default()
            })
        };
        let xy = || SketchPlane::World(Plane::XY);
        let mut pd = PersistentData::default();
        let outline = rect_sketch(xy(), 100, (0.0, 0.0), (106.0, 40.0));
        add(&mut pd, SKETCH, ModelingOperation::Sketch(outline));
        add(&mut pd, EXTRUDE, through(SKETCH, ExtrudeMode::Add));
        let cutout = rect_sketch(xy(), 300, (x, 10.0), (x + 20.0, 30.0));
        add(&mut pd, 20, ModelingOperation::Sketch(cutout));
        add(&mut pd, 21, through(20, ExtrudeMode::Subtract));
        pd
    };
    let hole = Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![Point2D::new(60.0, 20.0)],
        references: vec![EdgeDistance {
            edge: top_edge(&bar(20.0), [20.0, 20.0, 20.0]),
            distance: 40.0,
        }],
        extent: ExtrudeExtent::Blind { depth: 3.0 },
        ..Hole::new(4.0)
    };
    // The edge passed the spot. On its other side the hole would break out of the end of the bar.
    let mut pd = bar(65.0);
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let [x, y] = wall_center(&pd);
    assert!(close(x, 25.0) && close(y, 20.0), "{x}, {y}");
}

#[test]
fn a_picked_wall_warns_when_its_number_moves_to_another_hole() {
    use modeling_module::operation::offset_face::OffsetFace;
    use modeling_module::topo::name::GeometryKey;

    let mut pd = plate();
    let points = [151, FREE_POINT, 152].map(Uuid::from_u128);
    for (id, x) in [(points[0], 2.0), (points[2], 8.0)] {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(SKETCH),
            change: ModelingChange::Sketch(SketchChange::AddPoint {
                id,
                point: SketchPoint {
                    pos: Point2D::new(x, 5.0),
                    fixed: false,
                },
            }),
        });
    }
    let centers = |points: &[Uuid]| {
        Some(SketchPoints {
            sketch: Uuid::from_u128(SKETCH),
            points: points.to_vec(),
        })
    };
    let hole = Hole {
        points: centers(&points),
        extent: ExtrudeExtent::ThroughAll,
        drill: drill(Hole::new(1.0).tip(), true),
        ..Hole::new(1.0)
    };
    removed(&mut pd, hole);
    let wall = face_at(&pd, [5.0, 5.0, 2.5]);
    add(
        &mut pd,
        10,
        ModelingOperation::OffsetFace(OffsetFace {
            faces: vec![wall],
            offset: -0.25,
        }),
    );
    let radius = |pd: &PersistentData, x| {
        let GeometryKey::Cylinder { radius, .. } = face_at(pd, [x, 5.0, 2.5]).fingerprint.geometry
        else {
            panic!("the bore has a cylindrical wall");
        };
        radius
    };
    assert!(pd.build().warnings.is_empty());
    assert!(close(radius(&pd, 5.0), 0.75) && close(radius(&pd, 8.0), 0.5));
    let mut moved = pd.clone();
    moved.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: points[1],
            pos: Point2D::new(6.0, 5.0),
        }),
    });
    assert!(close(radius(&moved, 6.0), 0.75));
    assert!(moved.build().warnings.is_empty());
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(HOLE),
        change: ModelingChange::Hole(HoleChange::SetPoints(centers(&points[1..]))),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(close(radius(&pd, 5.0), 0.5) && close(radius(&pd, 8.0), 0.75));
    let [warning] = built.warnings.as_slice() else {
        panic!("expected the changed center, got {:?}", built.warnings);
    };
    assert_eq!(warning.step, Uuid::from_u128(10));
    assert!(warning.message.contains("another hole"));
    assert!(warning.pick_again.is_some());
    assert!(!warning.accept.is_empty());
    common::assert_cached_edits_build_afresh(&pd);
    warning.accept.iter().cloned().for_each(|tx| pd.apply(tx));
    assert!(pd.build().warnings.is_empty());
    assert!(close(radius(&pd, 8.0), 0.75));
}
