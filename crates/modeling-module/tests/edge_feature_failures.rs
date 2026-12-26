// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget, SecondSize, Uneven};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{EndRadius, Fillet, FilletTarget, RadiusSet};
use modeling_module::operation::pattern::{Axis, AxisRef};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::session_data::Rollback;
use modeling_module::step_error::{
    ChamferError, Corner, FilletError, Length, PickedEdge, WalkError,
};
use modeling_module::tool::sizes::{start_radius, Rounding};
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use occara::shape::{CurveType, Shape};
use std::cell::Cell;
use uuid::Uuid;
use web_time::{Duration, Instant};

mod common;
use common::{add, rect_sketch, saved_part, saved_part_at, Stopped};

const PROBE: u128 = 900;

fn circle_sketch(center: (f64, f64), radius: f64, id_base: u128) -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            Uuid::from_u128(id_base),
            SketchPoint {
                pos: Point2D::new(center.0, center.1),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(id_base + 1),
            SketchEntity::Circle {
                center: Uuid::from_u128(id_base),
                radius,
            },
        )],
        ..Sketch::default()
    }
}

fn extrude(pd: &mut PersistentData, id: u128, sketch: u128, depth: f64) {
    add(
        pd,
        id,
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
        }),
    );
}

/// A 2 x 2 x 2 box standing on the XY plane.
fn cube() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (0.0, 0.0),
            (2.0, 2.0),
        )),
    );
    extrude(&mut pd, 2, 1, 2.0);
    pd
}

/// References to the edges of the built model that `pick` takes, in model order.
fn edges_where(pd: &PersistentData, pick: impl Fn(&occara::shape::Edge) -> bool) -> Vec<TopoRef> {
    let built = pd.build();
    built
        .shape
        .edges()
        .filter(|e| pick(e))
        .map(|e| {
            built
                .names
                .reference(&Shape::from_edge(&e), &built.shape)
                .expect("the edge is named")
        })
        .collect()
}

fn edge_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    edges_where(pd, |e| {
        e.centroid().is_some_and(|c| {
            (c.x() - at[0]).abs() + (c.y() - at[1]).abs() + (c.z() - at[2]).abs() < 0.05
        })
    })
    .pop()
    .expect("an edge sits there")
}

fn probe_errors(mut pd: PersistentData, operation: ModelingOperation) -> Vec<WalkError> {
    add(&mut pd, PROBE, operation);
    pd.build_with(&Stopped(Instant::now()))
        .errors
        .into_iter()
        .filter(|e| e.step == Uuid::from_u128(PROBE))
        .map(|e| e.error)
        .collect()
}

fn fillet(edges: Vec<TopoRef>, radius: f64) -> ModelingOperation {
    ModelingOperation::Fillet(Fillet::new(radius, FilletTarget::Edges(edges)))
}

fn chamfer(edges: Vec<TopoRef>, distance: f64) -> ModelingOperation {
    ModelingOperation::Chamfer(Chamfer::new(distance, ChamferTarget::Edges(edges)))
}

#[test]
fn a_fillet_wider_than_the_faces_names_the_edge_and_a_radius_that_builds() {
    let pd = cube();
    let edges = vec![edge_at(&pd, [1.0, 0.0, 2.0]), edge_at(&pd, [1.0, 2.0, 0.0])];
    let errors = probe_errors(pd.clone(), fillet(edges.clone(), 5.0));
    let [WalkError::Fillet(FilletError::TooLarge { edge, builds })] = errors.as_slice() else {
        panic!("{errors:?}");
    };
    assert_eq!(*edge, PickedEdge(Some(0)));
    assert!(builds.to_mm() < 2.0, "{builds}");
    assert_eq!(probe_errors(pd, fillet(edges, builds.to_mm())), []);
}

/// A 60 degree wedge, 1 mm thick at its back, standing 2 mm tall.
fn wedge() -> PersistentData {
    let tip = 3f64.sqrt() / 2.0;
    let corners = [(0.0, 0.0), (tip, 0.5), (0.0, 1.0)];
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(Sketch {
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
            entities: (0..3u128)
                .map(|i| {
                    (
                        Uuid::from_u128(20 + i),
                        SketchEntity::Line {
                            start: Uuid::from_u128(10 + i),
                            end: Uuid::from_u128(10 + (i + 1) % 3),
                        },
                    )
                })
                .collect(),
            ..Sketch::default()
        }),
    );
    extrude(&mut pd, 2, 1, 2.0);
    pd
}

