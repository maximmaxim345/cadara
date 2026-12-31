//! The commands on what an Assembly holds besides its placements and joints: each passes the
//! window and reopening, and Revert puts everything back.
use super::{
    common::Fixture, revert, AssemblyModule, Error, ModelingModule, ModelingTransaction, UserId,
    Window,
};
use assembly_module::assembly::{Assembly, AssemblyTransaction as Tx, InlinePart, InstanceChange};
use assembly_module::number::Number as Place;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number as PartNumber};
use modeling_module::persistent_data::PersistentData;
use project::{DataId, DocumentId, LogKey};
use serde_json::{json, Value};
use uuid::Uuid;

fn assembly(w: &Window, data: DataId) -> Assembly {
    w.view()
        .open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .persistent
        .clone()
}

/// Runs `edits` as one request, which stays known after reopening, and returns its entry.
fn deliver(w: &mut Window, document: DocumentId, edits: &[Value]) -> LogKey {
    let ops: Vec<_> = edits
        .iter()
        .map(|edit| json!({"op":"assembly_edit","document":document,"edit":edit}))
        .collect();
    let request = Uuid::new_v4();
    w.batch(document.uuid(), &json!(ops), false, request)
        .unwrap_or_else(|e| panic!("{edits:?}: {e:?}"));
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request), "{edits:?}");
    key
}

/// Runs `edits`, then takes them back, and returns the Assembly they made.
fn reverted(w: &mut Window, document: DocumentId, data: DataId, edits: &[Value]) -> Assembly {
    let before = assembly(w, data);
    let key = deliver(w, document, edits);
    let made = assembly(w, data);
    assert_ne!(made, before, "{edits:?} changes nothing");
    w.undo_batch(key)
        .unwrap_or_else(|e| panic!("Revert of {edits:?}: {e:?}"));
    assert_eq!(assembly(w, data), before, "Revert of {edits:?}");
    assert_eq!(w.undo_batch(key), Err(Error::Stale), "a second Revert");
    made
}

#[test]
fn the_override_of_a_lost_parameter_goes_and_comes_back() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(part, ModelingTransaction::SetParameter(depth.clone()));
    let (doc, data) = f.document::<AssemblyModule>();
    let id = Uuid::from_u128(10);
    f.place(data, 10, part, 0.);
    let gone = Uuid::from_u128(99);
    let set = |text| Expression::new(text, Units::default());
    f.change(
        data,
        Tx::EditInstance {
            id,
            change: InstanceChange::SetOverrides([(gone, set("7")), (depth.id, set("4"))].into()),
        },
    );
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let typed = json!([{"op":"assembly_edit","document":doc,"edit":{
        "action":"set_override","instance":id,"parameter":gone,"expression":"3 mm"}}]);
    assert!(w.batch(doc.uuid(), &typed, false, Uuid::new_v4()).is_err());
    let reset = json!({"action":"reset_override","instance":id,"parameter":gone});
    let made = reverted(&mut w, doc, data, &[reset]);
    let left: Vec<_> = made.instances()[0].overrides.keys().copied().collect();
    assert_eq!(left, [depth.id]);
    assert!(w
        .view()
        .open_data_by_id::<ModelingModule>(part)
        .is_some_and(|p| p.persistent.parameters().iter().count() == 1));
}

/// A project of a Part placed twice in an Assembly, which has a part of its own reading its
/// parameter `gap`, also through an override of one placement.
struct Parameters {
    document: DocumentId,
    data: DataId,
    inside: DataId,
    gap: Uuid,
    w: Window,
}

const PLATE: Uuid = Uuid::from_u128(10);
const LEG: Uuid = Uuid::from_u128(11);
/// The extrude of the part inside.
const CUBE: Uuid = Uuid::from_u128(2);

