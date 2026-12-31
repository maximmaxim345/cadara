// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, Create, ModelingTransaction, PersistentData, Step,
};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{ShellError, WalkError};
use modeling_module::topo::name::{
    CapSide, Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::time::{Duration, Instant};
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
        settles: false,
        real_size: false,
        from_circles: vec![],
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
            .then(|| (name.clone(), NameRegistry::fingerprint(&sub)))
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
            .then(|| (name.clone(), NameRegistry::fingerprint(&sub)))
        })
        .expect("the box has a named top edge");
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet::new(
            0.2,
            FilletTarget::Edges(vec![TopoRef {
                name,
                selector: RefSelector::Single,
                fingerprint,
                adjacency: vec![],
            }]),
        )),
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
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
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
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: Some(Uuid::from_u128(SHELL)),
            name: format!("Step {id}"),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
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

/// A circle about the origin.
fn circle(radius: f64) -> Sketch {
    let center = Uuid::from_u128(10);
    let middle = SketchPoint {
        pos: Point2D::new(0.0, 0.0),
        fixed: false,
    };
    Sketch {
        points: vec![(center, middle)],
        entities: vec![(Uuid::from_u128(11), SketchEntity::Circle { center, radius })],
        ..rect_sketch(SketchPlane::World(Plane::XY), 0, (0.0, 0.0), (1.0, 1.0))
    }
}

/// `sketch` with its points `scale` times as far from the origin.
fn scaled(sketch: Sketch, scale: f64) -> Sketch {
    let points = sketch.points.into_iter().map(|(id, mut point)| {
        point.pos = Point2D::new(point.pos.x * scale, point.pos.y * scale);
        (id, point)
    });
    Sketch {
        points: points.collect(),
        ..sketch
    }
}

/// A loft from `bottom` on XY to `top` `height` above, and its flat face at the height `opened`.
fn lofted(bottom: Sketch, top: Sketch, height: f64, opened: f64) -> (PersistentData, TopoRef) {
    let mut pd = PersistentData::default();
    let top = Sketch {
        plane: SketchPlane::World(Plane::XY).with_offset(height),
        ..top
    };
    add(&mut pd, 1, ModelingOperation::Sketch(bottom));
    add(&mut pd, 2, ModelingOperation::Sketch(top));
    let loft = Loft {
        sections: vec![Uuid::from_u128(1), Uuid::from_u128(2)],
        mode: ExtrudeMode::Add,
        ..Loft::default()
    };
    add(&mut pd, 3, ModelingOperation::Loft(loft));
    let built = pd.build();
    let face = built
        .shape
        .faces()
        .find(|f| f.centroid().is_some_and(|c| (c.z() - opened).abs() < 1e-6))
        .expect("the loft has the end");
    let face = built
        .names
        .reference(&Shape::from_face(&face), &built.shape)
        .expect("the end is named");
    (pd, face)
}

/// `body` with its face opened by a shell `thickness` thick inward.
fn shelled_end((mut pd, face): (PersistentData, TopoRef), thickness: f64) -> BuiltModel {
    let shell = Shell {
        thickness: -thickness,
        faces: vec![face],
    };
    add(&mut pd, SHELL, ModelingOperation::Shell(shell));
    pd.build()
}

/// A cone from a radius of 20 to one of 10, and its top.
fn cone() -> (PersistentData, TopoRef) {
    lofted(circle(20.0), circle(10.0), 10.0, 10.0)
}

#[test]
fn shell_hollows_a_lofted_cone() {
    let solid = cone().0.build().shape.volume();
    let built = shelled_end(cone(), 0.5);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.volume();
    assert!(volume > 0.0 && volume < solid / 4.0, "{volume} of {solid}");
    assert_eq!(built.shape.faces().count(), 5);
}