#[test]
fn a_fillet_on_a_sharp_wedge_needs_more_room_than_its_radius() {
    let pd = wedge();
    let tip = edge_at(&pd, [3f64.sqrt() / 2.0, 0.5, 1.0]);
    // The faces beside the tip are 1 mm wide, a 60 degree corner rounds back sqrt(3) times its radius.
    let errors = probe_errors(pd.clone(), fillet(vec![tip.clone()], 0.8));
    let [WalkError::Fillet(FilletError::TooLarge { edge, builds })] = errors.as_slice() else {
        panic!("{errors:?}");
    };
    assert_eq!(*edge, PickedEdge(Some(0)));
    assert!(builds.to_mm() < 0.8 && builds.to_mm() > 0.4, "{builds}");
    assert_eq!(probe_errors(pd, fillet(vec![tip], builds.to_mm())), []);
}

/// A disc of radius 105 with a pillar of radius 7.5 standing out of its rim, both 51 tall.
fn disc_with_pillar() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(circle_sketch((0.0, 0.0), 105.0, 100)),
    );
    extrude(&mut pd, 2, 1, 51.0);
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(circle_sketch((50.0, 97.5), 7.5, 200)),
    );
    extrude(&mut pd, 4, 3, 51.0);
    pd
}

/// The top arc of the pillar, which ends at corners where the disc's rim and a hollow edge meet it.
fn pillar_top(pd: &PersistentData) -> TopoRef {
    edges_where(pd, |e| {
        e.circle_radius().is_some_and(|r| (r - 7.5).abs() < 1e-6)
            && e.centroid().is_some_and(|c| (c.z() - 51.0).abs() < 1e-6)
    })
    .pop()
    .expect("the pillar has a top arc")
}

/// The edges that end where the top arc of the pillar does: the disc's rim and the two hollow edges.
fn meeting_pillar_top(pd: &PersistentData) -> Vec<TopoRef> {
    let top = pillar_top(pd);
    let ends: Vec<Shape> = pd
        .build()
        .names
        .resolve_single(&top)
        .expect("the pillar has a top arc")
        .vertices()
        .map(|v| Shape::from_vertex(&v))
        .collect();
    let mut edges = edges_where(pd, |e| {
        let place = |v: &Shape| NameRegistry::fingerprint(v);
        Shape::from_edge(e).vertices().any(|v| {
            let at = place(&Shape::from_vertex(&v));
            ends.iter().any(|end| place(end).matches(&at))
        })
    });
    edges.retain(|e| e.name != top.name);
    edges
}

/// The edges where the pillar meets the disc, which run up to the corners of its top arc.
fn pillar_corners(pd: &PersistentData) -> Vec<TopoRef> {
    edges_where(pd, |e| {
        e.curve_type()
            .is_some_and(|c| matches!(c, CurveType::Line { .. }))
            && e.centroid()
                .is_some_and(|c| ((c.x() - 50.0).hypot(c.y() - 97.5) - 7.5).abs() < 1e-6)
    })
}

#[test]
fn a_fillet_ending_at_a_corner_it_cannot_round_says_to_pick_the_edges_there() {
    let pd = disc_with_pillar();
    let errors = probe_errors(pd.clone(), fillet(vec![pillar_top(&pd)], 1.0));
    assert_eq!(
        errors,
        [WalkError::Fillet(FilletError::Corner(Corner {
            edge: PickedEdge(Some(0)),
            on_chain: false,
            radius: None,
        }))]
    );
    let mut edges = vec![pillar_top(&pd)];
    edges.extend(pillar_corners(&pd));
    assert_eq!(probe_errors(pd, fillet(edges, 1.0)), []);
}

