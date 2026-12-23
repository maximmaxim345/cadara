// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    projected_point_ids, DistanceAxis, Plane, Point2D, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPlane, SketchPoint, ORIGIN, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{AngleSpread, PatternKind, SketchPattern};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{
    Create, ModelProjection, ModelingTransaction, PersistentData, Rename, StepError,
};
use modeling_module::profile::build_profile;
use modeling_module::step_error::{SketchError, WalkError};
use modeling_module::topo::name::{
    CapSide, CurveFragmentKey, FragmentStart, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use std::f64::consts::PI;
use std::sync::Arc;
use uuid::Uuid;

const BASE_SKETCH: u128 = 100;
const BASE_EXTRUDE: u128 = 200;
const SKETCH: u128 = 300;
const EXTRUDE: u128 = 400;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn add_step(pd: &mut PersistentData, step: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: id(step),
        before: None,
        name: "x".into(),
        operation,
        part_number: None,
    }));
}

fn extrude(sketch: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
    })
}

fn sketch(points: Vec<(u128, f64, f64)>, entities: Vec<(u128, SketchEntity)>) -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: points
            .into_iter()
            .map(|(n, x, y)| {
                (
                    id(n),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: entities.into_iter().map(|(n, e)| (id(n), e)).collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
    }
}

/// A unit-depth prism of `base`, extruded up from the XY plane.
fn prism(base: Sketch) -> PersistentData {
    let mut pd = PersistentData::default();
    add_step(&mut pd, BASE_SKETCH, ModelingOperation::Sketch(base));
    add_step(&mut pd, BASE_EXTRUDE, extrude(BASE_SKETCH, 1.0));
    pd
}

/// Projected-edge entity `n` for the bottom cap edge of base entity `entity`.
fn projected(pd: &PersistentData, n: u128, entity: u128) -> (Uuid, SketchEntity) {
    let name = TopoName {
        step: id(BASE_EXTRUDE),
        kind: SubshapeKind::Edge,
        tag: NameTag::ExtrudeCapEdge {
            boundary: CurveFragmentKey {
                entity: id(entity),
                start: FragmentStart::Own,
            },
            side: CapSide::Start,
        },
        parents: vec![],
    };
    let fingerprint = pd.build().names.resolve(&name)[0].fingerprint;
    (
        id(n),
        SketchEntity::Projected {
            reference: Arc::new(TopoRef {
                name,
                selector: RefSelector::Single,
                fingerprint,
                adjacency: vec![],
            }),
        },
    )
}

fn assert_mass(pd: &PersistentData, expected: f64) {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-3,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

#[test]
fn projected_arc_keeps_its_side_of_the_chord() {
    // An arc bulging up over a chord on the x axis: its complement bulges down.
    let base = sketch(
        vec![(1, 0.0, -0.5), (2, 1.0, 0.0), (3, -1.0, 0.0)],
        vec![
            (
                10,
                SketchEntity::Arc {
                    center: id(1),
                    start: id(2),
                    end: id(3),
                },
            ),
            (
                11,
                SketchEntity::Line {
                    start: id(3),
                    end: id(2),
                },
            ),
        ],
    );
    let mut pd = prism(base);
    let entities = vec![projected(&pd, 50, 10), projected(&pd, 51, 11)];
    let mut projection = sketch(vec![], vec![]);
    projection.entities = entities;
    add_step(&mut pd, SKETCH, ModelingOperation::Sketch(projection));
    add_step(&mut pd, EXTRUDE, extrude(SKETCH, -0.5));
    let radius_sq: f64 = 1.25;
    let half_angle = (1.0 / radius_sq.sqrt()).asin();
    let segment = radius_sq.mul_add(half_angle, -0.5);
    assert_mass(&pd, segment * 1.5);
}

#[test]
fn a_projected_fillet_arc_solves() {
    use modeling_module::operation::fillet::{Fillet, FilletTarget};
    use modeling_module::topo::registry::NameRegistry;
    let mut pd = prism(unit_square());
    add_step(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Fillet(Fillet {
            radius: 0.2,
            target: FilletTarget::WholeBody,
        }),
    );
    let built = pd.build();
    let arc = built
        .shape
        .edges()
        .find(|e| {
            let (first, last) = e.endpoints().unwrap();
            let (first, last) = (first.point(), last.point());
            e.circle_axis()
                .is_some_and(|a| a.direction().get_components().2.abs() > 1.0 - 1e-9)
                && (first.x() - last.x()).hypot(first.y() - last.y()) > 1e-6
        })
        .expect("the rounded corners have horizontal arcs");
    let sub = occara::shape::Shape::from_edge(&arc);
    let mut follower = sketch(vec![(60, 0.0, 0.0)], vec![]);
    follower.entities.push((
        id(50),
        SketchEntity::Projected {
            reference: Arc::new(TopoRef {
                name: built
                    .names
                    .name_of(&sub)
                    .expect("fillet arcs are named")
                    .clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            }),
        },
    ));
    follower.constraints.push((
        id(62),
        SketchConstraint::Coincident {
            a: id(60),
            b: projected_point_ids(id(50))[0],
        },
    ));
    add_step(&mut pd, SKETCH, ModelingOperation::Sketch(follower));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
}

#[test]
fn projected_circle_is_a_profile() {
    let base = sketch(
        vec![(1, 0.0, 0.0)],
        vec![(
            10,
            SketchEntity::Circle {
                center: id(1),
                radius: 1.0,
            },
        )],
    );
    let mut pd = prism(base);
    let entities = vec![projected(&pd, 50, 10)];
    let mut projection = sketch(vec![], vec![]);
    projection.entities = entities;
    add_step(&mut pd, SKETCH, ModelingOperation::Sketch(projection));
    add_step(&mut pd, EXTRUDE, extrude(SKETCH, -0.5));
    assert_mass(&pd, PI * 1.5);
}

fn unit_square() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    sketch(
        corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| (1 + i as u128, *x, *y))
            .collect(),
        (0..4u128)
            .map(|i| {
                (
                    10 + i,
                    SketchEntity::Line {
                        start: id(1 + i),
                        end: id(1 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
    )
}

fn move_base_point(pd: &mut PersistentData, point: u128, x: f64, y: f64) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(BASE_SKETCH),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: id(point),
            pos: Point2D::new(x, y),
        }),
    });
}

