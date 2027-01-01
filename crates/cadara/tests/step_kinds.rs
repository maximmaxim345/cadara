//! Every kind of step has what the compiler does not ask for when a new one is added.
//!
//! The kinds are those of the steps in `data/every-change/log.jsonl`, and `every_change.rs` fails
//! until that log holds each of them, so there is no second list to keep.

use modeling_module::{
    number::Number,
    operation::{
        loft::{Loft, LoftEnd},
        ModelingOperation, Operation,
    },
    persistent_data::PersistentData,
    session_data::SessionData,
    tool::StepTool,
};
use serde_json::Value;
use std::collections::BTreeSet;

/// Adds every step the JSON `value` creates to `found`.
fn collect(value: Value, found: &mut Vec<ModelingOperation>) {
    match value {
        Value::Array(items) => items.into_iter().for_each(|item| collect(item, found)),
        Value::Object(fields) => {
            for (key, value) in fields {
                if key == "operation" {
                    found.push(serde_json::from_value(value).expect("this build reads the step"));
                } else {
                    collect(value, found);
                }
            }
        }
        _ => {}
    }
}

/// A loft with both of its numbers, which no loft of the log has.
fn tangent_loft() -> ModelingOperation {
    let end = LoftEnd::Tangent {
        weight: LoftEnd::WEIGHT,
    };
    ModelingOperation::Loft(Loft {
        start: end,
        end,
        ..Loft::new()
    })
}

fn steps() -> Vec<ModelingOperation> {
    let mut found = vec![tangent_loft()];
    for line in include_str!("data/every-change/log.jsonl").lines() {
        let entry = serde_json::from_str(line).expect("the log is JSON");
        collect(entry, &mut found);
    }
    assert!(found.len() > 1, "the log creates steps");
    found
}

fn kind(step: &ModelingOperation) -> String {
    let shown = format!("{step:?}");
    shown.split('(').next().unwrap_or_default().to_owned()
}

/// `step` after the changes that make it `target` went through the log.
fn replayed(step: &ModelingOperation, target: &ModelingOperation) -> ModelingOperation {
    let mut step = step.clone();
    for change in step.changes_to(target) {
        step.apply_change(change);
    }
    step
}

/// `step` with one of its inputs that are no numbers changed, `None` for a kind that has numbers and for a
/// sketch, which is only edited change by change.
fn repicked(step: &ModelingOperation) -> Option<ModelingOperation> {
    let mut step = step.clone();
    match &mut step {
        ModelingOperation::Combine(combine) => combine.keep_tools = !combine.keep_tools,
        ModelingOperation::Split(split) => split.tool = None,
        ModelingOperation::DeleteFace(delete) => delete.faces.clear(),
        ModelingOperation::Import(import) => import.file_name.push('2'),
        _ => return None,
    }
    Some(step)
}

#[test]
fn every_number_of_a_step_shows_its_value_and_takes_a_typed_one() {
    let loft = Number::of(&tangent_loft());
    assert_eq!(loft, [Number::StartWeight, Number::EndWeight]);
    let mut forgotten = Vec::new();
    for step in steps() {
        for number in Number::of(&step) {
            let Some(shown) = number.get(&step) else {
                forgotten.push(format!("{number:?} shows no value in {step:?}"));
                continue;
            };
            let mut typed = step.clone();
            number.set(&mut typed, shown + 1.);
            if number
                .get(&typed)
                .is_none_or(|now| (now - shown - 1.).abs() > 1e-9)
            {
                forgotten.push(format!(
                    "{number:?} does not keep a typed value in {step:?}"
                ));
            }
            if replayed(&step, &typed) != typed {
                forgotten.push(format!("{number:?} does not reach the log in {step:?}"));
            }
        }
    }
    assert!(forgotten.is_empty(), "{}", forgotten.join("\n"));
}

#[test]
fn an_edit_of_every_kind_reaches_the_log() {
    let steps = steps();
    let mut reaches = BTreeSet::from(["Sketch".to_owned()]);
    for step in &steps {
        let edited = repicked(step).or_else(|| {
            let number = Number::of(step).into_iter().next()?;
            let mut typed = step.clone();
            number.set(&mut typed, number.get(step)? + 1.);
            Some(typed)
        });
        if edited.is_some_and(|edited| edited != *step && replayed(step, &edited) == edited) {
            reaches.insert(kind(step));
        }
    }
    let kinds: BTreeSet<String> = steps.iter().map(kind).collect();
    let lost: Vec<_> = kinds.difference(&reaches).collect();
    assert!(
        lost.is_empty(),
        "no edit of these reaches the log: {lost:?}"
    );
}

/// Whether a step of this kind can add a body, which then gets a part number.
const fn adds_a_body(step: &ModelingOperation) -> bool {
    match step {
        ModelingOperation::Extrude(_)
        | ModelingOperation::Revolve(_)
        | ModelingOperation::Sweep(_)
        | ModelingOperation::Loft(_)
        | ModelingOperation::Pattern(_)
        | ModelingOperation::Coil(_)
        | ModelingOperation::Split(_)
        | ModelingOperation::Gear(_)
        | ModelingOperation::Thicken(_)
        | ModelingOperation::Lid(_)
        | ModelingOperation::ContourFlange(_) => true,
        ModelingOperation::Sketch(_)
        | ModelingOperation::Fillet(_)
        | ModelingOperation::Chamfer(_)
        | ModelingOperation::Datum(_)
        | ModelingOperation::Hole(_)
        | ModelingOperation::Shell(_)
        | ModelingOperation::Move(_)
        | ModelingOperation::ReferenceImage(_)
        | ModelingOperation::Import(_)
        | ModelingOperation::Combine(_)
        | ModelingOperation::Rib(_)
        | ModelingOperation::Draft(_)
        | ModelingOperation::DeleteFace(_)
        | ModelingOperation::OffsetFace(_)
        | ModelingOperation::MoveFace(_)
        | ModelingOperation::Flange(_)
        | ModelingOperation::ConvertToSheet(_)
        | ModelingOperation::Scale(_)
        | ModelingOperation::Thread(_) => false,
    }
}

#[test]
fn every_kind_that_can_add_a_body_numbers_it() {
    let (part, session) = (PersistentData::default(), SessionData::default());
    let tool = StepTool::new(&part, &session);
    for step in steps() {
        assert_eq!(
            tool.part_number(&step, None, []).is_some(),
            adds_a_body(&step),
            "{step:?}"
        );
    }
}