#[test]
fn shell_hollows_a_lofted_half_disc_all_the_way() {
    // The volumes of the walls, summed up over the height. The kernel's sharp joins leave a part of the body filled.
    for (wall, exact) in [(1.5, 4_227.9), (4.0, 9_216.0)] {
        let body = lofted(half_disc(), scaled(half_disc(), 0.6), 30.0, 30.0);
        let built = shelled_end(body, wall);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let volume = built.shape.volume();
        assert!((volume / exact - 1.0).abs() < 1e-3, "{wall}: {volume}");
    }
}

#[test]
fn shell_of_a_rectangle_lofted_to_a_circle_ends_and_builds_from_the_other_end() {
    let body = |opened| {
        let xy = SketchPlane::World(Plane::XY);
        let rectangle = rect_sketch(xy, 100, (-30.0, -18.0), (30.0, 18.0));
        lofted(rectangle, circle(11.0), 80.0, opened)
    };
    // The kernel can't open the round end, where the corners run out. The sharp joins worked on it for minutes.
    let started = Instant::now();
    let built = shelled_end(body(80.0), 1.5);
    let errors: Vec<WalkError> = built.errors.into_iter().map(|e| e.error).collect();
    assert_eq!(errors, [WalkError::Shell(ShellError::Kernel)]);
    if std::env::var_os("CADARA_TEST_TIME_LIMITS").is_some() {
        assert!(started.elapsed() < Duration::from_secs(40));
    }
    // As the message says.
    let built = shelled_end(body(0.0), 1.5);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.faces().count(), 13);
}

#[test]
fn a_handle_drag_tries_the_sharp_joins_only_on_release() {
    let errors = |handle_drag| drafted_shell(cone(), 0.5, handle_drag);
    assert_eq!(errors(true), [WalkError::Shell(ShellError::Kernel)]);
    assert_eq!(errors(false), []);
}

#[test]
fn a_handle_drag_past_the_radius_of_the_edges_builds() {
    for handle_drag in [true, false] {
        let pd = extruded(rounded_rectangle(40.0, 30.0, 2.0));
        let face = top_cap_ref(&pd.build());
        let errors = drafted_shell((pd, face), 3.0, handle_drag);
        assert_eq!(errors, []);
    }
}

/// The errors of a drafted shell `thickness` thick inward that opens the face of `body`.
fn drafted_shell(
    (pd, face): (PersistentData, TopoRef),
    thickness: f64,
    handle_drag: bool,
) -> Vec<WalkError> {
    let session = SessionData {
        handle_drag,
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(SHELL),
                name: String::new(),
                operation: ModelingOperation::Shell(Shell {
                    thickness: -thickness,
                    faces: vec![face],
                }),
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
    built.errors.into_iter().map(|e| e.error).collect()
}

/// A cylinder of radius 20 and height 30 on the XY plane, its top opened by a shell `thickness` thick inward.
fn shelled_cylinder(thickness: f64) -> (f64, BuiltModel) {
    let mut sketch = half_disc();
    sketch.points.truncate(1);
    sketch.entities = vec![(
        Uuid::from_u128(20),
        SketchEntity::Circle {
            center: Uuid::from_u128(10),
            radius: 20.0,
        },
    )];
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::Blind { depth: 30.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let solid = pd.build().shape.volume();
    let face = top_cap_ref(&pd.build());
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness: -thickness,
            faces: vec![face],
        }),
    );
    (solid, pd.build())
}

#[test]
fn shell_walls_thicker_than_a_round_body_are_too_thick() {
    for wall in [20.5, 22.0, 25.0] {
        let (solid, built) = shelled_cylinder(wall);
        let errors: Vec<WalkError> = built.errors.into_iter().map(|e| e.error).collect();
        assert_eq!(errors, [WalkError::Shell(ShellError::TooThick)], "{wall}");
        assert!((built.shape.volume() - solid).abs() < 1e-6, "{wall}");
    }
}

#[test]
fn shell_walls_just_below_the_radius_of_a_round_body_build() {
    for wall in [1.0, 10.0, 19.0, 19.9] {
        let (solid, built) = shelled_cylinder(wall);
        assert!(built.errors.is_empty(), "{wall}: {:?}", built.errors);
        let r = 20.0 - wall;
        let hollow = std::f64::consts::PI * r * r * (30.0 - wall);
        let volume = built.shape.volume();
        assert!(
            (volume - (solid - hollow)).abs() < 1e-6 * solid,
            "{wall}: {volume} against {}",
            solid - hollow
        );
    }
}

