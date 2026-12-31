//! A session marker alone does not establish that the assistant could have
//! authored a replacement pattern or a placement's complete override table.
use super::{
    revert, AssemblyModule, AssemblyTransaction, Axis, Error, Expression, Fixture, InstanceChange,
    ModelingModule, ModelingOperation, ModelingTransaction, Parameter, Pattern, PatternSource,
    ProjectSource, Units, Uuid, Window, WorldAxis,
};
use assembly_module::assembly::InlinePart;
use modeling_module::{
    expression::ParameterOverrides,
    number::{Input, Number},
    operation::{pattern::PatternChange, ModelingChange},
    persistent_data::TypedNote,
};
use project::ChangeBuilder;
use serde_json::json;

fn marked(f: &Fixture) -> (Window, Uuid) {
    let request = Uuid::new_v4();
    let author = revert::typed_author(f.project().uuid(), f.project().current_branch(), request);
    (Window::new(f.project().fork_replica(author)), request)
}

fn refused(w: &mut Window, request: Uuid) {
    let key = w.project.log().last().unwrap().key();
    let len = w.project.log_len();
    assert!(!revert::committed(&w.project, request));
    assert_eq!(w.undo_batch(key), Err(Error::Denied));
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn a_forged_unit_warning_cannot_apply_a_millimeter_formula_as_inches() {
    use modeling_module::expression::LengthUnit;

    let mut f = Fixture::new();
    let (_, part) = f.part(2.);
    let depth = Parameter::new("depth", "1 mm");
    f.part_change(part, ModelingTransaction::SetParameter(depth.clone()));
    f.part_change(
        part,
        ModelingTransaction::SetParameter(Parameter::new("copies", "2")),
    );
    f.part_change(
        part,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new(
                "depth",
                Units {
                    length: LengthUnit::Inch,
                    ..Units::default()
                },
            )),
            settled: None,
        },
    );
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, part, 0.);
    let view = f.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part)
        .unwrap()
        .persistent;
    let note = |text| {
        data.fitting(
            &Parameter {
                expression: Expression::new(text, Units::default()),
                ..depth.clone()
            },
            &[],
            None,
        )
        .note
    };
    assert!(matches!(note("copies + 1"), Some(TypedNote::ReadAs { .. })));
    assert!(matches!(note("4"), Some(TypedNote::Stored { .. })));
    let placed = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    let id = Uuid::from_u128(10);
    for (text, millimeters) in [("copies + 1", 76.2), ("4", 101.6)] {
        let mut raw = placed.persistent.instance(id).unwrap().overrides.clone();
        raw.insert(depth.id, Expression::new(text, Units::default()));
        let part = data.overridden(&raw);
        let extrude = part.resolve(&part.steps()[1], &[]).unwrap();
        assert!((Number::Depth.get(&extrude.operation).unwrap() - millimeters).abs() < 1e-9);
        let (mut marked, request) = marked(&f);
        marked.manual(
            &placed,
            AssemblyTransaction::EditInstance {
                id,
                change: InstanceChange::SetOverrides(raw),
            },
        );
        marked.reopen();
        refused(&mut marked, request);
    }
    let mut w = Window::new(f.project().fork_replica(super::UserId::new()));
    let mut ops = json!([{"op":"assembly_edit","document":doc,"as":"skip_unit_warning","edit":{
        "action":"set_override","instance":Uuid::from_u128(10),"parameter":depth.id,"expression":"copies + 1"}}]);
    let len = w.project.log_len();
    assert_eq!(
        w.batch(doc.uuid(), &ops, false, Uuid::new_v4()),
        Err(Error::Denied.at(0))
    );
    assert_eq!(w.project.log_len(), len);

    ops[0]["as"] = json!("fitted");
    for expression in ["4", "(copies + 1) mm"] {
        ops[0]["edit"]["expression"] = json!(expression);
        let request = Uuid::new_v4();
        w.batch(doc.uuid(), &ops, false, request).unwrap();
        assert!(revert::committed(&w.project, request));
    }
}

