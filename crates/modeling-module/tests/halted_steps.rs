use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::inputs::{Halt, ProjectInputs, WalkedStep};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::ModelingChange;
use modeling_module::persistent_data::{
    BuiltModel, ModelingTransaction, PersistentData, Rename, WalkCache,
};
use modeling_module::step_error::WalkError;
use module::DataSection;
use std::cell::RefCell;
use uuid::Uuid;

mod common;
use common::cube;

/// Halts the steps walked with the values in `halted` and notes the steps walked.
#[derive(Default)]
struct Halting {
    halted: Vec<WalkedStep>,
    walked: RefCell<Vec<WalkedStep>>,
}

impl ProjectInputs for Halting {
    fn walking(&self, step: WalkedStep) {
        self.walked.borrow_mut().push(step);
    }

    fn halted(&self, step: WalkedStep) -> Option<Halt> {
        self.halted.contains(&step).then_some(Halt::Stopped)
    }
}

fn two_cubes() -> PersistentData {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    cube(&mut pd, 5.0, 3);
    pd
}

/// Step `id` as a walk of `pd` names it to its project.
fn walked(pd: &PersistentData, id: u128) -> WalkedStep {
    let inputs = Halting::default();
    let _ = pd.build_with(&inputs);
    inputs
        .walked
        .into_inner()
        .into_iter()
        .find(|walked| walked.step == Uuid::from_u128(id))
        .expect("the walk applies the step")
}

/// `pd` built with the step `halted` left out.
fn built_halting(pd: &PersistentData, halted: WalkedStep) -> BuiltModel {
    pd.build_with(&Halting {
        halted: vec![halted],
        ..Halting::default()
    })
}

#[test]
fn a_halted_step_fails_and_the_walk_goes_on() {
    let pd = two_cubes();
    let inputs = Halting {
        halted: vec![walked(&pd, 2)],
        ..Halting::default()
    };
    let built = pd.build_with(&inputs);
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].step, Uuid::from_u128(2));
    assert_eq!(built.errors[0].error, WalkError::Halted(Halt::Stopped));
    assert_eq!(built.bodies.len(), 1);
    let walked: Vec<_> = inputs.walked.borrow().iter().map(|w| w.step).collect();
    assert_eq!(walked, [1, 3, 4].map(Uuid::from_u128).to_vec());
}

#[test]
fn a_halt_holds_only_for_the_values_it_was_walked_with() {
    let mut pd = two_cubes();
    let halted = walked(&pd, 2);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(2),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: 2.0,
        })),
    });
    let built = built_halting(&pd, halted);
    assert!(built.errors.is_empty());
    assert_eq!(built.bodies.len(), 2);
}

#[test]
fn a_halt_lets_go_once_a_step_before_it_changes() {
    let mut pd = two_cubes();
    let halted = walked(&pd, 4);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(2),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: 2.0,
        })),
    });
    assert!(built_halting(&pd, halted).errors.is_empty());
}

#[test]
fn a_halt_holds_through_a_rename_and_a_suppress_round_trip() {
    let mut pd = two_cubes();
    let halted = walked(&pd, 2);
    let id = Uuid::from_u128(2);
    pd.apply(ModelingTransaction::Rename(Rename {
        id,
        new_name: "Slow".into(),
    }));
    for suppressed in [true, false] {
        pd.apply(ModelingTransaction::Suppress {
            step_id: id,
            suppressed,
        });
    }
    let built = built_halting(&pd, halted);
    assert_eq!(built.errors[0].error, WalkError::Halted(Halt::Stopped));
}

#[test]
fn a_halt_lets_go_once_a_parameter_before_it_has_another_name() {
    let mut pd = two_cubes();
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "tall", "1 mm",
    )));
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(2),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new("tall", Units::default())),
        settled: None,
    });
    let inputs = Halting {
        halted: vec![walked(&pd, 4)],
        ..Halting::default()
    };
    let cache = WalkCache::default();
    assert_eq!(pd.build_cached(&inputs, &cache.walk()).errors.len(), 1);
    pd.apply(ModelingTransaction::RenameParameter {
        from: "tall".into(),
        to: "height".into(),
    });
    let built = pd.build_cached(&inputs, &cache.walk());
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
}
