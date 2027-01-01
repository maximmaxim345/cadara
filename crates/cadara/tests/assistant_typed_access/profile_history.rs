//! Preserve references to swept features and formulas through the designer's history.
use super::super::{AssemblyModule, DrawingModule, Error};
use super::{
    id, rail, revert, rod, Feature, Fixture, Input, ModelingModule, Parameter, Sketch, Tx, UserId,
    Window,
};
use crate::bare::bare;
use assembly_module::assembly::{AssemblyTransaction as A, InstanceChange};
use design_tools::drawing_edit;
use drawing_module::{Dimension, DimensionChange, DrawingTransaction as D};
use modeling_module::expression::{Expression, Units};
use project::{DataId, DocumentId, LogKey};
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

fn resized_tube() -> (Window, LogKey, DataId, DataId, Parameter) {
    let mut f = Fixture::new();
    let (doc, data, span, scale) = super::linked_tube(&mut f);
    f.part_change(data, Tx::SetParameter(Parameter::new("gain", "1")));
    let (_, places) = f.document::<AssemblyModule>();
    f.place(places, 10, data, 0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let resize = json!([{"op":"part_edit","document":doc,"edit":{
        "action":"edit_parameter","parameter":span.id,"expression":"8 mm"}}]);
    w.batch(doc.uuid(), &resize, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    (w, key, data, places, scale)
}

#[test]
fn a_redo_of_a_parameter_must_fit_an_independently_restored_formula() {
    let (mut a, key, data, places, scale) = resized_tube();
    let view = a.view();
    let source = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let assembly = view.open_data_by_id::<AssemblyModule>(places).unwrap();
    a.manual(&source, Tx::SetParameter(Parameter::new("gain", "0.4")));
    a.project.undo();
    // Either edit by itself fits. Both together give a 0.64 mm diameter
    // after Revert, smaller than the two 0.4 mm walls.
    let value = Expression::new("gain * 0.4", Units::default());
    let mut placed = Window::new(a.project.fork_replica(UserId::new()));
    placed.manual(
        &assembly,
        A::EditInstance {
            id: id(10),
            change: InstanceChange::SetOverrides([(scale.id, value.clone())].into()),
        },
    );
    placed.project.undo();
    let len = placed.project.log_len();
    assert_eq!(placed.undo_batch(key).map_err(bare), Err(Error::Invalid));
    assert_eq!(placed.project.log_len(), len);

    let mut source_edit = Window::new(a.project.fork_replica(UserId::new()));
    source_edit.manual(
        &source,
        Tx::SetParameter(Parameter {
            expression: value,
            ..scale
        }),
    );
    source_edit.project.undo();
    let len = source_edit.project.log_len();
    assert_eq!(source_edit.undo_batch(key), Err(Error::Stale));
    assert_eq!(source_edit.project.log_len(), len);
    // Replacing this session's Redo with an unrelated number is safe.
    source_edit.manual(&source, Tx::SetParameter(Parameter::new("pitch", "1 mm")));
    source_edit.project.undo();
    source_edit.undo_batch(key).unwrap();
    source_edit.project.redo();
    let now = source_edit.view();
    let tube = now.open_data_by_id::<ModelingModule>(data).unwrap();
    assert!(tube
        .persistent
        .parameters()
        .iter()
        .any(|p| p.name == "pitch"));
    assert!(tube.persistent.build().errors.is_empty());
}

#[test]
fn a_parameter_group_can_restore_the_bore_before_it_reaches_the_log() {
    let (mut w, key, data, _, _) = resized_tube();
    let view = w.view();
    let source = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut changes = project::ChangeBuilder::from(&view);
    for (name, value) in [("multiplier", "gain * 0.15"), ("gain", "2")] {
        source.apply_persistent(Tx::SetParameter(Parameter::new(name, value)), &mut changes);
    }
    w.project
        .apply_changes(changes, &modules::registry())
        .unwrap();
    w.project.undo();
    w.undo_batch(key).unwrap();
    w.project.redo();
    let now = w.view();
    let tube = now
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent;
    assert!(tube.build().errors.is_empty());
    let resolved = tube.resolve(&tube.steps()[1], &[]).unwrap();
    assert_eq!(
        modeling_module::number::Number::Diameter.get(&resolved.operation),
        Some(1.2)
    );
}

#[test]
fn a_redo_removing_a_placement_cannot_hide_another_sessions_override() {
    let (mut a, key, _, places, scale) = resized_tube();
    let view = a.view();
    let assembly = view.open_data_by_id::<AssemblyModule>(places).unwrap();
    a.manual(&assembly, A::RemoveInstance(id(10)));
    a.project.undo();
    for (value, safe) in [("0.25", true), ("0.15", false)] {
        let mut b = Window::new(a.project.fork_replica(UserId::new()));
        b.manual(
            &assembly,
            A::EditInstance {
                id: id(10),
                change: InstanceChange::SetOverrides(
                    [(scale.id, Expression::new(value, Units::default()))].into(),
                ),
            },
        );
        b.project.undo();
        let len = b.project.log_len();
        if safe {
            b.undo_batch(key).unwrap();
        } else {
            assert_eq!(b.undo_batch(key).map_err(bare), Err(Error::Invalid));
            assert_eq!(b.project.log_len(), len);
        }
        b.project.redo();
        let view = b.view();
        let placed = view.open_data_by_id::<AssemblyModule>(places).unwrap();
        assert_eq!(
            placed.persistent.instance(id(10)).unwrap().overrides[&scale.id].text,
            value
        );
    }
}

#[test]
fn a_later_diameter_formula_can_read_the_parameter_on_redo() {
    let (mut w, key, data, _, _) = resized_tube();
    let view = w.view();
    let source = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let diameter = |text| Tx::SetExpression {
        step_id: id(2),
        input: Input::Number(modeling_module::number::Number::Diameter),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    };
    let mut direct = Window::new(w.project.fork_replica(UserId::new()));
    direct.manual(&source, diameter("span * 0.15"));
    direct.project.undo();
    let len = direct.project.log_len();
    assert_eq!(direct.undo_batch(key).map_err(bare), Err(Error::Invalid));
    assert_eq!(direct.project.log_len(), len);

    w.manual(&source, diameter("span * gain"));
    w.manual(&source, Tx::SetParameter(Parameter::new("gain", "0.15")));
    w.project.undo();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key).map_err(bare), Err(Error::Invalid));
    assert_eq!(w.project.log_len(), len);
    // Both changes can also be dormant on the same stack.
    w.project.undo();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key).map_err(bare), Err(Error::Invalid));
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn the_restored_diameter_must_fit_the_wall_after_redo_of_a_different_parameter() {
    let (mut w, key, data, _, scale) = resized_tube();
    let view = w.view();
    let source = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let set = |value| {
        Tx::SetParameter(Parameter {
            expression: Expression::new(value, Units::default()),
            ..scale.clone()
        })
    };
    let refuse = |w: &mut Window| {
        let len = w.project.log_len();
        assert_eq!(w.undo_batch(key).map_err(bare), Err(Error::Invalid));
        assert_eq!(w.project.log_len(), len);
    };
    w.manual(&source, set("0.15"));
    w.project.undo();
    refuse(&mut w);
    w.project.redo();
    // Undo of an apparently safe replacement can expose the same value.
    w.manual(&source, set("0.25"));
    refuse(&mut w);
    w.project.undo();
    w.project.undo();
    w.manual(&source, set("0.25"));
    w.project.undo();
    w.undo_batch(key).unwrap();
    w.project.redo();
    let now = w.view();
    let tube = now
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent;
    assert!(tube.build().errors.is_empty());
    let resolved = tube.resolve(&tube.steps()[1], &[]).unwrap();
    assert_eq!(
        modeling_module::number::Number::Diameter.get(&resolved.operation),
        Some(1.)
    );
}

