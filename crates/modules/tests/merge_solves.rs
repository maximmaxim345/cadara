//! A sketch two writers changed apart is solved again by every build, with either writer
//! holding the higher key, or its step shows why it can't be
//! (`docs/specs/history-semantics.md` section 16).

#[path = "common/peers.rs"]
mod peers;

use flate2::read::ZlibDecoder;
use model_cache::ModelCache;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::inputs::{NoProject, ProjectInputs, WalkedStep};
use modeling_module::number::Input;
use modeling_module::operation::sketch::{
    DimensionPlacement, DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchPoint,
    ORIGIN,
};
use modeling_module::operation::sketch_commit::{followed_changes, solve_edit};
use modeling_module::operation::sketch_polygon::{polygon_part, PolygonPart};
use modeling_module::operation::sketch_solve::{apply_solution, converged_moves, solve_typed};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, WalkCache};
use modeling_module::session_data::Rollback;
use modeling_module::step_error::{SketchError, WalkError};
use modeling_module::ModelingModule;
use module::DataSection;
use peers::{
    both_orders, bracket_of, commit_all, create, depth, hexagon, plain_rectangle, point,
    sketch_edit, sketch_of, sync, take_control, Peer, POLYGON, SKETCH,
};
use project::{BranchId, ModuleRegistry, Project, ProjectView, SolvesParts, ViewChanges};
use sketch_solver::SolveStatus;
use std::cell::RefCell;
use std::io::Read;
use std::sync::Arc;
use uuid::Uuid;

const WIDTH: Uuid = Uuid::from_u128(130);
const HEIGHT: Uuid = Uuid::from_u128(131);

/// The sketch as built, with the errors of its step.
type Built = (Sketch, Vec<WalkError>);

/// A window that stays open on a part while its project changes, with the caches it keeps and
/// the web worker's copy of its view.
#[derive(Default)]
struct Window {
    walks: WalkCache,
    models: Option<ModelCache>,
    replica: Option<(ProjectView, ProjectView)>,
}

fn sketch_in(model: &modeling_module::persistent_data::BuiltModel) -> Built {
    let sketch = model.sketches.iter().find(|(id, _)| *id == SKETCH);
    let errors = model.errors.iter().filter(|error| error.step == SKETCH);
    (
        sketch.unwrap().1.clone(),
        errors.map(|error| error.error.clone()).collect(),
    )
}

fn part_in(view: &ProjectView, peer: &Peer) -> PersistentData {
    let part = view.open_data_by_id::<ModelingModule>(peer.part).unwrap();
    part.persistent.clone()
}

impl Window {
    /// What the window builds of the peer's part, which a cold build, both caches, the worker
    /// and the saved file have to agree on.
    fn build(&mut self, peer: &Peer, reg: &ModuleRegistry) -> Built {
        let view = peer.project.create_view(reg).unwrap();
        let data = part_in(&view, peer);
        let cold = sketch_in(&data.build());

        let warm = data.build_cached(&NoProject, &self.walks.walk());
        assert_eq!(sketch_in(&warm), cold);

        let (sent, replica) = self.replica.take().unzip();
        let changes = view.changes_since(sent.as_ref()).to_bytes();
        let replica = ViewChanges::from_bytes(&changes, reg)
            .unwrap()
            .apply(replica, reg);
        assert_eq!(part_in(&replica, peer), data);

        let bytes = peer.project.to_bytes(reg).unwrap();
        let reopened = Project::from_bytes(&bytes, reg).unwrap();
        let reopened = reopened.create_view(reg).unwrap();
        assert_eq!(sketch_in(&part_in(&reopened, peer).build()), cold);

        let models = self
            .models
            .get_or_insert_with(|| ModelCache::new(modules::kinds()));
        let shown = models.shown(&Arc::new(view), peer.part).unwrap();
        assert_eq!(sketch_in(shown.model()), cold);
        let view = peer.project.create_view(reg).unwrap();
        self.replica = Some((view, replica));
        cold
    }
}

fn merged(peer: &Peer, reg: &ModuleRegistry) -> bool {
    let data = peer.data(reg);
    data.steps().iter().any(|step| step.merged)
}

fn distance(id: Uuid, a: u128, b: u128, value: f64) -> SketchChange {
    SketchChange::AddConstraint {
        id,
        constraint: SketchConstraint::Distance {
            a: point(a),
            b: point(b),
            value,
            axis: DistanceAxis::Aligned,
        },
    }
}