fn parameters() -> Parameters {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (document, data) = f.document::<AssemblyModule>();
    let inside = f.inline_part(document);
    f.change(
        data,
        Tx::AddInlinePart(InlinePart {
            data: inside,
            name: "Leg".into(),
        }),
    );
    f.place(data, 10, part, 0.);
    f.place(data, 11, inside, 50.);
    for id in [PLATE, LEG] {
        f.change(
            data,
            Tx::EditInstance {
                id,
                change: InstanceChange::SetGrounded(false),
            },
        );
    }
    let gap = Parameter::new("gap", "4 mm");
    let set = |text| Expression::new(text, Units::default());
    f.change(data, Tx::SetParameter(gap.clone()));
    f.change(data, Tx::SetParameter(Parameter::new("twice", "gap * 2")));
    let own = Parameter::new("own", "gap / 4");
    f.modeling(inside, ModelingTransaction::SetParameter(own.clone()));
    f.modeling(
        inside,
        ModelingTransaction::SetExpression {
            step_id: CUBE,
            input: Input::Number(PartNumber::Depth),
            expression: Some(set("gap / 2")),
            settled: None,
        },
    );
    for change in [
        InstanceChange::SetOverrides([(own.id, set("gap + 2 mm"))].into()),
        InstanceChange::SetExpression(Place::Position(1), Some(set("twice"))),
    ] {
        f.change(data, Tx::EditInstance { id: LEG, change });
    }
    Parameters {
        document,
        data,
        inside,
        gap: gap.id,
        w: Window::new(f.project().fork_replica(UserId::new())),
    }
}

impl Parameters {
    fn part(&self) -> PersistentData {
        let view = self.w.view();
        let part = view.open_data_by_id::<ModelingModule>(self.inside);
        part.unwrap().persistent.clone()
    }

    /// Runs `edits` and takes them back, also in the part of the Assembly. Returns what they made.
    fn reverted(&mut self, edits: &[Value]) -> (Assembly, PersistentData) {
        let (before, part) = (assembly(&self.w, self.data), self.part());
        let key = deliver(&mut self.w, self.document, edits);
        let made = (assembly(&self.w, self.data), self.part());
        assert_ne!(made.0, before, "{edits:?} changes nothing");
        self.w
            .undo_batch(key)
            .unwrap_or_else(|e| panic!("Revert of {edits:?}: {e:?}"));
        assert_eq!(assembly(&self.w, self.data), before, "Revert of {edits:?}");
        assert_eq!(self.part(), part, "Revert of {edits:?}");
        assert_eq!(self.w.undo_batch(key), Err(Error::Stale));
        made
    }
}

/// The texts of `part`: its parameters, then its numbers.
fn texts(part: &PersistentData) -> Vec<&str> {
    let parameters = part.parameters().iter().map(|p| &p.expression);
    let numbers = part.steps().iter().flat_map(|step| &step.expressions);
    let texts = parameters.chain(numbers.map(|(_, expression)| expression));
    texts.map(|expression| expression.text.as_str()).collect()
}

#[test]
fn the_parameters_of_an_assembly_and_their_readers_come_back() {
    let mut p = parameters();
    let gap = p.gap;
    let named = |assembly: &Assembly, name: &str| {
        let mut parameters = assembly.parameters().iter();
        parameters.find(|p| p.name == name).cloned()
    };
    let add = json!({"action":"add_parameter","name":"depth","expression":"gap / 2"});
    let (made, _) = p.reverted(&[add]);
    assert!(named(&made, "depth").is_some());

    let edit = json!({"action":"edit_parameter","parameter":gap,"expression":"6 mm"});
    let (made, _) = p.reverted(&[edit]);
    assert!((made.instance(LEG).unwrap().placement.translation[1] - 12.).abs() < 1e-9);

    let rename = json!({"action":"rename_parameter","parameter":gap,"name":"space"});
    let (made, part) = p.reverted(&[rename]);
    let overrides = &made.instance(LEG).unwrap().overrides;
    assert!(overrides.values().all(|e| e.text == "space + 2 mm"));
    assert_eq!(texts(&part), ["space / 4", "space / 2"]);

    let remove = json!({"action":"remove_parameter","parameter":gap});
    let (made, part) = p.reverted(&[remove]);
    assert_eq!(named(&made, "twice").unwrap().expression.text, "(4 mm) * 2");
    assert!((made.instance(LEG).unwrap().placement.translation[1] - 8.).abs() < 1e-9);
    assert!(named(&made, "gap").is_none());
    assert!(texts(&part).iter().all(|text| !text.contains("gap")));
    let overrides = &made.instance(LEG).unwrap().overrides;
    assert!(overrides.values().all(|e| !e.text.contains("gap")));

    let formula = json!({"action":"set_expression","item":PLATE,"field":"z_mm","expression":"gap"});
    let (made, _) = p.reverted(&[formula]);
    assert!((made.instance(PLATE).unwrap().placement.translation[2] - 4.).abs() < 1e-9);
    let clear = json!({"action":"clear_expression","item":LEG,"field":"y_mm"});
    let (made, _) = p.reverted(&[clear]);
    assert!(made.instance(LEG).unwrap().expressions.is_empty());
}