#[test]
fn a_changing_fillet_ending_at_a_corner_it_cannot_round_names_a_radius_for_the_edges_there() {
    let pd = disc_with_pillar();
    let top = pillar_top(&pd);
    let ends = pd
        .build()
        .radius_ends(std::slice::from_ref(&top))
        .expect("the arc has two ends");
    for start in ends {
        let mut changing = Fillet::new(4.0, FilletTarget::Edges(vec![top.clone()]));
        changing.end = Some(Box::new(EndRadius { radius: 6.0, start }));
        let errors = probe_errors(pd.clone(), ModelingOperation::Fillet(changing.clone()));
        let [error @ WalkError::Fillet(FilletError::Corner(Corner {
            radius: Some(radius),
            ..
        }))] = errors.as_slice()
        else {
            panic!("{errors:?}");
        };
        assert_eq!(
            error.to_string(),
            format!("The fillet can't end at the corner where Edge 1 meets other edges. Use Add another radius to round the edges that meet it there too. A radius of {radius} builds.")
        );
        changing.more_sets = vec![RadiusSet {
            id: Uuid::from_u128(1000),
            radius: radius.to_mm(),
            edges: meeting_pillar_top(&pd),
            end: None,
        }];
        assert_eq!(
            probe_errors(pd.clone(), ModelingOperation::Fillet(changing)),
            []
        );
    }
}

/// The disc with a boss of radius 45 on it and a pillar out of its rim like the other one, but with a flat outer side,
/// so the outline of its top is one chain of an arc, that side and another arc.
fn disc_with_boss() -> PersistentData {
    let mut pd = PersistentData::default();
    for (id, sketch, height) in [
        (1, circle_sketch((0.0, 0.0), 105.0, 100), 51.0),
        (3, circle_sketch((0.0, -40.0), 45.0, 200), 100.0),
    ] {
        add(&mut pd, id, ModelingOperation::Sketch(sketch));
        extrude(&mut pd, id + 1, id, height);
    }
    let point = |i: u128| Uuid::from_u128(300 + i);
    let line = |start, end| SketchEntity::Line {
        start: point(start),
        end: point(end),
    };
    let arc = |center, start, end| SketchEntity::Arc {
        center: point(center),
        start: point(start),
        end: point(end),
    };
    let places = [
        (3.0, 102.0),
        (3.0, 117.0),
        (-3.0, 117.0),
        (-3.0, 102.0),
        (3.0, 109.5),
        (-3.0, 109.5),
    ];
    let pillar = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..)
            .zip(places)
            .map(|(i, (x, y))| {
                let pos = Point2D::new(x, y);
                (point(i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: vec![
            (Uuid::from_u128(310), arc(4, 0, 1)),
            (Uuid::from_u128(311), line(1, 2)),
            (Uuid::from_u128(312), arc(5, 2, 3)),
            (Uuid::from_u128(313), line(3, 0)),
        ],
        ..Sketch::default()
    };
    add(&mut pd, 5, ModelingOperation::Sketch(pillar));
    extrude(&mut pd, 6, 5, 51.0);
    pd
}

#[test]
fn a_corner_at_the_end_of_a_chain_names_the_set_rounding_it() {
    let pd = disc_with_boss();
    let boss = edges_where(&pd, |e| {
        e.circle_radius().is_some_and(|r| (r - 45.0).abs() < 1e-6)
            && e.centroid().is_some_and(|c| (c.z() - 100.0).abs() < 1e-6)
    });
    assert_eq!(boss.len(), 1);
    let mut fillet = Fillet::new(30.0, FilletTarget::Edges(boss));
    fillet.more_sets = vec![RadiusSet {
        id: Uuid::from_u128(1000),
        radius: 1.0,
        edges: vec![edge_at(&pd, [0.0, 117.0, 51.0])],
        end: None,
    }];
    assert_eq!(
        probe_errors(pd.clone(), ModelingOperation::Fillet(fillet)),
        [WalkError::FilletSet {
            set: 1,
            error: FilletError::Corner(Corner {
                edge: PickedEdge(Some(0)),
                on_chain: true,
                radius: None,
            }),
        }]
    );
}

#[test]
fn a_chamfer_names_a_corner_only_when_picking_the_edges_there_builds() {
    let pd = disc_with_pillar();
    let top = pillar_top(&pd);
    let errors = probe_errors(pd, chamfer(vec![top], 1.0));
    assert_eq!(
        errors,
        [WalkError::Chamfer(ChamferError::Corner(Corner {
            edge: PickedEdge(Some(0)),
            on_chain: false,
            radius: None,
        }))]
    );
}

/// A shaft of radius 5 with a block from z = 10 on it, whose side at y = 0 meets the shaft along its seam.
fn block_on_a_shaft() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(circle_sketch((0.0, 0.0), 5.0, 100)),
    );
    extrude(&mut pd, 2, 1, 30.0);
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY).with_offset(10.0),
            300,
            (0.0, 0.0),
            (8.0, 3.0),
        )),
    );
    extrude(&mut pd, 4, 3, 4.0);
    pd
}

