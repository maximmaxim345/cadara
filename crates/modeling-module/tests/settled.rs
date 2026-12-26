//! Changes that solve a sketch store what the solve settled on, and replay applies that
//! without solving (`docs/specs/saved-format.md` section 13).

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    ModelingTransaction, PersistentData, Settled, SettledPoint, SettledRadius, SettledStep,
};
use modeling_module::session_data::{Draft, DraftOrigin, SessionChange, SessionData};
use modeling_module::step_error::{SketchError, WalkError};
use modeling_module::tool::StepTool;
use modeling_module::ModelingModule;
use module::tool::Write;
use module::DataSection;
use uuid::Uuid;

mod common;
use common::{add, cube};

const SKETCH: u128 = 1;
const SECOND: u128 = 12;
const THIRD: u128 = 22;
const FREE: u128 = 2;
const CIRCLE: u128 = 20;
const LENGTH: u128 = 100;
const RADIUS: u128 = 101;
const AGAIN: u128 = 102;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// A fixed point, a free point 10 away from it and a circle of radius 1 around the fixed one.
fn sketch() -> Sketch {
    let point = |n, x, fixed| {
        (
            id(n),
            SketchPoint {
                pos: Point2D::new(x, 0.0),
                fixed,
            },
        )
    };
    Sketch {
        points: vec![point(1, 0.0, true), point(FREE, 10.0, false)],
        entities: vec![(
            id(CIRCLE),
            SketchEntity::Circle {
                center: id(1),
                radius: 1.0,
            },
        )],
        constraints: vec![
            (
                id(LENGTH),
                SketchConstraint::Distance {
                    a: id(1),
                    b: id(FREE),
                    value: 10.0,
                    axis: DistanceAxis::Aligned,
                },
            ),
            (
                id(RADIUS),
                SketchConstraint::Radius {
                    entity: id(CIRCLE),
                    value: 1.0,
                },
            ),
        ],
        ..Sketch::default()
    }
}

fn part() -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch()));
    pd
}

fn typed(step: u128, dimension: u128, text: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: id(step),
        input: Input::Dimension(id(dimension)),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    }
}

fn with_settled(tx: &ModelingTransaction, settled: Settled) -> ModelingTransaction {
    let ModelingTransaction::SetExpression {
        step_id,
        input,
        expression,
        ..
    } = tx.clone()
    else {
        panic!("only expressions take a settled solve here");
    };
    ModelingTransaction::SetExpression {
        step_id,
        input,
        expression,
        settled: Some(settled),
    }
}

fn settled_of(tx: &ModelingTransaction) -> Option<Settled> {
    match tx {
        ModelingTransaction::SetExpression { settled, .. } => settled.clone(),
        _ => panic!("not an expression"),
    }
}

fn sketch_of(pd: &PersistentData, step: u128) -> Sketch {
    let step = pd.steps().iter().find(|s| s.id == id(step)).unwrap();
    let ModelingOperation::Sketch(sketch) = &step.operation else {
        panic!("the step is a sketch");
    };
    sketch.clone()
}

fn position(sketch: &Sketch, point: u128) -> Point2D {
    sketch
        .points
        .iter()
        .find(|(i, _)| *i == id(point))
        .unwrap()
        .1
        .pos
}

fn radius(sketch: &Sketch) -> f64 {
    match sketch.entities[0].1 {
        SketchEntity::Circle { radius, .. } => radius,
        _ => unreachable!("the sketch holds one circle"),
    }
}

fn applied(mut pd: PersistentData, txs: Vec<ModelingTransaction>) -> PersistentData {
    for tx in txs {
        pd.apply(tx);
    }
    pd
}