#[test]
fn a_converted_override_is_authorized_and_recognized_from_its_stored_value() {
    let mut f = Fixture::new();
    let (_, part) = f.part(2.);
    let depth = Parameter::new("depth", "1");
    f.part_change(part, ModelingTransaction::SetParameter(depth.clone()));
    f.part_change(
        part,
        ModelingTransaction::SetParameter(Parameter::new("copies", "2")),
    );
    f.part_change(
        part,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("depth in", Units::default())),
            settled: None,
        },
    );
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, part, 0.);
    let view = f.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part)
        .unwrap()
        .persistent;
    let fitted = data.fitting(
        &Parameter {
            expression: Expression::new("50.8", Units::default()),
            ..depth.clone()
        },
        &[],
        None,
    );
    assert!(matches!(fitted.note, Some(TypedNote::Converted { .. })));
    let mut w = Window::new(f.project().fork_replica(super::UserId::new()));
    let id = Uuid::from_u128(10);
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{
        "action":"set_override","instance":id,"parameter":depth.id,"expression":"50.8"}}]);
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    let view = w.view();
    let current = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    assert_eq!(
        current.persistent.instance(id).unwrap().overrides[&depth.id],
        fitted.expression
    );
    assert!(revert::committed(&w.project, request));
    w.undo_batch(key).unwrap();

    // The inch suffix on the reader is explicit. Fitting the typed value
    // strips its matching suffix, leaving the same text that would have
    // been ambiguous on the implicit inch reader in the other test.
    let mut ops = ops;
    ops[0]["edit"]["expression"] = json!("(copies + 1) in");
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    let view = w.view();
    let current = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    assert_eq!(
        current.persistent.instance(id).unwrap().overrides[&depth.id].text,
        "copies + 1"
    );
    assert!(revert::committed(&w.project, request));
    w.undo_batch(key).unwrap();
}

#[test]
fn undo_cannot_restore_an_override_after_the_depth_reader_switches_units() {
    use modeling_module::expression::LengthUnit;

    let mut f = Fixture::new();
    let (_, part) = f.part(2.);
    let depth = Parameter::new("depth", "1 mm");
    f.part_change(part, ModelingTransaction::SetParameter(depth.clone()));
    f.part_change(
        part,
        ModelingTransaction::SetParameter(Parameter::new("copies", "2")),
    );
    let reader = |units| ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(2),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new("depth", units)),
        settled: None,
    };
    f.part_change(part, reader(Units::default()));
    let (doc, assembly) = f.document::<AssemblyModule>();
    let id = Uuid::from_u128(10);
    f.place(assembly, 10, part, 0.);
    f.change(
        assembly,
        AssemblyTransaction::EditInstance {
            id,
            change: InstanceChange::SetOverrides(
                [(depth.id, Expression::new("copies + 1", Units::default()))].into(),
            ),
        },
    );
    let mut w = Window::new(f.project().fork_replica(super::UserId::new()));
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{"action":"reset_override","instance":id,"parameter":depth.id}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.manual(
        &w.view().open_data_by_id::<ModelingModule>(part).unwrap(),
        reader(Units {
            length: LengthUnit::Inch,
            ..Units::default()
        }),
    );
    let len = w.project.log_len();
    assert!(matches!(w.undo_batch(key), Err(Error::Design(reason)) if reason.contains("override")));
    assert_eq!(w.project.log_len(), len);

    w.manual(
        &w.view().open_data_by_id::<ModelingModule>(part).unwrap(),
        reader(Units::default()),
    );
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
fn a_standalone_pattern_expression_must_agree_with_the_numeric_fallback() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    f.part_change(
        data,
        ModelingTransaction::SetParameter(Parameter::new("qty", "3")),
    );
    super::row(&mut f, data, 3, "3");
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let id = Uuid::from_u128(3);
    for (step_id, expression) in [
        (id, "33"),
        (id, "qty * 11"),
        (id, "4"),
        (Uuid::from_u128(2), "qty"),
        (Uuid::from_u128(999), "qty"),
    ] {
        let (mut w, request) = marked(&f);
        w.manual(
            &part,
            ModelingTransaction::SetExpression {
                step_id,
                input: Input::Number(Number::Count),
                expression: Some(Expression::new(expression, Units::default())),
                settled: None,
            },
        );
        w.reopen();
        refused(&mut w, request);
    }
    let mut w = Window::new(f.project().fork_replica(super::UserId::new()));
    let request = Uuid::new_v4();
    let ops = json!([{"op":"part_edit","document":doc,"edit":{"action":"expression","step":id,
        "field":"count","unit":"count","expression":"qty"}}]);
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent,
        part.persistent
    );
}