#[test]
fn a_fillet_or_chamfer_ending_along_the_seam_of_a_shaft_fails_instead_of_crashing() {
    let pd = block_on_a_shaft();
    let arc = edges_where(&pd, |e| {
        e.circle_radius().is_some() && e.centroid().is_some_and(|c| (c.z() - 10.0).abs() < 1e-6)
    });
    assert_eq!(arc.len(), 1);
    assert_eq!(
        probe_errors(pd.clone(), fillet(arc.clone(), 1.0)),
        [WalkError::Fillet(FilletError::KernelOnEdge)]
    );
    assert_eq!(
        probe_errors(pd, chamfer(arc, 1.0)),
        [WalkError::Chamfer(ChamferError::KernelOnEdge)]
    );
}

#[test]
fn a_chamfer_of_two_sizes_names_the_corner_and_builds_with_the_edges_there() {
    let pd = disc_with_pillar();
    let uneven = |edges: Vec<TopoRef>| {
        let sides = pd.build().chamfer_sides(&edges, &[]);
        ModelingOperation::Chamfer(Chamfer {
            uneven: Some(Box::new(Uneven {
                size: SecondSize::Distance(1.2),
                sides,
                flip: false,
            })),
            ..Chamfer::new(1.0, ChamferTarget::Edges(edges))
        })
    };
    let mut edges = vec![pillar_top(&pd)];
    assert_eq!(
        probe_errors(pd.clone(), uneven(edges.clone())),
        [WalkError::Chamfer(ChamferError::Corner(Corner {
            edge: PickedEdge(Some(0)),
            on_chain: false,
            radius: None,
        }))]
    );
    edges.extend(meeting_pillar_top(&pd));
    assert_eq!(probe_errors(pd.clone(), uneven(edges)), []);
}

#[test]
fn a_fillet_the_kernel_refuses_from_the_picked_edge_starts_from_another_edge_of_its_chain() {
    let pd = saved_part(include_bytes!("data/drybox-1.log"));
    // The shorter of the two arcs around the lid's lower ledge, which the kernel fails to start from.
    let arc = edges_where(&pd, |e| {
        e.circle_radius().is_some_and(|r| (r - 103.8).abs() < 1e-6)
            && e.length().is_some_and(|l| (l - 163.05).abs() < 0.01)
    })
    .pop()
    .expect("the ledge has the short arc");
    let mut pd = pd;
    add(&mut pd, PROBE, fillet(vec![arc], 0.2));
    let built = pd.build();
    assert_eq!(built.errors, []);
    let rounded = built
        .shape
        .faces()
        .filter(|f| {
            built
                .names
                .name_of(&Shape::from_face(f))
                .is_some_and(|n| n.step == Uuid::from_u128(PROBE))
        })
        .count();
    assert!(rounded > 0);
}

#[test]
fn a_fillet_beside_a_sliver_face_names_its_width() {
    let mut pd = cube();
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY).with_offset(2.0),
            300,
            (0.0, 0.0),
            (2.0, 1.95),
        )),
    );
    extrude(&mut pd, 4, 3, 1.0);
    let ledge = edge_at(&pd, [1.0, 2.0, 2.0]);
    assert_eq!(
        probe_errors(pd, fillet(vec![ledge], 0.5)),
        [WalkError::Fillet(FilletError::NarrowFace {
            edge: PickedEdge(Some(0)),
            width: Length::mm(0.05),
        })]
    );
}