#[test]
fn snapping_a_linked_coordinate_to_the_axis_and_resizing_a_tube_survives_reopen() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(rail()));
    f.step(data, 2, Feature::Sweep(rod()));
    f.step(data, 3, Feature::Sketch(Sketch::default()));
    f.part_change(data, Tx::SetParameter(Parameter::new("span", "12 mm")));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let setup = json!([{"op":"sketch_edit","document":doc,"edit":{
        "action":"regular_polygon","sketch":id(3),"x_mm":"span","y_mm":"-span",
        "sides":6,"fit":"inscribed","radius_mm":2}}]);
    let result = w.batch(doc.uuid(), &setup, false, Uuid::new_v4()).unwrap();
    let before = w.view();
    let original = before.open_data_by_id::<ModelingModule>(data).unwrap();
    for axis in ["x_constraint", "y_constraint"] {
        let constraint: Uuid =
            serde_json::from_value(result["result"]["operations"][0][axis].clone()).unwrap();
        let input = Input::Dimension(constraint);
        assert!(original.persistent.steps()[2].formula(&input).is_some());
        let ops = json!([
            {"op":"sketch_edit","document":doc,"edit":{"action":"set_coordinate",
                "sketch":id(3),"constraint":constraint,"offset_mm":0,"replace_expression":true}},
            {"op":"part_edit","document":doc,"edit":{
                "action":"number","step":id(2),"field":"diameter","unit":"mm","value":3}}
        ]);
        let request = Uuid::new_v4();
        w.batch(doc.uuid(), &ops, false, request).unwrap();
        let key = w.project.log().last().unwrap().key();
        w.reopen();
        let now = w.view();
        let current = now.open_data_by_id::<ModelingModule>(data).unwrap();
        let step = &current.persistent.steps()[2];
        assert!(step.formula(&input).is_none());
        let Feature::Sketch(s) = &step.operation else {
            panic!()
        };
        assert!(s.snapped(constraint).is_some());
        assert!(!input.is_in(&step.operation));
        assert!(revert::committed(&w.project, request));
        w.undo_batch(key).unwrap();
        assert_eq!(
            w.view()
                .open_data_by_id::<ModelingModule>(data)
                .unwrap()
                .persistent,
            original.persistent
        );
    }
}