fn length(sketch: &Sketch, a: u128, b: u128) -> f64 {
    let at = |i| sketch.point_position(point(i)).unwrap();
    at(a).distance(at(b))
}

/// Writes `changes` as the app does, from the sketch it shows.
fn draw(peer: &mut Peer, reg: &ModuleRegistry, changes: Vec<SketchChange>) {
    let data = peer.data(reg);
    let stored = sketch_of(&data).unwrap();
    let step = data.steps().iter().find(|step| step.id == SKETCH).unwrap();
    let (walked, _) = sketch_in(&data.build());
    let walked = step.solves_in_walk().then_some((stored, &walked));
    let changes = solve_edit(stored, walked, changes, false).unwrap();
    commit_all(peer, reg, changes.into_iter().map(sketch_edit));
}

fn typed(dimension: Uuid, text: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: SKETCH,
        input: Input::Dimension(dimension),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    }
}

fn set(name: &str, text: &str) -> ModelingTransaction {
    ModelingTransaction::SetParameter(Parameter::new(name, text))
}

fn delete_parameter(name: &str, value: &str) -> ModelingTransaction {
    ModelingTransaction::DeleteParameter {
        name: name.into(),
        value: Some(value.into()),
        settled: None,
    }
}

/// Alex's bracket on a rectangle with its first corner fixed and `made` drawn on it.
fn drawn(reg: &ModuleRegistry, made: Vec<SketchChange>) -> Peer {
    let ModelingOperation::Sketch(mut sketch) = plain_rectangle() else {
        unreachable!("a rectangle is a sketch");
    };
    sketch.points[0].1.fixed = true;
    let mut base = bracket_of(reg, ModelingOperation::Sketch(sketch));
    if !made.is_empty() {
        draw(&mut base, reg, made);
    }
    base
}

/// Storing where the walk shows the sketch leaves nothing for a further solve, bit for bit.
fn assert_rests(peer: &Peer, reg: &ModuleRegistry) {
    let data = peer.data(reg);
    let stored = sketch_of(&data).unwrap();
    let (built, errors) = sketch_in(&data.build());
    assert_eq!(errors, []);
    assert_eq!(built, *stored);
}

#[test]
fn a_polygon_dragged_apart_from_taking_control_of_it_keeps_its_sides_equal() {
    let reg = modules::registry();
    let mut base = drawn(&reg, vec![]);
    commit_all(&mut base, &reg, hexagon().into_iter().map(sketch_edit));
    let first = polygon_part(POLYGON, PolygonPart::Corner(0));
    let mut sizes = Vec::new();
    both_orders(&base, &reg, |mut alex, mut robin| {
        let mut window = Window::default();
        window.build(&alex, &reg);
        let control = take_control(&alex.sketch(&reg));
        commit_all(&mut alex, &reg, control.into_iter().map(sketch_edit));
        let dragged = SketchChange::MovePoint {
            id: first,
            pos: Point2D::new(102.0, 0.0),
        };
        robin.commit(&reg, sketch_edit(dragged));
        sync(&mut [&mut alex, &mut robin], &reg);
        assert_eq!(alex.data(&reg), robin.data(&reg));
        assert!(merged(&alex, &reg));

        let (sketch, errors) = window.build(&alex, &reg);
        assert_eq!(errors, []);
        let corner = |k: u32| {
            let id = polygon_part(POLYGON, PolygonPart::Corner(k % 6));
            sketch.point_position(id).unwrap()
        };
        let side = corner(0).distance(corner(1));
        for k in 0..6 {
            assert!((corner(k).distance(corner(k + 1)) - side).abs() < 1e-9);
            let center = sketch.point_position(ORIGIN).unwrap();
            assert!((corner(k).distance(center) - side).abs() < 1e-9);
        }
        sizes.push(side);
    });
    // The first corner alone moves when the drag applies last, and the solve gives in both ways.
    assert!((sizes[0] - 91.714).abs() < 1e-3, "{sizes:?}");
    assert!((sizes[1] - 102.0).abs() < 1e-9, "{sizes:?}");
}