/// A rectangle from `(-w/2, -h/2)` to `(w/2, h/2)` whose corners are arcs of radius `r`.
fn rounded_rectangle(w: f64, h: f64, r: f64) -> Sketch {
    let (x, y) = (w / 2.0, h / 2.0);
    let point = |id: u128, px: f64, py: f64| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(px, py),
                fixed: false,
            },
        )
    };
    let corners = [
        (x - r, y - r),
        (-x + r, y - r),
        (-x + r, -y + r),
        (x - r, -y + r),
    ];
    let ends = [
        [(x, y - r), (x - r, y)],
        [(-x + r, y), (-x, y - r)],
        [(-x, -y + r), (-x + r, -y)],
        [(x - r, -y), (x, -y + r)],
    ];
    let mut points = Vec::new();
    let mut entities = Vec::new();
    for (i, (center, [start, end])) in corners.iter().zip(ends).enumerate() {
        let base = 10 * i as u128;
        points.push(point(base + 1, center.0, center.1));
        points.push(point(base + 2, start.0, start.1));
        points.push(point(base + 3, end.0, end.1));
        entities.push((
            Uuid::from_u128(base + 4),
            SketchEntity::Arc {
                center: Uuid::from_u128(base + 1),
                start: Uuid::from_u128(base + 2),
                end: Uuid::from_u128(base + 3),
            },
        ));
        let next = 10 * ((i as u128 + 1) % 4);
        entities.push((
            Uuid::from_u128(base + 5),
            SketchEntity::Line {
                start: Uuid::from_u128(base + 3),
                end: Uuid::from_u128(next + 2),
            },
        ));
    }
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points,
        entities,
        ..rect_sketch(SketchPlane::World(Plane::XY), 0, (0.0, 0.0), (1.0, 1.0))
    }
}

#[test]
fn shell_walls_inside_and_outside_rounded_corners_build() {
    for wall in [1.0, 1.9, -3.0] {
        let built = shelled_top(rounded_rectangle(40.0, 30.0, 2.0), wall);
        assert!(built.errors.is_empty(), "{wall}: {:?}", built.errors);
        assert_eq!(
            built.shape.faces().count(),
            if wall > 0.0 { 19 } else { 27 }
        );
    }
}

/// Asserts that `built` is a box 40 x 30 x 10 of volume `outer`, whose walls are `wall` thick and meet in sharp edges inside.
fn assert_sharp_inside(built: &BuiltModel, outer: f64, wall: f64) {
    assert!(built.errors.is_empty(), "{wall}: {:?}", built.errors);
    let inside = 2.0f64.mul_add(-wall, 40.0) * 2.0f64.mul_add(-wall, 30.0) * (10.0 - wall);
    let volume = built.shape.volume();
    assert!(
        (volume - (outer - inside)).abs() < 1e-6 * outer,
        "{wall}: {volume} against {}",
        outer - inside
    );
    let faces = built.shape.faces().map(|f| Shape::from_face(&f));
    let names = faces.filter_map(|f| built.names.name_of(&f).cloned());
    let inner = names.filter(|name| name.tag == NameTag::ShellInnerFace);
    assert_eq!(inner.count(), 5, "{wall}");
}

#[test]
fn shell_walls_thicker_than_the_radius_of_the_edges_meet_in_sharp_edges() {
    let outer = std::f64::consts::PI
        .mul_add(4.0, -16.0)
        .mul_add(10.0, 12000.0);
    for wall in [2.1, 3.0, 7.0] {
        let built = shelled_top(rounded_rectangle(40.0, 30.0, 2.0), wall);
        assert_sharp_inside(&built, outer, wall);
    }
}