fn dimensions(w: &Window, doc: DocumentId, data: DataId, step: Uuid) -> [Box<Dimension>; 2] {
    let view = Arc::new(w.view());
    let drawing = view.open_data_by_id::<DrawingModule>(data).unwrap();
    let sheet = &drawing.persistent.sheets()[0];
    let base = sheet.views()[0].id;
    let snapshot = Uuid::new_v4();
    let mut found = [None, None];
    let mut offset = 0;
    loop {
        let page = drawing_edit::candidates(&view, &w.cache, doc.uuid(), snapshot, offset).unwrap();
        for row in page["items"].as_array().unwrap().iter().filter(|row| {
            row["view"] == json!(base) && !row["single_kinds"].as_array().unwrap().is_empty()
        }) {
            let edit = serde_json::from_value(json!({"action":"add_dimension","sheet":sheet.id,
                "view":base,"picks":[row["selection"]]}))
            .unwrap();
            let plan =
                drawing_edit::plan(&view, &w.cache, doc.uuid(), &edit, Uuid::new_v4()).unwrap();
            let [D::AddDimension(d)] = &plan.writes[..] else {
                panic!()
            };
            let on = &d.measures.items().next().unwrap().on.name;
            found[usize::from(on.step == step)] = Some(d.clone());
            if found.iter().all(Option::is_some) {
                return found.map(Option::unwrap);
            }
        }
        offset = serde_json::from_value(page["next_offset"].clone())
            .expect("There are dimensionable edges on the old cube and the new rod");
    }
}

fn drawing_of_rod(nested: bool) -> (Window, DataId, LogKey, [Box<Dimension>; 2]) {
    let mut f = Fixture::new();
    let (part, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(rail()));
    f.cube(data, -5., 30);
    f.cube(data, 45., 32);
    let source = if nested {
        let (_, sub) = f.document::<AssemblyModule>();
        f.place(sub, 40, data, 0.);
        let (doc, parent) = f.document::<AssemblyModule>();
        f.place(parent, 41, sub, 0.);
        doc
    } else {
        part
    };
    let (doc, drawing) = f.document::<DrawingModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"drawing_edit","document":doc,"edit":{
        "action":"start_sheet","source_document":source,"direction":"front"}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let (key, step) = add_rod(&mut w, part);
    let picks = dimensions(&w, doc, drawing, step);
    assert_eq!(
        picks[1].measures.items().next().unwrap().path.len(),
        if nested { 2 } else { 0 }
    );
    (w, drawing, key, picks)
}

