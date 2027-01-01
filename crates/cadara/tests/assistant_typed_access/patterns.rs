//! A single world-axis pattern is a regular Part feature, including on reopen.
#[path = "pattern_receipts.rs"]
mod receipts;

use super::{
    common::Fixture, imported, revert, AssemblyModule, Error, ModelingModule, ModelingTransaction,
    Rename, UserId, Window,
};
use assembly_module::assembly::{AssemblyTransaction, InlinePart, InstanceChange};
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::{Input, Number},
    operation::{
        pattern::{Axis, AxisRef, Pattern, PatternSource, SecondDirection, WorldAxis},
        ModelingOperation,
    },
    persistent_data::Create,
};
use project::{Attachment, AttachmentId, ChangeBuilder, DataId, DocumentId, ProjectSource};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

fn row(f: &mut Fixture, data: DataId, count: u32, expression: &str) {
    f.step(
        data,
        3,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(2)]),
            direction: Axis::world(WorldAxis::X),
            count,
            spacing: 5.,
            second: None,
        }),
    );
    f.part_change(
        data,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(3),
            input: Input::Number(Number::Count),
            expression: Some(Expression::new(expression, Units::default())),
            settled: None,
        },
    );
}

#[test]
fn inline_override_counts_resolve_parameters_from_the_host_assembly() {
    let mut f = Fixture::new();
    let (doc, assembly) = f.document::<AssemblyModule>();
    let data = f.inline_part(doc);
    f.change(
        assembly,
        AssemblyTransaction::AddInlinePart(InlinePart {
            data,
            name: "Insert".into(),
        }),
    );
    f.change(
        assembly,
        AssemblyTransaction::SetParameter(Parameter::new("copies", "40")),
    );
    let qty = Parameter::new("qty", "2");
    f.part_change(data, ModelingTransaction::SetParameter(qty.clone()));
    row(&mut f, data, 2, "qty");
    f.place(assembly, 10, data, 0.);
    let view = f.view();
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent;
    let changed = part.overridden(&[(qty.id, Expression::new("copies", Units::default()))].into());
    assert_eq!(
        design_tools::part_edit::check_placed_budget(&view, data, part, &changed),
        Err(design_tools::PlanError::TooLarge)
    );
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let len = w.project.log_len();
    let mut ops = json!([{"op":"assembly_edit","document":doc,"edit":{"action":"set_override","instance":Uuid::from_u128(10),"parameter":qty.id,"expression":"copies"}}]);
    assert_eq!(
        w.batch(doc.uuid(), &ops, false, Uuid::new_v4()),
        Err(Error::TooLarge.at(0))
    );
    assert_eq!(w.project.log_len(), len);
    // The host value is also legal input when its formula fits the limit.
    ops[0]["edit"]["expression"] = json!("copies / 10");
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent
    );
}

#[test]
fn undo_checks_the_restored_count_with_later_source_or_placement_values() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    let size = Parameter::new("span", "10 mm");
    let factor = Parameter::new("multiplier", "1");
    for p in [&size, &factor] {
        f.part_change(data, ModelingTransaction::SetParameter(p.clone()));
    }
    row(&mut f, data, 10, "span / (1 mm) * multiplier");
    let (assembly, places) = f.document::<AssemblyModule>();
    let instance = Uuid::from_u128(10);
    f.place(places, 10, data, 0.);
    let scale = |multiplier| AssemblyTransaction::EditInstance {
        id: instance,
        change: InstanceChange::SetOverrides(
            [(factor.id, Expression::new(multiplier, Units::default()))].into(),
        ),
    };
    f.change(places, scale("2"));
    // Both states are legal. The old 10 mm combined with the new factor
    // would require 40 copies, so no inverse may reach the project.
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let change = json!([{"op":"part_edit","document":doc,"edit":{"action":"edit_parameter","parameter":size.id,"expression":"5 mm"}}]);
    w.batch(doc.uuid(), &change, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.manual(
        &w.view().open_data_by_id::<AssemblyModule>(places).unwrap(),
        scale("4"),
    );
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::TooLarge));
    assert_eq!(w.project.log_len(), len);
    w.manual(
        &w.view().open_data_by_id::<AssemblyModule>(places).unwrap(),
        scale("3"),
    );
    // Undo could restore the previous 40-copy combination even while
    // the current one fits. Discard its Redo before accepting the inverse.
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::TooLarge));
    assert_eq!(w.project.log_len(), len);
    w.project.undo();
    w.project.undo();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::TooLarge));
    assert_eq!(w.project.log_len(), len);
    w.manual(
        &w.view().open_data_by_id::<AssemblyModule>(places).unwrap(),
        scale("3"),
    );
    w.undo_batch(key).unwrap();

    // In the other direction the override is restored, and the source has
    // changed independently from 10 mm to 20 mm.
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let reset = json!([{"op":"assembly_edit","document":assembly,"edit":{"action":"reset_override","instance":instance,"parameter":factor.id}}]);
    w.batch(assembly.uuid(), &reset, false, Uuid::new_v4())
        .unwrap();
    let key = w.project.log().last().unwrap().key();
    w.manual(
        &w.view().open_data_by_id::<ModelingModule>(data).unwrap(),
        ModelingTransaction::SetParameter(Parameter {
            expression: Expression::new("20 mm", Units::default()),
            ..size
        }),
    );
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::TooLarge));
    assert_eq!(w.project.log_len(), len);
    w.project.undo();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::TooLarge));
    assert_eq!(w.project.log_len(), len);
}

