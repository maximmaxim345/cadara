// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    compute_regions, DistanceAxis, Plane, Point2D, ResolvedFrame, Sketch, SketchChange,
    SketchConstraint, SketchEntity, SketchPoint, ORIGIN,
};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_solve::{
    classify_addition, converged_moves, polygon_moves, solve_sketch, Addition,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::topo::name::{
    CurveFragmentKey, FragmentStart, NameTag, SubshapeKind, TopoName,
};
use module::DataSection;
use sketch_solver::ConstraintState;
use uuid::Uuid;

const POLYGON: Uuid = Uuid::from_u128(77);
const SKETCH: Uuid = Uuid::from_u128(1000);
const EXTRUDE: Uuid = Uuid::from_u128(1001);

fn part(part: PolygonPart) -> Uuid {
    polygon_part(POLYGON, part)
}

fn polygon(center: Uuid, sides: u32, fit: PolygonFit) -> SketchPolygon {
    SketchPolygon { center, sides, fit }
}

/// A polygon with its first corner at `corner`, around the origin or a center of its own at `center`.
fn sketch_with(sides: u32, fit: PolygonFit, center: Option<Point2D>, corner: Point2D) -> Sketch {
    let mut sketch = Sketch::default();
    let center_id = center.map_or(ORIGIN, |pos| {
        sketch.apply_change(SketchChange::AddPoint {
            id: part(PolygonPart::Center),
            point: SketchPoint { pos, fixed: false },
        });
        part(PolygonPart::Center)
    });
    sketch.apply_change(SketchChange::AddPoint {
        id: part(PolygonPart::Corner(0)),
        point: SketchPoint {
            pos: corner,
            fixed: false,
        },
    });
    sketch.apply_change(SketchChange::SetPolygon {
        id: POLYGON,
        polygon: polygon(center_id, sides, fit),
    });
    sketch
}

fn hexagon() -> Sketch {
    sketch_with(6, PolygonFit::Inscribed, None, Point2D::new(20.0, 0.0))
}

fn dof(sketch: &Sketch) -> Option<ConstraintState> {
    solve_sketch(sketch, None).state
}

fn solve(sketch: &mut Sketch) {
    for change in converged_moves(sketch) {
        sketch.apply_change(change);
    }
}

fn corner(sketch: &Sketch, k: u32) -> Point2D {
    sketch.point_position(part(PolygonPart::Corner(k))).unwrap()
}

fn set_sides(sketch: &mut Sketch, sides: u32) {
    let mut changed = *sketch.polygon(POLYGON).unwrap();
    changed.sides = sides;
    sketch.apply_change(SketchChange::SetPolygon {
        id: POLYGON,
        polygon: changed,
    });
}

#[test]
fn a_polygon_keeps_only_its_center_size_and_turn_free() {
    let sketch = hexagon();
    let lines = sketch
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, SketchEntity::Line { .. }))
        .count();
    assert_eq!((lines, sketch.points.len()), (6, 6));
    assert_eq!(
        dof(&sketch),
        Some(ConstraintState::UnderConstrained { dof: 2 })
    );
    let own = sketch_with(
        6,
        PolygonFit::Inscribed,
        Some(Point2D::new(5.0, 5.0)),
        Point2D::new(15.0, 5.0),
    );
    assert_eq!(
        dof(&own),
        Some(ConstraintState::UnderConstrained { dof: 4 })
    );
}

#[test]
fn a_second_side_of_the_same_length_repeats_the_first_wherever_it_lies() {
    for step in 0..300 {
        let at = f64::from(step);
        let center = Point2D::new(0.37f64.mul_add(at, -60.0), 0.73f64.mul_add(-at, 80.0));
        let corner = Point2D::new(center.x + 21.3, center.y - 0.11 * at);
        let mut sketch = sketch_with(5, PolygonFit::Inscribed, Some(center), corner);
        let size = |side: u32| {
            let Some(SketchEntity::Line { start, end }) =
                sketch.entity(part(PolygonPart::Side(side)))
            else {
                unreachable!("a side is a line")
            };
            SketchChange::AddConstraint {
                id: Uuid::from_u128(500 + u128::from(side)),
                constraint: SketchConstraint::Distance {
                    a: start,
                    b: end,
                    value: 20.0,
                    axis: DistanceAxis::Aligned,
                },
            }
        };
        let (first, second) = (size(0), size(2));
        sketch.apply_change(first);
        solve(&mut sketch);
        assert_eq!(
            classify_addition(&sketch, &[second]),
            Addition::Implied,
            "{step}"
        );
    }
}