#[test]
fn a_new_expression_stores_what_its_solve_settled_on() {
    let pd = part();
    let txs = pd.settled(vec![
        typed(SKETCH, LENGTH, "30"),
        typed(SKETCH, RADIUS, "4"),
    ]);
    let length = settled_of(&txs[0]).expect("the length solved the sketch");
    assert_eq!(length.points.len(), 1);
    let SettledPoint(moved, x, y) = length.points[0];
    assert_eq!(moved, id(FREE));
    assert!((x - 30.0).abs() < 1e-9 && y.abs() < 1e-9, "{x} {y}");
    assert!(length.radii.is_empty());
    let radius = settled_of(&txs[1]).expect("the radius solved the sketch");
    assert_eq!(radius.radii.len(), 1);
    assert!(
        (radius.radii[0].1 - 2.0).abs() < 1e-9,
        "the dimension shows the diameter: {radius:?}"
    );

    let solved = applied(
        part(),
        vec![typed(SKETCH, LENGTH, "30"), typed(SKETCH, RADIUS, "4")],
    );
    assert_eq!(
        applied(part(), txs).steps(),
        solved.steps(),
        "the stored solve replays to the same bits as solving"
    );
}

#[test]
fn replay_moves_to_the_stored_positions_without_solving() {
    let stored = Settled {
        points: vec![SettledPoint(id(FREE), 12.5, 7.25)],
        radii: vec![SettledRadius(id(CIRCLE), 2.75)],
    };
    let pd = applied(
        part(),
        vec![with_settled(&typed(SKETCH, LENGTH, "30"), stored)],
    );
    let sketch = sketch_of(&pd, SKETCH);
    assert_eq!(position(&sketch, FREE), Point2D::new(12.5, 7.25));
    assert_eq!(radius(&sketch).to_bits(), 2.75f64.to_bits());
    assert!(pd.steps()[0].expressions.is_empty());
}

#[test]
fn an_empty_stored_solve_moves_nothing_and_a_missing_one_solves() {
    let pd = applied(
        part(),
        vec![with_settled(
            &typed(SKETCH, LENGTH, "30"),
            Settled::default(),
        )],
    );
    assert_eq!(
        position(&sketch_of(&pd, SKETCH), FREE),
        Point2D::new(10.0, 0.0)
    );

    let pd = applied(part(), vec![typed(SKETCH, LENGTH, "30")]);
    assert!((position(&sketch_of(&pd, SKETCH), FREE).x - 30.0).abs() < 1e-9);
}

#[test]
fn a_stored_point_the_sketch_no_longer_holds_is_skipped() {
    let stored = Settled {
        points: vec![
            SettledPoint(id(999), 1.0, 1.0),
            SettledPoint(id(FREE), 20.0, 0.0),
        ],
        radii: vec![SettledRadius(id(998), 3.0)],
    };
    let pd = applied(
        part(),
        vec![with_settled(&typed(SKETCH, LENGTH, "30"), stored)],
    );
    let sketch = sketch_of(&pd, SKETCH);
    assert_eq!(position(&sketch, FREE), Point2D::new(20.0, 0.0));
    assert_eq!(sketch.points.len(), 2);
    assert_eq!(radius(&sketch).to_bits(), 1f64.to_bits());
}

#[test]
fn changes_that_solve_nothing_store_nothing() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 10);
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("w", "3")));
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch()));
    let depth = ModelingTransaction::SetExpression {
        step_id: id(11),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new("2", Units::default())),
        settled: None,
    };
    let plain_none = ModelingTransaction::SetExpression {
        step_id: id(SKETCH),
        input: Input::Dimension(id(LENGTH)),
        expression: None,
        settled: None,
    };
    let txs = pd.settled(vec![
        depth.clone(),
        typed(SKETCH, LENGTH, "w * 2"),
        plain_none.clone(),
    ]);
    assert_eq!(txs[0], depth, "an extrude solves no sketch");
    assert_eq!(
        txs[1],
        typed(SKETCH, LENGTH, "w * 2"),
        "a live expression stays"
    );
    assert_eq!(txs[2], plain_none);
    let delete = ModelingTransaction::DeleteParameter {
        name: "w".into(),
        value: None,
        settled: None,
    };
    assert_eq!(pd.settled(vec![delete.clone()]), vec![delete]);
}