#[test]
fn shell_walls_that_swallow_a_chamfer_meet_in_sharp_edges() {
    let mut pd = extruded(rect_sketch(
        SketchPlane::World(Plane::XY),
        0,
        (0.0, 0.0),
        (40.0, 30.0),
    ));
    let built = pd.build();
    let edges = built.shape.edges().map(|e| Shape::from_edge(&e));
    let edges = edges
        .filter(|e| (NameRegistry::fingerprint(e).centroid[2] - 5.0).abs() < 1e-6)
        .map(|e| built.names.reference(&e, &built.shape).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(edges.len(), 4);
    let chamfer = Chamfer {
        distance: 1.0,
        target: ChamferTarget::Edges(edges),
        uneven: None,
    };
    add(&mut pd, FILLET, ModelingOperation::Chamfer(chamfer));
    let face = top_cap_ref(&pd.build());
    for wall in [1.8, 3.0] {
        let mut pd = pd.clone();
        let shell = Shell {
            thickness: -wall,
            faces: vec![face.clone()],
        };
        add(&mut pd, SHELL, ModelingOperation::Shell(shell));
        assert_sharp_inside(&pd.build(), 12000.0 - 20.0, wall);
    }
}

/// A plate 120 x 60 x 10 with 30 holes of radius 3 through it, its top opened by a shell 1 thick.
fn shelled_plate_with_holes() -> (f64, BuiltModel) {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(rect_sketch(xy.clone(), 0, (0.0, 0.0), (120.0, 60.0))),
    );
    let extrude = |sketch: u128, depth: f64, mode: ExtrudeMode| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(mode),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        })
    };
    add(&mut pd, EXTRUDE, extrude(SKETCH, 10.0, ExtrudeMode::Add));
    let mut holes = Sketch {
        plane: xy,
        ..Sketch::default()
    };
    for i in 0..30u128 {
        let (column, row) = ((i % 6) as f64, (i / 6) as f64);
        holes.points.push((
            Uuid::from_u128(1000 + i),
            SketchPoint {
                pos: Point2D::new(10.0 + 20.0 * column, 6.0 + 12.0 * row),
                fixed: false,
            },
        ));
        holes.entities.push((
            Uuid::from_u128(2000 + i),
            SketchEntity::Circle {
                center: Uuid::from_u128(1000 + i),
                radius: 3.0,
            },
        ));
    }
    add(&mut pd, 600, ModelingOperation::Sketch(holes));
    add(&mut pd, 601, extrude(600, 10.0, ExtrudeMode::Subtract));
    let solid = pd.build().shape.volume();
    let face = top_cap_ref(&pd.build());
    add(
        &mut pd,
        SHELL,
        ModelingOperation::Shell(Shell {
            thickness: -1.0,
            faces: vec![face],
        }),
    );
    (solid, pd.build())
}

#[test]
fn shell_hollows_a_plate_with_holes() {
    let (solid, built) = shelled_plate_with_holes();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.volume();
    assert!(volume > 0.0 && volume < solid / 2.0, "{volume} of {solid}");
}

#[test]
fn dragging_a_later_step_keeps_the_shell_hollow_after_release() {
    use modeling_module::inputs::NoProject;
    use modeling_module::persistent_data::WalkCache;

    let (mut pd, top) = cone();
    let shell = Shell {
        thickness: -0.5,
        faces: vec![top],
    };
    add(&mut pd, SHELL, ModelingOperation::Shell(shell));
    let sketch = common::square_sketch(40.0, 1000);
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    let mut session = common::drafting(ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(SKETCH),
        picked_mode: Some(ExtrudeMode::NewBody),
        ..Extrude::default()
    }));
    let cache = WalkCache::default();
    let fresh = pd.build_session(&session);
    assert!(fresh.errors.is_empty());
    assert!(fresh.preview.unwrap().handle.is_some());
    for dragging in [true, false] {
        session.handle_drag = dragging;
        let cached = pd.build_shown_cached(session.shown(), &NoProject, &cache.walk());
        assert_eq!(cached.errors, fresh.errors, "dragging {dragging}");
        assert!((cached.shape.volume() - fresh.shape.volume()).abs() < 1e-6);
    }
}