#[test]
fn revert_keeps_a_parameter_the_designer_reads_by_now() {
    let formula = |text: &str| {
        let formula = Expression::new(text, Units::default());
        let change = InstanceChange::SetExpression(Place::Position(2), Some(formula));
        Tx::EditInstance { id: PLATE, change }
    };
    let add = json!({"action":"add_parameter","name":"depth","expression":"3 mm"});
    let mut p = parameters();
    let key = deliver(&mut p.w, p.document, std::slice::from_ref(&add));
    let view = p.w.view();
    let stored = view.open_data_by_id::<AssemblyModule>(p.data).unwrap();
    p.w.manual(&stored, formula("depth"));
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale));

    // A formula on something else stays, also with a parameter renamed under it.
    let mut p = parameters();
    let rename = json!({"action":"rename_parameter","parameter":p.gap,"name":"space"});
    let key = deliver(&mut p.w, p.document, &[rename]);
    let view = p.w.view();
    let stored = view.open_data_by_id::<AssemblyModule>(p.data).unwrap();
    p.w.manual(&stored, formula("twice"));
    p.w.undo_batch(key).unwrap();
    let made = assembly(&p.w, p.data);
    let mut names = made.parameters().iter().map(|p| p.name.as_str());
    assert!(names.any(|name| name == "gap"));
    let plate = &made.instance(PLATE).unwrap().expressions;
    assert_eq!(plate.get(Place::Position(2)).unwrap().text, "twice");
}

#[test]
fn one_request_adds_a_parameter_and_uses_it() {
    let mut p = parameters();
    let ops = json!([
        {"op":"assembly_edit","document":p.document,"as":"lift",
            "edit":{"action":"add_parameter","name":"lift","expression":"9 mm"}},
        {"op":"assembly_edit","document":p.document,
            "edit":{"action":"set_expression","item":PLATE,"field":"z_mm","expression":"lift + gap"}},
        {"op":"assembly_edit","document":p.document,
            "edit":{"action":"rename_parameter","parameter":{"ref":"lift"},"name":"raise"}},
        {"op":"assembly_edit","document":p.document,
            "edit":{"action":"rename_parameter","parameter":p.gap,"name":"space"}},
        {"op":"assembly_edit","document":p.document,
            "edit":{"action":"remove_parameter","parameter":p.gap}}]);
    let (before, part) = (assembly(&p.w, p.data), p.part());
    let request = Uuid::new_v4();
    let report = p.w.batch(p.document.uuid(), &ops, false, request).unwrap();
    let results = &report["result"]["operations"];
    assert_eq!(results[2]["parameter"]["used_by"], json!([PLATE]));
    assert_eq!(
        results[4]["removed_parameter"]["replaced_by"],
        json!("(4 mm)")
    );
    let made = assembly(&p.w, p.data);
    let plate = made.instance(PLATE).unwrap();
    assert!((plate.placement.translation[2] - 13.).abs() < 1e-9);
    p.w.reopen();
    assert!(revert::committed(&p.w.project, request));
    let key = p.w.project.log().last().unwrap().key();
    p.w.undo_batch(key).unwrap();
    assert_eq!(assembly(&p.w, p.data), before);
    assert_eq!(p.part(), part);
}

#[test]
fn a_part_of_another_document_keeps_a_parameter_from_changing() {
    let mut f = Fixture::new();
    let (other, _) = f.part(0.);
    let elsewhere = f.inline_part(other);
    let (document, data) = f.document::<AssemblyModule>();
    // A merge can list a part here that lives in another document.
    f.change(
        data,
        Tx::AddInlinePart(InlinePart {
            data: elsewhere,
            name: "Elsewhere".into(),
        }),
    );
    let gap = Parameter::new("gap", "4 mm");
    f.change(data, Tx::SetParameter(gap.clone()));
    let own = Parameter::new("own", "gap + 1 mm");
    f.modeling(elsewhere, ModelingTransaction::SetParameter(own));
    f.place(data, 10, elsewhere, 0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let before = w.project.log().len();
    for edit in [
        json!({"action":"rename_parameter","parameter":gap.id,"name":"space"}),
        json!({"action":"remove_parameter","parameter":gap.id}),
    ] {
        let ops = json!([{"op":"assembly_edit","document":document,"edit":edit}]);
        let refused = w.batch(document.uuid(), &ops, false, Uuid::new_v4());
        assert!(refused.is_err(), "{ops}");
    }
    assert_eq!(w.project.log().len(), before);
}