/// The size a too large fillet or chamfer names, `None` when it names none.
fn advised(errors: &[WalkError]) -> Option<f64> {
    match errors {
        [WalkError::Fillet(
            FilletError::TooLarge { builds, .. } | FilletError::Smaller { builds },
        )
        | WalkError::Chamfer(
            ChamferError::TooLarge { builds, .. }
            | ChamferError::Meets { builds, .. }
            | ChamferError::Smaller { builds, .. },
        )] => Some(builds.to_mm()),
        _ => None,
    }
}

#[test]
fn a_chamfer_too_large_for_the_dry_box_lid_names_a_distance_that_builds() {
    let pd = saved_part(include_bytes!("data/drybox.log"));
    let lid_edge = edge_at(&pd, [0.0, -14.5, 100.5]);
    let errors = probe_errors(pd.clone(), chamfer(vec![lid_edge.clone()], 3.0));
    assert!(
        matches!(
            errors.as_slice(),
            [WalkError::Chamfer(ChamferError::TooLarge { .. })]
        ),
        "{errors:?}"
    );
    let distance = advised(&errors).expect("the error names a distance");
    assert_eq!(probe_errors(pd, chamfer(vec![lid_edge], distance)), []);
}

#[test]
fn a_fillet_whose_faces_leave_room_for_more_names_a_radius_that_builds_without_blaming_them() {
    let pd = saved_part(include_bytes!("data/drybox-1.log"));
    // The pillar's top arc runs on along the rim, where the wall below has an edge 0.5 mm down, yet a 0.85 mm fillet builds.
    let arc = edge_at(&pd, [-50.5238, 101.1205, 51.0]);
    let errors = probe_errors(pd.clone(), fillet(vec![arc.clone()], 2.0));
    assert!(
        matches!(
            errors.as_slice(),
            [WalkError::Fillet(FilletError::Smaller { .. })]
        ),
        "{errors:?}"
    );
    let radius = advised(&errors).expect("the error names a radius");
    assert_eq!(probe_errors(pd, fillet(vec![arc], radius)), []);
}

/// A clock that runs an hour on each time it is read.
struct HourPerRead(Cell<u32>, Instant);

impl ProjectInputs for HourPerRead {
    fn now(&self) -> Instant {
        self.0.set(self.0.get() + 1);
        self.1 + Duration::from_secs(3600 * u64::from(self.0.get()))
    }
}

#[test]
fn a_failed_fillet_out_of_time_for_trial_builds_says_only_that_it_failed() {
    let mut pd = cube();
    let edges = vec![edge_at(&pd, [1.0, 0.0, 2.0]), edge_at(&pd, [1.0, 2.0, 0.0])];
    add(&mut pd, PROBE, fillet(edges, 5.0));
    let errors: Vec<WalkError> = pd
        .build_with(&HourPerRead(Cell::new(0), Instant::now()))
        .errors
        .into_iter()
        .map(|e| e.error)
        .collect();
    assert_eq!(errors, [WalkError::Fillet(FilletError::Kernel)]);
}

/// A clock that jumps an hour on its second read and then stands still.
struct JumpOnce(Cell<u32>, Instant);

impl ProjectInputs for JumpOnce {
    fn now(&self) -> Instant {
        self.0.set(self.0.get() + 1);
        if self.0.get() == 1 {
            self.1
        } else {
            self.1 + Duration::from_secs(3600)
        }
    }
}

#[test]
fn failing_fillets_share_one_diagnosis_time_per_walk() {
    let mut pd = cube();
    let edges = vec![edge_at(&pd, [1.0, 0.0, 2.0]), edge_at(&pd, [1.0, 2.0, 0.0])];
    add(&mut pd, PROBE, fillet(edges.clone(), 5.0));
    add(&mut pd, PROBE + 1, fillet(edges, 5.0));
    let errors: Vec<WalkError> = pd
        .build_with(&JumpOnce(Cell::new(0), Instant::now()))
        .errors
        .into_iter()
        .map(|e| e.error)
        .collect();
    assert_eq!(
        errors,
        [
            WalkError::Fillet(FilletError::Kernel),
            WalkError::Fillet(FilletError::Kernel)
        ]
    );
}