/// A unit cube with a circle centered on an end of its projected right edge,
/// extruded half way up the cube.
fn cube_with_corner_circle() -> PersistentData {
    let mut pd = prism(unit_square());
    let mut boss = sketch(
        vec![(60, 1.0, 0.0)],
        vec![(
            61,
            SketchEntity::Circle {
                center: id(60),
                radius: 0.25,
            },
        )],
    );
    boss.entities.push(projected(&pd, 50, 11));
    boss.constraints.push((
        id(62),
        SketchConstraint::Coincident {
            a: id(60),
            b: projected_point_ids(id(50))[0],
        },
    ));
    add_step(&mut pd, SKETCH, ModelingOperation::Sketch(boss));
    add_step(&mut pd, EXTRUDE, extrude(SKETCH, 0.5));
    pd
}

#[test]
fn geometry_constrained_to_a_projection_follows_the_model() {
    let mut pd = cube_with_corner_circle();
    // Three quarters of the boss stick out of the cube's corner.
    let outside = 0.75 * PI * 0.25 * 0.25 * 0.5;
    assert_mass(&pd, 1.0 + outside);
    move_base_point(&mut pd, 2, 1.5, 0.0);
    move_base_point(&mut pd, 3, 1.5, 1.0);
    assert_mass(&pd, 1.5 + outside);
}

#[test]
fn a_projection_the_constraints_cannot_follow_is_a_problem() {
    let mut pd = cube_with_corner_circle();
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SKETCH),
        change: ModelingChange::Sketch(SketchChange::AddConstraint {
            id: id(63),
            constraint: SketchConstraint::Distance {
                a: id(60),
                b: projected_point_ids(id(50))[1],
                value: 1.0,
                axis: DistanceAxis::Aligned,
            },
        }),
    });
    assert!(pd.build().errors.is_empty());
    move_base_point(&mut pd, 3, 1.0, 2.0);
    assert!(
        pd.build().errors.contains(&StepError {
            step: id(SKETCH),
            error: WalkError::Sketch(SketchError::ProjectionsUnsolved),
            suppressed: None,
        }),
        "the stretched edge cannot keep the circle one unit from its end"
    );
}

#[test]
fn vanished_projected_edge_is_repairable() {
    let mut pd = cube_with_corner_circle();
    // Opening the square leaves no cube, so its edges are gone.
    pd.apply(ModelingTransaction::Edit {
        step_id: id(BASE_SKETCH),
        change: ModelingChange::Sketch(SketchChange::DeleteEntity { id: id(11) }),
    });
    let built = pd.build();
    let lost: Vec<&WalkError> = built
        .errors
        .iter()
        .filter(|e| e.step == id(SKETCH))
        .map(|e| &e.error)
        .collect();
    assert_eq!(
        lost,
        [&WalkError::Sketch(SketchError::MissingProjection {
            entity: id(50)
        })]
    );
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SKETCH),
        change: ModelingChange::Sketch(SketchChange::DeleteEntity { id: id(50) }),
    });
    let built = pd.build();
    assert!(
        built.errors.iter().all(|e| e.step != id(SKETCH)),
        "deleting the lost projection repairs the sketch: {:?}",
        built.errors
    );
}