#[test]
fn a_standalone_count_must_fit_the_placements_at_that_point_in_the_batch() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    let qty = Parameter::new("qty", "3");
    f.part_change(data, ModelingTransaction::SetParameter(qty.clone()));
    super::row(&mut f, data, 3, "3");
    let (assembly, places) = f.document::<AssemblyModule>();
    let instance = Uuid::from_u128(10);
    f.place(places, 10, data, 0.);
    f.change(
        places,
        AssemblyTransaction::EditInstance {
            id: instance,
            change: InstanceChange::SetOverrides(
                [(qty.id, Expression::new("33", Units::default()))].into(),
            ),
        },
    );
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let id = Uuid::from_u128(3);
    let (mut w, request) = marked(&f);
    w.manual(
        &part,
        ModelingTransaction::SetExpression {
            step_id: id,
            input: Input::Number(Number::Count),
            expression: Some(Expression::new("qty", Units::default())),
            settled: None,
        },
    );
    w.reopen();
    refused(&mut w, request);

    let mut w = Window::new(f.project().fork_replica(super::UserId::new()));
    let request = Uuid::new_v4();
    let ops = json!([
        {"op":"assembly_edit","document":assembly,"edit":{"action":"reset_override","instance":instance,"parameter":qty.id}},
        {"op":"part_edit","document":doc,"edit":{"action":"expression","step":id,
            "field":"count","unit":"count","expression":"qty"}}
    ]);
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(places)
            .unwrap()
            .persistent,
        view.open_data_by_id::<AssemblyModule>(places)
            .unwrap()
            .persistent
    );
}

#[test]
fn a_marked_pattern_replacement_cannot_change_its_definition_or_two_fields() {
    let mut f = Fixture::new();
    let (_, part) = f.part(2.);
    let row = |source, axis, count, spacing| Pattern::Linear {
        source: PatternSource::Features(vec![Uuid::from_u128(source)]),
        direction: Axis::world(axis),
        count,
        spacing,
        second: None,
    };
    f.step(
        part,
        3,
        ModelingOperation::Pattern(row(2, WorldAxis::X, 3, 5.)),
    );
    let replace = |pattern| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(3),
        change: ModelingChange::Pattern(PatternChange::Set(pattern)),
    };
    let view = f.view();
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    for pattern in [
        row(2, WorldAxis::Y, 4, 5.),
        row(1, WorldAxis::X, 4, 5.),
        row(2, WorldAxis::X, 4, 6.),
        row(2, WorldAxis::X, 33, 5.),
        row(2, WorldAxis::X, 3, 0.),
        Pattern::Circular {
            source: PatternSource::Features(vec![Uuid::from_u128(2)]),
            axis: Axis::world(WorldAxis::Z),
            count: 3,
            angle: std::f64::consts::TAU,
        },
    ] {
        let (mut w, request) = marked(&f);
        w.manual(&data, replace(pattern));
        refused(&mut w, request);
    }
    let (mut w, request) = marked(&f);
    w.manual(&data, replace(row(2, WorldAxis::X, 4, 5.)));
    assert!(revert::committed(&w.project, request));

    // The identical edit cannot be addressed as a standalone Part command
    // on a non-primary data section of an Assembly.
    let (doc, _) = f.document::<AssemblyModule>();
    let inline = f.inline_part(doc);
    f.step(
        inline,
        3,
        ModelingOperation::Pattern(row(2, WorldAxis::X, 3, 5.)),
    );
    let (mut w, request) = marked(&f);
    let view = f.view();
    let data = view.open_data_by_id::<ModelingModule>(inline).unwrap();
    w.manual(&data, replace(row(2, WorldAxis::X, 4, 5.)));
    refused(&mut w, request);
}

