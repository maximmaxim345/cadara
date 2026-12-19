use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, Create, ModelingTransaction, PersistentData, Step,
};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{ShellError, WalkError};
use modeling_module::topo::name::{
    CapSide, Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const SKETCH: u128 = 100;
const EXTRUDE: u128 = 200;
const FILLET: u128 = 300;
const SHELL: u128 = 500;

fn box_model() -> PersistentData {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(10 + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(20 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(10 + i),
                        end: Uuid::from_u128(10 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
    };
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    pd
}

/// Reference to the top extrude cap of the built box.
fn top_cap_ref(built: &BuiltModel) -> TopoRef {
    let (name, fingerprint) = built
        .shape
        .faces()
        .find_map(|f| {
            let sub = Shape::from_face(&f);
            let name = built.names.name_of(&sub)?;
            matches!(
                name.tag,
                NameTag::ExtrudeCap {
                    side: CapSide::End,
                    ..
                }
            )
            .then(|| {
                (
                    name.clone(),
                    modeling_module::topo::registry::NameRegistry::fingerprint(&sub),
                )
            })
        })
        .expect("the box has a named top cap");
    TopoRef {
        name,
        selector: RefSelector::Single,
        fingerprint,
        adjacency: vec![],
    }
}

fn shelled_box() -> PersistentData {
    let mut pd = box_model();
    let cap = top_cap_ref(&pd.build());
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness: -0.1,
            faces: vec![cap],
        }),
    );
    pd
}

#[test]
fn shell_hollows_box_and_names_inner_faces() {
    let pd = shelled_box();
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // Open-top box with 0.1 walls: 1.0 minus the 0.8 x 0.8 x 0.9 cavity.
    let expected = 0.8f64.mul_add(-(0.8 * 0.9), 1.0);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    // Inner offset faces carry shell names with their source face as parent.
    let inner: Vec<TopoName> = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter(|n| matches!(n.tag, NameTag::ShellInnerFace))
        .collect();
    assert_eq!(inner.len(), 5, "one inner face per kept box face");
    assert!(inner
        .iter()
        .all(|n| n.step == Uuid::from_u128(SHELL) && n.parents.len() == 1));
    // The removed cap's name lives on as the opening rim face.
    let cap = top_cap_ref(&pd.build());
    assert_eq!(built.names.resolve(&cap.name).len(), 1);
}

#[test]
fn shell_reference_survives_sketch_edit() {
    let mut pd = shelled_box();
    // Stretch the box to 1.5 along x; the picked cap ref must still resolve.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(11),
            pos: Point2D::new(1.5, 0.0),
        }),
    });
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(12),
            pos: Point2D::new(1.5, 1.0),
        }),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = 1.3f64.mul_add(-(0.8 * 0.9), 1.5);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

#[test]
fn shell_with_dead_reference_reports_error() {
    let mut pd = box_model();
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness: -0.1,
            faces: vec![TopoRef {
                name: TopoName {
                    step: Uuid::from_u128(999),
                    kind: SubshapeKind::Face,
                    tag: NameTag::FilletFace,
                    parents: vec![],
                },
                selector: RefSelector::Single,
                fingerprint: Fingerprint {
                    centroid: [99.0, 99.0, 99.0],
                    size: 1.0,
                    geometry: GeometryKey::Unknown,
                },
                adjacency: vec![],
            }],
        }),
    );
    let built = pd.build();
    assert!(
        built
            .errors
            .iter()
            .any(|e| e.step == Uuid::from_u128(SHELL)),
        "{:?}",
        built.errors
    );
    // The body is left un-shelled rather than half-applied.
    assert!((built.shape.volume() - 1.0).abs() < 1e-6);
}

/// The errors of a shell opening the top cap of `pd` after a fillet on one of the cap's edges.
fn shell_errors_of_filleted_top(mut pd: PersistentData) -> Vec<WalkError> {
    let built = pd.build();
    let (name, fingerprint) = built
        .shape
        .edges()
        .find_map(|e| {
            let sub = Shape::from_edge(&e);
            let name = built.names.name_of(&sub)?;
            matches!(
                name.tag,
                NameTag::ExtrudeCapEdge {
                    side: CapSide::End,
                    ..
                }
            )
            .then(|| {
                (
                    name.clone(),
                    modeling_module::topo::registry::NameRegistry::fingerprint(&sub),
                )
            })
        })
        .expect("the box has a named top edge");
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet {
            radius: 0.2,
            target: FilletTarget::Edges(vec![TopoRef {
                name,
                selector: RefSelector::Single,
                fingerprint,
                adjacency: vec![],
            }]),
        }),
    );
    let filleted = pd.build();
    let cap = top_cap_ref(&filleted);
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness: -0.1,
            faces: vec![cap],
        }),
    );
    pd.build()
        .errors
        .into_iter()
        .filter(|e| e.step == Uuid::from_u128(SHELL))
        .map(|e| e.error)
        .collect()
}