#[test]
fn a_constraint_from_each_side_holds_after_undo_redo_the_next_edit_and_a_save() {
    let reg = modules::registry();
    let base = drawn(&reg, vec![]);
    both_orders(&base, &reg, |mut alex, mut robin| {
        let mut window = Window::default();
        window.build(&alex, &reg);
        draw(&mut alex, &reg, vec![distance(WIDTH, 0, 1, 50.0)]);
        draw(&mut robin, &reg, vec![distance(HEIGHT, 1, 2, 30.0)]);
        sync(&mut [&mut alex, &mut robin], &reg);
        assert_eq!(alex.data(&reg), robin.data(&reg));

        let holds = |built: &Built| {
            assert_eq!(built.1, []);
            assert!((length(&built.0, 0, 1) - 50.0).abs() < 1e-9);
            assert!((length(&built.0, 1, 2) - 30.0).abs() < 1e-9);
        };
        let both = window.build(&alex, &reg);
        holds(&both);
        assert_eq!(Window::default().build(&robin, &reg), both);

        let stored = alex.sketch(&reg);
        alex.project.undo_in(alex.part);
        assert!(!merged(&alex, &reg));
        let (alone, errors) = window.build(&alex, &reg);
        assert_eq!(errors, []);
        assert!((length(&alone, 1, 2) - 30.0).abs() < 1e-9);
        alex.project.redo_in(alex.part);
        assert_eq!(alex.sketch(&reg), stored);
        assert_eq!(window.build(&alex, &reg), both);

        let far = SketchChange::MovePoint {
            id: point(3),
            pos: Point2D::new(-7.0, 31.0),
        };
        draw(&mut alex, &reg, vec![far]);
        assert!(merged(&alex, &reg), "both edits still apply");
        assert_rests(&alex, &reg);
        let after = window.build(&alex, &reg);
        holds(&after);
        for i in 0..3 {
            let at = |sketch: &Sketch| sketch.point_position(point(i)).unwrap();
            assert!(
                at(&after.0).distance(at(&both.0)) <= 1e-12,
                "stays as shown"
            );
        }
        robin.receive(&alex, &reg);
        assert_eq!(Window::default().build(&robin, &reg), after);
    });
}

#[test]
fn constraints_that_contradict_show_on_the_step_until_one_goes() {
    let reg = modules::registry();
    let base = drawn(&reg, vec![]);
    let mut errors = Vec::new();
    both_orders(&base, &reg, |mut alex, mut robin| {
        let mut window = Window::default();
        window.build(&alex, &reg);
        draw(&mut alex, &reg, vec![distance(WIDTH, 0, 1, 41.0)]);
        draw(&mut robin, &reg, vec![distance(HEIGHT, 0, 1, 50.0)]);
        sync(&mut [&mut alex, &mut robin], &reg);
        assert_eq!(alex.data(&reg), robin.data(&reg));
        let entries = alex.project.log().len();

        let (built, failed) = window.build(&alex, &reg);
        assert_eq!(built, alex.sketch(&reg), "the stored positions stay");
        let model = alex.data(&reg).build();
        assert_eq!(model.bodies.len(), 1, "later steps build on them");
        assert_eq!(alex.project.log().len(), entries);
        errors.push(failed);

        // An edit that leaves both keeps the error.
        alex.commit(&reg, depth(12.0));
        draw(
            &mut alex,
            &reg,
            vec![SketchChange::MovePoint {
                id: point(3),
                pos: Point2D::new(-7.0, 31.0),
            }],
        );
        assert_eq!(window.build(&alex, &reg).1, errors[0]);

        draw(
            &mut alex,
            &reg,
            vec![SketchChange::DeleteConstraint { id: HEIGHT }],
        );
        let (built, failed) = window.build(&alex, &reg);
        assert_eq!(failed, []);
        assert!((length(&built, 0, 1) - 41.0).abs() < 1e-9);
        assert_rests(&alex, &reg);
    });
    let contradicts = WalkError::Sketch(SketchError::MergeContradicts);
    assert_eq!(errors, [[contradicts.clone()], [contradicts.clone()]]);
    assert_eq!(
        contradicts.to_string(),
        "Edits that didn't know of each other left this sketch with constraints that contradict \
         each other. Remove a constraint or change a value."
    );
}