/// The tables two stacks of edits reach together count, though no edit names a whole one.
#[test]
fn undo_checks_the_overrides_that_two_redos_bring_back_together() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    let size = Parameter::new("span", "10 mm");
    let [wide, high] = ["wide", "high"].map(|name| Parameter::new(name, "1"));
    for p in [&size, &wide, &high] {
        f.part_change(data, ModelingTransaction::SetParameter(p.clone()));
    }
    row(&mut f, data, 10, "span / (1 mm) * wide * high");
    let (_, places) = f.document::<AssemblyModule>();
    f.place(places, 10, data, 0.);
    let reg = modules::registry();
    let double = |w: &mut Window, parameter: Uuid, scope: DataId| {
        let view = w.view();
        let mut cb = ChangeBuilder::from(&view);
        let two = Expression::new("2", Units::default());
        view.open_data_by_id::<AssemblyModule>(places)
            .unwrap()
            .apply_persistent(
                AssemblyTransaction::EditInstance {
                    id: Uuid::from_u128(10),
                    change: InstanceChange::ChangeOverrides([(parameter, Some(two))].into()),
                },
                &mut cb,
            );
        w.project.apply_changes_in(cb, scope, &reg).unwrap();
    };
    // 10 copies become 5, and the old 10 mm needs 20 with one parameter doubled, 40 with both.
    let change = json!([{"op":"part_edit","document":doc,"edit":{"action":"edit_parameter","parameter":size.id,"expression":"5 mm"}}]);
    for both in [false, true] {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        w.batch(doc.uuid(), &change, false, Uuid::new_v4()).unwrap();
        let key = w.project.log().last().unwrap().key();
        double(&mut w, wide.id, places);
        if both {
            double(&mut w, high.id, data);
            w.project.undo_in(data);
        }
        w.project.undo_in(places);
        let len = w.project.log_len();
        if both {
            assert_eq!(w.undo_batch(key), Err(Error::TooLarge));
            assert_eq!(w.project.log_len(), len);
        } else {
            w.undo_batch(key).unwrap();
        }
    }
}

