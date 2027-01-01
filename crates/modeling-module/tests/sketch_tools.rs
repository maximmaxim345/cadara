// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    compute_regions, DimensionPlacement, Plane, Point2D, ResolvedFrame, Sketch, SketchChange,
    SketchConstraint, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_edit::{dropped, extend_changes, extension, ExtendError};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{
    CapSide, CurveFragmentKey, FragmentStart, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use sketch_solver::{ConstraintState, SolveStatus};
use std::sync::Arc;
use uuid::Uuid;

fn add_step(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: "x".into(),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
}

fn line(start: u128, end: u128) -> SketchEntity {
    SketchEntity::Line {
        start: Uuid::from_u128(start),
        end: Uuid::from_u128(end),
    }
}

fn point(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

#[test]
fn construction_rectangle_constrains_but_forms_no_region() {
    // A circle inside a construction rectangle: the rectangle still solves
    // constraints but contributes no profile region.
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| (Uuid::from_u128(1 + i as u128), point(*x, *y)))
            .collect(),
        entities: (0..4u128)
            .map(|i| (Uuid::from_u128(11 + i), line(1 + i, 1 + (i + 1) % 4)))
            .collect(),
        constraints: vec![(
            Uuid::from_u128(31),
            SketchConstraint::Horizontal {
                line: Uuid::from_u128(11),
            },
        )],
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
    sketch.points.push((Uuid::from_u128(5), point(0.0, 0.0)));
    sketch.entities.push((
        Uuid::from_u128(15),
        SketchEntity::Circle {
            center: Uuid::from_u128(5),
            radius: 0.5,
        },
    ));
    for i in 0..4u128 {
        sketch.apply_change(SketchChange::SetConstruction {
            id: Uuid::from_u128(11 + i),
            construction: true,
        });
    }
    let frame = ResolvedFrame::world(Plane::XY);
    let regions = compute_regions(Uuid::nil(), &sketch, &frame, &NoProject).unwrap();
    assert_eq!(regions.len(), 1, "only the circle encloses a region");
    // The construction lines still participate in solving.
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
}

/// Box from a unit square sketch, then a second sketch made of the four
/// projected bottom cap edges, extruded downward.
fn projected_slab_model() -> PersistentData {
    const SKETCH_A: u128 = 100;
    const EXTRUDE_A: u128 = 200;
    const SKETCH_B: u128 = 300;
    const EXTRUDE_B: u128 = 400;
    let base = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
            .iter()
            .enumerate()
            .map(|(i, (x, y))| (Uuid::from_u128(10 + i as u128), point(*x, *y)))
            .collect(),
        entities: (0..4u128)
            .map(|i| (Uuid::from_u128(20 + i), line(10 + i, 10 + (i + 1) % 4)))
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
    add_step(&mut pd, SKETCH_A, ModelingOperation::Sketch(base));
    add_step(
        &mut pd,
        EXTRUDE_A,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH_A),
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
    let built = pd.build();
    let projected: Vec<(Uuid, SketchEntity)> = (0..4u128)
        .map(|i| {
            let name = TopoName {
                step: Uuid::from_u128(EXTRUDE_A),
                kind: SubshapeKind::Edge,
                tag: NameTag::ExtrudeCapEdge {
                    boundary: CurveFragmentKey {
                        entity: Uuid::from_u128(20 + i),
                        start: FragmentStart::Own,
                    },
                    side: CapSide::Start,
                },
                parents: vec![],
            };
            let fingerprint = built.names.resolve(&name)[0].fingerprint;
            (
                Uuid::from_u128(50 + i),
                SketchEntity::Projected {
                    reference: Arc::new(TopoRef {
                        name,
                        selector: RefSelector::Single,
                        fingerprint,
                        adjacency: vec![],
                    }),
                },
            )
        })
        .collect();
    add_step(
        &mut pd,
        SKETCH_B,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: vec![],
            entities: projected,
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
        }),
    );
    add_step(
        &mut pd,
        EXTRUDE_B,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH_B),
            extent: ExtrudeExtent::Blind { depth: -0.5 },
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

#[test]
fn projected_edges_follow_upstream_resize() {
    let mut pd = projected_slab_model();
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(
        (built.shape.volume() - 1.5).abs() < 1e-6,
        "mass: {}",
        built.shape.volume()
    );
    // Widen the base square; the projected profile must follow.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(100),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(11),
            pos: Point2D::new(1.5, 0.0),
        }),
    });
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(100),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(12),
            pos: Point2D::new(1.5, 1.0),
        }),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = 1.5f64.mul_add(1.0, 1.5 * 0.5);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

/// Tic-tac-toe grid: four long lines whose overhangs get trimmed away.
fn grid_sketch() -> Sketch {
    let points = vec![
        (Uuid::from_u128(1), point(-0.5, 0.0)),
        (Uuid::from_u128(2), point(1.5, 0.0)),
        (Uuid::from_u128(3), point(-0.5, 1.0)),
        (Uuid::from_u128(4), point(1.5, 1.0)),
        (Uuid::from_u128(5), point(0.0, -0.5)),
        (Uuid::from_u128(6), point(0.0, 1.5)),
        (Uuid::from_u128(7), point(1.0, -0.5)),
        (Uuid::from_u128(8), point(1.0, 1.5)),
    ];
    let entities = vec![
        (Uuid::from_u128(11), line(1, 2)),
        (Uuid::from_u128(12), line(3, 4)),
        (Uuid::from_u128(13), line(5, 6)),
        (Uuid::from_u128(14), line(7, 8)),
    ];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points,
        entities,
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
    }
}