#[test]
fn a_deleted_parameter_stores_each_sketch_it_solved() {
    let mut pd = PersistentData::default();
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("w", "30")));
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch()));
    add(&mut pd, SECOND, ModelingOperation::Sketch(sketch()));
    add(&mut pd, THIRD, ModelingOperation::Sketch(sketch()));
    pd.apply(typed(SKETCH, LENGTH, "w"));
    pd.apply(typed(SECOND, LENGTH, "w"));
    pd.apply(typed(THIRD, LENGTH, "w / 3"));
    let before = pd.clone();
    let delete = ModelingTransaction::DeleteParameter {
        name: "w".into(),
        value: Some("(30)".into()),
        settled: None,
    };
    let txs = pd.settled(vec![delete.clone()]);
    let ModelingTransaction::DeleteParameter {
        settled: Some(settled),
        ..
    } = &txs[0]
    else {
        panic!("the delete solved the sketches reading the parameter");
    };
    let steps: Vec<Uuid> = settled.iter().map(|s| s.step).collect();
    assert_eq!(steps, [id(SKETCH), id(SECOND), id(THIRD)], "{settled:?}");
    assert!(settled.iter().all(|s| s.radii.is_empty()));
    assert!((settled[1].points[0].1 - 30.0).abs() < 1e-9, "{settled:?}");
    assert!(
        settled[2].points.is_empty(),
        "the third sketch solved without moving and is listed empty: {settled:?}"
    );
    assert_eq!(
        applied(before.clone(), txs.clone()).steps(),
        applied(before.clone(), vec![delete]).steps(),
        "the stored solves replay to the same bits as solving"
    );

    let only_first = ModelingTransaction::DeleteParameter {
        name: "w".into(),
        value: Some("(30)".into()),
        settled: Some(vec![SettledStep {
            step: id(SKETCH),
            points: vec![SettledPoint(id(FREE), 5.5, 0.0)],
            radii: vec![],
            unsolved: false,
        }]),
    };
    let pd = applied(before, vec![only_first]);
    assert_eq!(
        position(&sketch_of(&pd, SKETCH), FREE),
        Point2D::new(5.5, 0.0)
    );
    assert_eq!(
        position(&sketch_of(&pd, SECOND), FREE),
        Point2D::new(10.0, 0.0),
        "a sketch the list leaves out moves nothing"
    );
}