#[test]
fn constraints_a_solve_and_the_search_for_a_contradiction_both_give_up_on_say_so() {
    let reg = modules::registry();
    let mut base = drawn(&reg, vec![]);
    let count = 128;
    let at = |i: u128| Uuid::from_u128(1000 + i);
    let points = (0..count).map(|i| SketchChange::AddPoint {
        id: at(i),
        point: SketchPoint {
            pos: Point2D::new(10.0 * i as f64, 100.0 + (i % 2) as f64),
            fixed: i == 0 || i == count - 1,
        },
    });
    commit_all(&mut base, &reg, points.map(sketch_edit));
    both_orders(&base, &reg, |mut alex, mut robin| {
        let mut window = Window::default();
        window.build(&alex, &reg);
        let far = SketchChange::MovePoint {
            id: at(count / 2),
            pos: Point2D::new(640.0, 3000.0),
        };
        alex.commit(&reg, sketch_edit(far));
        let links = (0..count - 1).map(|i| SketchChange::AddConstraint {
            id: Uuid::from_u128(5000 + i),
            constraint: SketchConstraint::Distance {
                a: at(i),
                b: at(i + 1),
                value: 10.0_f64.hypot(1.0),
                axis: DistanceAxis::Aligned,
            },
        });
        commit_all(&mut robin, &reg, links.map(sketch_edit));
        assert_eq!(sketch_in(&robin.data(&reg).build()).1, []);
        sync(&mut [&mut alex, &mut robin], &reg);

        let (built, errors) = window.build(&alex, &reg);
        assert_eq!(errors, [WalkError::Sketch(SketchError::MergeUnsolved)]);
        assert_eq!(built, alex.sketch(&reg), "the stored positions stay");
    });
}

#[test]
fn an_undone_edit_below_a_stored_solve_counts_like_one_made_apart() {
    let reg = modules::registry();
    let mut alex = drawn(&reg, vec![distance(WIDTH, 0, 1, 40.0)]);
    let mut robin = alex.fork(2);
    let mut window = Window::default();
    let wider = SketchChange::SetConstraintValue {
        id: WIDTH,
        value: 60.0,
    };
    draw(&mut alex, &reg, vec![wider]);
    robin.receive(&alex, &reg);
    draw(&mut robin, &reg, vec![distance(HEIGHT, 1, 2, 30.0)]);
    assert!(!merged(&robin, &reg));
    window.build(&robin, &reg);
    alex.receive(&robin, &reg);
    alex.project.undo_in(alex.part);
    robin.receive(&alex, &reg);
    assert!(merged(&alex, &reg));
    let (built, errors) = window.build(&robin, &reg);
    assert_eq!(errors, []);
    assert!((length(&built, 0, 1) - 40.0).abs() < 1e-9);
    assert!((length(&built, 1, 2) - 30.0).abs() < 1e-9);
    alex.project.redo_in(alex.part);
    assert!(!merged(&alex, &reg));
}

#[test]
fn a_branch_merged_into_one_that_changed_the_sketch_too_solves_it() {
    let reg = modules::registry();
    let mut alex = drawn(&reg, vec![]);
    let mut window = Window::default();
    let tall = BranchId::from_uuid(Uuid::from_u128(0xb7a4));
    alex.project.create_branch(tall, "Tall", &reg).unwrap();
    draw(&mut alex, &reg, vec![distance(HEIGHT, 1, 2, 30.0)]);
    assert!(!merged(&alex, &reg));
    alex.project.resume_branch(BranchId::main());
    draw(&mut alex, &reg, vec![distance(WIDTH, 0, 1, 50.0)]);
    assert!(!merged(&alex, &reg));
    alex.project.merge_branch(tall, BranchId::main());
    assert!(merged(&alex, &reg));
    let (built, errors) = window.build(&alex, &reg);
    assert_eq!(errors, []);
    assert!((length(&built, 0, 1) - 50.0).abs() < 1e-9);
    assert!((length(&built, 1, 2) - 30.0).abs() < 1e-9);

    let view = alex.project.create_view(&reg).unwrap();
    let document = view.documents().next().unwrap();
    let copy = alex
        .project
        .duplicate_document(document.id, "/Copy".try_into().unwrap(), &reg)
        .unwrap();
    let view = alex.project.create_view(&reg).unwrap();
    let copy = view.open_document(copy).unwrap().primary();
    let part = view.open_data_by_id::<ModelingModule>(copy).unwrap();
    assert_eq!(sketch_in(&part.persistent.build()).0, built);

    alex.project.resume_branch(tall);
    assert!(!merged(&alex, &reg));
}

