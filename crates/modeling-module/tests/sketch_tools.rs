use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    compute_regions, Plane, Point2D, ResolvedFrame, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_edit::{extend_changes, trim_changes};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{
    CapSide, CurveFragmentKey, FragmentStart, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use sketch_solver::SolveStatus;
use uuid::Uuid;

fn add_step(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: "x".into(),
        operation,
        part_number: None,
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
        driven: vec![],
        patterns: vec![],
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
    let regions = compute_regions(Uuid::nil(), &sketch, &frame).unwrap();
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
        driven: vec![],
        patterns: vec![],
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
            regions: RegionSelection::All,
            faces: Vec::new(),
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
                SketchEntity::ProjectedEdge {
                    reference: Box::new(TopoRef {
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
            driven: vec![],
            patterns: vec![],
        }),
    );
    add_step(
        &mut pd,
        EXTRUDE_B,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH_B),
            extent: ExtrudeExtent::Blind { depth: -0.5 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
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
        (built.shape.mass() - 1.5).abs() < 1e-6,
        "mass: {}",
        built.shape.mass()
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
        (built.shape.mass() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.mass()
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
        driven: vec![],
        patterns: vec![],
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
    let regions = compute_regions(Uuid::nil(), &sketch, &frame).unwrap();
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
        driven: vec![],
        patterns: vec![],
    };
    let changes = extend_changes(&sketch, Uuid::from_u128(11), Uuid::from_u128(2))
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
    assert_eq!(kept, vec![id(20), id(22), id(23)]);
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