#[test]
fn a_step_built_from_a_sketch_with_errors_says_so() {
    let mut pd = cube_with_corner_circle();
    for change in [
        SketchChange::AddPoint {
            id: id(70),
            point: SketchPoint {
                pos: Point2D::new(3.0, 0.0),
                fixed: false,
            },
        },
        SketchChange::AddPoint {
            id: id(71),
            point: SketchPoint {
                pos: Point2D::new(3.0, 1.0),
                fixed: false,
            },
        },
        SketchChange::AddEntity {
            id: id(72),
            entity: SketchEntity::Line {
                start: id(70),
                end: id(71),
            },
        },
    ] {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }
    let ring = sketch(
        vec![(80, 4.0, 0.5)],
        vec![(
            81,
            SketchEntity::Circle {
                center: id(80),
                radius: 0.25,
            },
        )],
    );
    add_step(&mut pd, 500, ModelingOperation::Sketch(ring));
    add_step(
        &mut pd,
        600,
        ModelingOperation::Revolve(Revolve {
            sketch_id: id(500),
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: id(SKETCH),
                    entity: id(72),
                },
                flip: false,
            }),
            angle: PI,
            mode: ExtrudeMode::NewBody,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    for (step, name) in [
        (SKETCH, "Sketch 2"),
        (EXTRUDE, "Extrude 2"),
        (600, "Revolve 1"),
    ] {
        pd.apply(ModelingTransaction::Rename(Rename {
            id: id(step),
            new_name: name.into(),
        }));
    }
    pd.apply(ModelingTransaction::Edit {
        step_id: id(BASE_SKETCH),
        change: ModelingChange::Sketch(SketchChange::DeleteEntity { id: id(11) }),
    });
    let built = pd.build();
    let warnings = |step: u128| -> Vec<&str> {
        built
            .warnings
            .iter()
            .filter(|w| w.step == id(step))
            .map(|w| w.message.as_str())
            .collect()
    };
    assert_eq!(
        warnings(EXTRUDE),
        ["Sketch 2 has errors, so Extrude 2 may be wrong."]
    );
    assert_eq!(
        warnings(600),
        ["Sketch 2 has errors, so Revolve 1 may be wrong."]
    );
}

#[test]
fn deleting_a_projected_edge_drops_constraints_on_its_points() {
    let pd = cube_with_corner_circle();
    let ModelingOperation::Sketch(mut boss) = pd
        .steps()
        .iter()
        .find(|s| s.id == id(SKETCH))
        .expect("the boss sketch was added")
        .operation
        .clone()
    else {
        unreachable!("step {SKETCH} is a sketch");
    };
    boss.apply_change(SketchChange::DeleteEntity { id: id(50) });
    assert!(boss.constraints.is_empty(), "{:?}", boss.constraints);
}

#[test]
fn a_region_pick_on_a_shown_face_sketch_takes_its_projected_edges() {
    let mut pd = prism(unit_square());
    let mut face = sketch(
        vec![(60, 0.5, 0.5)],
        vec![(
            61,
            SketchEntity::Circle {
                center: id(60),
                radius: 0.2,
            },
        )],
    );
    face.entities
        .extend((0..4).map(|i| projected(&pd, 50 + i, 10 + i)));
    add_step(&mut pd, SKETCH, ModelingOperation::Sketch(face.clone()));
    let built = pd.build();
    let walked = &built
        .sketches
        .iter()
        .find(|(s, _)| *s == id(SKETCH))
        .unwrap()
        .1;
    let shown = face.with_projections(walked);
    let profile = build_profile(id(SKETCH), &shown);
    let around = profile
        .region_containing(Point2D::new(0.1, 0.1))
        .unwrap()
        .key
        .boundary
        .clone();
    let mut pattern = SketchPattern {
        sources: Vec::new(),
        kind: PatternKind::Mirror { axis: Y_AXIS },
    };
    assert!(pattern.toggle_region(&shown, &profile, &around));
    pattern.sources.sort();
    assert_eq!(pattern.sources, [id(50), id(51), id(52), id(53), id(61)]);
}

#[test]
fn a_region_pick_takes_a_drawn_line_lying_on_a_projected_edge() {
    let mut pd = prism(unit_square());
    let mut rib = sketch(
        vec![(60, 0.2, 0.0), (61, 0.6, 0.0), (62, 0.4, -0.3)],
        [(70, 60, 61), (71, 61, 62), (72, 62, 60)]
            .into_iter()
            .map(|(n, a, b)| {
                (
                    n,
                    SketchEntity::Line {
                        start: id(a),
                        end: id(b),
                    },
                )
            })
            .collect(),
    );
    rib.entities.push(projected(&pd, 50, 10));
    add_step(&mut pd, SKETCH, ModelingOperation::Sketch(rib.clone()));
    let built = pd.build();
    let walked = &built
        .sketches
        .iter()
        .find(|(s, _)| *s == id(SKETCH))
        .unwrap()
        .1;
    let shown = rib.with_projections(walked);
    let profile = build_profile(id(SKETCH), &shown);
    let around = profile
        .region_containing(Point2D::new(0.4, -0.1))
        .unwrap()
        .key
        .boundary
        .clone();
    assert!(
        around.iter().any(|key| key.entity == id(50)),
        "the projected edge bounds the rib's region"
    );
    let mut pattern = SketchPattern {
        sources: Vec::new(),
        kind: PatternKind::Mirror { axis: Y_AXIS },
    };
    assert!(pattern.toggle_region(&shown, &profile, &around));
    pattern.sources.sort();
    assert_eq!(pattern.sources, [id(70), id(71), id(72)]);
}

/// A face sketch on the unit cube's bottom with its four edges projected and `drawn` added.
fn shown_face_sketch(points: Vec<(u128, f64, f64)>, drawn: Vec<(u128, SketchEntity)>) -> Sketch {
    let mut pd = prism(unit_square());
    let mut face = sketch(points, drawn);
    face.entities
        .extend((0..4).map(|i| projected(&pd, 50 + i, 10 + i)));
    add_step(&mut pd, SKETCH, ModelingOperation::Sketch(face.clone()));
    let built = pd.build();
    let walked = &built
        .sketches
        .iter()
        .find(|(s, _)| *s == id(SKETCH))
        .unwrap()
        .1;
    face.with_projections(walked)
}