/// The value of `w` arrives without positions for the sketch that reads it, which the walk
/// solves for as long as it reads a parameter, so the mark isn't needed.
#[test]
fn a_parameter_set_apart_from_typing_it_moves_the_sketch_to_its_value() {
    let reg = modules::registry();
    for through_another in [false, true] {
        let mut base = drawn(&reg, vec![distance(WIDTH, 0, 1, 40.0)]);
        if through_another {
            base.commit(&reg, set("v", "w * 3"));
        }
        let (text, first, then) = if through_another {
            ("v", 30.0, 60.0)
        } else {
            ("w", 10.0, 20.0)
        };
        both_orders(&base, &reg, |mut alex, mut robin| {
            let mut window = Window::default();
            alex.commit(&reg, set("w", "20"));
            robin.commit(&reg, typed(WIDTH, text));
            let (alone, _) = window.build(&robin, &reg);
            assert!((length(&alone, 0, 1) - first).abs() < 1e-9);
            sync(&mut [&mut alex, &mut robin], &reg);
            assert!(!merged(&robin, &reg));
            let (built, errors) = window.build(&robin, &reg);
            assert_eq!(errors, []);
            assert!((length(&built, 0, 1) - then).abs() < 1e-9);
        });
    }
}

#[test]
fn a_dimension_that_loses_its_parameter_apart_from_typing_it_moves_to_the_value_put_there() {
    let reg = modules::registry();
    // The deletion solves the sketch for its width, or knows nothing of it.
    for (width, wide) in [("w * 4", 48.0), ("40", 40.0)] {
        let made = vec![distance(WIDTH, 0, 1, 40.0), distance(HEIGHT, 1, 2, 25.0)];
        let mut base = drawn(&reg, made);
        base.commit(&reg, typed(WIDTH, width));
        both_orders(&base, &reg, |mut alex, mut robin| {
            let mut window = Window::default();
            alex.commit(&reg, delete_parameter("w", "12"));
            robin.commit(&reg, typed(HEIGHT, "w * 3"));
            sync(&mut [&mut alex, &mut robin], &reg);
            assert_eq!(alex.data(&reg), robin.data(&reg));
            let (built, errors) = window.build(&alex, &reg);
            assert_eq!(errors, []);
            assert!((length(&built, 0, 1) - wide).abs() < 1e-9);
            assert!((length(&built, 1, 2) - 36.0).abs() < 1e-9);
        });
    }
}

/// Adds another sketch, whose width reads `w`.
fn read_elsewhere(peer: &mut Peer, reg: &ModuleRegistry) {
    let other = Uuid::from_u128(4);
    let ModelingOperation::Sketch(mut sketch) = plain_rectangle() else {
        unreachable!("a rectangle is a sketch");
    };
    sketch.apply_change(distance(WIDTH, 0, 1, 40.0));
    let sketch = ModelingOperation::Sketch(sketch);
    peer.commit(reg, create(other, "Sketch 3", sketch));
    let mut reads = typed(WIDTH, "w * 4");
    if let ModelingTransaction::SetExpression { step_id, .. } = &mut reads {
        *step_id = other;
    }
    peer.commit(reg, reads);
}

#[test]
fn a_dimension_typed_apart_from_a_delete_that_settled_another_sketch_moves_its_own() {
    let reg = modules::registry();
    let mut base = drawn(&reg, vec![distance(HEIGHT, 1, 2, 25.0)]);
    read_elsewhere(&mut base, &reg);
    both_orders(&base, &reg, |mut alex, mut robin| {
        let mut window = Window::default();
        alex.commit(&reg, delete_parameter("w", "12"));
        robin.commit(&reg, typed(HEIGHT, "w * 3"));
        sync(&mut [&mut alex, &mut robin], &reg);
        let (built, errors) = window.build(&alex, &reg);
        assert_eq!(errors, []);
        assert!((length(&built, 1, 2) - 36.0).abs() < 1e-9);
    });
}

#[test]
fn the_value_of_a_deleted_parameter_that_contradicts_the_sketch_shows_on_the_step() {
    let reg = modules::registry();
    let same = Uuid::from_u128(132);
    let made = vec![distance(HEIGHT, 1, 2, 30.0), distance(same, 1, 2, 30.0)];
    let base = drawn(&reg, made);
    both_orders(&base, &reg, |mut alex, mut robin| {
        let mut window = Window::default();
        alex.commit(&reg, set("w", "12"));
        alex.commit(&reg, delete_parameter("w", "12"));
        robin.commit(&reg, typed(HEIGHT, "w * 3"));
        assert_eq!(window.build(&robin, &reg).1, []);
        sync(&mut [&mut alex, &mut robin], &reg);
        let (_, errors) = window.build(&robin, &reg);
        assert_eq!(errors, [WalkError::Sketch(SketchError::MergeContradicts)]);
    });
}

