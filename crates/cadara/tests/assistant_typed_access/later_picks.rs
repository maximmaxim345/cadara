//! A Fillet or Chamfer a designer changes or repairs after a batch counts on the edges the batch
//! made, however it picks them, also while that change waits in Redo.
use super::{common::Fixture, Error, ModelingModule, ModelingTransaction, UserId, Window};
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::{Input, Number},
    operation::{
        chamfer::{Chamfer, ChamferChange, ChamferTarget},
        fillet::{Fillet, FilletChange, FilletTarget, RadiusSet},
        pattern::{Axis, Pattern, PatternSource, WorldAxis},
        ModelingChange, ModelingOperation,
    },
    persistent_data::{BuiltModel, Create},
    topo::name::TopoRef,
};
use occara::shape::Shape;
use serde_json::{json, Value};
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// The upright edge of the cube that starts at `x`, at its corner nearest to the origin.
fn upright(model: &BuiltModel, x: f64) -> TopoRef {
    let mut edges = model.shape.edges().map(|edge| Shape::from_edge(&edge));
    let edge = edges.find(|edge| {
        let at = edge.as_edge().unwrap().centroid().unwrap();
        (at.x() - x).hypot(at.y()).hypot(at.z() - 0.5) < 1e-6
    });
    let edge = edge.expect("a cube has upright edges");
    model.names.reference(&edge, &model.shape).unwrap()
}

/// A cube twice in a row, step 3, and the edges of the first one rounded and cut. A formula reads the
/// count from `copies` when there is one.
fn rounded(copies: Option<&Parameter>) -> (Fixture, Uuid, project::DataId) {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let row = ModelingOperation::Pattern(Pattern::Linear {
        source: PatternSource::Features(vec![id(2)]),
        direction: Axis::world(WorldAxis::X),
        count: 2,
        spacing: 5.,
        second: None,
    });
    f.step(data, 3, row);
    if let Some(copies) = copies {
        f.part_change(data, ModelingTransaction::SetParameter(copies.clone()));
        f.part_change(
            data,
            ModelingTransaction::SetExpression {
                step_id: id(3),
                input: Input::Number(Number::Count),
                expression: Some(Expression::new(&copies.name, Units::default())),
                settled: None,
            },
        );
    }
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let model = part.persistent.build();
    let [first, second] = [0., 5.].map(|x| vec![upright(&model, x)]);
    let fillet = Fillet::new(0.1, FilletTarget::Edges(first));
    f.step(data, 4, ModelingOperation::Fillet(fillet));
    let chamfer = Chamfer {
        distance: 0.1,
        target: ChamferTarget::Edges(second),
        uneven: None,
    };
    f.step(data, 5, ModelingOperation::Chamfer(chamfer));
    (f, doc.uuid(), data)
}

fn created(n: u128, operation: ModelingOperation) -> ModelingTransaction {
    ModelingTransaction::Create(Create {
        id: id(n),
        name: "Later".into(),
        operation,
        before: None,
        folder: None,
        part_number: None,
        joins_touching: true,
    })
}

/// The write of "Looks right" that puts `picked` in place of the edge `held` of step `n`.
fn repaired(n: u128, held: &TopoRef, picked: &TopoRef) -> ModelingTransaction {
    ModelingTransaction::ReplaceReferences {
        step_id: id(n),
        replacements: vec![(held.clone(), picked.clone())],
    }
}

fn edited(n: u128, change: ModelingChange) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: id(n),
        change,
    }
}

#[test]
fn a_later_pick_of_an_edge_the_batch_made_blocks_revert() {
    let (f, doc, data) = rounded(None);
    let edit = json!({"action":"number","step":id(3),"field":"count","unit":"count","value":3});
    blocks_revert(&f, doc, data, &edit);
}

#[test]
fn a_later_pick_of_an_edge_a_formula_made_blocks_revert() {
    let copies = Parameter::new("copies", "2");
    let (f, doc, data) = rounded(Some(&copies));
    let edit = json!({"action":"edit_parameter","parameter":copies.id,"expression":"3"});
    blocks_revert(&f, doc, data, &edit);
}