#[test]
fn clicks_in_both_halves_a_line_splits_a_projected_face_into_pick_each_edge_once() {
    let shown = shown_face_sketch(
        vec![(60, 0.0, 0.5), (61, 1.0, 0.5)],
        vec![(
            70,
            SketchEntity::Line {
                start: id(60),
                end: id(61),
            },
        )],
    );
    let profile = build_profile(id(SKETCH), &shown);
    let half = |y: f64| {
        profile
            .region_containing(Point2D::new(0.5, y))
            .unwrap()
            .key
            .boundary
            .clone()
    };
    let mut pattern = SketchPattern {
        sources: Vec::new(),
        kind: PatternKind::Mirror { axis: Y_AXIS },
    };
    assert!(pattern.toggle_region(&shown, &profile, &half(0.25)));
    let sorted = |pattern: &SketchPattern| {
        let mut sources = pattern.sources.clone();
        sources.sort();
        sources
    };
    assert_eq!(sorted(&pattern), [id(50), id(51), id(53), id(70)]);
    assert!(pattern.toggle_region(&shown, &profile, &half(0.75)));
    assert_eq!(sorted(&pattern), [id(50), id(51), id(52), id(53), id(70)]);
    assert!(pattern.toggle_region(&shown, &profile, &half(0.25)));
    assert_eq!(sorted(&pattern), [id(51), id(52), id(53), id(70)]);
}

/// The projected face sketch with closed polygons of lines through the corners drawn, points numbered from 60 and lines from 80.
fn face_with_polygons(corners: &[&[(f64, f64)]]) -> Sketch {
    let mut points = Vec::new();
    let mut lines = Vec::new();
    for polygon in corners {
        let start = 60 + points.len() as u128;
        for (i, (x, y)) in polygon.iter().enumerate() {
            let n = start + i as u128;
            points.push((n, *x, *y));
            let next = start + ((i + 1) % polygon.len()) as u128;
            lines.push((
                n + 20,
                SketchEntity::Line {
                    start: id(n),
                    end: id(next),
                },
            ));
        }
    }
    shown_face_sketch(points, lines)
}

#[test]
fn ribs_drawn_on_a_projected_edge_fill_alone() {
    let shown = face_with_polygons(&[
        &[(0.1, 0.0), (0.3, 0.0), (0.2, 0.3)],
        &[(0.7, 0.0), (0.9, 0.0), (0.8, 0.3)],
    ]);
    let profile = build_profile(id(SKETCH), &shown);
    let mut probes: Vec<f64> = profile
        .drawn_filled_regions(&shown)
        .iter()
        .map(|region| region.probe.x)
        .collect();
    probes.sort_by(f64::total_cmp);
    assert_eq!(probes.len(), 2, "the two ribs, not the face around them");
    assert!(probes[0] > 0.1 && probes[0] < 0.3 && probes[1] > 0.7 && probes[1] < 0.9);
}

#[test]
fn drawn_lines_closed_by_a_projected_edge_fill_alone() {
    let shown = shown_face_sketch(
        vec![
            (60, 0.2, 0.0),
            (61, 0.2, 0.3),
            (62, 0.6, 0.3),
            (63, 0.6, 0.0),
        ],
        [(60, 61), (61, 62), (62, 63)]
            .into_iter()
            .enumerate()
            .map(|(i, (start, end))| {
                (
                    80 + i as u128,
                    SketchEntity::Line {
                        start: id(start),
                        end: id(end),
                    },
                )
            })
            .collect(),
    );
    let profile = build_profile(id(SKETCH), &shown);
    let filled = profile.drawn_filled_regions(&shown);
    assert_eq!(filled.len(), 1, "the drawn U and the edge closing it");
    assert!(filled[0].probe.x > 0.2 && filled[0].probe.x < 0.6 && filled[0].probe.y < 0.3);
}

#[test]
fn a_drawn_rectangle_around_a_projected_face_fills_whole() {
    let shown = face_with_polygons(&[&[(-0.5, -0.5), (1.5, -0.5), (1.5, 1.5), (-0.5, 1.5)]]);
    let profile = build_profile(id(SKETCH), &shown);
    assert_eq!(profile.regions.len(), 2);
    assert_eq!(
        profile.drawn_filled_regions(&shown).len(),
        2,
        "the frame and the face inside it"
    );
}

#[test]
fn a_drawn_circle_inside_a_projected_face_fills_alone() {
    let shown = shown_face_sketch(
        vec![(60, 0.5, 0.5)],
        vec![(
            61,
            SketchEntity::Circle {
                center: id(60),
                radius: 0.2,
            },
        )],
    );
    let profile = build_profile(id(SKETCH), &shown);
    let filled = profile.drawn_filled_regions(&shown);
    assert_eq!(filled.len(), 1);
    assert_eq!(filled[0].outer.fragments[0].0.entity, id(61));
}