#[test]
fn two_parameters_deleted_apart_leave_the_sketch_at_both_values() {
    let reg = modules::registry();
    let made = vec![distance(WIDTH, 0, 1, 40.0), distance(HEIGHT, 1, 2, 25.0)];
    let mut base = drawn(&reg, made);
    base.commit(&reg, set("v", "w * 3"));
    base.commit(&reg, typed(WIDTH, "w * 5"));
    base.commit(&reg, typed(HEIGHT, "v"));
    both_orders(&base, &reg, |mut alex, mut robin| {
        let mut window = Window::default();
        alex.commit(&reg, delete_parameter("v", "w * 3"));
        robin.commit(&reg, delete_parameter("w", "(11)"));
        sync(&mut [&mut alex, &mut robin], &reg);
        assert_eq!(alex.data(&reg), robin.data(&reg));
        let (built, errors) = window.build(&alex, &reg);
        assert_eq!(errors, []);
        assert!((length(&built, 0, 1) - 55.0).abs() < 1e-9);
        assert!((length(&built, 1, 2) - 33.0).abs() < 1e-9);
        assert!(built
            .constraints
            .iter()
            .all(|(id, _)| [WIDTH, HEIGHT].contains(id)));
    });
}

#[test]
fn a_value_typed_into_a_merged_sketch_solves_from_the_positions_shown() {
    let reg = modules::registry();
    let base = drawn(&reg, vec![distance(WIDTH, 0, 1, 40.0)]);
    both_orders(&base, &reg, |mut alex, mut robin| {
        let mut window = Window::default();
        let wider = SketchChange::SetConstraintValue {
            id: WIDTH,
            value: 60.0,
        };
        draw(&mut alex, &reg, vec![wider]);
        draw(&mut robin, &reg, vec![distance(HEIGHT, 1, 2, 30.0)]);
        sync(&mut [&mut alex, &mut robin], &reg);
        let (mut shown, _) = window.build(&alex, &reg);
        shown.apply_change(SketchChange::SetConstraintValue {
            id: HEIGHT,
            value: 55.0,
        });
        for change in converged_moves(&shown) {
            shown.apply_change(change);
        }
        alex.commit(&reg, typed(HEIGHT, "55"));
        assert_rests(&alex, &reg);
        assert_eq!(window.build(&alex, &reg).1, []);
        let now = alex.sketch(&reg);
        for i in 0..4 {
            let at = |sketch: &Sketch| sketch.point_position(point(i)).unwrap();
            assert!(at(&now).distance(at(&shown)) <= 1e-12);
        }
    });
}

/// A build that is stopped in a step skips it until the step changes, so solving it again has to
/// count as a change.
#[test]
fn a_mark_makes_the_walk_name_the_step_anew() {
    #[derive(Default)]
    struct Walked(RefCell<Vec<WalkedStep>>);
    impl ProjectInputs for Walked {
        fn walking(&self, step: WalkedStep) {
            self.0.borrow_mut().push(step);
        }
    }
    let reg = modules::registry();
    let walked = |data: &PersistentData| {
        let walked = Walked::default();
        let _ = data.build_with(&walked);
        walked.0.into_inner()
    };
    let mut data = drawn(&reg, vec![]).data(&reg);
    let before = walked(&data);
    ModelingModule::solve_again(&mut data, &serde_json::json!({ "step": SKETCH }));
    let after = walked(&data);
    assert_eq!(before.len(), after.len());
    assert!(before
        .iter()
        .zip(&after)
        .all(|(a, b)| a.step == b.step && a != b));
}