/// The Enclosure of `bench-tester-d.log` with Fillet 3 on the cutout and the rib Extrude 5 after it.
#[test]
fn a_fillet_the_kernel_builds_broken_fails_and_later_adds_keep_the_model() {
    let pd = saved_part_at(include_bytes!("data/bench-tester-d.log"), "Enclosure", 28);
    let step = |name: &str| {
        pd.steps()
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("the enclosure has {name}"))
            .id
    };
    let built = pd.build_until_with(Rollback::After(step("Fillet 3")), &Stopped(Instant::now()));
    let error = built
        .errors
        .iter()
        .find(|e| e.step == step("Fillet 3"))
        .expect("the broken fillet fails");
    assert!(
        error.error.to_string().contains("or less"),
        "it names a size that builds: {}",
        error.error
    );
    let built = pd.build();
    assert!(built.shape.is_valid());
    assert_eq!(built.shape.solids().len(), 1, "{:?}", built.errors);
    assert!(
        built.errors.iter().all(|e| e.step == step("Fillet 3")),
        "{:?}",
        built.errors
    );
}

/// A ring 10 mm high with a 0.6 mm wall, and its two top rims.
fn thin_ring() -> (PersistentData, Vec<TopoRef>) {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(circle_sketch((0.0, 0.0), 10.0, 100)),
    );
    extrude(&mut pd, 2, 1, 10.0);
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(circle_sketch((0.0, 0.0), 9.4, 110)),
    );
    add(
        &mut pd,
        4,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(3),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            picked_mode: Some(ExtrudeMode::Subtract),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let rims = edges_where(&pd, |e| {
        e.circle_radius().is_some() && e.centroid().is_some_and(|c| (c.z() - 10.0).abs() < 1e-6)
    });
    (pd, rims)
}

#[test]
fn a_chamfer_as_large_as_the_room_of_a_thin_wall_names_a_distance_that_builds() {
    let (pd, rims) = thin_ring();
    let errors = probe_errors(pd.clone(), chamfer(rims.clone(), 0.3));
    let distance = advised(&errors).expect("the error names a distance");
    assert_eq!(probe_errors(pd, chamfer(rims, distance)), []);
}

#[test]
fn chamfers_meeting_across_a_thin_face_name_both_edges() {
    let (pd, rims) = thin_ring();
    let errors = probe_errors(pd, chamfer(rims, 0.3));
    let [WalkError::Chamfer(ChamferError::Meets { edge, other, .. })] = errors.as_slice() else {
        panic!("{errors:?}");
    };
    assert_eq!([edge.0, other.0].map(|p| p.is_some()), [true, true]);
    assert_ne!(edge, other);
}