#[test]
fn a_projected_face_alone_fills() {
    let shown = shown_face_sketch(vec![], vec![]);
    let profile = build_profile(id(SKETCH), &shown);
    assert_eq!(profile.drawn_filled_regions(&shown).len(), 1);
}

/// A unit cube with a circle centered on the projection of its bottom corner at (1, 0).
fn cube_with_vertex_circle() -> PersistentData {
    let mut pd = prism(unit_square());
    let boss = sketch(
        vec![(60, 1.0, 0.0)],
        vec![(
            61,
            SketchEntity::Circle {
                center: id(60),
                radius: 0.25,
            },
        )],
    );
    add_step(&mut pd, SKETCH, ModelingOperation::Sketch(boss));
    let corner = pd
        .build()
        .projectable(id(SKETCH))
        .into_iter()
        .find(|p| p.curve.is_none() && p.points[0].1.distance(Point2D::new(1.0, 0.0)) < 1e-9)
        .expect("the cube has a corner at (1, 0)");
    for change in [
        SketchChange::AddEntity {
            id: corner.id,
            entity: corner.entity,
        },
        SketchChange::AddConstraint {
            id: id(62),
            constraint: SketchConstraint::Coincident {
                a: id(60),
                b: corner.points[0].0,
            },
        },
    ] {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }
    add_step(&mut pd, EXTRUDE, extrude(SKETCH, 0.5));
    pd
}

#[test]
fn geometry_on_a_projected_vertex_follows_the_model() {
    let mut pd = cube_with_vertex_circle();
    let outside = 0.75 * PI * 0.25 * 0.25 * 0.5;
    assert_mass(&pd, 1.0 + outside);
    move_base_point(&mut pd, 2, 1.5, 0.0);
    move_base_point(&mut pd, 3, 1.5, 1.0);
    assert_mass(&pd, 1.5 + outside);
}

#[test]
fn overlapping_projections_keep_the_one_on_the_sketch_plane() {
    let mut pd = prism(unit_square());
    add_step(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(sketch(vec![], vec![])),
    );
    let built = pd.build();
    let projections = built.projectable(id(SKETCH));
    let depth = |entity: &SketchEntity| {
        let SketchEntity::Projected { reference } = entity else {
            unreachable!("projectable lists projections");
        };
        let shape = built.names.resolve_single(reference).expect("it resolves");
        let point = match shape.as_vertex() {
            Some(vertex) => vertex.point(),
            None => shape.as_edge().and_then(|e| e.centroid()).expect("an edge"),
        };
        point.z()
    };
    let (vertices, edges): (Vec<_>, Vec<_>) = projections.iter().partition(|p| p.curve.is_none());
    // The top corners and edges project onto the bottom ones, and the upright edges to points.
    assert_eq!((vertices.len(), edges.len()), (4, 4));
    let depths: Vec<f64> = projections.iter().map(|p| depth(&p.entity)).collect();
    assert!(depths.iter().all(|z| z.abs() < 1e-9), "{depths:?}");
}

#[test]
fn deleting_a_projected_point_deletes_its_vertex_projection() {
    let pd = cube_with_vertex_circle();
    let ModelingOperation::Sketch(mut boss) = pd
        .steps()
        .iter()
        .find(|s| s.id == id(SKETCH))
        .expect("the boss sketch was added")
        .operation
        .clone()
    else {
        unreachable!("step {SKETCH} is a sketch");
    };
    let projection = boss
        .entities
        .iter()
        .find(|(_, e)| matches!(e, SketchEntity::Projected { .. }))
        .map(|(id, _)| *id)
        .expect("the corner is projected");
    boss.apply_change(SketchChange::DeletePoint {
        id: projected_point_ids(projection)[0],
    });
    assert!(boss.entities.iter().all(|(e, _)| *e != projection));
    assert!(boss.constraints.is_empty(), "{:?}", boss.constraints);
}

/// The walked empty sketch on the bottom of a unit cube after storing the
/// projections at `pieces`, each a corner or the two corners an edge runs
/// between, then the changes `then` makes for the stored projections.
fn cube_with_projections(
    pieces: &[&[(f64, f64)]],
    then: impl FnOnce(&[ModelProjection]) -> Vec<SketchChange>,
) -> (Vec<Uuid>, Sketch) {
    let mut pd = prism(unit_square());
    add_step(
        &mut pd,
        SKETCH,
        ModelingOperation::Sketch(sketch(vec![], vec![])),
    );
    let projectable = pd.build().projectable(id(SKETCH));
    let mut stored = vec![];
    for piece in pieces {
        let corners: Vec<Point2D> = piece.iter().map(|(x, y)| Point2D::new(*x, *y)).collect();
        let projection = projectable
            .iter()
            .find(|p| {
                p.points.len() == corners.len()
                    && corners
                        .iter()
                        .all(|c| p.points.iter().any(|(_, at)| at.distance(*c) < 1e-9))
            })
            .expect("the cube has this corner or edge");
        stored.push(projection.clone());
    }
    let changes = stored
        .iter()
        .map(|p| SketchChange::AddEntity {
            id: p.id,
            entity: p.entity.clone(),
        })
        .collect::<Vec<_>>()
        .into_iter()
        .chain(then(&stored));
    for change in changes {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }
    let walked = pd
        .build()
        .sketches
        .into_iter()
        .find(|(step, _)| *step == id(SKETCH))
        .expect("the sketch is walked")
        .1;
    (stored.iter().map(|p| p.id).collect(), walked)
}