#[test]
fn shell_opening_tangent_to_fillet_reports_error() {
    assert_eq!(
        shell_errors_of_filleted_top(box_model()),
        [WalkError::Shell(ShellError::SmoothOpening)]
    );
}

#[test]
fn shell_opening_a_face_with_a_through_hole_and_a_fillet_names_the_fillet() {
    let mut pd = box_model();
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: 1.0,
    };
    add(
        &mut pd,
        600,
        ModelingOperation::Sketch(rect_sketch(plane, 700, (0.4, 0.4), (0.6, 0.6))),
    );
    add(
        &mut pd,
        601,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(600),
            extent: ExtrudeExtent::Blind { depth: -1.5 },
            picked_mode: Some(ExtrudeMode::Subtract),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    assert_eq!(
        shell_errors_of_filleted_top(pd),
        [WalkError::Shell(ShellError::SmoothOpening)]
    );
}

#[test]
fn shell_too_thick_asks_for_a_smaller_thickness() {
    let mut pd = box_model();
    let cap = top_cap_ref(&pd.build());
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness: -0.6,
            faces: vec![cap],
        }),
    );
    let built = pd.build();
    assert!(
        built.errors.iter().any(|e| e.step == Uuid::from_u128(SHELL)
            && e.error == WalkError::Shell(ShellError::TooThick)),
        "{:?}",
        built.errors
    );
}

#[test]
fn shell_opening_a_face_with_a_hole_says_so() {
    let mut pd = shelled_box();
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: 1.0,
    };
    for (id, operation) in [
        (
            600,
            ModelingOperation::Sketch(rect_sketch(plane, 700, (0.4, 0.4), (0.6, 0.6))),
        ),
        (
            601,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(600),
                extent: ExtrudeExtent::Blind { depth: -0.5 },
                picked_mode: Some(ExtrudeMode::Subtract),
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: Some(Uuid::from_u128(SHELL)),
            name: format!("Step {id}"),
            operation,
            part_number: None,
        }));
    }
    let built = pd.build();
    assert!(
        built.errors.iter().any(|e| e.step == Uuid::from_u128(SHELL)
            && e.error == WalkError::Shell(ShellError::FaceWithHoles)),
        "{:?}",
        built.errors
    );
}

#[test]
fn shell_hollows_the_body_of_the_opened_face_beside_another_body() {
    let mut pd = box_model();
    common::cube(&mut pd, 3.0, 1);
    let cap = top_cap_ref(&pd.build());
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness: -0.1,
            faces: vec![cap],
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let masses: Vec<f64> = built.shape.solids().iter().map(Shape::volume).collect();
    assert_eq!(masses.len(), 2);
    assert!(masses.iter().any(|m| (m - 1.0).abs() < 1e-6), "{masses:?}");
    assert!(masses.iter().any(|m| *m < 0.5), "{masses:?}");
}

/// The centroid of the outer side of a peg, a solid of its own beside the dry box's main body.
const PEG_SIDE: [f64; 3] = [19.86, -11.47, 39.0];

fn masses(shape: &Shape) -> Vec<f64> {
    shape.solids().iter().map(Shape::volume).collect()
}

/// The masses of the solids of `log` before and after a shell of `thickness` opening the face whose centroid is at `at`.
fn shelled(log: &[u8], at: [f64; 3], thickness: f64) -> (Vec<f64>, Vec<f64>, Vec<WalkError>) {
    let mut pd = common::saved_part(log);
    let built = pd.build();
    let before = masses(&built.shape);
    let face = built
        .shape
        .faces()
        .find(|f| {
            f.centroid().is_some_and(|c| {
                (c.x() - at[0]).abs() + (c.y() - at[1]).abs() + (c.z() - at[2]).abs() < 1.0
            })
        })
        .expect("a face sits there");
    let face = built
        .names
        .reference(&Shape::from_face(&face), &built.shape)
        .expect("the face is named");
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness,
            faces: vec![face],
        }),
    );
    let built = pd.build();
    let after = masses(&built.shape);
    (
        before,
        after,
        built.errors.into_iter().map(|e| e.error).collect(),
    )
}

#[test]
fn shell_hollows_a_dry_box_peg_and_refuses_the_main_body_it_would_break() {
    let dry_box = include_bytes!("data/drybox.log");
    let (before, peg, errors) = shelled(dry_box, PEG_SIDE, -1.0);
    assert_eq!(errors, []);
    assert_eq!(peg[0], before[0]);
    assert!(peg[1] > 0.0 && peg[1] < before[1], "{peg:?}");
    let (before, main, errors) = shelled(dry_box, [0.0, 0.0, 82.0], -1.0);
    assert_eq!(errors, [WalkError::Shell(ShellError::Kernel)]);
    assert_eq!(main, before);
}