#[test]
fn a_diameter_and_a_horizontal_side_define_it_and_it_stays_regular() {
    let mut sketch = hexagon();
    for (n, constraint) in [
        SketchConstraint::Radius {
            entity: part(PolygonPart::Circle),
            value: 25.0,
        },
        SketchConstraint::Horizontal {
            line: part(PolygonPart::Side(0)),
        },
    ]
    .into_iter()
    .enumerate()
    {
        sketch.apply_change(SketchChange::AddConstraint {
            id: Uuid::from_u128(500 + n as u128),
            constraint,
        });
    }
    solve(&mut sketch);
    assert_eq!(dof(&sketch), Some(ConstraintState::FullyConstrained));
    for k in 0..6 {
        assert!((corner(&sketch, k).distance(Point2D::default()) - 25.0).abs() < 1e-6);
    }
    assert!((corner(&sketch, 0).y - corner(&sketch, 1).y).abs() < 1e-6);
}

#[test]
fn a_side_count_change_keeps_the_constraints_on_remaining_sides() {
    let mut sketch = hexagon();
    for (n, side) in [1, 5].into_iter().enumerate() {
        sketch.apply_change(SketchChange::AddConstraint {
            id: Uuid::from_u128(600 + n as u128),
            constraint: SketchConstraint::Horizontal {
                line: part(PolygonPart::Side(side)),
            },
        });
    }
    set_sides(&mut sketch, 4);
    let kept: Vec<u128> = sketch
        .constraints
        .iter()
        .map(|(i, _)| i.as_u128())
        .collect();
    assert_eq!(kept, vec![600]);
    assert!(sketch.entity(part(PolygonPart::Side(4))).is_none());
    assert!(sketch
        .point_position(part(PolygonPart::Corner(4)))
        .is_none());
    assert!((corner(&sketch, 1).x - 0.0).abs() < 1e-9);
    set_sides(&mut sketch, 8);
    assert_eq!(sketch.points.len(), 8);
}

#[test]
fn a_side_count_change_turns_a_held_side_instead_of_shrinking_the_polygon() {
    let mut sketch = sketch_with(7, PolygonFit::Inscribed, None, Point2D::new(20.0, 0.0));
    sketch.apply_change(SketchChange::AddConstraint {
        id: Uuid::from_u128(650),
        constraint: SketchConstraint::Horizontal {
            line: part(PolygonPart::Side(4)),
        },
    });
    solve(&mut sketch);
    let radius = corner(&sketch, 0).distance(Point2D::default());
    set_sides(&mut sketch, 5);
    for change in polygon_moves(&sketch) {
        sketch.apply_change(change);
    }
    assert!((corner(&sketch, 0).distance(Point2D::default()) - radius).abs() < 1e-6);
    assert!((corner(&sketch, 4).y - corner(&sketch, 0).y).abs() < 1e-6);
}

#[test]
fn a_side_count_outside_three_to_a_hundred_never_reaches_a_sketch() {
    let mut sketch = hexagon();
    set_sides(&mut sketch, 2);
    assert_eq!(sketch.polygon(POLYGON).map(|p| p.sides), Some(6));
    let mut stored = serde_json::to_value(hexagon()).unwrap();
    stored["polygons"][0][1]["sides"] = 4_000_000_000_u32.into();
    let read: Sketch = serde_json::from_value(stored).unwrap();
    assert!(read.polygons.is_empty());
    assert_eq!(read.entities.len(), hexagon().entities.len());
}