#[test]
fn a_pattern_replacement_cannot_hide_a_new_count_behind_an_existing_formula() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    f.part_change(
        data,
        ModelingTransaction::SetParameter(Parameter::new("copies", "3")),
    );
    super::row(&mut f, data, 3, "copies");
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let step = &part.persistent.steps()[2];
    let mut replacement = step.operation.clone();
    Number::Count.set(&mut replacement, 4.);
    let ModelingOperation::Pattern(pattern) = replacement else {
        panic!()
    };
    let (mut w, request) = marked(&f);
    w.manual(
        &part,
        ModelingTransaction::Edit {
            step_id: step.id,
            change: ModelingChange::Pattern(PatternChange::Set(pattern)),
        },
    );
    refused(&mut w, request);

    let mut w = Window::new(f.project().fork_replica(super::UserId::new()));
    let request = Uuid::new_v4();
    let ops = json!([{"op":"part_edit","document":doc,"edit":{"action":"number","step":step.id,
        "field":"count","unit":"count","value":4,"replace_expression":true}}]);
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent,
        part.persistent
    );
}

#[test]
fn a_marked_override_must_change_just_one_known_parameter() {
    let mut f = Fixture::new();
    let (_, part) = f.part(2.);
    let a = Parameter::new("height", "2 mm");
    let b = Parameter::new("width", "1 mm");
    for p in [&a, &b] {
        f.part_change(part, ModelingTransaction::SetParameter(p.clone()));
    }
    let (_, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, part, 0.);
    let set = |table| AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(10),
        change: InstanceChange::SetOverrides(table),
    };
    let mm = |text| Expression::new(text, Units::default());
    f.change(assembly, set([(a.id, mm("3 mm"))].into()));
    let view = f.view();
    let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    let mut inserted = data
        .persistent
        .instance(Uuid::from_u128(10))
        .unwrap()
        .clone();
    inserted.id = Uuid::from_u128(11);
    let (mut w, request) = marked(&f);
    w.manual(&data, AssemblyTransaction::AddInstance(inserted));
    refused(&mut w, request);
    for overrides in [
        ParameterOverrides::from([(a.id, mm("4 mm")), (b.id, mm("5 mm"))]),
        // Same table length, but an addition and a removal.
        [(b.id, mm("5 mm"))].into(),
        [(a.id, mm("3 mm")), (Uuid::new_v4(), mm("4 mm"))].into(),
        [(a.id, mm("missing + 1 mm"))].into(),
        [(a.id, mm("1000001 mm"))].into(),
    ] {
        let (mut w, request) = marked(&f);
        w.manual(&data, set(overrides));
        refused(&mut w, request);
    }
    for overrides in [
        ParameterOverrides::new(),
        [(a.id, mm("4 mm"))].into(),
        [(a.id, mm("3 mm")), (b.id, mm("5 mm"))].into(),
    ] {
        let (mut w, request) = marked(&f);
        w.manual(&data, set(overrides));
        assert!(revert::committed(&w.project, request));
    }
}