fn add_rod(w: &mut Window, part: DocumentId) -> (LogKey, Uuid) {
    let ops = json!([{"op":"part_edit","document":part,"as":"rod","edit":{
        "action":"sweep","name":"Rod","mode":"new_body","path_sketch":id(1),
        "path":[id(20)],"profile":{"kind":"round","diameter_mm":2}}}]);
    let result = w.batch(part.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let step = serde_json::from_value(result["result"]["aliases"]["rod"]["id"].clone()).unwrap();
    (w.project.log().last().unwrap().key(), step)
}

#[test]
fn a_redo_removing_a_view_cannot_hide_another_sessions_dimension() {
    let (mut a, drawing, key, [cube, rod]) = drawing_of_rod(true);
    let view = a.view();
    let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
    a.manual(&book, D::RemoveView(rod.view));
    a.project.undo();
    let mut repick = Window::new(a.project.fork_replica(UserId::new()));
    repick.manual(&book, D::AddDimension(cube.clone()));
    repick.manual(
        &book,
        D::EditDimension {
            id: cube.id,
            change: DimensionChange::SetMeasures(Box::new(rod.measures.clone())),
        },
    );
    repick.project.undo();
    let len = repick.project.log_len();
    assert_eq!(repick.undo_batch(key), Err(Error::Stale));
    assert_eq!(repick.project.log_len(), len);

    for (pick, safe) in [(cube, true), (rod, false)] {
        let mut b = Window::new(a.project.fork_replica(UserId::new()));
        b.manual(&book, D::AddDimension(pick.clone()));
        b.project.undo();
        let len = b.project.log_len();
        if safe {
            b.undo_batch(key).unwrap();
        } else {
            assert_eq!(b.undo_batch(key), Err(Error::Stale));
            assert_eq!(b.project.log_len(), len);
        }
        b.project.redo();
        let now = b.view();
        let restored = now.open_data_by_id::<DrawingModule>(drawing).unwrap();
        assert_eq!(restored.persistent.dimension(pick.id), Some(pick.as_ref()));
    }
}

#[test]
fn a_redo_of_a_joint_or_either_snap_still_needs_the_new_circular_edge() {
    use assembly_module::joint::{Joint, JointChange, Snap};
    use modeling_module::{operation::pattern::WorldAxis, snap::SnapGeometry};
    use occara::shape::Shape;

    for nested in [false, true] {
        let mut f = Fixture::new();
        let (part, data) = f.document::<ModelingModule>();
        f.step(data, 1, Feature::Sketch(rail()));
        f.cube(data, -5., 30);
        let source = if nested {
            let (_, sub) = f.document::<AssemblyModule>();
            f.place(sub, 40, data, 0.);
            sub
        } else {
            data
        };
        let (_, places) = f.document::<AssemblyModule>();
        f.place(places, 41, source, 0.);
        f.place(places, 42, data, 5.);
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let (key, step) = add_rod(&mut w, part);
        let view = Arc::new(w.view());
        let assembly = view.open_data_by_id::<AssemblyModule>(places).unwrap();
        let model = w.cache.built(&view, source).unwrap();
        let rim = model
            .shape
            .edges()
            .find(|e| e.circle_axis().is_some())
            .unwrap();
        let pick = model
            .names
            .reference(&Shape::from_edge(&rim), &model.shape)
            .unwrap();
        assert_eq!(pick.name.instances().count(), usize::from(nested));
        assert_eq!(
            pick.name
                .parents
                .first()
                .filter(|_| nested)
                .unwrap_or(&pick.name)
                .step,
            step
        );
        let snap = Snap::new(id(41), SnapGeometry::CircleCenter(pick), None);
        assert!(snap.frame(&w.cache.built(&view, places).unwrap()).is_some());
        let origin = |instance| {
            Some(Box::new(Snap::new(
                id(instance),
                SnapGeometry::Origin { axis: WorldAxis::Z },
                None,
            )))
        };
        let joint = Joint {
            id: id(50),
            first: origin(41),
            second: origin(42),
            ..Joint::default()
        };
        let mut independent = Window::new(w.project.fork_replica(UserId::new()));
        independent.manual(&assembly, A::AddJoint(joint.clone()));
        independent.project.undo();
        independent.undo_batch(key).unwrap();
        independent.project.redo();
        assert_eq!(
            independent
                .view()
                .open_data_by_id::<AssemblyModule>(places)
                .unwrap()
                .persistent
                .joints(),
            std::slice::from_ref(&joint)
        );
        let refuse = |w: &mut Window| {
            let len = w.project.log_len();
            assert_eq!(w.undo_batch(key), Err(Error::Stale));
            assert_eq!(w.project.log_len(), len);
        };
        for first in [true, false] {
            let mut j = joint.clone();
            let mut changed = Window::new(w.project.fork_replica(UserId::new()));
            let picked = Some(Box::new(snap.clone()));
            let change = if first {
                JointChange::SetFirst(picked)
            } else {
                std::mem::swap(&mut j.first, &mut j.second);
                JointChange::SetSecond(picked)
            };
            changed.manual(&assembly, A::AddJoint(j));
            changed.manual(
                &assembly,
                A::EditJoint {
                    id: joint.id,
                    change,
                },
            );
            changed.project.undo();
            refuse(&mut changed);
        }
        w.manual(
            &assembly,
            A::AddJoint(Joint {
                first: Some(Box::new(snap)),
                ..joint
            }),
        );
        w.project.undo();
        refuse(&mut w);
        w.project.redo();
        w.manual(&assembly, A::RemoveJoint(id(50)));
        refuse(&mut w);
    }
}

#[test]
fn pending_drawing_dimensions_and_repicks_keep_the_swept_feature() {
    for nested in [false, true] {
        let (mut w, drawing, key, [cube, rod]) = drawing_of_rod(nested);
        let view = w.view();
        let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
        let refuses = |w: &mut Window| {
            let len = w.project.log_len();
            assert_eq!(w.undo_batch(key), Err(Error::Stale));
            assert_eq!(w.project.log_len(), len);
        };
        let mut edited = Window::new(w.project.fork_replica(UserId::new()));
        let mut unrelated = Window::new(w.project.fork_replica(UserId::new()));
        unrelated.manual(&book, D::AddDimension(cube.clone()));
        unrelated.project.undo();
        unrelated.undo_batch(key).unwrap();
        unrelated.project.redo();
        assert!(unrelated
            .view()
            .open_data_by_id::<DrawingModule>(drawing)
            .unwrap()
            .persistent
            .dimension(cube.id)
            .is_some());
        w.manual(&book, D::AddDimension(rod.clone()));
        refuses(&mut w);
        w.project.undo();
        refuses(&mut w);
        // Deleting the view in another session does not discard the
        // pending Redo of the dimension. Undo can reveal the view again.
        let mut hidden = Window::new(w.project.fork_replica(UserId::new()));
        hidden.manual(&book, D::RemoveView(rod.view));
        refuses(&mut hidden);
        w.project.redo();
        assert_eq!(
            w.view()
                .open_data_by_id::<DrawingModule>(drawing)
                .unwrap()
                .persistent
                .dimension(rod.id),
            Some(rod.as_ref())
        );
        w.manual(&book, D::RemoveDimension(rod.id));
        refuses(&mut w);

        edited.manual(&book, D::AddDimension(cube.clone()));
        edited.manual(
            &book,
            D::EditDimension {
                id: cube.id,
                change: DimensionChange::SetMeasures(Box::new(rod.measures)),
            },
        );
        edited.project.undo();
        refuses(&mut edited);
    }
}

#[test]
fn a_dimension_on_an_independent_copy_can_redo_with_the_same_step_names() {
    use drawing_module::ViewChange;
    use modeling_module::persistent_data::Create;
    use project::ChangeBuilder;

    let (mut w, drawing, key, [_, rod]) = drawing_of_rod(false);
    let view = w.view();
    let book = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
    let (source, _) = book.persistent.seen(rod.view).unwrap();
    let original = view.open_data_by_id::<ModelingModule>(source).unwrap();
    let mut edits = ChangeBuilder::from(&view);
    let copy = view
        .create_document::<ModelingModule>(&mut edits, "/Copy".try_into().unwrap())
        .primary;
    w.project
        .apply_changes(edits, &modules::registry())
        .unwrap();
    let copied = w.view();
    let part = copied.open_data_by_id::<ModelingModule>(copy).unwrap();
    let mut edits = ChangeBuilder::from(&copied);
    for step in original.persistent.steps() {
        part.apply_persistent(
            Tx::Create(Create {
                id: step.id,
                name: step.name.clone(),
                operation: step.operation.clone(),
                part_number: step.part_number,
                joins_touching: step.joins_touching,
                before: None,
                folder: None,
            }),
            &mut edits,
        );
    }
    w.project
        .apply_changes(edits, &modules::registry())
        .unwrap();
    let switch = D::EditView {
        id: rod.view,
        change: ViewChange::SetSource(copy),
    };
    // A dormant source switch on a different stack must not make a
    // dimension picked on the original look like a pick on the copy.
    let mut a = Window::new(w.project.fork_replica(UserId::new()));
    a.manual(&book, switch.clone());
    a.project.undo();
    let mut b = Window::new(a.project.fork_replica(UserId::new()));
    b.manual(&book, D::AddDimension(rod.clone()));
    b.project.undo();
    let len = b.project.log_len();
    assert_eq!(b.undo_batch(key), Err(Error::Stale));
    assert_eq!(b.project.log_len(), len);

    w.manual(&book, switch);
    w.manual(&book, D::AddDimension(rod.clone()));
    w.project.undo();
    w.undo_batch(key).unwrap();
    w.project.redo();
    let now = w.view();
    let book = now.open_data_by_id::<DrawingModule>(drawing).unwrap();
    assert_eq!(book.persistent.seen(rod.view).unwrap().0, copy);
    assert_eq!(book.persistent.dimension(rod.id), Some(rod.as_ref()));
    assert_eq!(
        now.open_data_by_id::<ModelingModule>(copy)
            .unwrap()
            .persistent,
        original.persistent
    );
}