#[test]
fn its_geometry_is_never_edited_alone_and_delete_takes_it_all() {
    let mut sketch = sketch_with(
        5,
        PolygonFit::Inscribed,
        Some(Point2D::new(1.0, 1.0)),
        Point2D::new(11.0, 1.0),
    );
    let before = sketch.clone();
    for change in [
        SketchChange::DeleteEntity {
            id: part(PolygonPart::Side(2)),
        },
        SketchChange::DeletePoint {
            id: part(PolygonPart::Corner(0)),
        },
        SketchChange::MovePoint {
            id: part(PolygonPart::Corner(3)),
            pos: Point2D::new(50.0, 50.0),
        },
    ] {
        sketch.apply_change(change);
    }
    assert_eq!(sketch, before);
    sketch.apply_change(SketchChange::DeletePolygon { id: POLYGON });
    assert!(sketch.points.is_empty() && sketch.entities.is_empty());
    assert!(sketch.construction.is_empty());
}

/// A hexagon with a user line from (30, 30) to corner `k`, and that line's id.
fn hexagon_with_line_to(k: u32) -> (Sketch, Uuid) {
    let mut sketch = hexagon();
    let (start, line) = (Uuid::from_u128(700), Uuid::from_u128(701));
    sketch.apply_change(SketchChange::AddPoint {
        id: start,
        point: SketchPoint {
            pos: Point2D::new(30.0, 30.0),
            fixed: false,
        },
    });
    sketch.apply_change(SketchChange::AddEntity {
        id: line,
        entity: SketchEntity::Line {
            start,
            end: part(PolygonPart::Corner(k)),
        },
    });
    (sketch, line)
}

#[test]
fn a_line_ending_on_a_corner_keeps_that_corner_when_the_polygon_loses_it() {
    let (mut sketch, line) = hexagon_with_line_to(2);
    let at = corner(&sketch, 2);
    sketch.apply_change(SketchChange::DeletePolygon { id: POLYGON });
    assert!(sketch.entity(line).is_some());
    assert_eq!(sketch.points.len(), 2);
    assert_eq!(corner(&sketch, 2), at);
    let (mut sketch, line) = hexagon_with_line_to(5);
    set_sides(&mut sketch, 4);
    assert!(sketch.entity(line).is_some());
    assert!(sketch.polygon_of(part(PolygonPart::Corner(5))).is_none());
    assert_eq!(sketch.points.len(), 4 + 2);
}

#[test]
fn a_circumscribed_polygon_has_a_side_through_the_click() {
    let click = Point2D::new(0.0, 10.0);
    let fit = polygon(ORIGIN, 6, PolygonFit::Circumscribed);
    let sketch = sketch_with(
        6,
        PolygonFit::Circumscribed,
        None,
        fit.first_corner(Point2D::default(), click),
    );
    let (a, b) = (corner(&sketch, 0), corner(&sketch, 1));
    let middle = Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y));
    assert!(middle.distance(click) < 1e-9);
    let Some(SketchEntity::Circle { radius, .. }) = sketch.entity(part(PolygonPart::Circle)) else {
        panic!("the polygon has its circle");
    };
    assert!((radius - 10.0).abs() < 1e-9);
}

#[test]
fn taking_control_keeps_the_shape_and_its_freedom() {
    for (sides, fit) in [(6, PolygonFit::Inscribed), (6, PolygonFit::Circumscribed)] {
        let mut sketch = sketch_with(sides, fit, None, Point2D::new(20.0, 3.0));
        let before = dof(&sketch);
        let points = sketch.points.clone();
        let mut n = 0u128;
        for change in sketch.take_control_changes(POLYGON, || {
            n += 1;
            Uuid::from_u128(0x7000 + n)
        }) {
            sketch.apply_change(change);
        }
        assert!(sketch.polygons.is_empty());
        assert_eq!(sketch.points, points);
        assert_eq!(dof(&sketch), before, "{fit:?}");
        sketch.apply_change(SketchChange::DeleteEntity {
            id: part(PolygonPart::Side(2)),
        });
        assert!(sketch.entity(part(PolygonPart::Side(2))).is_none());
    }
}