#[test]
fn projections_meeting_at_a_model_vertex_share_its_point() {
    let corner = Point2D::new(1.0, 0.0);
    let (ids, walked) = cube_with_projections(
        &[
            &[(0.0, 0.0), (1.0, 0.0)],
            &[(1.0, 0.0), (1.0, 1.0)],
            &[(1.0, 0.0)],
        ],
        |_| vec![],
    );
    let at_corner: Vec<Uuid> = walked
        .points
        .iter()
        .filter(|(_, p)| p.pos.distance(corner) < 1e-9)
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(at_corner, [projected_point_ids(ids[2])[0]]);
    for edge in &ids[..2] {
        let entity = walked.entity(*edge).expect("the edge is walked");
        assert!(entity.points().contains(&at_corner[0]), "{entity:?}");
    }
}

#[test]
fn a_projected_edge_between_shared_corners_is_a_pattern_source() {
    let (ids, walked) = cube_with_projections(
        &[
            &[(0.0, 0.0), (1.0, 0.0)],
            &[(1.0, 0.0), (1.0, 1.0)],
            &[(0.0, 1.0), (0.0, 0.0)],
            &[(1.0, 1.0), (0.0, 1.0)],
        ],
        |_| vec![],
    );
    let pattern = SketchPattern {
        sources: Vec::new(),
        kind: PatternKind::Mirror { axis: Y_AXIS },
    };
    assert_eq!(walked.points.len(), 4);
    assert!(pattern.can_copy(&walked, ids[3]));
}

#[test]
fn a_copy_of_a_sketch_shares_the_names_of_its_projected_edges() {
    let pd = prism(unit_square());
    let mut drawn = Sketch::default();
    drawn.entities.push(projected(&pd, 1, 11));
    let copy = drawn.clone();
    let reference = |sketch: &Sketch| match &sketch.entities[0].1 {
        SketchEntity::Projected { reference } => Arc::clone(reference),
        other => panic!("expected a projected edge, got {other:?}"),
    };
    assert!(Arc::ptr_eq(&reference(&drawn), &reference(&copy)));

    let SketchEntity::Projected { reference: renamed } = &mut drawn.entities[0].1 else {
        panic!("still a projected edge");
    };
    Arc::make_mut(renamed).name.step = id(9);
    assert_eq!(reference(&copy).name.step, id(BASE_EXTRUDE));
}

/// The point projection `p` puts at `at`.
fn point_at(p: &ModelProjection, at: (f64, f64)) -> Uuid {
    p.points
        .iter()
        .find(|(_, pos)| pos.distance(Point2D::new(at.0, at.1)) < 1e-9)
        .expect("the projection has a point there")
        .0
}

#[test]
fn an_edge_end_a_constraint_holds_keeps_its_point_at_a_projected_vertex() {
    let mut end = None;
    let (_, walked) =
        cube_with_projections(&[&[(0.0, 0.0), (1.0, 0.0)], &[(1.0, 0.0)]], |stored| {
            let own = point_at(&stored[0], (1.0, 0.0));
            end = Some(own);
            vec![
                SketchChange::AddPoint {
                    id: id(60),
                    point: SketchPoint {
                        pos: Point2D::new(1.0, 0.0),
                        fixed: false,
                    },
                },
                SketchChange::AddConstraint {
                    id: id(61),
                    constraint: SketchConstraint::Coincident { a: id(60), b: own },
                },
            ]
        });
    let end = end.expect("the edge was stored");
    assert!(walked.points.iter().any(|(p, _)| *p == end));
}

#[test]
fn an_edge_end_a_pattern_turns_about_keeps_its_point_at_a_projected_vertex() {
    let mut center = None;
    let (_, walked) =
        cube_with_projections(&[&[(0.0, 0.0), (1.0, 0.0)], &[(1.0, 0.0)]], |stored| {
            let own = point_at(&stored[0], (1.0, 0.0));
            center = Some(own);
            vec![
                SketchChange::AddPoint {
                    id: id(60),
                    point: SketchPoint {
                        pos: Point2D::new(1.5, 0.0),
                        fixed: false,
                    },
                },
                SketchChange::AddEntity {
                    id: id(61),
                    entity: SketchEntity::Circle {
                        center: id(60),
                        radius: 0.1,
                    },
                },
                SketchChange::SetPattern {
                    id: id(70),
                    pattern: SketchPattern {
                        sources: vec![id(61)],
                        kind: PatternKind::Circular {
                            center: own,
                            count: 3,
                            angle: 2.0 * PI,
                            spread: AngleSpread::Total,
                        },
                    },
                },
            ]
        });
    let center = center.expect("the edge was stored");
    assert!(walked.points.iter().any(|(p, _)| *p == center));
}

