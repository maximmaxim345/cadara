//! A rename walks no step again, but those whose messages name what was renamed.

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::inputs::NoProject;
use modeling_module::number::{Input, Number};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, Rename, WalkCache};
use modeling_module::step_error::WalkError;
use module::DataSection;
use occara::shape::Shape;
use std::sync::atomic::{AtomicU64, Ordering};
use uuid::Uuid;

mod common;
use common::{add, cube, renames};

/// How many steps a walk of `pd` on `cache` walks itself.
fn walked(pd: &PersistentData, cache: &WalkCache) -> u64 {
    let steps = AtomicU64::new(0);
    let _ = pd.build_cached(&NoProject, &cache.walk().counting(&steps));
    steps.load(Ordering::Relaxed)
}

#[test]
fn a_rename_in_a_part_without_messages_walks_no_step() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    cube(&mut pd, 3.0, 3);
    for (name, text) in [("wide", "1 mm"), ("deep", "2 * wide")] {
        pd.apply(ModelingTransaction::SetParameter(Parameter::new(
            name, text,
        )));
    }
    type_depth(&mut pd, "deep + wide");
    let cache = WalkCache::default();
    assert_eq!(walked(&pd, &cache), 4);
    let renames = renames(&pd, &pd.build());
    assert_eq!(renames.len(), 8);
    for rename in renames {
        pd.apply(rename.clone());
        assert_eq!(walked(&pd, &cache), 0, "{rename:?}");
    }
}

fn type_depth(pd: &mut PersistentData, text: &str) {
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(2),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    });
}

#[test]
fn an_error_quotes_a_formula_as_it_reads_now() {
    for (parameters, text) in [
        ([("wide", "deep"), ("deep", "wide + 1")], "wide"),
        ([("wide", "2 mm"), ("deep", "wide * wide")], "deep"),
        ([("wide", "2 mm"), ("deep", "missing + wide")], "deep"),
    ] {
        let mut pd = PersistentData::default();
        cube(&mut pd, 0.0, 1);
        cube(&mut pd, 3.0, 3);
        for (name, text) in parameters {
            pd.apply(ModelingTransaction::SetParameter(Parameter::new(
                name, text,
            )));
        }
        type_depth(&mut pd, text);
        let error = &pd.build().errors[0];
        assert!(matches!(error.error, WalkError::Input(_)), "{error}");
        let cache = WalkCache::default();
        let _ = walked(&pd, &cache);
        for rename in renames(&pd, &pd.build()) {
            pd.apply(rename.clone());
            let kept = pd.build_cached(&NoProject, &cache.walk());
            assert_eq!(kept.errors, pd.build().errors, "{rename:?}");
        }
    }
}

#[test]
fn only_the_first_of_two_formulas_with_one_value_walks_its_step() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "wide", "1 mm",
    )));
    let cache = WalkCache::default();
    assert_eq!(walked(&pd, &cache), 2);
    type_depth(&mut pd, "wide");
    assert_eq!(walked(&pd, &cache), 1);
    type_depth(&mut pd, "0.5 * wide * 2");
    assert_eq!(walked(&pd, &cache), 0);
}

/// Three boxes and a chamfer on an edge of the first box, whose extrude is suppressed.
fn chamfer_on_a_suppressed_step() -> PersistentData {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let built = pd.build();
    let mut edges = built.shape.edges().map(|edge| Shape::from_edge(&edge));
    let edge = edges.find_map(|edge| built.names.reference(&edge, &built.shape));
    cube(&mut pd, 3.0, 3);
    let chamfer = Chamfer {
        distance: 0.1,
        target: ChamferTarget::Edges(vec![edge.unwrap()]),
        uneven: None,
    };
    add(&mut pd, 5, ModelingOperation::Chamfer(chamfer));
    cube(&mut pd, 6.0, 6);
    pd.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(2),
        suppressed: true,
    });
    assert_eq!(pd.build().errors[0].to_string(), "Step 2 is suppressed.");
    pd
}

#[test]
fn a_rename_walks_from_the_step_whose_message_names_it() {
    let mut pd = chamfer_on_a_suppressed_step();
    let cache = WalkCache::default();
    assert_eq!(walked(&pd, &cache), 6);
    let renames = renames(&pd, &pd.build());
    for (rename, steps) in renames.into_iter().zip([0, 3, 0, 0, 0, 0, 0, 0, 0]) {
        pd.apply(rename.clone());
        assert_eq!(walked(&pd, &cache), steps, "{rename:?}");
    }
    let error = pd.build().errors[0].to_string();
    assert_eq!(error, "Step 2 renamed is suppressed.");
}

/// A message taking a name some other way than by asking for it still holds until that changes.
#[test]
fn a_rename_walks_from_a_message_with_the_name_in_its_words() {
    let mut pd = chamfer_on_a_suppressed_step();
    let rename = |new_name: &str| {
        ModelingTransaction::Rename(Rename {
            id: Uuid::from_u128(3),
            new_name: new_name.into(),
        })
    };
    let cache = WalkCache::default();
    pd.apply(rename("Suppressed"));
    assert_eq!(walked(&pd, &cache), 6);
    pd.apply(rename("Other"));
    assert_eq!(walked(&pd, &cache), 3, "Step 2 is suppressed.");
    pd.apply(rename("Another"));
    assert_eq!(walked(&pd, &cache), 0);
}