fn model(sketch: Sketch) -> PersistentData {
    let regions = compute_regions(
        SKETCH,
        &sketch,
        &ResolvedFrame::world(Plane::XY),
        &NoProject,
    )
    .unwrap();
    let probe = Point2D::new(1.0, 1.0);
    let key = build_profile(SKETCH, &sketch)
        .region_containing(probe)
        .unwrap()
        .key
        .clone();
    let hit = regions.iter().find(|r| r.key == key).unwrap();
    let refs = vec![RegionRef::new(hit.key.clone(), probe)];
    let mut pd = PersistentData::default();
    for (step, operation) in [
        (SKETCH, ModelingOperation::Sketch(sketch)),
        (
            EXTRUDE,
            ModelingOperation::Extrude(Extrude {
                sketch_id: SKETCH,
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::Regions(refs),
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: step,
            before: None,
            name: "x".into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    pd
}

/// Area of a regular polygon with `sides` corners 20 from its center.
fn area(sides: u32) -> f64 {
    let n = f64::from(sides);
    0.5 * n * 400.0 * (std::f64::consts::TAU / n).sin()
}

#[test]
fn an_extrude_follows_the_side_count() {
    let mut pd = model(hexagon());
    for sides in [6, 9, 4] {
        if sides != 6 {
            let changed = polygon(ORIGIN, sides, PolygonFit::Inscribed);
            pd.apply(ModelingTransaction::Edit {
                step_id: SKETCH,
                change: ModelingChange::Sketch(SketchChange::SetPolygon {
                    id: POLYGON,
                    polygon: changed,
                }),
            });
        }
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{sides}: {:?}", built.warnings);
        assert!((built.shape.volume() - area(sides)).abs() < 1e-6, "{sides}");
    }
}

#[test]
fn a_pick_following_a_polygon_that_lost_most_sides_shows_the_region_it_builds() {
    let mut pd = model(sketch_with(
        20,
        PolygonFit::Inscribed,
        None,
        Point2D::new(20.0, 0.0),
    ));
    pd.apply(ModelingTransaction::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(SketchChange::SetPolygon {
            id: POLYGON,
            polygon: polygon(ORIGIN, 4, PolygonFit::Inscribed),
        }),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((built.shape.volume() - area(4)).abs() < 1e-6);
    let [ModelingOperation::Sketch(sketch), ModelingOperation::Extrude(extrude)] =
        [0, 1].map(|step| &pd.steps()[step].operation)
    else {
        panic!("a sketch and its Extrude");
    };
    let RegionSelection::Regions(picks) = &extrude.regions else {
        panic!("the Extrude picks regions");
    };
    let profile = build_profile(SKETCH, sketch);
    assert!(profile.covered_by(&picks[0]).is_empty());
    assert_eq!(
        profile.picked_by(sketch, &picks[0]).map(|r| r.len()),
        Some(1)
    );
}

fn spine(k: u32, sides: u32) -> TopoName {
    let side = |k| CurveFragmentKey {
        entity: part(PolygonPart::Side(k)),
        start: FragmentStart::Own,
    };
    TopoName {
        step: EXTRUDE,
        kind: SubshapeKind::Edge,
        tag: NameTag::ExtrudeSpineEdge {
            incident: [side((k + sides - 1) % sides), side(k)],
        },
        parents: vec![],
    }
}

#[test]
fn a_fillet_keeps_its_corner_or_names_the_one_it_lost() {
    let mut pd = model(hexagon());
    let built = pd.build();
    for (step, k) in [(1002, 2), (1003, 0)] {
        let name = spine(k, 6);
        let live = built.names.resolve(&name);
        assert_eq!(live.len(), 1, "corner {k}");
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(step),
            before: None,
            name: "f".into(),
            operation: ModelingOperation::Fillet(Fillet::new(
                1.0,
                FilletTarget::Edges(vec![built
                    .names
                    .reference(&live[0].shape, &built.shape)
                    .unwrap()]),
            )),
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    pd.apply(ModelingTransaction::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(SketchChange::SetPolygon {
            id: POLYGON,
            polygon: polygon(ORIGIN, 8, PolygonFit::Inscribed),
        }),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let warned: Vec<Uuid> = built.warnings.iter().map(|w| w.step).collect();
    assert_eq!(warned, vec![Uuid::from_u128(1003)], "{:?}", built.warnings);
}