#[test]
fn a_center_pick_on_a_source_center_takes_the_projected_corner_under_it() {
    let (_, walked) = cube_with_projections(
        &[&[(0.0, 0.0), (1.0, 0.0)], &[(1.0, 0.0), (1.0, 1.0)]],
        |stored| {
            vec![
                SketchChange::AddPoint {
                    id: id(60),
                    point: SketchPoint {
                        pos: Point2D::new(1.0, 0.0),
                        fixed: false,
                    },
                },
                SketchChange::AddEntity {
                    id: id(61),
                    entity: SketchEntity::Circle {
                        center: id(60),
                        radius: 0.1,
                    },
                },
                SketchChange::AddConstraint {
                    id: id(62),
                    constraint: SketchConstraint::Coincident {
                        a: id(60),
                        b: point_at(&stored[0], (1.0, 0.0)),
                    },
                },
            ]
        },
    );
    let corner = walked
        .points
        .iter()
        .find(|(p, at)| *p != id(60) && at.pos.distance(Point2D::new(1.0, 0.0)) < 1e-9)
        .expect("the edges put a point on the corner")
        .0;
    let pattern = SketchPattern {
        sources: vec![id(61)],
        kind: PatternKind::Circular {
            center: ORIGIN,
            count: 3,
            angle: 2.0 * PI,
            spread: AngleSpread::Total,
        },
    };
    assert_eq!(pattern.center_pick(&walked, id(60)), Some(corner));
    assert_eq!(pattern.center_pick(&walked, corner), Some(corner));
}

/// A reference to `edge` of `built`, as a click on it stores.
fn edge_ref(
    built: &modeling_module::persistent_data::BuiltModel,
    edge: &occara::shape::Edge,
) -> TopoRef {
    let sub = occara::shape::Shape::from_edge(edge);
    TopoRef {
        name: built.names.name_of(&sub).expect("edges are named").clone(),
        selector: RefSelector::Single,
        fingerprint: modeling_module::topo::registry::NameRegistry::fingerprint(&sub),
        adjacency: vec![],
    }
}

fn empty_sketch_on(plane: Plane) -> ModelingOperation {
    let mut empty = sketch(vec![], vec![]);
    empty.plane = SketchPlane::World(plane);
    ModelingOperation::Sketch(empty)
}