#[test]
fn edits_made_in_turn_and_edits_no_solve_reads_leave_no_mark() {
    let reg = modules::registry();
    let mut alex = drawn(&reg, vec![distance(WIDTH, 0, 1, 40.0)]);
    draw(&mut alex, &reg, vec![distance(HEIGHT, 1, 2, 30.0)]);
    alex.project.undo_in(alex.part);
    draw(&mut alex, &reg, vec![distance(HEIGHT, 1, 2, 31.0)]);
    alex.commit(&reg, set("w", "7"));
    alex.commit(&reg, typed(WIDTH, "w * 5"));
    alex.commit(&reg, delete_parameter("w", "7"));
    let mut robin = alex.fork(2);
    assert!(!merged(&alex, &reg));
    for _ in 0..3 {
        alex.commit(&reg, depth(11.0));
        let to = SketchChange::MovePoint {
            id: point(3),
            pos: Point2D::new(-2.0, 28.0),
        };
        draw(&mut robin, &reg, vec![to]);
        let sits = SketchChange::PlaceDimension {
            id: WIDTH,
            at: DimensionPlacement {
                along: None,
                across: 9.0,
            },
        };
        alex.commit(&reg, sketch_edit(sits));
        sync(&mut [&mut alex, &mut robin], &reg);
        assert!(!merged(&alex, &reg));
    }
}

#[test]
fn neither_the_log_nor_a_project_file_holds_the_mark() {
    let reg = modules::registry();
    let base = drawn(&reg, vec![]);
    both_orders(&base, &reg, |mut alex, mut robin| {
        draw(&mut alex, &reg, vec![distance(WIDTH, 0, 1, 50.0)]);
        draw(&mut robin, &reg, vec![distance(HEIGHT, 1, 2, 30.0)]);
        sync(&mut [&mut alex, &mut robin], &reg);
        draw(
            &mut alex,
            &reg,
            vec![distance(Uuid::from_u128(132), 2, 3, 45.0)],
        );
        assert!(merged(&alex, &reg));
        let step = alex.data(&reg).steps()[0].clone();
        assert!(serde_json::to_string(&step)
            .unwrap()
            .contains("\"merged\":true"));
        let log = serde_json::to_string(alex.project.log()).unwrap();
        assert!(!log.contains("merged\":"));
        let file = alex.project.to_bytes(&reg).unwrap();
        let mut text = String::new();
        // After the magic bytes and the version of the file.
        ZlibDecoder::new(&file[8..])
            .read_to_string(&mut text)
            .unwrap();
        assert!(text.contains("MovePoint") && !text.contains("merged\":"));

        let unmarked = serde_json::to_string(&base.data(&reg).steps()[0]).unwrap();
        assert!(!unmarked.contains("merged"));
        assert!(serde_json::from_str::<modeling_module::persistent_data::Step>(&unmarked).is_ok());
    });
}

struct Rng(u64);

impl Rng {
    const fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    #[allow(clippy::cast_precision_loss, reason = "a small number")]
    const fn size(&mut self, from: u64, to: u64) -> f64 {
        (from + self.below(to - from)) as f64
    }
}

/// The sketch as a build of nothing after it shows it, with its errors.
fn sketch_alone(data: &PersistentData) -> Built {
    sketch_in(&data.build_until(Rollback::After(SKETCH)))
}

/// Whether the sketch stands where its own solve leaves it, bit for bit.
fn rests(sketch: &Sketch) -> bool {
    let solved = solve_typed(sketch);
    let mut after = sketch.clone();
    apply_solution(&mut after, &solved);
    solved.status == SolveStatus::Converged && after == *sketch
}

/// Commits `args` unless they leave the sketch as numbers that don't solve, which the app shows
/// before anyone accepts them.
fn commit_solving(peer: &mut Peer, reg: &ModuleRegistry, all: Vec<ModelingTransaction>) {
    let mut after = peer.data(reg);
    for args in after.settled(all.clone()) {
        after.apply(args);
    }
    let step = after.steps().iter().find(|step| step.id == SKETCH).unwrap();
    if step.solves_in_walk() || rests(sketch_of(&after).unwrap()) {
        commit_all(peer, reg, all);
    }
}