#[test]
fn a_different_historical_count_is_not_the_original_desktop_pattern() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    let size = Parameter::new("span", "20 mm");
    let factor = Parameter::new("multiplier", "2");
    for p in [&size, &factor] {
        f.part_change(data, ModelingTransaction::SetParameter(p.clone()));
    }
    row(&mut f, data, 40, "span / (1 mm) * multiplier");
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"part_edit","document":doc,"edit":{
        "action":"edit_parameter","parameter":size.id,"expression":"10 mm"}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    // The original 40 copies may come back exactly. Reverting alongside
    // this different multiplier would grow 18 copies to a new 36.
    w.manual(
        &w.view().open_data_by_id::<ModelingModule>(data).unwrap(),
        ModelingTransaction::SetParameter(Parameter {
            expression: Expression::new("1.8", Units::default()),
            ..factor
        }),
    );
    w.project.undo();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::TooLarge));
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn pattern_counts_include_placement_overrides_in_edits_and_validation_trials() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    let size = Parameter::new("span", "10 mm");
    let factor = Parameter::new("multiplier", "1");
    for p in [&size, &factor] {
        f.part_change(data, ModelingTransaction::SetParameter(p.clone()));
    }
    row(&mut f, data, 10, "span / (1 mm) * multiplier");
    let (assembly, places) = f.document::<AssemblyModule>();
    f.place(places, 10, data, 0.);
    let instance = Uuid::from_u128(10);
    f.change(
        places,
        AssemblyTransaction::EditInstance {
            id: instance,
            change: InstanceChange::SetOverrides(
                [(factor.id, Expression::new("3", Units::default()))].into(),
            ),
        },
    );
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let len = w.project.log_len();
    // At 110% the source has 11 instances, but its placement would have 33.
    let change = json!([{"op":"part_edit","document":doc,"edit":{"action":"edit_parameter","parameter":size.id,"expression":"11 mm"}}]);
    assert_eq!(
        w.batch(doc.uuid(), &change, false, Uuid::new_v4()),
        Err(Error::TooLarge.at(0))
    );
    assert_eq!(
        super::actual::edit::parameter_edits(&w.view(), doc.uuid(), size.id, 11., "mm"),
        Err(Error::TooLarge)
    );
    let report = design_tools::validation::check(
        &w.project,
        &modules::registry(),
        &w.cache,
        doc.uuid(),
        Some(size.id),
    )
    .unwrap();
    assert_ne!(report["trials"][0]["status"], "too_large");
    assert!(report["trials"][0]["geometry"].is_object());
    assert_eq!(report["trials"][1]["status"], "too_large");
    assert!(report["trials"][1].get("geometry").is_none());
    assert_eq!(w.project.log_len(), len);
    let mut override_edit = json!([{"op":"assembly_edit","document":assembly,"edit":{"action":"set_override","instance":instance,"parameter":factor.id,"expression":"4"}}]);
    assert_eq!(
        w.batch(assembly.uuid(), &override_edit, false, Uuid::new_v4()),
        Err(Error::TooLarge.at(0))
    );
    override_edit[0]["edit"]["expression"] = json!("2");
    w.batch(assembly.uuid(), &override_edit, true, Uuid::new_v4())
        .unwrap();
    for forged in [
        "tamper_override",
        "tamper_second_override",
        "tamper_idle_override",
    ] {
        override_edit[0]["as"] = json!(forged);
        assert_eq!(
            w.batch(assembly.uuid(), &override_edit, false, Uuid::new_v4()),
            Err(Error::Denied.at(0)),
            "{forged}"
        );
    }
    assert_eq!(w.project.log_len(), len);

    f.change(
        places,
        AssemblyTransaction::EditInstance {
            id: instance,
            change: InstanceChange::SetOverrides(
                [
                    (factor.id, Expression::new("4", Units::default())),
                    (size.id, Expression::new("5 mm", Units::default())),
                ]
                .into(),
            ),
        },
    );
    let mut reset = Window::new(f.project().fork_replica(UserId::new()));
    let clear = json!([{"op":"assembly_edit","document":assembly,"edit":{"action":"reset_override","instance":instance,"parameter":size.id}}]);
    assert_eq!(
        reset.batch(assembly.uuid(), &clear, true, Uuid::new_v4()),
        Err(Error::TooLarge.at(0))
    );
}

#[test]
fn editing_the_count_does_not_authorize_reversing_the_pattern() {
    let mut f = Fixture::new();
    let (doc, _) = f.part(2.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let mut ops = json!([
        {"op":"part_edit","document":doc,"as":"row","edit":{"action":"linear_pattern","name":"Array","source":"body","step":Uuid::from_u128(2),"axis":"x","count":3,"spacing_mm":4}},
        {"op":"part_edit","document":doc,"as":"tamper_number","edit":{"action":"number","step":{"ref":"row"},"field":"count","unit":"count","value":4}}
    ]);
    let len = w.project.log_len();
    assert_eq!(
        w.batch(doc.uuid(), &ops, false, Uuid::new_v4()),
        Err(Error::Denied.at(1))
    );
    assert_eq!(w.project.log_len(), len);
    ops[1]["as"] = json!("longer");
    w.batch(doc.uuid(), &ops, true, Uuid::new_v4()).unwrap();
}

#[test]
fn each_pattern_commits_only_its_request_and_reverts_unless_edited_later() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    let step = Uuid::from_u128(2);
    for edit in [
        json!({"action":"linear_pattern","name":"Array","source":"body","step":step,"axis":"x","count":3,"spacing_mm":4}),
        json!({"action":"circular_pattern","name":"Ring","source":"body","step":step,"axis":"z","count":4,"angle_deg":360}),
        json!({"action":"mirror","name":"Pair","source":"body","step":step,"plane":"yz"}),
    ] {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let mut ops = json!([{"op":"part_edit","document":doc,"edit":edit,"as":"tamper_feature"}]);
        let len = w.project.log_len();
        assert_eq!(
            w.batch(doc.uuid(), &ops, false, Uuid::new_v4()),
            Err(Error::Denied.at(0))
        );
        assert_eq!(w.project.log_len(), len);
        ops[0]["as"] = json!("copies");
        let request = Uuid::new_v4();
        let result = w.batch(doc.uuid(), &ops, false, request).unwrap();
        let key = w.project.log().last().unwrap().key();
        w.reopen();
        assert!(revert::committed(&w.project, request));
        let now = w.view();
        let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
        let pattern = &part.persistent.steps()[2];
        assert_eq!(
            result["result"]["aliases"]["copies"]["id"],
            json!(pattern.id)
        );
        assert!(matches!(pattern.operation, ModelingOperation::Pattern(_)));
        let mut conflict = Window::new(w.project.fork_replica(UserId::new()));
        conflict.manual(
            &part,
            ModelingTransaction::Rename(Rename {
                id: pattern.id,
                new_name: "Later".into(),
            }),
        );
        assert_eq!(conflict.undo_batch(key), Err(Error::Stale));
        conflict.project.undo();
        assert_eq!(conflict.undo_batch(key), Err(Error::Stale));
        w.undo_batch(key).unwrap();
        assert_eq!(
            w.view()
                .open_data_by_id::<ModelingModule>(data)
                .unwrap()
                .persistent,
            f.view()
                .open_data_by_id::<ModelingModule>(data)
                .unwrap()
                .persistent
        );
    }
}

