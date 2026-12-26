use iced::time::{Duration, Instant};
use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::session_data::{ConstraintKind, SketchTool};
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::constrain::{self, Click, Fit};
use modeling_workspace::viewport::inference::ModelSnaps;
use modeling_workspace::viewport::point_drag::PointDrag;
use modeling_workspace::viewport::sketch_mode::{
    delete_changes, pick_at, snap, tool_click, Cursor, SketchPick, ToolState,
};
use module::DataSection;
use uuid::Uuid;

/// Pixels per sketch unit, so snap radii are a tenth of a unit.
const PX_PER_WORLD: f64 = 100.0;

fn at(x: f64, y: f64) -> Cursor {
    Cursor {
        pos: Point2D::new(x, y),
        px_per_world: PX_PER_WORLD,
    }
}

fn point(n: u128, x: f64, y: f64) -> (Uuid, SketchPoint) {
    (
        Uuid::from_u128(n),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    )
}

/// The geometry of a unit cube standing on the XY plane, as projected into a sketch on that plane.
fn cube_snaps() -> ModelSnaps {
    ModelSnaps(cube().build().projectable(SKETCH))
}

/// The empty sketch on the plane of the cube's bottom.
const SKETCH: Uuid = Uuid::from_u128(300);

/// A unit cube standing on the XY plane with an empty sketch on that plane.
fn cube() -> PersistentData {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let square = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| point(i + 1, corners[i as usize].0, corners[i as usize].1))
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(10 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(1 + i),
                        end: Uuid::from_u128(1 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    };
    let base = Uuid::from_u128(100);
    let mut pd = PersistentData::default();
    for (id, operation) in [
        (base, ModelingOperation::Sketch(square)),
        (
            Uuid::from_u128(200),
            ModelingOperation::Extrude(Extrude {
                sketch_id: base,
                extent: ExtrudeExtent::Blind { depth: 1.0 },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
        (
            SKETCH,
            ModelingOperation::Sketch(Sketch {
                plane: SketchPlane::World(Plane::XY),
                ..Sketch::default()
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id,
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

/// The kinds of the projections `changes` store, each before its first use.
fn projected(changes: &[SketchChange]) -> Vec<SubshapeKind> {
    let mut kinds = vec![];
    for (i, change) in changes.iter().enumerate() {
        let SketchChange::AddEntity {
            id,
            entity: SketchEntity::Projected { reference },
        } = change
        else {
            continue;
        };
        let mut sketch = Sketch::default();
        for earlier in &changes[..i] {
            sketch.apply_change(earlier.clone());
        }
        let used_before = sketch.constraints.iter().any(|(_, c)| {
            c.refs()
                .iter()
                .any(|r| *r == *id || *r == projection_point(*id))
        });
        assert!(!used_before, "projection {id} is stored after its use");
        kinds.push(reference.name.kind);
    }
    kinds
}

fn projection_point(id: Uuid) -> Uuid {
    modeling_module::operation::sketch::projected_point_ids(id)[0]
}

/// Draws a line from where `from` snaps to where `to` snaps on `sketch`, returning its changes.
fn draw_line(sketch: &Sketch, model: &ModelSnaps, from: Cursor, to: Cursor) -> Vec<SketchChange> {
    let mut state = ToolState::default();
    state.model = model.clone();
    let _ = tool_click(SketchTool::Line, &mut state, from, sketch);
    state.model = model.clone();
    tool_click(SketchTool::Line, &mut state, to, sketch).changes
}

fn constraints(changes: &[SketchChange]) -> Vec<SketchConstraint> {
    changes
        .iter()
        .filter_map(|c| match c {
            SketchChange::AddConstraint { constraint, .. } => Some(constraint.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_line_from_a_model_corner_projects_only_that_corner() {
    let changes = draw_line(
        &Sketch::default(),
        &cube_snaps(),
        at(1.03, 0.02),
        at(1.6, 0.53),
    );
    assert_eq!(projected(&changes), [SubshapeKind::Vertex]);
    assert!(
        constraints(&changes)
            .iter()
            .any(|c| matches!(c, SketchConstraint::Coincident { .. })),
        "{changes:?}"
    );
}

#[test]
fn a_corner_snapped_on_the_first_click_projects_after_it_leaves_the_nearby_snaps() {
    let mut state = ToolState::default();
    state.model = cube_snaps();
    let _ = tool_click(
        SketchTool::Line,
        &mut state,
        at(1.03, 0.02),
        &Sketch::default(),
    );
    state.model = ModelSnaps::default();
    let changes = tool_click(
        SketchTool::Line,
        &mut state,
        at(3.0, 2.0),
        &Sketch::default(),
    )
    .changes;
    assert_eq!(projected(&changes), [SubshapeKind::Vertex]);
}

#[test]
fn a_line_ending_on_a_model_edge_projects_only_that_edge() {
    let changes = draw_line(
        &Sketch::default(),
        &cube_snaps(),
        at(1.6, 0.9),
        at(1.03, 0.3),
    );
    assert_eq!(projected(&changes), [SubshapeKind::Edge]);
    assert!(
        constraints(&changes)
            .iter()
            .any(|c| matches!(c, SketchConstraint::PointOnEntity { .. })),
        "{changes:?}"
    );
}

#[test]
fn a_line_ending_at_a_model_edge_midpoint_projects_that_edge_with_a_midpoint() {
    let changes = draw_line(
        &Sketch::default(),
        &cube_snaps(),
        at(1.6, 0.9),
        at(1.04, 0.53),
    );
    assert_eq!(projected(&changes), [SubshapeKind::Edge]);
    assert!(
        constraints(&changes)
            .iter()
            .any(|c| matches!(c, SketchConstraint::Midpoint { .. })),
        "{changes:?}"
    );
}

#[test]
fn the_sketch_point_wins_over_the_model_corner_under_it() {
    let sketch = Sketch {
        points: vec![point(1, 1.0, 0.0)],
        ..Sketch::default()
    };
    let changes = draw_line(&sketch, &cube_snaps(), at(1.03, 0.02), at(1.6, 0.53));
    assert!(projected(&changes).is_empty(), "{changes:?}");
    assert!(changes.iter().any(|c| matches!(
        c,
        SketchChange::AddEntity { entity: SketchEntity::Line { start, .. }, .. } if *start == Uuid::from_u128(1)
    )));
}

/// The changes of a drag of the free end at (2, 0.5) of a line from (3, 0.5) along `path`, released after a rest.
fn dragged_end(path: &[(f64, f64)]) -> Vec<SketchChange> {
    let sketch = Sketch {
        points: vec![point(1, 3.0, 0.5), point(2, 2.0, 0.5)],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Line {
                start: Uuid::from_u128(1),
                end: Uuid::from_u128(2),
            },
        )],
        ..Sketch::default()
    };
    let model = cube_snaps();
    let start = Instant::now();
    let mut drag = PointDrag::new(Uuid::from_u128(2));
    let mut last = None;
    let mut time = 0;
    for (x, y) in path {
        time += 16;
        drag.model = model.clone();
        last = drag
            .update(&sketch, at(*x, *y), start + Duration::from_millis(time))
            .or(last);
    }
    let solved = last.expect("the drag solves");
    drag.release_changes(
        &sketch,
        &solved.positions,
        &solved.radii,
        start + Duration::from_millis(time + 300),
    )
}

#[test]
fn a_drag_released_on_a_model_edge_projects_it() {
    let changes = dragged_end(&[(1.5, 0.3), (1.03, 0.4), (1.02, 0.6)]);
    assert_eq!(projected(&changes), [SubshapeKind::Edge]);
    assert!(
        constraints(&changes)
            .iter()
            .any(|c| matches!(c, SketchConstraint::PointOnEntity { .. })),
        "{changes:?}"
    );
}

#[test]
fn a_drag_that_lets_go_of_a_model_edge_projects_nothing() {
    let changes = dragged_end(&[(1.5, 0.3), (1.03, 0.4), (1.02, 0.6), (1.4, 0.7)]);
    assert!(projected(&changes).is_empty(), "{changes:?}");
}

#[test]
fn a_trim_near_a_model_edge_crossing_ignores_the_edge() {
    let sketch = Sketch {
        points: vec![point(1, 0.5, 0.5), point(2, 1.5, 0.5)],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Line {
                start: Uuid::from_u128(1),
                end: Uuid::from_u128(2),
            },
        )],
        ..Sketch::default()
    };
    let mut state = ToolState::default();
    state.model = cube_snaps();
    let changes = tool_click(SketchTool::Trim, &mut state, at(1.05, 0.5), &sketch).changes;
    // A line crossing nothing is deleted whole.
    assert!(
        changes.contains(&SketchChange::DeleteEntity {
            id: Uuid::from_u128(11)
        }),
        "{changes:?}"
    );
    assert!(projected(&changes).is_empty(), "{changes:?}");
}

/// What a click of the armed `kind` at `cursor` picks after `picks` with `model` near, as the viewport resolves it.
fn constraint_pick(
    kind: ConstraintKind,
    sketch: &Sketch,
    model: &ModelSnaps,
    picks: &[SketchPick],
    cursor: Cursor,
) -> Option<SketchPick> {
    let pick = pick_at(
        sketch,
        &snap(sketch, cursor.pos, cursor.px_per_world, false, &NoProject),
        cursor.pos,
        cursor.px_per_world,
    );
    constrain::model_pick(
        kind,
        &model.onto(sketch),
        picks,
        pick,
        model,
        cursor.pos,
        cursor.px_per_world,
        false,
    )
}

#[test]
fn a_dimension_to_a_model_edge_on_an_axis_measures_to_the_edge_and_projects_it() {
    let sketch = Sketch {
        points: vec![point(1, 0.5, 0.4)],
        ..Sketch::default()
    };
    let picks = [SketchPick::Point(Uuid::from_u128(1))];
    let model = cube_snaps();
    let edge = constraint_pick(
        ConstraintKind::Dimension,
        &sketch,
        &model,
        &picks,
        at(0.5, 0.02),
    )
    .expect("the model edge over the X axis is picked");
    let Fit::Complete(dimension) = constrain::evaluate(
        ConstraintKind::Dimension,
        &model.onto(&sketch),
        &[picks[0], edge],
    ) else {
        panic!("a point and a model edge make a dimension");
    };
    assert!(
        matches!(dimension[..], [SketchConstraint::PointLineDistance { value, .. }] if (value - 0.4).abs() < 1e-9),
        "{dimension:?}"
    );
    let changes = model.stored_in(vec![SketchChange::AddConstraint {
        id: Uuid::from_u128(50),
        constraint: dimension[0].clone(),
    }]);
    assert_eq!(projected(&changes), [SubshapeKind::Edge]);
}

#[test]
fn a_sketch_line_wins_over_the_model_edge_under_it() {
    let sketch = Sketch {
        points: vec![point(1, 0.0, 1.0), point(2, 1.0, 1.0)],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Line {
                start: Uuid::from_u128(1),
                end: Uuid::from_u128(2),
            },
        )],
        ..Sketch::default()
    };
    assert_eq!(
        constraint_pick(
            ConstraintKind::Horizontal,
            &sketch,
            &cube_snaps(),
            &[],
            at(0.5, 1.02)
        ),
        Some(SketchPick::Entity(Uuid::from_u128(11)))
    );
}

#[test]
fn a_placing_click_on_a_model_edge_the_dimension_cannot_take_places_it() {
    let sketch = Sketch {
        points: vec![point(1, 0.5, 0.5)],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Circle {
                center: Uuid::from_u128(1),
                radius: 0.2,
            },
        )],
        ..Sketch::default()
    };
    let mut picks = vec![SketchPick::Entity(Uuid::from_u128(11))];
    let pick = constraint_pick(
        ConstraintKind::Dimension,
        &sketch,
        &cube_snaps(),
        &picks,
        at(1.02, 0.5),
    );
    let click = constrain::click(ConstraintKind::Dimension, &sketch, &mut picks, pick);
    assert!(matches!(click, Click::Place(_)), "{click:?}");
}

#[test]
fn a_placing_click_near_a_model_edge_parallel_to_the_dimensioned_line_places_it() {
    let sketch = Sketch {
        points: vec![point(1, 0.2, 0.9), point(2, 0.8, 0.9)],
        entities: vec![(
            Uuid::from_u128(11),
            SketchEntity::Line {
                start: Uuid::from_u128(1),
                end: Uuid::from_u128(2),
            },
        )],
        ..Sketch::default()
    };
    let mut picks = vec![SketchPick::Entity(Uuid::from_u128(11))];
    let pick = constraint_pick(
        ConstraintKind::Dimension,
        &sketch,
        &cube_snaps(),
        &picks,
        at(0.5, 1.04),
    );
    let click = constrain::click(ConstraintKind::Dimension, &sketch, &mut picks, pick);
    assert!(matches!(click, Click::Place(_)), "{click:?}");
}

/// The cube's sketch walked after storing the cube's projections whose points lie at `pieces`, with their ids.
fn walked_projections(pieces: &[&[(f64, f64)]]) -> (Vec<Uuid>, Sketch) {
    let mut pd = cube();
    let projectable = pd.build().projectable(SKETCH);
    let mut ids = vec![];
    for piece in pieces {
        let projection = projectable
            .iter()
            .find(|p| {
                p.points.len() == piece.len()
                    && piece.iter().all(|(x, y)| {
                        p.points
                            .iter()
                            .any(|(_, at)| at.distance(Point2D::new(*x, *y)) < 1e-9)
                    })
            })
            .expect("the cube has this corner or edge");
        ids.push(projection.id);
        pd.apply(ModelingTransaction::Edit {
            step_id: SKETCH,
            change: ModelingChange::Sketch(SketchChange::AddEntity {
                id: projection.id,
                entity: projection.entity.clone(),
            }),
        });
    }
    let walked = pd
        .build()
        .sketches
        .into_iter()
        .find(|(step, _)| *step == SKETCH)
        .expect("the sketch is walked")
        .1;
    (ids, walked)
}

/// The id of the point `sketch` holds at `(x, y)`.
fn point_id_at(sketch: &Sketch, x: f64, y: f64) -> Uuid {
    sketch
        .points
        .iter()
        .find(|(_, p)| p.pos.distance(Point2D::new(x, y)) < 1e-9)
        .expect("a point lies there")
        .0
}

#[test]
fn deleting_a_corner_two_projected_edges_share_deletes_only_the_edge_it_came_with() {
    let (ids, walked) = walked_projections(&[&[(0.0, 0.0), (1.0, 0.0)], &[(1.0, 0.0), (1.0, 1.0)]]);
    let corner = point_id_at(&walked, 1.0, 0.0);
    let deleted: Vec<Uuid> = delete_changes(&walked, &[SketchPick::Point(corner)])
        .into_iter()
        .filter_map(|c| match c {
            SketchChange::DeleteEntity { id } => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(deleted, [ids[0]]);
}

#[test]
fn deleting_a_projected_edge_keeps_the_projected_vertex_at_its_end() {
    let (ids, walked) = walked_projections(&[&[(0.0, 0.0), (1.0, 0.0)], &[(1.0, 0.0)]]);
    let corner = point_id_at(&walked, 1.0, 0.0);
    let changes = delete_changes(&walked, &[SketchPick::Entity(ids[0])]);
    assert!(
        !changes.contains(&SketchChange::DeletePoint { id: corner }),
        "{changes:?}"
    );
}