#[test]
fn shell_refuses_walls_outside_a_curved_wall_the_kernel_builds_inside_out() {
    let (before, after, errors) = shelled(
        include_bytes!("data/drybox-1.log"),
        [0.0, -109.0, 35.0],
        0.5,
    );
    assert_eq!(errors, [WalkError::Shell(ShellError::SmoothOpening)]);
    assert_eq!(after, before);
}

/// A body extruded 10 from `sketch`, its top opened by a shell `thickness` thick.
fn shelled_top(sketch: Sketch, thickness: f64) -> BuiltModel {
    let mut pd = extruded(sketch);
    let face = top_cap_ref(&pd.build());
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness: -thickness,
            faces: vec![face],
        }),
    );
    pd.build()
}

/// `sketch` extruded 10 up.
fn extruded(sketch: Sketch) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    pd
}

/// A half disc of radius 20 below the X axis, an arc and the line closing it.
fn half_disc() -> Sketch {
    let point = |id: u128, x: f64, y: f64| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        )
    };
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![
            point(10, 0.0, 0.0),
            point(11, -20.0, 0.0),
            point(12, 20.0, 0.0),
        ],
        entities: vec![
            (
                Uuid::from_u128(20),
                SketchEntity::Arc {
                    center: Uuid::from_u128(10),
                    start: Uuid::from_u128(11),
                    end: Uuid::from_u128(12),
                },
            ),
            (
                Uuid::from_u128(21),
                SketchEntity::Line {
                    start: Uuid::from_u128(12),
                    end: Uuid::from_u128(11),
                },
            ),
        ],
        ..rect_sketch(SketchPlane::World(Plane::XY), 0, (0.0, 0.0), (1.0, 1.0))
    }
}

#[test]
fn shell_hollows_a_body_whose_side_is_one_arc_and_one_line() {
    for wall in [0.4f64, 0.5, 1.0, 2.0] {
        let built = shelled_top(half_disc(), wall);
        assert!(built.errors.is_empty(), "{wall}: {:?}", built.errors);
        // The inside is the disc of radius 20 - wall cut wall below its diameter, wall above the bottom.
        let r = 20.0 - wall;
        let inner =
            (r * r * (wall / r).acos() - wall * r.mul_add(r, -wall * wall).sqrt()) * (10.0 - wall);
        let outer = std::f64::consts::PI * 200.0 * 10.0;
        let volume = built.shape.volume();
        assert!(
            (volume - (outer - inner)).abs() < 1e-6 * outer,
            "{wall}: {volume} against {}",
            outer - inner
        );
        assert_eq!(built.shape.faces().count(), 7, "{wall}");
    }
}

#[test]
fn shell_hollows_a_lofted_cone() {
    let circle = |plane: SketchPlane, base: u128, radius: f64| Sketch {
        plane,
        points: vec![(
            Uuid::from_u128(base),
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(base + 1),
            SketchEntity::Circle {
                center: Uuid::from_u128(base),
                radius,
            },
        )],
        ..rect_sketch(SketchPlane::World(Plane::XY), 0, (0.0, 0.0), (1.0, 1.0))
    };
    let xy = SketchPlane::World(Plane::XY);
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(circle(xy.clone(), 10, 20.0)),
    );
    let top = SketchPlane::Offset {
        base: Box::new(xy),
        distance: 10.0,
    };
    add(&mut pd, 2, ModelingOperation::Sketch(circle(top, 20, 10.0)));
    add(
        &mut pd,
        3,
        ModelingOperation::Loft(Loft {
            sections: vec![Uuid::from_u128(1), Uuid::from_u128(2)],
            mode: ExtrudeMode::Add,
            centerline: CurveChain::default(),
        }),
    );
    let lofted = pd.build();
    let solid = lofted.shape.volume();
    let face = lofted
        .shape
        .faces()
        .find(|f| f.centroid().is_some_and(|c| (c.z() - 10.0).abs() < 1e-6))
        .expect("the cone has a top");
    let face = lofted
        .names
        .reference(&Shape::from_face(&face), &lofted.shape)
        .expect("the top is named");
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness: -0.5,
            faces: vec![face],
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.volume();
    assert!(volume > 0.0 && volume < solid / 4.0, "{volume} of {solid}");
    assert_eq!(built.shape.faces().count(), 5);
}

#[test]
fn a_handle_drag_tries_the_other_joins_only_on_release() {
    let pd = extruded(half_disc());
    let face = top_cap_ref(&pd.build());
    let session = |handle_drag| SessionData {
        handle_drag,
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(SHELL),
                name: String::new(),
                operation: ModelingOperation::Shell(Shell {
                    thickness: -0.5,
                    faces: vec![face.clone()],
                }),
                part_number: None,
                expressions: vec![],
                suppressed: false,
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let errors = |handle_drag| -> Vec<WalkError> {
        pd.build_session(&session(handle_drag))
            .errors
            .into_iter()
            .map(|e| e.error)
            .collect()
    };
    assert_eq!(errors(true), [WalkError::Shell(ShellError::Kernel)]);
    assert_eq!(errors(false), []);
}