/// The line entity nearest to a probe point, by segment distance.
fn entity_near(sketch: &Sketch, at: Point2D) -> Uuid {
    let pos = |id: &Uuid| {
        sketch
            .points
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, p)| p.pos)
            .unwrap()
    };
    sketch
        .entities
        .iter()
        .filter_map(|(id, e)| {
            let SketchEntity::Line { start, end } = e else {
                return None;
            };
            let (a, b) = (pos(start), pos(end));
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len_sq = dx.mul_add(dx, dy * dy);
            let t = ((at.x - a.x).mul_add(dx, (at.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
            let (px, py) = (dx.mul_add(t, a.x), dy.mul_add(t, a.y));
            Some((*id, (at.x - px).hypot(at.y - py)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
        .unwrap()
}

#[test]
fn trimming_grid_overhangs_leaves_closed_square() {
    let mut sketch = grid_sketch();
    let mut counter = 1000u128;
    let overhangs = [
        (-0.25, 0.0),
        (1.25, 0.0),
        (-0.25, 1.0),
        (1.25, 1.0),
        (0.0, -0.25),
        (0.0, 1.25),
        (1.0, -0.25),
        (1.0, 1.25),
    ];
    for (x, y) in overhangs {
        let at = Point2D::new(x, y);
        let entity = entity_near(&sketch, at);
        let changes = trim_changes(&sketch, entity, at, || {
            counter += 1;
            Uuid::from_u128(counter)
        })
        .expect("an overhang fragment is trimmable");
        for change in changes {
            sketch.apply_change(change);
        }
    }
    // What remains is exactly the unit square: one region, four entities,
    // every endpoint on a corner.
    let frame = ResolvedFrame::world(Plane::XY);
    let regions = compute_regions(Uuid::nil(), &sketch, &frame, &NoProject).unwrap();
    assert_eq!(regions.len(), 1);
    assert_eq!(sketch.entities.len(), 4);
    let corner = |v: f64| v.abs() < 1e-9 || (v - 1.0).abs() < 1e-9;
    for (id, entity) in &sketch.entities {
        let SketchEntity::Line { start, end } = entity else {
            panic!("trim produced a non-line entity");
        };
        for pid in [start, end] {
            let (_, p) = sketch.points.iter().find(|(i, _)| i == pid).unwrap();
            assert!(
                corner(p.pos.x) && corner(p.pos.y),
                "entity {id} endpoint off the square: {:?}",
                p.pos
            );
        }
    }
}

#[test]
fn extend_moves_endpoint_to_first_hit() {
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![
            (Uuid::from_u128(1), point(0.0, 0.0)),
            (Uuid::from_u128(2), point(0.5, 0.0)),
            (Uuid::from_u128(3), point(1.0, -1.0)),
            (Uuid::from_u128(4), point(1.0, 1.0)),
        ],
        entities: vec![
            (Uuid::from_u128(11), line(1, 2)),
            (Uuid::from_u128(12), line(3, 4)),
        ],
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
    let changes = extend_changes(
        &sketch,
        Uuid::from_u128(11),
        Uuid::from_u128(2),
        Uuid::new_v4,
    )
    .expect("the extended line hits the vertical line");
    let [SketchChange::MovePoint { id, pos }] = changes.as_slice() else {
        panic!("extend produces one move: {changes:?}");
    };
    assert_eq!(*id, Uuid::from_u128(2));
    assert!(
        (pos.x - 1.0).abs() < 1e-9 && pos.y.abs() < 1e-9,
        "moved to {pos:?}"
    );
}

#[test]
fn trimming_keeps_direction_constraints_and_drops_the_midpoint() {
    let id = Uuid::from_u128;
    // Line 10 runs past the crossing line 12, and line 11 branches off its midpoint.
    let mut sketch = Sketch {
        points: [
            (1, (0.0, 0.0)),
            (2, (4.0, 0.0)),
            (3, (2.0, 0.0)),
            (4, (2.0, 1.0)),
            (5, (3.0, -1.0)),
            (6, (3.0, 1.0)),
        ]
        .into_iter()
        .map(|(i, (x, y))| (id(i), point(x, y)))
        .collect(),
        entities: vec![
            (id(10), line(1, 2)),
            (id(11), line(3, 4)),
            (id(12), line(5, 6)),
        ],
        constraints: vec![
            (id(20), SketchConstraint::Horizontal { line: id(10) }),
            (
                id(21),
                SketchConstraint::Midpoint {
                    point: id(3),
                    line: id(10),
                },
            ),
            (id(22), SketchConstraint::Vertical { line: id(11) }),
            (id(23), SketchConstraint::Vertical { line: id(12) }),
        ],
        ..Sketch::default()
    };
    let mut counter = 100u128;
    let changes = trim_changes(&sketch, id(10), Point2D::new(3.5, 0.0), || {
        counter += 1;
        id(counter)
    })
    .expect("the overhang is trimmable");
    for change in changes {
        sketch.apply_change(change);
    }
    let kept: Vec<Uuid> = sketch.constraints.iter().map(|(c, _)| *c).collect();
    assert_eq!(kept[..3], [id(20), id(22), id(23)]);
    assert!(
        matches!(
            sketch.constraints[3..],
            [(_, SketchConstraint::PointOnEntity { entity, .. })] if entity == id(12)
        ),
        "only the new end's hold on the cutter is added: {:?}",
        sketch.constraints
    );
    let solved = solve_sketch(&sketch, None);
    assert_eq!(solved.status, SolveStatus::Converged);
    for (p, expected) in [(1, (0.0, 0.0)), (3, (2.0, 0.0)), (4, (2.0, 1.0))] {
        let (_, at) = solved.positions.iter().find(|(i, _)| *i == id(p)).unwrap();
        assert!(
            at.distance(Point2D::new(expected.0, expected.1)) < 1e-9,
            "point {p} stays: {at:?}"
        );
    }
}

/// Applies `changes` from a trim or extend to `sketch`.
fn applied(mut sketch: Sketch, changes: Vec<SketchChange>) -> Sketch {
    for change in changes {
        sketch.apply_change(change);
    }
    sketch
}

/// Position of point `id`, which must exist.
fn position(sketch: &Sketch, id: Uuid) -> Point2D {
    sketch.point_position(id).expect("the point exists")
}

#[test]
fn trimming_a_circle_between_two_lines_keeps_one_arc_with_its_id() {
    let id = Uuid::from_u128;
    // A unit circle crossed by the lines y = 0.5 and y = -0.5.
    let sketch = Sketch {
        points: [(1, (0.0, 0.0)), (2, (-2.0, 0.5)), (3, (2.0, 0.5))]
            .into_iter()
            .chain([(4, (-2.0, -0.5)), (5, (2.0, -0.5))])
            .map(|(i, (x, y))| (id(i), point(x, y)))
            .collect(),
        entities: vec![
            (
                id(10),
                SketchEntity::Circle {
                    center: id(1),
                    radius: 1.0,
                },
            ),
            (id(11), line(2, 3)),
            (id(12), line(4, 5)),
        ],
        constraints: vec![(
            id(20),
            SketchConstraint::Radius {
                entity: id(10),
                value: 1.0,
            },
        )],
        ..Sketch::default()
    };
    let mut fresh = 100;
    let changes = trim_changes(&sketch, id(10), Point2D::new(1.0, 0.0), || {
        fresh += 1;
        id(fresh)
    })
    .expect("the circle is trimmable");
    let trimmed = applied(sketch, changes);
    let arcs: Vec<_> = trimmed
        .entities
        .iter()
        .filter(|(_, e)| !matches!(e, SketchEntity::Line { .. }))
        .collect();
    let [(arc, SketchEntity::Arc { center, start, end })] = arcs.as_slice() else {
        panic!("one arc is left: {arcs:?}");
    };
    assert_eq!((*arc, *center), (id(10), id(1)));
    let half = 3f64.sqrt() / 2.0;
    assert!(position(&trimmed, *start).distance(Point2D::new(half, 0.5)) < 1e-9);
    assert!(position(&trimmed, *end).distance(Point2D::new(half, -0.5)) < 1e-9);
    assert!(trimmed.constraints.iter().any(|(c, _)| *c == id(20)));
}

#[test]
fn trimming_the_start_of_an_arc_moves_its_start_to_the_crossing() {
    let id = Uuid::from_u128;
    // The upper half of the unit circle, counterclockwise from (1, 0), crossed by x = 0.5.
    let sketch = Sketch {
        points: [(1, (0.0, 0.0)), (2, (1.0, 0.0)), (3, (-1.0, 0.0))]
            .into_iter()
            .chain([(4, (0.5, -1.0)), (5, (0.5, 2.0))])
            .map(|(i, (x, y))| (id(i), point(x, y)))
            .collect(),
        entities: vec![
            (
                id(10),
                SketchEntity::Arc {
                    center: id(1),
                    start: id(2),
                    end: id(3),
                },
            ),
            (id(11), line(4, 5)),
        ],
        ..Sketch::default()
    };
    let mut fresh = 100;
    let changes = trim_changes(&sketch, id(10), Point2D::new(0.9, 0.44), || {
        fresh += 1;
        id(fresh)
    })
    .expect("the arc end is trimmable");
    let trimmed = applied(sketch, changes);
    let Some((_, SketchEntity::Arc { center, start, end })) =
        trimmed.entities.iter().find(|(e, _)| *e == id(10))
    else {
        panic!("the arc keeps its id: {:?}", trimmed.entities);
    };
    assert_eq!((*center, *end), (id(1), id(3)));
    let crossing = Point2D::new(0.5, 3f64.sqrt() / 2.0);
    assert!(position(&trimmed, *start).distance(crossing) < 1e-9);
    assert!(
        trimmed.point_position(id(2)).is_none(),
        "the old start is gone"
    );
    assert_eq!(trimmed.entities.len(), 2);
}

#[test]
fn extending_an_arc_follows_its_circle_to_the_line() {
    let id = Uuid::from_u128;
    // A quarter of the unit circle from (1, 0) to (0, 1), and the line x = -0.5.
    let sketch = Sketch {
        points: [(1, (0.0, 0.0)), (2, (1.0, 0.0)), (3, (0.0, 1.0))]
            .into_iter()
            .chain([(4, (-0.5, -2.0)), (5, (-0.5, 2.0))])
            .map(|(i, (x, y))| (id(i), point(x, y)))
            .collect(),
        entities: vec![
            (
                id(10),
                SketchEntity::Arc {
                    center: id(1),
                    start: id(2),
                    end: id(3),
                },
            ),
            (id(11), line(4, 5)),
        ],
        ..Sketch::default()
    };
    let half = 3f64.sqrt() / 2.0;
    for (endpoint, expected) in [(3, (-0.5, half)), (2, (-0.5, -half))] {
        let changes = extend_changes(&sketch, id(10), id(endpoint), Uuid::new_v4)
            .expect("the arc reaches the line");
        let [SketchChange::MovePoint { id: moved, pos }] = changes.as_slice() else {
            panic!("extend produces one move: {changes:?}");
        };
        assert_eq!(*moved, id(endpoint));
        assert!(
            pos.distance(Point2D::new(expected.0, expected.1)) < 1e-9,
            "{endpoint}: {pos:?}"
        );
    }
}

#[test]
fn an_extrude_of_a_region_bounded_by_a_trimmed_circle_survives() {
    let id = Uuid::from_u128;
    // A 4 x 2 rectangle with a circle biting into its right side.
    let corners = [(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)];
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (1..)
            .zip(corners)
            .map(|(i, (x, y))| (id(i), point(x, y)))
            .collect(),
        entities: (0..4)
            .map(|i| (id(10 + i), line(1 + i, 1 + (i + 1) % 4)))
            .collect(),
        ..Sketch::default()
    };
    sketch.points.push((id(5), point(4.0, 1.0)));
    sketch.entities.push((
        id(14),
        SketchEntity::Circle {
            center: id(5),
            radius: 0.5,
        },
    ));
    let profile = modeling_module::profile::build_profile(id(1), &sketch);
    let region = profile
        .region_containing(Point2D::new(1.0, 1.0))
        .expect("the rectangle holds a region");
    let mut pd = PersistentData::default();
    add_step(&mut pd, 1, ModelingOperation::Sketch(sketch.clone()));
    add_step(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(1),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::Regions(vec![modeling_module::profile::RegionRef::new(
                region.key.clone(),
                region.probe,
            )]),
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let bitten = 0.125f64.mul_add(-std::f64::consts::PI, 8.0);
    let first = pd.build();
    assert!(
        (first.shape.volume() - bitten).abs() < 1e-6,
        "{}",
        first.shape.volume()
    );
    let curved = |built: &modeling_module::persistent_data::BuiltModel| {
        built
            .shape
            .faces()
            .map(|f| occara::shape::Shape::from_face(&f))
            .find(|f| {
                !matches!(
                    modeling_module::topo::registry::NameRegistry::fingerprint(f).geometry,
                    modeling_module::topo::name::GeometryKey::Plane { .. }
                )
            })
            .expect("the bite is a curved face")
    };
    let bite = first
        .names
        .reference(&curved(&first), &first.shape)
        .expect("the bite face is named");
    let mut fresh = 100;
    let changes = trim_changes(&sketch, id(14), Point2D::new(4.5, 1.0), || {
        fresh += 1;
        id(fresh)
    })
    .expect("the outer half of the circle is trimmable");
    for change in changes {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(1),
            change: ModelingChange::Sketch(change),
        });
    }
    let trimmed = pd.build();
    assert!(trimmed.errors.is_empty(), "{:?}", trimmed.errors);
    assert!(
        (trimmed.shape.volume() - bitten).abs() < 1e-6,
        "{}",
        trimmed.shape.volume()
    );
    assert!(
        trimmed.names.resolve_single(&bite).is_some(),
        "a pick on the bite face still resolves"
    );
}

#[test]
fn trimming_picks_the_piece_under_the_click_beside_a_short_one() {
    let id = Uuid::from_u128;
    // Line 10 from x 0 to x 11, crossed by line 11 at x 10.
    let mut sketch = Sketch {
        points: [
            (1, (0.0, 0.0)),
            (2, (11.0, 0.0)),
            (3, (10.0, -1.0)),
            (4, (10.0, 1.0)),
        ]
        .into_iter()
        .map(|(i, (x, y))| (id(i), point(x, y)))
        .collect(),
        entities: vec![(id(10), line(1, 2)), (id(11), line(3, 4))],
        ..Sketch::default()
    };
    let mut fresh = 100;
    let changes = trim_changes(&sketch, id(10), Point2D::new(9.0, 0.0), || {
        fresh += 1;
        id(fresh)
    })
    .expect("the long piece is trimmable");
    for change in changes {
        sketch.apply_change(change);
    }
    let Some((_, SketchEntity::Line { start, end })) =
        sketch.entities.iter().find(|(e, _)| *e == id(10))
    else {
        panic!("the line keeps its id");
    };
    let at = |p: &Uuid| sketch.point_position(*p).expect("the end exists");
    assert!(
        at(start).distance(Point2D::new(10.0, 0.0)) < 1e-9,
        "{:?}",
        at(start)
    );
    assert_eq!(*end, id(2));
}

#[test]
fn trimming_a_circle_at_line_ends_on_it_stays_fully_defined() {
    use modeling_module::operation::sketch::ORIGIN;
    let id = Uuid::from_u128;
    // A dimensioned unit circle at the origin with a horizontal and a vertical
    // radius line, their outer ends held on the circle.
    let mut sketch = Sketch {
        points: [(1, (0.0, 0.0)), (2, (1.0, 0.0)), (3, (0.0, 1.0))]
            .into_iter()
            .map(|(i, (x, y))| (id(i), point(x, y)))
            .collect(),
        entities: vec![
            (
                id(10),
                SketchEntity::Circle {
                    center: id(1),
                    radius: 1.0,
                },
            ),
            (id(11), line(1, 2)),
            (id(12), line(1, 3)),
        ],
        constraints: vec![
            (
                id(20),
                SketchConstraint::Coincident {
                    a: id(1),
                    b: ORIGIN,
                },
            ),
            (
                id(21),
                SketchConstraint::Radius {
                    entity: id(10),
                    value: 1.0,
                },
            ),
            (id(22), SketchConstraint::Horizontal { line: id(11) }),
            (id(23), SketchConstraint::Vertical { line: id(12) }),
            (
                id(24),
                SketchConstraint::PointOnEntity {
                    point: id(2),
                    entity: id(10),
                },
            ),
            (
                id(25),
                SketchConstraint::PointOnEntity {
                    point: id(3),
                    entity: id(10),
                },
            ),
        ],
        ..Sketch::default()
    };
    assert_eq!(
        solve_sketch(&sketch, None).state,
        Some(ConstraintState::FullyConstrained)
    );
    let changes = trim_changes(&sketch, id(10), Point2D::new(0.7, 0.7), || {
        unreachable!("the arc reuses the line ends")
    })
    .expect("the quarter between the lines is trimmable");
    sketch = applied(sketch, changes);
    assert!(matches!(
        sketch.entity(id(10)),
        Some(SketchEntity::Arc { start, end, .. }) if start == id(3) && end == id(2)
    ));
    assert_eq!(
        solve_sketch(&sketch, None).state,
        Some(ConstraintState::FullyConstrained)
    );
}

#[test]
fn trimmed_ends_stay_on_the_lines_that_cut_them() {
    let id = Uuid::from_u128;
    // A unit circle crossed by the lines y = 0.5 and y = -0.5.
    let sketch = Sketch {
        points: [(1, (0.0, 0.0)), (2, (-2.0, 0.5)), (3, (2.0, 0.5))]
            .into_iter()
            .chain([(4, (-2.0, -0.5)), (5, (2.0, -0.5))])
            .map(|(i, (x, y))| (id(i), point(x, y)))
            .collect(),
        entities: vec![
            (
                id(10),
                SketchEntity::Circle {
                    center: id(1),
                    radius: 1.0,
                },
            ),
            (id(11), line(2, 3)),
            (id(12), line(4, 5)),
        ],
        ..Sketch::default()
    };
    let freedom = |sketch: &Sketch| match solve_sketch(sketch, None).state {
        Some(ConstraintState::UnderConstrained { dof }) => dof,
        state => panic!("the sketch is under defined: {state:?}"),
    };
    let before = freedom(&sketch);
    let mut fresh = 100;
    let changes = trim_changes(&sketch, id(10), Point2D::new(1.0, 0.0), || {
        fresh += 1;
        id(fresh)
    })
    .expect("the circle is trimmable");
    let trimmed = applied(sketch, changes);
    assert_eq!(freedom(&trimmed), before);
    // Tilting the upper line takes the arc start along.
    let solved = solve_sketch(&trimmed, Some((id(3), Point2D::new(2.0, 0.8))));
    let at = |p: Uuid| solved.positions.iter().find(|(i, _)| *i == p).unwrap().1;
    let Some(SketchEntity::Arc { start, .. }) = trimmed.entity(id(10)) else {
        panic!("the circle became an arc");
    };
    let (a, b, s) = (at(id(2)), at(id(3)), at(start));
    let off_line = (b.x - a.x).mul_add(s.y - a.y, -((b.y - a.y) * (s.x - a.x))) / a.distance(b);
    assert!(
        off_line.abs() < 1e-6,
        "the arc start left the line: {off_line}"
    );
}

#[test]
fn trim_cuts_and_trims_construction_curves() {
    let id = Uuid::from_u128;
    // A construction unit circle crossed by the line y = 0.5 and the construction line y = -0.5.
    let mut sketch = Sketch {
        points: [(1, (0.0, 0.0)), (2, (-2.0, 0.5)), (3, (2.0, 0.5))]
            .into_iter()
            .chain([(4, (-2.0, -0.5)), (5, (2.0, -0.5))])
            .map(|(i, (x, y))| (id(i), point(x, y)))
            .collect(),
        entities: vec![
            (
                id(10),
                SketchEntity::Circle {
                    center: id(1),
                    radius: 1.0,
                },
            ),
            (id(11), line(2, 3)),
            (id(12), line(4, 5)),
        ],
        ..Sketch::default()
    };
    for construction in [id(10), id(12)] {
        sketch.apply_change(SketchChange::SetConstruction {
            id: construction,
            construction: true,
        });
    }
    let mut fresh = 100;
    let changes = trim_changes(&sketch, id(10), Point2D::new(1.0, 0.0), || {
        fresh += 1;
        id(fresh)
    })
    .expect("the construction circle is trimmable");
    let trimmed = applied(sketch, changes);
    let Some(SketchEntity::Arc { start, end, .. }) = trimmed.entity(id(10)) else {
        panic!("the circle became an arc: {:?}", trimmed.entities);
    };
    let half = 3f64.sqrt() / 2.0;
    assert!(position(&trimmed, start).distance(Point2D::new(half, 0.5)) < 1e-9);
    assert!(position(&trimmed, end).distance(Point2D::new(half, -0.5)) < 1e-9);
}

#[test]
fn trimming_the_middle_of_an_arc_keeps_both_ends_on_one_circle() {
    let id = Uuid::from_u128;
    // The upper half of the unit circle crossed by x = -0.5 and x = 0.5.
    let sketch = Sketch {
        points: [(1, (0.0, 0.0)), (2, (1.0, 0.0)), (3, (-1.0, 0.0))]
            .into_iter()
            .chain([(4, (0.5, -1.0)), (5, (0.5, 2.0))])
            .chain([(6, (-0.5, -1.0)), (7, (-0.5, 2.0))])
            .map(|(i, (x, y))| (id(i), point(x, y)))
            .collect(),
        entities: vec![
            (
                id(10),
                SketchEntity::Arc {
                    center: id(1),
                    start: id(2),
                    end: id(3),
                },
            ),
            (id(11), line(4, 5)),
            (id(12), line(6, 7)),
        ],
        ..Sketch::default()
    };
    let mut fresh = 100;
    let changes = trim_changes(&sketch, id(10), Point2D::new(0.0, 1.0), || {
        fresh += 1;
        id(fresh)
    })
    .expect("the middle of the arc is trimmable");
    let trimmed = applied(sketch, changes);
    let arcs: Vec<(Uuid, Uuid, Uuid)> = trimmed
        .entities
        .iter()
        .filter_map(|(i, e)| match e {
            SketchEntity::Arc { start, end, .. } => Some((*i, *start, *end)),
            _ => None,
        })
        .collect();
    let [(kept, kept_start, _), (added, _, added_end)] = arcs.as_slice() else {
        panic!("two arcs: {arcs:?}");
    };
    assert_eq!((*kept, *kept_start, *added_end), (id(10), id(2), id(3)));
    assert!(trimmed.constraints.iter().any(|(_, c)| {
        *c == SketchConstraint::EqualRadius {
            a: id(10),
            b: *added,
        }
    }));
}

#[test]
fn extending_a_line_stops_at_a_circle() {
    let id = Uuid::from_u128;
    // A line from x -3 to x -2 aimed at a unit circle at the origin.
    let sketch = Sketch {
        points: [(1, (-3.0, 0.0)), (2, (-2.0, 0.0)), (3, (0.0, 0.0))]
            .into_iter()
            .map(|(i, (x, y))| (id(i), point(x, y)))
            .collect(),
        entities: vec![
            (id(10), line(1, 2)),
            (
                id(11),
                SketchEntity::Circle {
                    center: id(3),
                    radius: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    };
    let changes =
        extend_changes(&sketch, id(10), id(2), Uuid::new_v4).expect("the line reaches the circle");
    assert_eq!(
        changes,
        vec![SketchChange::MovePoint {
            id: id(2),
            pos: Point2D::new(-1.0, 0.0),
        }]
    );
}

/// Points by id and position, and lines by id and their ends.
fn sketch_of(points: &[(u128, (f64, f64))], lines: &[(u128, (u128, u128))]) -> Sketch {
    Sketch {
        points: points
            .iter()
            .map(|&(i, (x, y))| (Uuid::from_u128(i), point(x, y)))
            .collect(),
        entities: lines
            .iter()
            .map(|&(i, (a, b))| (Uuid::from_u128(i), line(a, b)))
            .collect(),
        ..Sketch::default()
    }
}

fn trimmed(sketch: &Sketch, entity: u128, at: (f64, f64)) -> Vec<SketchChange> {
    let mut counter = 1000u128;
    trim_changes(
        sketch,
        Uuid::from_u128(entity),
        Point2D::new(at.0, at.1),
        || {
            counter += 1;
            Uuid::from_u128(counter)
        },
    )
    .expect("the piece is trimmable")
}

fn distance(a: u128, b: u128, value: f64) -> SketchConstraint {
    SketchConstraint::Distance {
        a: Uuid::from_u128(a),
        b: Uuid::from_u128(b),
        value,
        axis: modeling_module::operation::sketch::DistanceAxis::Aligned,
    }
}

#[test]
fn trimming_a_line_inside_a_circle_on_its_end_keeps_the_line_s_dimension() {
    let id = Uuid::from_u128;
    let mut sketch = sketch_of(&[(1, (0.0, 10.0)), (2, (20.0, 10.0))], &[(10, (1, 2))]);
    sketch.entities.push((
        id(11),
        SketchEntity::Circle {
            center: id(2),
            radius: 3.0,
        },
    ));
    sketch.constraints.push((id(20), distance(1, 2, 20.0)));
    let changes = trimmed(&sketch, 10, (18.5, 10.0));
    assert!(dropped(&sketch, &changes).is_empty());
    let sketch = applied(sketch, changes);
    assert!(sketch.constraints.iter().any(|(c, _)| *c == id(20)));
    assert!(
        sketch.constraints.iter().any(|(_, c)| matches!(
            c,
            SketchConstraint::PointOnEntity { point, entity } if *point == id(2) && *entity == id(10)
        )),
        "the circle's center stays on the trimmed line: {:?}",
        sketch.constraints
    );
}

#[test]
fn a_trimmed_end_hands_its_constraints_to_the_point_it_coincided_with() {
    let id = Uuid::from_u128;
    let mut sketch = sketch_of(
        &[
            (1, (0.0, 0.0)),
            (2, (10.0, 0.0)),
            (3, (10.0, 0.0)),
            (4, (10.0, 10.0)),
            (5, (5.0, -1.0)),
            (6, (5.0, 1.0)),
            (7, (20.0, 0.0)),
        ],
        &[(10, (1, 2)), (11, (3, 4)), (12, (5, 6))],
    );
    sketch.constraints = vec![
        (id(20), SketchConstraint::Coincident { a: id(2), b: id(3) }),
        (id(21), distance(2, 7, 10.0)),
    ];
    let changes = trimmed(&sketch, 10, (7.0, 0.0));
    assert!(dropped(&sketch, &changes).is_empty());
    let sketch = applied(sketch, changes);
    let (_, kept) = sketch
        .constraints
        .iter()
        .find(|(c, _)| *c == id(21))
        .expect("the dimension stays under its id");
    assert_eq!(*kept, distance(3, 7, 10.0));
}

#[test]
fn a_handed_constraint_keeps_its_place_in_the_list() {
    let id = Uuid::from_u128;
    let mut sketch = sketch_of(
        &[
            (1, (0.0, 0.0)),
            (2, (10.0, 0.0)),
            (3, (10.0, 0.0)),
            (4, (10.0, 10.0)),
            (5, (5.0, -1.0)),
            (6, (5.0, 1.0)),
            (7, (20.0, 0.0)),
        ],
        &[(10, (1, 2)), (11, (3, 4)), (12, (5, 6))],
    );
    sketch.constraints = vec![
        (id(20), SketchConstraint::Coincident { a: id(2), b: id(3) }),
        (id(21), distance(2, 7, 10.0)),
        (id(22), distance(3, 4, 10.0)),
    ];
    let sketch = applied(sketch.clone(), trimmed(&sketch, 10, (7.0, 0.0)));
    let order: Vec<Uuid> = sketch
        .constraints
        .iter()
        .map(|(c, _)| *c)
        .filter(|c| [id(21), id(22)].contains(c))
        .collect();
    assert_eq!(order, [id(21), id(22)]);
}

#[test]
fn a_dimension_on_a_removed_end_is_named_as_dropped() {
    let id = Uuid::from_u128;
    let mut sketch = sketch_of(
        &[
            (1, (0.0, 0.0)),
            (2, (10.0, 0.0)),
            (5, (5.0, -1.0)),
            (6, (5.0, 1.0)),
            (7, (20.0, 0.0)),
        ],
        &[(10, (1, 2)), (12, (5, 6))],
    );
    sketch.constraints = vec![(id(21), distance(2, 7, 10.0))];
    let changes = trimmed(&sketch, 10, (7.0, 0.0));
    assert_eq!(dropped(&sketch, &changes), [id(21)]);
}

#[test]
fn trimming_the_end_that_held_a_line_upright_keeps_it_vertical() {
    let id = Uuid::from_u128;
    let mut sketch = sketch_of(
        &[
            (1, (0.0, -5.0)),
            (2, (0.0, 5.0)),
            (5, (-1.0, 3.0)),
            (6, (1.0, 3.0)),
            (7, (0.0, 8.0)),
        ],
        &[(10, (1, 2)), (12, (5, 6))],
    );
    sketch.points[4].1.fixed = true;
    sketch.constraints = vec![(id(21), distance(2, 7, 3.0))];
    let sketch = applied(sketch.clone(), trimmed(&sketch, 10, (0.0, 4.0)));
    assert!(
        sketch
            .constraints
            .iter()
            .any(|(_, c)| matches!(c, SketchConstraint::Vertical { line } if *line == id(10))),
        "{:?}",
        sketch.constraints
    );
}

/// A trim's changes, checked to leave no constraint on geometry they delete.
fn trim_changes(
    sketch: &Sketch,
    entity: Uuid,
    at: Point2D,
    next_id: impl FnMut() -> Uuid,
) -> Option<Vec<SketchChange>> {
    let changes =
        modeling_module::operation::sketch_edit::trim_changes(sketch, entity, at, next_id)?;
    let after = applied(sketch.clone(), changes.clone());
    let exists = |s: &Sketch, id: Uuid| s.point_position(id).is_some() || s.entity(id).is_some();
    for (id, constraint) in &after.constraints {
        assert!(
            constraint
                .refs()
                .into_iter()
                .all(|r| !exists(sketch, r) || exists(&after, r)),
            "constraint {id} refers to deleted geometry: {constraint:?}"
        );
    }
    Some(changes)
}

#[test]
fn a_wholly_trimmed_line_hands_both_ends_on_with_their_marks() {
    let id = Uuid::from_u128;
    let mut sketch = sketch_of(
        &[
            (1, (0.0, 0.0)),
            (2, (10.0, 0.0)),
            (3, (0.0, 0.0)),
            (4, (10.0, 0.0)),
            (5, (-5.0, 5.0)),
            (6, (15.0, -5.0)),
            (7, (10.0, 2.0)),
            (8, (10.0, 8.0)),
        ],
        &[(10, (1, 2)), (11, (3, 5)), (12, (4, 6)), (13, (7, 8))],
    );
    let on_line = |point| SketchConstraint::PointOnEntity {
        point: id(point),
        entity: id(13),
    };
    sketch.constraints = vec![
        (id(20), SketchConstraint::Coincident { a: id(1), b: id(3) }),
        (id(21), SketchConstraint::Coincident { a: id(2), b: id(4) }),
        (id(22), distance(1, 2, 10.0)),
        (id(23), on_line(2)),
    ];
    let label = DimensionPlacement {
        along: Some(0.3),
        across: 4.0,
    };
    sketch.dimension_labels = vec![(id(22), label)];
    sketch.driven = vec![id(22)];
    sketch.automatic = vec![(id(23), id(2))];
    let changes = trimmed(&sketch, 10, (5.0, 0.0));
    assert!(dropped(&sketch, &changes).is_empty());
    let sketch = applied(sketch, changes);
    assert!(sketch.entity(id(10)).is_none());
    let constraint = |c: u128| {
        sketch
            .constraints
            .iter()
            .find(|(i, _)| *i == id(c))
            .map(|(_, c)| c.clone())
    };
    assert_eq!(constraint(22), Some(distance(3, 4, 10.0)));
    assert_eq!(sketch.dimension_label(id(22)), Some(label));
    assert!(sketch.is_driven(id(22)));
    assert_eq!(constraint(23), Some(on_line(4)));
    assert_eq!(sketch.snapped(id(23)), Some(id(4)));
}

#[test]
fn trimming_a_construction_line_leaves_one_rectangle_region() {
    let mut sketch = sketch_of(
        &[
            (1, (0.0, 0.0)),
            (2, (20.0, 0.0)),
            (3, (20.0, 10.0)),
            (4, (0.0, 10.0)),
            (5, (-20.0, 5.0)),
            (6, (30.0, 5.0)),
            (7, (-10.0, 0.0)),
            (8, (-10.0, 10.0)),
        ],
        &[
            (11, (1, 2)),
            (12, (2, 3)),
            (13, (3, 4)),
            (14, (4, 1)),
            (15, (5, 6)),
            (16, (7, 8)),
        ],
    );
    sketch.construction = vec![Uuid::from_u128(15), Uuid::from_u128(16)];
    let changes = trimmed(&sketch, 15, (-5.0, 5.0));
    let edited = common::dialog::sketch_edit(&sketch, changes, vec![]);
    let ModelingOperation::Sketch(after) = edited.operation else {
        panic!("the step stays a sketch");
    };
    let frame = ResolvedFrame::world(Plane::XY);
    let regions = compute_regions(Uuid::nil(), &after, &frame, &NoProject).unwrap();
    assert_eq!(regions.len(), 1);
    assert_eq!(after.entities.len(), 7);
    assert_eq!(after.construction.len(), 3);
}

#[test]
fn both_pieces_of_a_trimmed_construction_spline_stay_dashed() {
    use modeling_module::operation::sketch_spline::SplinePoint;

    let id = Uuid::from_u128;
    let mut sketch = sketch_of(
        &[
            (1, (0.0, 0.0)),
            (2, (30.0, 0.0)),
            (3, (10.0, -5.0)),
            (4, (10.0, 5.0)),
            (5, (20.0, -5.0)),
            (6, (20.0, 5.0)),
        ],
        &[(12, (3, 4)), (13, (5, 6))],
    );
    sketch.entities.push((
        id(11),
        SketchEntity::Spline {
            through: vec![SplinePoint::new(id(1)), SplinePoint::new(id(2))],
            closed: false,
        },
    ));
    sketch.construction.push(id(11));
    let changes = trimmed(&sketch, 11, (15.0, 0.0));
    let after = applied(sketch, changes);
    assert_eq!(after.construction.len(), 2);
    for piece in &after.construction {
        assert!(after.spline_points(*piece).is_some());
    }
}

fn dimensioned_line(fixed: bool) -> Sketch {
    let id = Uuid::from_u128;
    let mut sketch = sketch_of(
        &[
            (1, (0.0, 0.0)),
            (2, (10.0, 0.0)),
            (3, (20.0, -5.0)),
            (4, (20.0, 5.0)),
        ],
        &[(11, (1, 2)), (12, (3, 4))],
    );
    sketch.constraints = vec![
        (id(21), distance(1, 2, 10.0)),
        (id(22), SketchConstraint::Horizontal { line: id(11) }),
        (
            id(23),
            SketchConstraint::Fix {
                geometry: id(if fixed { 11 } else { 1 }),
            },
        ),
    ];
    sketch
}

#[test]
fn extend_preserves_a_driving_length_and_leaves_the_tip_alone() {
    let id = Uuid::from_u128;
    for fixed in [true, false] {
        let sketch = dimensioned_line(fixed);
        assert_eq!(solve_sketch(&sketch, None).status, SolveStatus::Converged);
        let preview = extension(&sketch, id(11), id(2), Uuid::new_v4).unwrap();
        assert!(preview.target.distance(Point2D::new(20.0, 0.0)) < 1e-7);
        assert_eq!(preview.changes(&sketch), Err(ExtendError::Blocked));
        assert!(extend_changes(&sketch, id(11), id(2), Uuid::new_v4).is_none());
    }
}

#[test]
fn extend_still_works_beside_a_contradiction() {
    let id = Uuid::from_u128;
    let mut sketch = dimensioned_line(true);
    sketch.constraints = vec![
        (id(21), distance(3, 4, 10.0)),
        (id(22), distance(3, 4, 12.0)),
    ];
    assert_ne!(solve_sketch(&sketch, None).status, SolveStatus::Converged);
    let changes = extend_changes(&sketch, id(11), id(2), Uuid::new_v4).unwrap();
    let after = applied(sketch, changes);
    assert!(position(&after, id(2)).distance(Point2D::new(20.0, 0.0)) < 1e-7);
}

#[test]
fn an_arc_and_a_spline_reach_the_next_curve_through_the_solve() {
    use modeling_module::operation::sketch_spline::SplinePoint;

    let id = Uuid::from_u128;
    let mut sketch = sketch_of(
        &[
            (1, (0.0, 0.0)),
            (2, (10.0, 0.0)),
            (3, (0.0, 10.0)),
            (4, (-20.0, 5.0)),
            (5, (0.0, 5.0)),
            (6, (30.0, 0.0)),
            (7, (35.0, 4.0)),
            (8, (40.0, 0.0)),
            (9, (60.0, -40.0)),
            (10, (60.0, 40.0)),
        ],
        &[(22, (4, 5)), (23, (9, 10))],
    );
    sketch.entities.push((
        id(21),
        SketchEntity::Arc {
            center: id(1),
            start: id(2),
            end: id(3),
        },
    ));
    sketch.entities.push((
        id(24),
        SketchEntity::Spline {
            through: [6, 7, 8].map(|n| SplinePoint::new(id(n))).to_vec(),
            closed: false,
        },
    ));
    for (curve, end) in [(21, 3), (24, 8)] {
        let hit = extension(&sketch, id(curve), id(end), Uuid::new_v4).unwrap();
        let target = hit.target;
        let changes = hit.changes(&sketch).expect("nothing holds the end");
        let step = common::dialog::sketch_edit(&sketch, changes, vec![]);
        let ModelingOperation::Sketch(after) = step.operation else {
            panic!("the step stays a sketch");
        };
        let reached = after
            .points
            .iter()
            .any(|(_, p)| p.pos.distance(target) < 1e-7);
        assert!(reached, "{curve} ends at {target:?}");
    }
}

#[test]
fn extend_takes_a_trimmed_end_back_past_the_curve_that_cut_it() {
    use modeling_module::operation::sketch_edit::trim_changes;
    let id = Uuid::from_u128;
    let sketch = sketch_of(
        &[
            (1, (0.0, 0.0)),
            (2, (30.0, 0.0)),
            (3, (10.0, -5.0)),
            (4, (10.0, 5.0)),
            (5, (20.0, -5.0)),
            (6, (20.0, 5.0)),
        ],
        &[(11, (1, 2)), (12, (3, 4)), (13, (5, 6))],
    );
    let edited = |sketch: &Sketch, changes| {
        let step = common::dialog::sketch_edit(sketch, changes, vec![]);
        let ModelingOperation::Sketch(after) = step.operation else {
            panic!("the step stays a sketch");
        };
        after
    };
    let cut = trim_changes(&sketch, id(11), Point2D::new(15.0, 0.0), Uuid::new_v4).unwrap();
    let trimmed = edited(&sketch, cut);
    let Some(SketchEntity::Line { end, .. }) = trimmed.entity(id(11)) else {
        panic!("the first piece is a line");
    };
    assert!(position(&trimmed, end).distance(Point2D::new(10.0, 0.0)) < 1e-7);
    let changes = extend_changes(&trimmed, id(11), end, Uuid::new_v4).expect("it goes on");
    let after = edited(&trimmed, changes);
    for (point, x, y) in [(end, 20.0, 0.0), (id(3), 10.0, -5.0), (id(4), 10.0, 5.0)] {
        assert!(position(&after, point).distance(Point2D::new(x, y)) < 1e-7);
    }
}

#[test]
fn extend_of_a_fixed_line_with_a_driven_length_reaches_the_hit() {
    let id = Uuid::from_u128;
    let mut sketch = dimensioned_line(true);
    sketch.driven.push(id(21));
    let changes = extend_changes(&sketch, id(11), id(2), Uuid::new_v4).unwrap();
    let step = common::dialog::sketch_edit(&sketch, changes, vec![]);
    let ModelingOperation::Sketch(after) = step.operation else {
        panic!("the step stays a sketch");
    };
    assert!(position(&after, id(2)).distance(Point2D::new(20.0, 0.0)) < 1e-7);
    assert_eq!(after.constraints, sketch.constraints);
    assert_eq!(solve_sketch(&after, None).status, SolveStatus::Converged);
}