#[test]
fn a_batch_marker_does_not_authorize_an_unsupported_pattern_in_history() {
    let mut f = Fixture::new();
    let (_, data) = f.part(2.);
    let request = Uuid::new_v4();
    let author = revert::typed_author(f.project().uuid(), f.project().current_branch(), request);
    let step = Uuid::from_u128(2);
    let other = Uuid::from_u128(3);
    let accepted = |change: fn(&mut Pattern)| {
        let mut pattern = Pattern::Linear {
            source: PatternSource::Features(vec![step]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 5.,
            second: None,
        };
        change(&mut pattern);
        let mut w = Window::new(f.project().fork_replica(author));
        w.manual(
            &f.view().open_data_by_id::<ModelingModule>(data).unwrap(),
            ModelingTransaction::Create(Create {
                id: other,
                name: "Array".into(),
                operation: ModelingOperation::Pattern(pattern),
                before: None,
                folder: None,
                part_number: Some(2),
                joins_touching: true,
            }),
        );
        revert::committed(&w.project, request)
    };
    assert!(accepted(|_| {}));
    assert!(!accepted(|p| {
        let Pattern::Linear { count, .. } = p else {
            unreachable!()
        };
        *count = 33;
    }));
    assert!(!accepted(|p| {
        let Pattern::Linear { direction, .. } = p else {
            unreachable!()
        };
        direction.reference = AxisRef::DatumAxis(Uuid::new_v4());
    }));
    assert!(!accepted(|p| {
        let Pattern::Linear { second, .. } = p else {
            unreachable!()
        };
        *second = Some(SecondDirection {
            direction: Axis::world(WorldAxis::Y),
            count: 2,
            spacing: 5.,
        });
    }));
    assert!(!accepted(|p| {
        let PatternSource::Features(steps) = p.source_mut() else {
            unreachable!()
        };
        steps.push(Uuid::new_v4());
    }));
}

#[test]
fn an_exact_desktop_placement_can_return_even_when_its_override_was_edited() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    let size = Parameter::new("span", "11 mm");
    let factor = Parameter::new("multiplier", "1");
    for p in [&size, &factor] {
        f.part_change(data, ModelingTransaction::SetParameter(p.clone()));
    }
    row(&mut f, data, 11, "span / (1 mm) * multiplier");
    let (_, places) = f.document::<AssemblyModule>();
    f.place(places, 10, data, 0.);
    let scale = |multiplier| AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(10),
        change: InstanceChange::SetOverrides(
            [(factor.id, Expression::new(multiplier, Units::default()))].into(),
        ),
    };
    f.change(places, scale("3"));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"part_edit","document":doc,"edit":{
        "action":"edit_parameter","parameter":size.id,"expression":"2 mm"}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    // The same table on a different placement has no such history.
    let mut added = Window::new(w.project.fork_replica(UserId::new()));
    let mut item = super::common::instance(11, data, 5.);
    item.overrides
        .insert(factor.id, Expression::new("3", Units::default()));
    added.manual(
        &added
            .view()
            .open_data_by_id::<AssemblyModule>(places)
            .unwrap(),
        AssemblyTransaction::AddInstance(item),
    );
    added.project.undo();
    let len = added.project.log_len();
    assert_eq!(added.undo_batch(key), Err(Error::TooLarge));
    assert_eq!(added.project.log_len(), len);

    // The original 33 copies already existed in the desktop project.
    // Undo of the last field edit would require only 22.
    for value in ["2", "3"] {
        w.manual(
            &w.view().open_data_by_id::<AssemblyModule>(places).unwrap(),
            scale(value),
        );
    }
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
    );
}