/// Picks an edge of the third cube `edit` adds in every way, and checks that `edit` can't be reverted.
fn blocks_revert(f: &Fixture, doc: Uuid, data: project::DataId, edit: &Value) {
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"part_edit","document":doc,"edit":edit}]);
    w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let view = w.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let model = part.persistent.build();
    let edges = vec![upright(&model, 10.)];
    let ModelingOperation::Fillet(fillet) = &part.persistent.steps()[3].operation else {
        panic!("the fourth step is the fillet");
    };
    let FilletTarget::Edges(held) = &fillet.target else {
        panic!("the fillet has its edges picked");
    };
    let chamfer = Chamfer {
        distance: 0.1,
        target: ChamferTarget::Edges(edges.clone()),
        uneven: None,
    };
    let set = RadiusSet {
        id: id(9),
        radius: 0.2,
        edges: edges.clone(),
        end: None,
    };
    let mut results = vec![];
    for (what, later) in [
        (
            "new fillet",
            created(
                6,
                ModelingOperation::Fillet(Fillet::new(0.1, FilletTarget::Edges(edges.clone()))),
            ),
        ),
        (
            "new chamfer",
            created(6, ModelingOperation::Chamfer(chamfer)),
        ),
        (
            "fillet",
            edited(
                4,
                ModelingChange::Fillet(FilletChange::SetTarget(FilletTarget::Edges(edges.clone()))),
            ),
        ),
        ("fillet repair", repaired(4, &held[0], &edges[0])),
        (
            "fillet set",
            edited(4, ModelingChange::Fillet(FilletChange::AddSet(set))),
        ),
        (
            "chamfer",
            edited(
                5,
                ModelingChange::Chamfer(ChamferChange::SetTarget(ChamferTarget::Edges(
                    edges.clone(),
                ))),
            ),
        ),
    ] {
        for pending in [false, true] {
            let mut w = Window::new(w.project.fork_replica(UserId::new()));
            w.manual(&part, later.clone());
            if pending {
                w.project.undo();
            }
            let len = w.project.log_len();
            let reverted = w.undo_batch(key);
            let kept = w.project.log_len() == len;
            results.push((what, pending, reverted, kept));
        }
    }
    let missed: Vec<_> = results
        .iter()
        .filter(|(_, _, reverted, kept)| *reverted != Err(Error::Stale) || !kept)
        .collect();
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn a_later_pick_on_a_step_the_batch_only_renamed_leaves_revert_open() {
    let (f, doc, data) = rounded(None);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let view = w.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let ModelingOperation::Chamfer(chamfer) = &part.persistent.steps()[4].operation else {
        panic!("the last step is the chamfer");
    };
    let ChamferTarget::Edges(edges) = chamfer.target.clone();
    let repair = repaired(5, &edges[0], &edges[0]);
    let pick = edited(
        4,
        ModelingChange::Fillet(FilletChange::SetTarget(FilletTarget::Edges(edges))),
    );
    let edge = vec![upright(&part.persistent.build(), 6.)];
    let fillet = created(
        6,
        ModelingOperation::Fillet(Fillet::new(0.1, FilletTarget::Edges(edge))),
    );
    let away = edited(5, ModelingChange::Chamfer(ChamferChange::SetDistance(0.2)));
    let ops = json!([{"op":"part_edit","document":doc,"edit":{
        "action":"rename","step":id(3),"name":"Row"}}]);
    w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    for (what, later, pending) in [
        ("pick", pick, true),
        ("distance", away, true),
        ("repair", repair, true),
        ("new fillet", fillet.clone(), true),
        ("new fillet", fillet, false),
    ] {
        let mut w = Window::new(w.project.fork_replica(UserId::new()));
        w.manual(&part, later);
        if pending {
            w.project.undo();
        }
        assert!(
            w.undo_batch(key).is_ok(),
            "{what}, waiting in Redo: {pending}"
        );
    }
}