/// One edit of the sketch or of a parameter as the app writes it, or an Undo or a Redo.
fn edit(peer: &mut Peer, reg: &ModuleRegistry, rng: &mut Rng, made: &mut u128) {
    let data = peer.data(reg);
    let stored = sketch_of(&data).unwrap();
    let dimension = [WIDTH, HEIGHT][rng.below(2) as usize];
    let has = |id: Uuid| stored.constraints.iter().any(|(i, _)| *i == id);
    let parameter = ["w", "v"][rng.below(2) as usize];
    let known = data.parameters().iter().any(|p| p.name == parameter);
    let change = match rng.below(12) {
        0 | 1 if has(dimension) => SketchChange::SetConstraintValue {
            id: dimension,
            value: rng.size(20, 60),
        },
        2 | 3 => SketchChange::MovePoint {
            id: point(1 + u128::from(rng.below(3))),
            pos: Point2D::new(rng.size(1, 70), rng.size(1, 50)),
        },
        4 => {
            *made += 1;
            let a = u128::from(rng.below(4));
            let b = (a + 1 + u128::from(rng.below(3))) % 4;
            distance(Uuid::from_u128(1000 + *made), a, b, rng.size(20, 60))
        }
        5 if !stored.constraints.is_empty() => {
            let at = rng.below(stored.constraints.len() as u64) as usize;
            SketchChange::DeleteConstraint {
                id: stored.constraints[at].0,
            }
        }
        6 if has(dimension) => {
            let text = ["w * 4", "v", "v + w", "33"][rng.below(4) as usize];
            return commit_solving(peer, reg, vec![typed(dimension, text)]);
        }
        7 => {
            let text = match parameter {
                "v" if data.parameters().iter().any(|p| p.name == "w") => "w * 3".into(),
                _ => format!("{}", rng.size(8, 14)),
            };
            peer.commit(reg, set(parameter, &text));
            return;
        }
        8 if known => {
            let text = data.parameters().iter().find(|p| p.name == parameter);
            let text = format!("({})", text.unwrap().expression.text);
            return commit_solving(peer, reg, vec![delete_parameter(parameter, &text)]);
        }
        9 => return peer.project.undo_in(peer.part),
        10 => return peer.project.redo_in(peer.part),
        _ => {
            peer.commit(reg, depth(rng.size(5, 20)));
            return;
        }
    };
    let step = data.steps().iter().find(|step| step.id == SKETCH).unwrap();
    let (walked, _) = sketch_alone(&data);
    let walked = step.solves_in_walk().then_some((stored, &walked));
    let Ok(changes) = solve_edit(stored, walked, vec![change], false) else {
        return;
    };
    commit_solving(peer, reg, changes.into_iter().map(sketch_edit).collect());
}

/// What a peer shows is solved: a sketch the walk builds as stored rests there, and one it
/// solves rests where the walk shows it.
fn assert_solved(peer: &Peer, reg: &ModuleRegistry, context: &str) -> bool {
    let data = peer.data(reg);
    let stored = sketch_of(&data).unwrap();
    let step = data.steps().iter().find(|step| step.id == SKETCH).unwrap();
    if !step.solves_in_walk() {
        assert!(rests(stored), "{context}: unmarked and unsolved");
        return false;
    }
    let (built, errors) = sketch_alone(&data);
    if errors.is_empty() && !built.constraints.is_empty() {
        let mut moved = stored.clone();
        for change in followed_changes(stored, &built) {
            moved.apply_change(change);
        }
        assert!(rests(&moved), "{context}: moves once stored");
    }
    step.merged
}

fn edit_apart(seed: u64, count: u128) -> bool {
    let reg = modules::registry();
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let made = vec![distance(WIDTH, 0, 1, 40.0), distance(HEIGHT, 1, 2, 25.0)];
    let mut first = drawn(&reg, made);
    read_elsewhere(&mut first, &reg);
    let mut peers: Vec<Peer> = (1..=count).map(|n| first.fork(n)).collect();
    let mut made = 0;
    for step in 0..24 {
        let i = rng.below(count as u64) as usize;
        if rng.below(4) == 0 {
            let from = peers[rng.below(count as u64) as usize].snapshot();
            peers[i].receive(&from, &reg);
        } else {
            edit(&mut peers[i], &reg, &mut rng, &mut made);
        }
        let context = format!("seed {seed} of {count} after {step}");
        assert!(!assert_solved(&peers[i], &reg, &context) || count > 1);
    }
    let mut all: Vec<&mut Peer> = peers.iter_mut().collect();
    sync(&mut all, &reg);
    for peer in &peers {
        assert_eq!(peer.data(&reg), peers[0].data(&reg), "seed {seed}");
    }
    assert_solved(&peers[0], &reg, &format!("seed {seed} of {count}"))
}

#[test]
fn a_sketch_edited_apart_at_random_is_solved_or_marked() {
    let marked = (0..60).filter(|seed| edit_apart(*seed, 2 + u128::from(seed % 2)));
    assert!(marked.count() > 20);
}

#[test]
fn a_sketch_of_one_writer_is_never_marked() {
    for seed in 0..30 {
        assert!(!edit_apart(seed, 1));
    }
}