/// A drum of radius 34 and height 30 under a cone, with a 10 mm hole across it whose top lies 0.1 mm under the rim.
fn drum_with_hole_under_its_rim() -> PersistentData {
    let corners = [
        (0.0, 0.0),
        (34.0, 0.0),
        (34.0, 30.0),
        (24.9, 44.0),
        (0.0, 44.0),
    ];
    let count = corners.len() as u128;
    let point = |i: u128| Uuid::from_u128(100 + i % count);
    let profile = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: (0..count)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    point(i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..count)
            .map(|i| {
                let line = SketchEntity::Line {
                    start: point(i),
                    end: point(i + 1),
                };
                (Uuid::from_u128(200 + i), line)
            })
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(profile));
    add(
        &mut pd,
        2,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(1),
            axis: Some(Axis::picked(AxisRef::SketchLine {
                sketch: Uuid::from_u128(1),
                entity: Uuid::from_u128(200 + count - 1),
            })),
            angle: std::f64::consts::TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    let mut hole = circle_sketch((10.0, 24.9), 5.0, 300);
    hole.plane = SketchPlane::World(Plane::YZ);
    add(&mut pd, 3, ModelingOperation::Sketch(hole));
    add(
        &mut pd,
        4,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(3),
            extent: ExtrudeExtent::ThroughAll,
            picked_mode: Some(ExtrudeMode::Subtract),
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

#[test]
fn a_fillet_leaving_a_face_that_cannot_mesh_fails_and_names_a_radius_that_builds() {
    let pd = drum_with_hole_under_its_rim();
    let rim = edge_at(&pd, [0.0, 0.0, 30.0]);
    let errors = probe_errors(pd.clone(), fillet(vec![rim.clone()], 0.5));
    assert!(
        !errors.is_empty(),
        "the 0.5 mm fillet builds, so the kernel may now leave every face of it drawable"
    );
    let radius = advised(&errors).unwrap_or_else(|| panic!("the error names a radius: {errors:?}"));
    assert_eq!(probe_errors(pd, fillet(vec![rim], radius)), []);
}

/// A 20 x 20 x 6 plate, its upright corners rounded by 3 when `rounded`, with a boss of radius 5
/// that stands `gap` off its side at x 20, or reaches past it when negative.
fn plate_with_boss(gap: f64, rounded: bool) -> PersistentData {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    let plate = rect_sketch(xy, 100, (0.0, 0.0), (20.0, 20.0));
    add(&mut pd, 1, ModelingOperation::Sketch(plate));
    extrude(&mut pd, 2, 1, 6.0);
    if rounded {
        let corners = [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)];
        let upright = corners.map(|(x, y)| edge_at(&pd, [x, y, 3.0]));
        add(&mut pd, 3, fillet(upright.into(), 3.0));
    }
    let boss = circle_sketch((15.0 - gap, 10.0), 5.0, 200);
    add(&mut pd, 4, ModelingOperation::Sketch(boss));
    extrude(&mut pd, 5, 4, 15.0);
    pd
}

#[test]
fn an_edge_that_another_one_only_just_touches_is_refused_by_name() {
    let pd = plate_with_boss(0.0, false);
    let sound = edge_at(&pd, [0.0, 10.0, 6.0]);
    let rim = edge_at(&pd, [20.0, 5.0, 6.0]);
    let around_the_boss = edge_at(&pd, [15.0, 10.0, 6.0]);
    assert_eq!(
        probe_errors(pd.clone(), fillet(vec![sound.clone()], 1.0)),
        []
    );
    let second = Corner {
        edge: PickedEdge(Some(1)),
        on_chain: false,
        radius: None,
    };
    for touched in [rim.clone(), around_the_boss] {
        let picked = vec![sound.clone(), touched];
        assert_eq!(
            probe_errors(pd.clone(), fillet(picked.clone(), 1.0)),
            [WalkError::Fillet(FilletError::Touched(second))]
        );
        assert_eq!(
            probe_errors(pd.clone(), chamfer(picked, 0.1)),
            [WalkError::Chamfer(ChamferError::Touched(second))]
        );
    }
    let error = probe_errors(pd, fillet(vec![rim], 1.0));
    assert_eq!(
        error[0].to_string(),
        "Another edge of the same face only just touches Edge 1, so the fillet can't be built there. \
         Change an earlier step to leave a gap or an overlap larger than the radius."
    );
}

#[test]
fn a_gap_or_an_overlap_larger_than_the_size_builds_as_the_refusal_says() {
    let gap = plate_with_boss(1.5, false);
    let whole_rim = edge_at(&gap, [20.0, 10.0, 6.0]);
    let overlap = plate_with_boss(-1.5, false);
    // The boss reaches past the side from y 10 - 3.57 on.
    let half_rim = edge_at(&overlap, [20.0, 3.215, 6.0]);
    for (pd, edge) in [(gap, whole_rim), (overlap, half_rim)] {
        for operation in [fillet(vec![edge.clone()], 1.0), chamfer(vec![edge], 1.0)] {
            assert_eq!(probe_errors(pd.clone(), operation), []);
        }
    }
}

#[test]
fn a_chain_that_runs_on_into_a_touched_edge_is_refused() {
    let pd = plate_with_boss(0.0, true);
    let front = edge_at(&pd, [10.0, 0.0, 6.0]);
    let chain = Corner {
        edge: PickedEdge(Some(0)),
        on_chain: true,
        radius: None,
    };
    assert_eq!(
        probe_errors(pd.clone(), fillet(vec![front.clone()], 1.0)),
        [WalkError::Fillet(FilletError::Touched(chain))]
    );
    assert_eq!(
        probe_errors(pd, chamfer(vec![front], 1.0)),
        [WalkError::Chamfer(ChamferError::Touched(chain))]
    );
}

/// A prism 20 mm tall over `points` on XY, with an arc about the point it names or else a line from each to the next.
fn prism(points: &[(f64, f64)], outline: &[(u128, u128, Option<u128>)]) -> PersistentData {
    let point = |i: u128| Uuid::from_u128(100 + i);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..)
            .zip(points)
            .map(|(i, (x, y))| {
                let pos = Point2D::new(*x, *y);
                (point(i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (200..)
            .zip(outline)
            .map(|(id, (start, end, center))| {
                let (start, end) = (point(*start), point(*end));
                let curve = match center.map(point) {
                    Some(center) => SketchEntity::Arc { center, start, end },
                    None => SketchEntity::Line { start, end },
                };
                (Uuid::from_u128(id), curve)
            })
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    extrude(&mut pd, 2, 1, 20.0);
    pd
}

/// The room of a fillet and of a chamfer on the edges at `at`, which are to be the same, and nine tenths of it builds.
#[track_caller]
fn assert_room(pd: &PersistentData, at: &[[f64; 3]], expected: f64) {
    let edges: Vec<_> = at.iter().map(|at| edge_at(pd, *at)).collect();
    let built = pd.build();
    for room in [built.fillet_room(&edges), built.chamfer_room(&edges)] {
        let room = room.expect("a few edges are measured");
        assert!((room - expected).abs() < 1e-3, "{room} is not {expected}");
    }
    let size = 0.9 * expected;
    assert_eq!(probe_errors(pd.clone(), fillet(edges.clone(), size)), []);
    assert_eq!(probe_errors(pd.clone(), chamfer(edges, size)), []);
}

#[test]
fn a_round_end_has_room_up_to_its_middle_and_a_pointed_one_up_to_its_tip() {
    let mut pin = PersistentData::default();
    let sketch = circle_sketch((0.0, 0.0), 2.0, 100);
    add(&mut pin, 1, ModelingOperation::Sketch(sketch));
    extrude(&mut pin, 2, 1, 20.0);
    assert_room(&pin, &[[0.0, 0.0, 20.0]], 2.0);

    let corners = [(0.0, 0.0), (12.0, 0.0), (6.0, 6.0)];
    let wedge = prism(&corners, &[(0, 1, None), (1, 2, None), (2, 0, None)]);
    let [base, right, left] = [[6.0, 0.0, 20.0], [9.0, 3.0, 20.0], [3.0, 3.0, 20.0]];
    assert_room(&wedge, &[base], 6.0);
    // All three meet in the middle of the circle that touches them.
    assert_room(&wedge, &[base, right, left], 6.0 * (2f64.sqrt() - 1.0));
}

#[test]
fn both_sides_of_a_wall_with_round_ends_share_its_thickness() {
    let points = [
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 2.0),
        (0.0, 2.0),
        (40.0, 1.0),
        (0.0, 1.0),
    ];
    let outline = [(0, 1, None), (1, 2, Some(4)), (2, 3, None), (3, 0, Some(5))];
    assert_room(&prism(&points, &outline), &[[20.0, 0.0, 20.0]], 1.0);
}

/// Twice the mean width of a half circle beside its straight edge is more than its radius.
#[test]
fn an_edge_of_a_half_round_face_starts_with_a_size_that_builds() {
    let points = [(-4.0, 0.0), (4.0, 0.0), (0.0, 0.0)];
    let half_rod = prism(&points, &[(0, 1, None), (1, 0, Some(2))]);
    let built = half_rod.build();
    let straight = [0.0, 0.0, 20.0];
    let round = [0.0, 8.0 / std::f64::consts::PI, 20.0];
    for at in [straight, round] {
        let edges = vec![edge_at(&half_rod, at)];
        for (room, step) in [
            (built.fillet_room(&edges), fillet as fn(_, _) -> _),
            (built.chamfer_room(&edges), chamfer),
        ] {
            let size = start_radius(Some(5.0), &edges, room, Rounding::Millimeters);
            let errors = probe_errors(half_rod.clone(), step(edges.clone(), size));
            assert_eq!(errors, [], "{size} in a room of {room:?} at {at:?}");
        }
    }
}