/// A Part that starts with an imported plate, whose file the project may lack.
fn plate(there: bool) -> (Fixture, DocumentId, DataId) {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let file = Attachment::new(include_bytes!("../../../occara/tests/data/plate.step").to_vec());
    let file = if there {
        f.attach(Arc::new(file))
    } else {
        AttachmentId::of(b"never arrived")
    };
    f.step(data, 1, imported(file));
    (f, doc, data)
}

/// A row of three plates.
fn plates(doc: DocumentId) -> Value {
    json!([{"op":"part_edit","document":doc,"as":"row","edit":{"action":"linear_pattern",
        "name":"Row","source":"body","step":Uuid::from_u128(1),"axis":"x","count":3,
        "spacing_mm":400}}])
}

#[test]
fn an_imported_body_repeats_and_comes_back_after_suppressing() {
    let (f, doc, data) = plate(true);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let part = |w: &Window| {
        let view = w.view();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        part.persistent.clone()
    };
    let bodies = |w: &mut Window| {
        let read = json!({"document":doc,"query":"bodies"});
        let page = w.call("geometry", read).unwrap();
        page["result"]["items"].as_array().unwrap().len()
    };
    let repeat = |w: &mut Window| {
        let made = w.batch(doc.uuid(), &plates(doc), false, Uuid::new_v4());
        let made = made.unwrap();
        assert_eq!(bodies(w), 3);
        made["result"]["aliases"]["row"]["id"].clone()
    };
    let before = part(&w);
    repeat(&mut w);
    let key = w.project.log().last().unwrap().key();
    w.undo_batch(key).unwrap();
    assert_eq!(part(&w), before);

    let row = repeat(&mut w);
    let repeated = part(&w);
    for (suppressed, left) in [(true, 1), (false, 3)] {
        let edit = json!([{"op":"part_edit","document":doc,
            "edit":{"action":"suppress","step":row,"suppressed":suppressed}}]);
        w.batch(doc.uuid(), &edit, false, Uuid::new_v4()).unwrap();
        assert_eq!(bodies(&mut w), left);
    }
    assert_eq!(part(&w), repeated);
}

#[test]
fn a_row_of_an_imported_body_keeps_to_the_limit() {
    let (mut f, doc, data) = plate(true);
    let copies = Parameter::new("copies", "3");
    f.part_change(data, ModelingTransaction::SetParameter(copies.clone()));
    let (parent, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, data, 0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let made = w
        .batch(doc.uuid(), &plates(doc), false, Uuid::new_v4())
        .unwrap();
    let formula = json!([{"op":"part_edit","document":doc,"edit":{"action":"expression",
        "step":made["result"]["aliases"]["row"]["id"],"field":"count","unit":"count",
        "expression":"copies"}}]);
    w.batch(doc.uuid(), &formula, false, Uuid::new_v4())
        .unwrap();
    let mut grow = |wanted: &str| {
        let edit = json!([{"op":"assembly_edit","document":parent,"edit":{
            "action":"set_override","instance":Uuid::from_u128(10),"parameter":copies.id,
            "expression":wanted}}]);
        let len = w.project.log_len();
        let reply = w.batch(parent.uuid(), &edit, false, Uuid::new_v4());
        assert_eq!(reply.is_ok(), w.project.log_len() > len);
        reply.map(|_| ())
    };
    assert_eq!(grow("40"), Err(Error::TooLarge.at(0)));
    assert_eq!(grow("4"), Ok(()));
}

#[test]
fn a_row_of_an_import_without_its_file_says_what_is_missing() {
    let (f, doc, _) = plate(false);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let len = w.project.log_len();
    let missing = "Step 1: The imported file is missing from this project.";
    assert_eq!(
        w.batch(doc.uuid(), &plates(doc), false, Uuid::new_v4()),
        Err(Error::Design(missing.into()).at(0))
    );
    assert_eq!(w.project.log_len(), len);
}