#[test]
fn settled_solves_are_written_as_the_spec_shows_and_old_entries_read_unchanged() {
    let tx = with_settled(
        &typed(SKETCH, LENGTH, "30"),
        Settled {
            points: vec![SettledPoint(
                id(FREE),
                -74.762_580_872_364_81,
                47.206_699_371_336_85,
            )],
            radii: vec![SettledRadius(id(CIRCLE), 6.0)],
        },
    );
    let json = serde_json::to_string(&tx).unwrap();
    assert!(
        json.ends_with(&format!(
            r#""settled":{{"points":[["{}",-74.76258087236481,47.20669937133685]],"radii":[["{}",6.0]]}}}}}}"#,
            id(FREE),
            id(CIRCLE)
        )),
        "{json}"
    );
    assert_eq!(
        serde_json::from_str::<ModelingTransaction>(&json).unwrap(),
        tx
    );

    let empty = with_settled(&typed(SKETCH, LENGTH, "30"), Settled::default());
    assert!(serde_json::to_string(&empty)
        .unwrap()
        .ends_with(r#""settled":{}}}"#));

    let old = typed(SKETCH, LENGTH, "30");
    let json = serde_json::to_string(&old).unwrap();
    assert!(!json.contains("settled"), "an old entry keeps its bytes");
    assert_eq!(
        serde_json::from_str::<ModelingTransaction>(&json).unwrap(),
        old
    );

    let delete = r#"{"DeleteParameter":{"name":"w","value":"(30)"}}"#;
    let read: ModelingTransaction = serde_json::from_str(delete).unwrap();
    assert_eq!(
        read,
        ModelingTransaction::DeleteParameter {
            name: "w".into(),
            value: Some("(30)".into()),
            settled: None,
        }
    );
    assert_eq!(serde_json::to_string(&read).unwrap(), delete);
}

#[test]
fn accepting_a_draft_stores_the_solves_of_its_edits_against_the_committed_step() {
    let pd = part();
    let committed = pd.steps()[0].clone();
    let mut session = SessionData::default();
    session.apply(SessionChange::OpenDraft(Draft {
        item: committed,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    session.apply(SessionChange::CheckpointDraft);
    session.apply(SessionChange::EditDraft(typed(SKETCH, LENGTH, "30")));
    session.apply(SessionChange::CheckpointDraft);
    session.apply(SessionChange::EditDraft(typed(SKETCH, RADIUS, "4")));
    let draft = session.draft.clone().unwrap();
    let DraftOrigin::Edit { edits } = &draft.origin else {
        panic!("an edit draft");
    };
    assert!(
        edits.iter().all(|e| settled_of(e).is_none()),
        "draft edits keep their form until Accept"
    );

    let writes: Vec<ModelingTransaction> = StepTool::new(&pd, &session)
        .accept()
        .into_iter()
        .filter_map(|write| match write {
            Write::Persistent(tx) => Some(tx),
            Write::Session(_) => None,
        })
        .collect();
    assert_eq!(writes.len(), 2);
    let first = settled_of(&writes[0]).expect("the first edit solved");
    assert!((first.points[0].1 - 30.0).abs() < 1e-9);
    let second = settled_of(&writes[1]).expect("the second edit solved");
    assert!((second.radii[0].1 - 2.0).abs() < 1e-9);
    let accepted = applied(pd, writes);
    assert_eq!(
        accepted.steps()[0],
        draft.item,
        "the part gets what the draft showed"
    );
}

/// A project of one part holding the sketch, then `txs` as one change, with the registry it replays with.
fn project_of(
    txs: Vec<ModelingTransaction>,
) -> (project::Project, project::ModuleRegistry, project::DataId) {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    commit(
        &mut project,
        &reg,
        data,
        vec![ModelingTransaction::Create(
            modeling_module::persistent_data::Create {
                id: id(SKETCH),
                before: None,
                name: "Sketch 1".into(),
                operation: ModelingOperation::Sketch(sketch()),
                part_number: None,
                joins_touching: true,
                folder: None,
            },
        )],
    );
    commit(&mut project, &reg, data, txs);
    (project, reg, data)
}

/// Applies `txs` to `data` as one change, storing their solves as the app does.
fn commit(
    project: &mut project::Project,
    reg: &project::ModuleRegistry,
    data: project::DataId,
    txs: Vec<ModelingTransaction>,
) {
    let view = project.create_view(reg).unwrap();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut cb = project::ChangeBuilder::from(&part);
    for tx in part.persistent.settled(txs) {
        part.apply_persistent(tx, &mut cb);
    }
    project.apply_changes(cb, reg).unwrap();
}

fn part_in(
    project: &project::Project,
    reg: &project::ModuleRegistry,
    data: project::DataId,
) -> PersistentData {
    let view = project.create_view(reg).unwrap();
    view.open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent
        .clone()
}

#[test]
fn undo_redo_and_a_saved_copy_keep_the_stored_solve() {
    // A stored solve no solver gives shows that replay takes it each time.
    let stored = Settled {
        points: vec![SettledPoint(id(FREE), 12.5, 7.25)],
        radii: vec![],
    };
    for tx in [
        typed(SKETCH, LENGTH, "30"),
        with_settled(&typed(SKETCH, LENGTH, "30"), stored),
    ] {
        let (mut project, reg, data) = project_of(vec![tx.clone()]);
        let done = part_in(&project, &reg, data);
        let moved = position(&sketch_of(&done, SKETCH), FREE);
        if settled_of(&tx).is_some() {
            assert_eq!(moved, Point2D::new(12.5, 7.25));
        } else {
            assert!((moved.x - 30.0).abs() < 1e-9, "{moved:?}");
        }

        project.undo();
        assert_eq!(
            position(&sketch_of(&part_in(&project, &reg, data), SKETCH), FREE),
            Point2D::new(10.0, 0.0)
        );
        project.redo();
        assert_eq!(part_in(&project, &reg, data), done);

        let bytes = project.to_bytes(&reg).unwrap();
        let reopened = project::Project::from_bytes(&bytes, &reg).unwrap();
        assert_eq!(part_in(&reopened, &reg, data), done);
    }
}

#[test]
fn undoing_an_earlier_change_of_another_session_keeps_the_stored_solve() {
    // Today's behavior until plan step 27 (`docs/specs/saved-format.md` section 13, open
    // points): replay applies a stored solve as it is, also when a change below it is gone.
    let (mut a, reg, data) = project_of(vec![typed(SKETCH, RADIUS, "3")]);
    let mut b = a.fork_replica(project::UserId::new());
    let ModelingTransaction::SetExpression {
        settled: Some(stored),
        ..
    } = part_in(&b, &reg, data)
        .settled(vec![typed(SKETCH, LENGTH, "30")])
        .remove(0)
    else {
        panic!("typing a dimension stores its solve");
    };
    commit(&mut b, &reg, data, vec![typed(SKETCH, LENGTH, "30")]);
    let solved = position(&sketch_of(&part_in(&b, &reg, data), SKETCH), FREE);
    assert_eq!(
        stored.points,
        vec![SettledPoint(id(FREE), solved.x, solved.y)],
        "the solve was recorded against the radius of the other session"
    );

    a.undo();
    a.merge_remote(&b, &reg).unwrap();
    let done = part_in(&a, &reg, data);
    let sketch = sketch_of(&done, SKETCH);
    assert_eq!(radius(&sketch), 1.0, "the earlier change is undone");
    let held = position(&sketch, FREE);
    assert_eq!(
        (held.x.to_bits(), held.y.to_bits()),
        (solved.x.to_bits(), solved.y.to_bits()),
        "the stored position replays as it is"
    );

    let bytes = a.to_bytes(&reg).unwrap();
    let reopened = project::Project::from_bytes(&bytes, &reg).unwrap();
    assert_eq!(part_in(&reopened, &reg, data), done);
    let again = project::Project::from_bytes(&reopened.to_bytes(&reg).unwrap(), &reg).unwrap();
    assert_eq!(part_in(&again, &reg, data), done);
}

/// A sketch whose free point is held 10 away by one distance and `w` away by another.
fn held_twice() -> PersistentData {
    let mut held = sketch();
    held.constraints.push((
        id(AGAIN),
        SketchConstraint::Distance {
            a: id(1),
            b: id(FREE),
            value: 10.0,
            axis: DistanceAxis::Aligned,
        },
    ));
    let mut pd = PersistentData::default();
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("w", "30")));
    add(&mut pd, SKETCH, ModelingOperation::Sketch(held));
    add(&mut pd, SECOND, ModelingOperation::Sketch(sketch()));
    pd.apply(typed(SKETCH, AGAIN, "w"));
    pd.apply(typed(SECOND, LENGTH, "w"));
    pd
}

fn errors(pd: &PersistentData) -> Vec<(Uuid, WalkError)> {
    let built = pd.build();
    built
        .errors
        .iter()
        .map(|e| (e.step, e.error.clone()))
        .collect()
}

fn expressions(pd: &PersistentData, step: u128) -> Vec<&str> {
    let step = pd.steps().iter().find(|s| s.id == id(step)).unwrap();
    step.live_expressions()
        .map(|(_, e)| e.text.as_str())
        .collect()
}

#[test]
fn a_sketch_the_deleted_value_does_not_solve_keeps_it_as_expression() {
    let pd = held_twice();
    let before = errors(&pd);
    assert_eq!(before, [(id(SKETCH), SketchError::Unsolved.into())]);
    let delete = ModelingTransaction::DeleteParameter {
        name: "w".into(),
        value: Some("(30)".into()),
        settled: None,
    };

    let txs = pd.settled(vec![delete.clone()]);
    let stored = serde_json::to_value(&txs[0]).unwrap();
    assert_eq!(
        stored["DeleteParameter"]["settled"][0],
        serde_json::json!({ "step": id(SKETCH), "unsolved": true })
    );
    assert_eq!(
        stored["DeleteParameter"]["settled"][1].get("unsolved"),
        None,
        "a sketch that solves is stored as before"
    );

    let after = applied(pd.clone(), txs);
    assert_eq!(expressions(&after, SKETCH), ["(30)"]);
    assert!(expressions(&after, SECOND).is_empty());
    assert_eq!(errors(&after), before, "the sketch still says it");

    let sound = applied(
        after.clone(),
        after.settled(vec![typed(SKETCH, LENGTH, "30")]),
    );
    assert!(expressions(&sound, SKETCH).is_empty());
    assert!(errors(&sound).is_empty());

    let old = applied(pd, vec![delete]);
    assert!(
        expressions(&old, SKETCH).is_empty(),
        "an entry that does not list the sketch as unsolved replays as before"
    );
}