/// The radii of the arcs a fillet of radius `0.2 * scale` between two upright cylinders projects
/// to on XY, the whole model scaled by `scale`.
fn fillet_rim_arcs(scale: f64) -> Vec<f64> {
    use modeling_module::operation::fillet::{Fillet, FilletTarget};
    use occara::shape::CurveType;
    let base = sketch(
        vec![(1, 0.0, 0.0), (2, 1.2 * scale, 0.0)],
        vec![
            (
                10,
                SketchEntity::Circle {
                    center: id(1),
                    radius: scale,
                },
            ),
            (
                11,
                SketchEntity::Circle {
                    center: id(2),
                    radius: 0.8 * scale,
                },
            ),
        ],
    );
    let mut pd = PersistentData::default();
    add_step(&mut pd, BASE_SKETCH, ModelingOperation::Sketch(base));
    add_step(&mut pd, BASE_EXTRUDE, extrude(BASE_SKETCH, scale));
    let built = pd.build();
    let spine = built
        .shape
        .edges()
        .find(|e| e.is_line() && e.centroid().is_some_and(|c| c.y() > 0.5 * scale))
        .expect("the cylinders meet in a vertical edge");
    add_step(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Fillet(Fillet {
            radius: 0.2 * scale,
            target: FilletTarget::Edges(vec![edge_ref(&built, &spine)]),
        }),
    );
    add_step(&mut pd, SKETCH, empty_sketch_on(Plane::XY));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(
        built
            .shape
            .edges()
            .any(|e| matches!(e.curve_type(), Some(CurveType::Other))),
        "OCCT builds this fillet from splines"
    );
    built
        .projectable(id(SKETCH))
        .iter()
        .filter_map(|p| match p.curve {
            Some(SketchEntity::Arc { center, start, .. }) => {
                let at = |id: Uuid| p.points.iter().find(|(p, _)| *p == id).map(|(_, at)| *at);
                Some(at(center)?.distance(at(start)?))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn spline_arcs_of_a_fillet_between_cylinders_project_as_arcs() {
    for scale in [1.0, 0.1] {
        let arcs = fillet_rim_arcs(scale);
        assert!(
            arcs.iter().any(|r| (r - 0.2 * scale).abs() < 1e-6 * scale),
            "at scale {scale} the fillet's rims project as arcs of its radius: {arcs:?}"
        );
    }
}

#[test]
fn a_circle_seen_side_on_projects_as_its_diameter() {
    let base = sketch(
        vec![(1, 0.0, 0.0)],
        vec![(
            10,
            SketchEntity::Circle {
                center: id(1),
                radius: 1.0,
            },
        )],
    );
    let mut pd = prism(base);
    add_step(&mut pd, SKETCH, empty_sketch_on(Plane::XZ));
    let lines: Vec<(Point2D, Point2D)> = pd
        .build()
        .projectable(id(SKETCH))
        .iter()
        .filter_map(|p| match p.curve {
            Some(SketchEntity::Line { .. }) => Some((p.points[0].1, p.points[1].1)),
            _ => None,
        })
        .collect();
    assert!(
        lines.iter().any(|(a, b)| {
            let (low, high) = if a.x < b.x { (a, b) } else { (b, a) };
            low.distance(Point2D::new(-1.0, 1.0)) < 1e-6
                && high.distance(Point2D::new(1.0, 1.0)) < 1e-6
        }),
        "the top rim spans the cylinder's width: {lines:?}"
    );
}

#[test]
fn an_edge_projecting_to_an_ellipse_is_refused() {
    use modeling_module::operation::pattern::{Axis, AxisRef};
    use modeling_module::operation::revolve::Revolve;
    use modeling_module::step_error::ProjectionError;
    let mut profile = sketch(
        vec![
            (1, 1.0, 1.0),
            (2, 2.0, 1.0),
            (3, 2.0, 2.0),
            (4, 1.0, 2.0),
            (5, 0.0, 0.0),
            (6, 1.0, -1.0),
        ],
        vec![
            (
                10,
                SketchEntity::Line {
                    start: id(1),
                    end: id(2),
                },
            ),
            (
                11,
                SketchEntity::Line {
                    start: id(2),
                    end: id(3),
                },
            ),
            (
                12,
                SketchEntity::Line {
                    start: id(3),
                    end: id(4),
                },
            ),
            (
                13,
                SketchEntity::Line {
                    start: id(4),
                    end: id(1),
                },
            ),
            (
                14,
                SketchEntity::Line {
                    start: id(5),
                    end: id(6),
                },
            ),
        ],
    );
    profile.construction.push(id(14));
    let mut pd = PersistentData::default();
    add_step(&mut pd, BASE_SKETCH, ModelingOperation::Sketch(profile));
    add_step(
        &mut pd,
        BASE_EXTRUDE,
        ModelingOperation::Revolve(Revolve {
            sketch_id: id(BASE_SKETCH),
            axis: Some(Axis {
                reference: AxisRef::SketchLine {
                    sketch: id(BASE_SKETCH),
                    entity: id(14),
                },
                flip: false,
            }),
            angle: PI / 2.0,
            mode: ExtrudeMode::Add,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    add_step(&mut pd, SKETCH, empty_sketch_on(Plane::XZ));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let tilted = built
        .shape
        .edges()
        .find(|e| {
            e.circle_axis()
                .is_some_and(|a| a.direction().get_components().1.abs() > 0.5)
        })
        .expect("the revolve sweeps arcs about its tilted axis");
    assert_eq!(
        built.projection_error(&edge_ref(&built, &tilted), id(SKETCH)),
        Some(ProjectionError::Unsupported)
    );
}

#[test]
fn a_hole_through_a_cylinder_wall_projects_where_its_rim_is_a_circle() {
    let wall = sketch(
        vec![(1, 0.0, 0.0)],
        vec![(
            10,
            SketchEntity::Circle {
                center: id(1),
                radius: 50.0,
            },
        )],
    );
    let mut pd = PersistentData::default();
    add_step(&mut pd, BASE_SKETCH, ModelingOperation::Sketch(wall));
    add_step(&mut pd, BASE_EXTRUDE, extrude(BASE_SKETCH, 10.0));
    let mut hole = sketch(
        vec![(2, 0.0, 5.0)],
        vec![(
            11,
            SketchEntity::Circle {
                center: id(2),
                radius: 0.5,
            },
        )],
    );
    hole.plane = SketchPlane::World(Plane::XZ);
    add_step(&mut pd, 500, ModelingOperation::Sketch(hole));
    add_step(
        &mut pd,
        600,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(500),
            extent: ExtrudeExtent::ThroughAll,
            picked_mode: Some(ExtrudeMode::Subtract),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    add_step(&mut pd, SKETCH, empty_sketch_on(Plane::YZ));
    add_step(&mut pd, 700, empty_sketch_on(Plane::XZ));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let rims: Vec<_> = built
        .shape
        .edges()
        .filter(|e| !e.is_line() && e.circle_axis().is_none())
        .collect();
    assert!(!rims.is_empty(), "the hole meets the wall in curves");
    for rim in &rims {
        let rim = edge_ref(&built, rim);
        assert_eq!(
            built.projection_error(&rim, id(SKETCH)),
            Some(modeling_module::step_error::ProjectionError::Unsupported),
            "seen from the side the rim runs there and back along a curve"
        );
        assert_eq!(built.projection_error(&rim, id(700)), None);
    }
    assert!(
        built.projectable(id(700)).iter().any(|p| matches!(
            p.curve,
            Some(SketchEntity::Circle { radius, .. }) if (radius - 0.5).abs() < 1e-6
        )),
        "seen along the hole the rim is its circle"
    );
}

#[test]
fn the_point_a_projection_keeps_is_not_a_lone_point() {
    let pd = prism(unit_square());
    let mut walked = sketch(vec![], vec![]);
    walked.entities.push(projected(&pd, 50, 11));
    walked.points.push((
        projected_point_ids(id(50))[0],
        SketchPoint {
            pos: Point2D::new(1.0, 0.0),
            fixed: true,
        },
    ));
    assert!(walked.lone_points().is_empty());
}