#[test]
fn receipt_checks_follow_prior_edits_and_survive_reopening() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(2.);
    let a = Parameter::new("height", "2 mm");
    let b = Parameter::new("width", "1 mm");
    for p in [&a, &b] {
        f.part_change(data, ModelingTransaction::SetParameter(p.clone()));
    }
    let (assembly, places) = f.document::<AssemblyModule>();
    let ops = json!([
        {"op":"part_edit","document":doc,"as":"row","edit":{"action":"linear_pattern","name":"Array","source":"body","step":Uuid::from_u128(2),"axis":"x","count":3,"spacing_mm":4}},
        {"op":"part_edit","document":doc,"edit":{"action":"number","step":{"ref":"row"},"field":"count","unit":"count","value":4}},
        {"op":"part_edit","document":doc,"edit":{"action":"expression","step":{"ref":"row"},"field":"spacing","unit":"mm","expression":"height + 5 mm"}},
        {"op":"assembly_edit","document":assembly,"as":"placed","edit":{"action":"insert","source_document":doc,"translation_mm":[3,0,0],"rotation_deg":[0,0,0]}},
        {"op":"assembly_edit","document":assembly,"edit":{"action":"set_override","instance":{"ref":"placed"},"parameter":a.id,"expression":"4 mm"}},
        {"op":"assembly_edit","document":assembly,"edit":{"action":"set_override","instance":{"ref":"placed"},"parameter":b.id,"expression":"3 mm"}},
        {"op":"assembly_edit","document":assembly,"edit":{"action":"reset_override","instance":{"ref":"placed"},"parameter":a.id}}
    ]);
    let mut w = Window::new(f.project().fork_replica(super::UserId::new()));
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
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
    assert!(w
        .view()
        .open_data_by_id::<AssemblyModule>(places)
        .unwrap()
        .persistent
        .instances()
        .is_empty());
}

#[test]
fn a_marked_rename_writes_just_the_new_name_into_the_parts_inside() {
    let mut f = Fixture::new();
    let (doc, assembly) = f.document::<AssemblyModule>();
    let inside = f.inline_part(doc);
    let listed = InlinePart {
        data: inside,
        name: "Leg".into(),
    };
    f.change(assembly, AssemblyTransaction::AddInlinePart(listed));
    let gap = Parameter::new("gap", "4 mm");
    f.change(assembly, AssemblyTransaction::SetParameter(gap));
    let own = Parameter::new("own", "gap + 1 mm");
    let text = |text| Expression::new(text, Units::default());
    let own = |new| Parameter {
        expression: text(new),
        ..own.clone()
    };
    let depth = |new| ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(2),
        input: Input::Number(Number::Depth),
        expression: Some(text(new)),
        settled: None,
    };
    let set = ModelingTransaction::SetParameter;
    f.modeling(inside, set(own("gap + 1 mm")));
    f.modeling(inside, depth("gap * 2"));

    let (own_new, depth_new) = (set(own("play + 1 mm")), depth("play * 2"));
    let written = |writes: &[&ModelingTransaction]| {
        let (mut w, request) = marked(&f);
        let view = f.view();
        let mut cb = ChangeBuilder::from(&w.project);
        let table = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        let rename = AssemblyTransaction::RenameParameter {
            from: "gap".into(),
            to: "play".into(),
        };
        table.apply_persistent(rename, &mut cb);
        let part = view.open_data_by_id::<ModelingModule>(inside).unwrap();
        for write in writes {
            part.apply_persistent((*write).clone(), &mut cb);
        }
        let registry = modules::registry();
        w.project.apply_changes(cb, &registry).unwrap();
        (w, request)
    };
    // Once they are all there, the next command of the batch may edit the part itself.
    let more = set(Parameter::new("more", "1 mm"));
    for writes in [
        vec![&own_new, &depth_new],
        vec![&own_new, &depth_new, &more],
        vec![&own_new, &depth_new, &depth("play * 3")],
    ] {
        let (w, request) = written(&writes);
        assert!(revert::committed(&w.project, request));
    }
    for writes in [
        vec![&set(own("play + 2 mm")), &depth_new],
        vec![&own_new, &depth("play * 3")],
        vec![&own_new, &more],
        vec![&own_new, &more, &depth_new],
        vec![&more, &own_new, &depth_new],
        vec![&depth_new],
    ] {
        let (mut w, request) = written(&writes);
        refused(&mut w, request);
    }
}
