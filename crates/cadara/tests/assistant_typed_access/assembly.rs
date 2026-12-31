//! The commands on what an Assembly holds besides its placements and joints: each passes the
//! window and reopening, and Revert puts everything back.
use super::{
    common::{
        machine::{self, Machine, APART, BLOCK, DOOR, GEARS, HINGE, LINK, SEAT, STEPS, TURNS},
        Fixture,
    },
    revert, AssemblyModule, Error, ModelingModule, ModelingTransaction, UserId, Window,
};
use assembly_module::assembly::{Assembly, AssemblyTransaction as Tx, InlinePart, InstanceChange};
use assembly_module::number::Number as Place;
use assembly_module::pattern::InstancePatternKind;
use model_cache::ModelCache;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number as PartNumber};
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::persistent_data::PersistentData;
use project::{DataId, DocumentId, LogKey};
use serde_json::{json, Value};
use std::sync::Arc;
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

/// A grounded plate with four holes and a pin in the first one, and a pin that lies free.
struct Pinned {
    document: DocumentId,
    data: DataId,
    w: Window,
}

const PIN: Uuid = Uuid::from_u128(21);
const LOOSE: Uuid = Uuid::from_u128(22);
const HELD: Uuid = Uuid::from_u128(30);

fn pinned() -> Pinned {
    let mut f = Fixture::new();
    let (_, plate) = f.document::<ModelingModule>();
    f.bar(plate, [0., 10.], 1, ExtrudeMode::Add);
    f.drill(plate, &[(1., 0.5), (3., 0.5), (5., 0.5), (7., 0.5)], 3);
    let (_, pin) = f.part(0.);
    let own = Parameter::new("own", "1 mm");
    f.modeling(pin, ModelingTransaction::SetParameter(own.clone()));
    let (document, data) = f.document::<AssemblyModule>();
    f.place(data, 20, plate, 0.);
    f.place(data, 21, pin, 30.);
    f.place(data, 22, pin, 50.);
    for id in [PIN, LOOSE] {
        let change = InstanceChange::SetGrounded(false);
        f.change(data, Tx::EditInstance { id, change });
    }
    let set = Expression::new("2 mm", Units::default());
    let change = InstanceChange::SetOverrides([(own.id, set)].into());
    f.change(data, Tx::EditInstance { id: LOOSE, change });
    let joint = f.joined_in_hole(30, 21, (20, plate), [1., 0.5, 1.]);
    f.change(data, joint);
    f.change(data, Tx::SetParameter(Parameter::new("many", "5")));
    Pinned {
        document,
        data,
        w: Window::new(f.project().fork_replica(UserId::new())),
    }
}

impl Pinned {
    fn reverted(&mut self, edit: Value) -> Assembly {
        reverted(&mut self.w, self.document, self.data, &[edit])
    }

    fn refused(&mut self, edit: Value) {
        let ops = json!([{"op":"assembly_edit","document":self.document,"edit":edit}]);
        let refused = self
            .w
            .batch(self.document.uuid(), &ops, false, Uuid::new_v4());
        assert!(refused.is_err(), "{edit}");
    }

    /// Leaves a pattern of the free pin in the Assembly and returns its ID and its copies.
    fn row(&mut self) -> (Uuid, Vec<Uuid>) {
        let edit = json!({"action":"create_linear_pattern","items":[LOOSE],"axis":"y","count":4,"spacing_mm":5});
        deliver(&mut self.w, self.document, &[edit]);
        let made = assembly(&self.w, self.data);
        let id = made.patterns()[0].id;
        (id, made.copies_of(id).unwrap())
    }
}

#[test]
fn patterns_and_what_their_copies_become_come_back() {
    let mut p = pinned();
    let made = p.reverted(json!({"action":"create_circular_pattern","items":[LOOSE],"axis":"z","count":3,"angle_deg":-90}));
    let kind = &made.patterns()[0].kind;
    assert!(
        matches!(kind, InstancePatternKind::Circular { count: 3, angle_deg, .. } if *angle_deg == -90.)
    );
    let made = p.reverted(json!({"action":"fill_holes","items":[PIN]}));
    let kind = &made.patterns()[0].kind;
    assert_eq!(*kind, InstancePatternKind::Holes { joint: Some(HELD) });
    p.refused(json!({"action":"fill_holes","items":[LOOSE]}));

    let (row, copies) = p.row();
    assert_eq!(copies.len(), 3);
    let own = |edit: &str| json!({"action":edit,"pattern":row});
    let made = p.reverted(
        json!({"action":"edit_pattern","pattern":row,"axis":"x","count":6,"spacing_mm":7,
        "items":[LOOSE, PIN]}),
    );
    let pattern = made.pattern(row).unwrap();
    assert_eq!(pattern.parts, [LOOSE, PIN]);
    assert!(
        matches!(pattern.kind, InstancePatternKind::Linear { count: 6, spacing, .. } if spacing == 7.)
    );
    let made = p.reverted(own("flip_pattern"));
    assert!(made.pattern(row).unwrap().kind.axis().unwrap().flip);
    p.reverted(json!({"action":"rename_pattern","pattern":row,"name":" Row "}));
    p.reverted(json!({"action":"change_pattern_kind","pattern":row,"kind":"circular"}));
    p.reverted(json!({"action":"set_expression","item":row,"field":"count","expression":"many"}));
    p.reverted(own("remove_pattern"));
    p.reverted(json!({"action":"leave_out_copies","pattern":row,"copies":[copies[1]]}));

    // The copies take the override of the placement along.
    let made = p.reverted(json!({"action":"take_out_copy","pattern":row,"copy":copies[0]}));
    let set = &made.instance(LOOSE).unwrap().overrides;
    assert_eq!(&made.instance(copies[0]).unwrap().overrides, set);
    let made = p.reverted(own("break_up_pattern"));
    assert!(made.patterns().is_empty());
    assert!(copies.iter().all(|id| made.instance(*id).is_some()));

    p.refused(json!({"action":"leave_out_copies","pattern":row,"copies":copies}));
    p.refused(json!({"action":"take_out_copy","pattern":row,"copy":PIN}));
    p.refused(json!({"action":"edit_pattern","pattern":row,"angle_deg":90}));
    p.refused(json!({"action":"edit_pattern","pattern":row,"items":[row]}));
    p.refused(json!({"action":"create_linear_pattern","items":[LOOSE],"axis":"x","count":101,"spacing_mm":2}));
    p.refused(own("restore_copies"));
    deliver(
        &mut p.w,
        p.document,
        &[json!({"action":"leave_out_copies","pattern":row,"copies":[copies[1]]})],
    );
    let made = p.reverted(own("restore_copies"));
    assert!(made.pattern(row).unwrap().skipped.is_empty());
}

#[test]
fn a_pin_taken_out_of_its_hole_keeps_its_joint() {
    let mut p = pinned();
    deliver(
        &mut p.w,
        p.document,
        &[json!({"action":"fill_holes","items":[PIN]})],
    );
    let row = assembly(&p.w, p.data).patterns()[0].id;
    let made = p.reverted(json!({"action":"break_up_pattern","pattern":row}));
    assert_eq!((made.instances().len(), made.joints().len()), (6, 4));
    let copy = made.instances().last().unwrap().id;
    let made = p.reverted(json!({"action":"take_out_copy","pattern":row,"copy":copy}));
    assert_eq!((made.instances().len(), made.joints().len()), (4, 2));
    assert_eq!(made.pattern(row).unwrap().skipped.len(), 1);
}

#[test]
fn one_request_makes_a_pattern_and_goes_on_with_it() {
    let mut p = pinned();
    let op = |edit: Value| json!({"op":"assembly_edit","document":p.document.uuid(),"edit":edit});
    let mut create = op(
        json!({"action":"create_linear_pattern","items":[LOOSE],"axis":"x","count":3,"spacing_mm":4}),
    );
    create["as"] = json!("row");
    let row = json!({"ref":"row"});
    let ops = json!([
        create,
        op(json!({"action":"edit_pattern","pattern":row,"count":4})),
        op(
            json!({"action":"set_expression","item":row,"field":"spacing_mm","expression":"many * 2 mm"})
        ),
        op(
            json!({"action":"create_linear_pattern","items":[row, PIN],"axis":"y","count":2,"spacing_mm":9})
        ),
    ]);
    let before = assembly(&p.w, p.data);
    let report =
        p.w.batch(p.document.uuid(), &ops, false, Uuid::new_v4())
            .unwrap();
    let results = &report["result"]["operations"];
    assert_eq!(results[1]["pattern"]["copies"], json!(3));
    assert_eq!(results[2]["formula"]["value"], json!(10.));
    // The free pin with its three copies and the pin in the hole.
    assert_eq!(results[3]["pattern"]["copies"], json!(5));
    let key = p.w.project.log().last().unwrap().key();
    p.w.undo_batch(key).unwrap();
    assert_eq!(assembly(&p.w, p.data), before);
}

#[test]
fn revert_keeps_a_pattern_the_designer_goes_on_with() {
    let edit = json!({"action":"create_linear_pattern","items":[LOOSE],"axis":"y","count":4,"spacing_mm":5});
    let mut p = pinned();
    let (_, copies) = p.row();
    let key = p.w.project.log().last().unwrap().key();
    // A joint on a copy, which no placement has the ID of.
    let view = p.w.view();
    let stored = view.open_data_by_id::<AssemblyModule>(p.data).unwrap();
    let mut joint = stored.persistent.joint(HELD).unwrap().clone();
    joint.id = Uuid::new_v4();
    joint.first.as_mut().unwrap().instance = copies[0];
    p.w.manual(&stored, Tx::AddJoint(joint));
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale));

    let mut p = pinned();
    let key = deliver(&mut p.w, p.document, &[edit]);
    let mut other = assembly(&p.w, p.data).patterns()[0].clone();
    other.id = Uuid::new_v4();
    other.parts = vec![PIN];
    let view = p.w.view();
    let stored = view.open_data_by_id::<AssemblyModule>(p.data).unwrap();
    p.w.manual(&stored, Tx::AddPattern(other.clone()));
    p.w.undo_batch(key).unwrap();
    assert_eq!(assembly(&p.w, p.data).patterns(), [other]);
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

/// The volume of the part inside as it is placed, 1 mm wide and deep and `gap / 2` high.
fn volume(p: &Parameters) -> f64 {
    let cache = ModelCache::new(modules::kinds());
    let built = design_tools::assembly_edit::build(&cache, &Arc::new(p.w.view()), p.data).unwrap();
    let mut placed = built.model.occurrences.iter();
    let leg = placed.find(|occurrence| occurrence.id == LEG).unwrap();
    leg.source.shape.volume()
}

#[test]
fn revert_of_a_rename_never_changes_a_size() {
    let renamed = || {
        let mut p = parameters();
        let rename = json!({"action":"rename_parameter","parameter":p.gap,"name":"space"});
        let key = deliver(&mut p.w, p.document, &[rename]);
        assert!((volume(&p) - 2.).abs() < 1e-9);
        (p, key)
    };
    let add = |p: &mut Parameters, name: &str, text: &str| {
        let view = p.w.view();
        let part = view.open_data_by_id::<ModelingModule>(p.inside).unwrap();
        let set = ModelingTransaction::SetParameter(Parameter::new(name, text));
        p.w.manual(&part, set);
    };
    // The part has a `gap` of its own by now, which its depth would read, or reads the new name.
    for (name, text) in [("gap", "1 mm"), ("late", "space")] {
        let (mut p, key) = renamed();
        add(&mut p, name, text);
        let stored = (assembly(&p.w, p.data), p.part());
        let length = p.w.project.log().len();
        assert_eq!(p.w.undo_batch(key), Err(Error::Stale), "{name} = {text}");
        assert_eq!(p.w.project.log().len(), length);
        assert_eq!((assembly(&p.w, p.data), p.part()), stored);
        assert!((volume(&p) - 2.).abs() < 1e-9);
    }
    // What reads neither name keeps nothing from going back.
    let (mut p, key) = renamed();
    add(&mut p, "late", "own * 2");
    p.w.undo_batch(key).unwrap();
    assert_eq!(texts(&p.part()), ["gap / 4", "own * 2", "gap / 2"]);
    assert!((volume(&p) - 2.).abs() < 1e-9);
}

#[test]
fn revert_of_a_rename_sees_a_part_that_reads_the_name_since() {
    // Nothing in the part reads `depth` when the assistant renames it, so the part gets no write.
    let mut p = parameters();
    let add = json!({"action":"add_parameter","name":"depth","expression":"3 mm"});
    deliver(&mut p.w, p.document, &[add]);
    let table = assembly(&p.w, p.data);
    let depth = table.parameters().iter().find(|p| p.name == "depth");
    let rename = json!({"action":"rename_parameter","parameter":depth.unwrap().id,"name":"high"});
    let key = deliver(&mut p.w, p.document, &[rename]);
    let view = p.w.view();
    let part = view.open_data_by_id::<ModelingModule>(p.inside).unwrap();
    let high = ModelingTransaction::SetExpression {
        step_id: CUBE,
        input: Input::Number(PartNumber::Depth),
        expression: Some(Expression::new("high", Units::default())),
        settled: None,
    };
    p.w.manual(&part, high);
    assert!((volume(&p) - 3.).abs() < 1e-9);
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale));
    assert!((volume(&p) - 3.).abs() < 1e-9);
}

#[test]
fn revert_keeps_a_parameter_another_one_reads_by_now() {
    let mut p = parameters();
    let add = json!({"action":"add_parameter","name":"depth","expression":"3 mm"});
    let key = deliver(&mut p.w, p.document, &[add]);
    let view = p.w.view();
    let stored = view.open_data_by_id::<AssemblyModule>(p.data).unwrap();
    let reader = Parameter::new("reader", "depth * 2");
    p.w.manual(&stored, Tx::SetParameter(reader));
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale));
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

struct Moving {
    machine: Machine,
    w: Window,
}

fn moving() -> Moving {
    let mut f = Fixture::new();
    let machine = f.machine();
    let w = Window::new(f.project().fork_replica(UserId::new()));
    Moving { machine, w }
}

impl Moving {
    fn stored(&self) -> Assembly {
        assembly(&self.w, self.machine.data)
    }

    fn run(&mut self, edits: &[Value]) -> LogKey {
        deliver(&mut self.w, self.machine.document, edits)
    }

    fn reverted(&mut self, edits: &[Value]) -> Assembly {
        reverted(&mut self.w, self.machine.document, self.machine.data, edits)
    }

    fn refused(&mut self, edit: Value) {
        let document = self.machine.document;
        let ops = json!([{"op":"assembly_edit","document":document,"edit":edit}]);
        let refused = self.w.batch(document.uuid(), &ops, false, Uuid::new_v4());
        assert!(refused.is_err(), "{edit}");
    }

    /// What the only edit of a request answers, taken back again.
    fn answer(&mut self, edit: &Value) -> Value {
        let document = self.machine.document;
        let ops = json!([{"op":"assembly_edit","document":document,"edit":edit}]);
        let report = self
            .w
            .batch(document.uuid(), &ops, false, Uuid::new_v4())
            .unwrap_or_else(|e| panic!("{edit}: {e:?}"));
        let key = self.w.project.log().last().unwrap().key();
        self.w.undo_batch(key).unwrap();
        report["result"]["operations"][0].clone()
    }
}

fn flexible(flexible: bool) -> Value {
    json!({"action":"set_flexible","instance":DOOR,"flexible":flexible})
}

fn swung(angle: f64) -> Value {
    json!({"action":"set_position","instance":DOOR,"joint":HINGE,"field":"angle_deg","value":angle})
}

fn positions(assembly: &Assembly) -> Option<Vec<Option<f64>>> {
    let door = assembly.instance(DOOR).unwrap().flexible.as_ref()?;
    Some(door.iter().map(|at| at.angle_deg).collect())
}

#[test]
fn a_flexible_door_and_where_it_stands_come_back() {
    let mut m = moving();
    m.refused(swung(75.));
    m.refused(json!({"action":"set_flexible","instance":BLOCK,"flexible":true}));
    let made = m.reverted(&[flexible(true)]);
    assert_eq!(positions(&made), Some(vec![]));
    let made = m.reverted(&[flexible(true), swung(75.)]);
    assert_eq!(positions(&made), Some(vec![Some(75.)]));

    m.run(&[flexible(true), swung(75.)]);
    let answer = m.answer(&swung(45.));
    let number = &answer["position"]["numbers"][0];
    assert_eq!(number["document"], json!(30.));
    assert_eq!(number["set"], json!(45.));
    assert!((number["reached"].as_f64().unwrap() - 45.).abs() < 1e-6);
    let reset =
        json!({"action":"reset_position","instance":DOOR,"joint":HINGE,"field":"angle_deg"});
    let made = m.reverted(&[reset]);
    assert_eq!(positions(&made), Some(vec![]));
    // The positions go with the switch and come back with it.
    let made = m.reverted(&[flexible(false)]);
    assert_eq!(positions(&made), None);
    assert_eq!(positions(&m.stored()), Some(vec![Some(75.)]));
    m.refused(json!({"action":"set_position","instance":DOOR,"joint":HINGE,"field":"offset_mm","value":4}));
    m.refused(json!({"action":"set_position","instance":DOOR,"path":[DOOR],"joint":HINGE,"field":"angle_deg","value":4}));
}

#[test]
fn a_door_inside_a_cabinet_swings_for_one_placement() {
    let mut f = Fixture::new();
    let (_, cube) = f.part(0.);
    let door = f.door(cube);
    let cabinet = f.assembly();
    let inner = Uuid::from_u128(7);
    f.stand(cabinet, inner, door, 0., false);
    f.make_flexible(cabinet, inner);
    let (document, data) = f.document::<AssemblyModule>();
    f.stand(data, DOOR, cabinet, 0., false);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let inside = json!({"action":"set_position","instance":DOOR,"path":[inner],"joint":HINGE,"field":"angle_deg","value":60});
    let made = reverted(&mut w, document, data, &[flexible(true), inside]);
    assert_eq!(positions(&made), Some(vec![Some(60.)]));
    let placed = made.instance(DOOR).unwrap().flexible.clone().unwrap();
    assert_eq!(placed.iter().next().unwrap().path, [inner]);
}

#[test]
fn a_joint_on_a_door_keeps_its_place_through_the_switch() {
    let mut m = moving();
    let on_door = json!({"action":"create_joint","first":machine::LEG,"second":DOOR,"kind":"rigid","axis":"z","flip":false});
    m.run(&[on_door]);
    m.reverted(&[flexible(true)]);
    m.run(&[flexible(true), swung(75.)]);
    m.reverted(&[swung(10.)]);
    m.reverted(&[flexible(false)]);
}

#[test]
fn linked_gears_come_back() {
    let mut m = moving();
    let per = |assembly: &Assembly| {
        let link = assembly.motion_link(LINK).unwrap();
        link.motion.both().unwrap().map(|side| side.per)
    };
    let made = m.reverted(&[json!({"action":"edit_link","link":LINK,"side":"second","per":2.5})]);
    assert_eq!(per(&made), [1., 2.5]);
    m.refused(json!({"action":"edit_link","link":LINK,"side":"first","field":"offset_mm"}));
    let teeth = json!({"action":"use_teeth","link":LINK});
    let made = m.reverted(std::slice::from_ref(&teeth));
    assert_eq!(per(&made), [40., 20.]);
    assert_eq!(made.motion_link(LINK).unwrap().motion.teeth, Some([20, 40]));
    let answer = m.answer(&teeth);
    let gears = &answer["motion_link"]["gears"];
    assert_eq!(gears["teeth"], json!([20, 40]));
    assert_eq!(gears["ratio"], json!("from_teeth"));
    assert_eq!(gears["interlocked"], json!(false));

    let interlock = json!({"action":"interlock_teeth","link":LINK});
    let made = m.reverted(&[teeth.clone(), interlock.clone()]);
    let turned = TURNS.map(|joint| made.joint(joint).unwrap().angle_deg);
    assert_ne!(turned, [0., 0.]);
    m.run(&[teeth]);
    let answer = m.answer(&interlock);
    assert_eq!(answer["motion_link"]["gears"]["interlocked"], json!(true));
}

#[test]
fn a_link_takes_the_other_motion_of_a_joint() {
    let mut m = moving();
    let slide = |id: Uuid| json!({"action":"change_joint_kind","joint":id,"kind":"cylindrical"});
    m.run(&TURNS.map(slide));
    let edit = json!({"action":"edit_link","link":LINK,"side":"first","field":"offset_mm","per":4});
    let made = m.reverted(&[edit]);
    let first = made.motion_link(LINK).unwrap().motion.sides[0].unwrap();
    assert_eq!((first.number, first.per), (Place::Offset, 4.));
    assert!(made.instance(GEARS[0]).is_some());
}

#[test]
fn an_edge_goes_to_its_other_face_and_back() {
    let mut m = moving();
    let other = json!({"action":"other_face","joint":SEAT,"side":"first"});
    let face = |assembly: &Assembly| {
        let snap = assembly.joint(SEAT).unwrap().first.clone().unwrap();
        snap.on.map(|on| format!("{on:?}"))
    };
    let made = m.reverted(std::slice::from_ref(&other));
    assert_ne!(face(&made), face(&m.stored()));
    m.run(std::slice::from_ref(&other));
    let made = m.reverted(&[other]);
    assert_ne!(face(&made), face(&m.stored()));
    m.refused(json!({"action":"other_face","joint":SEAT,"side":"second"}));
}

#[test]
fn whole_exploded_views_come_back() {
    let mut m = moving();
    let made = m.reverted(&[json!({"action":"duplicate_explosion","explosion":APART})]);
    let [apart, copy] = made.explosions() else {
        panic!("a view and its copy");
    };
    assert_ne!(copy.name, apart.name);
    assert_eq!(copy.steps.len(), 2);
    assert!(copy.steps.iter().all(|step| !STEPS.contains(&step.id)));

    let first =
        json!({"action":"reorder_step","explosion":APART,"step":STEPS[1],"before":STEPS[0]});
    let made = m.reverted(&[first]);
    let order = |assembly: &Assembly| -> Vec<Uuid> {
        let view = assembly.explosion(APART).unwrap();
        view.steps.iter().map(|step| step.id).collect()
    };
    assert_eq!(order(&made), [STEPS[1], STEPS[0]]);
    let made = m.reverted(&[json!({"action":"reorder_step","explosion":APART,"step":STEPS[0]})]);
    assert_eq!(order(&made), [STEPS[1], STEPS[0]]);
    m.refused(json!({"action":"reorder_step","explosion":APART,"step":STEPS[0],"before":STEPS[0]}));
    m.refused(json!({"action":"reorder_step","explosion":APART,"step":STEPS[0],"before":LINK}));

    let suggest = json!({"action":"suggest_explosion","name":" Suggested "});
    let made = m.reverted(std::slice::from_ref(&suggest));
    let view = made.explosions().last().unwrap();
    assert_eq!(view.name, "Suggested");
    assert!(!view.steps.is_empty());
    let answer = m.answer(&suggest);
    let steps = answer["step_ids"].as_array().unwrap();
    assert_eq!(json!(steps.len()), answer["step_count"]);
}

#[test]
fn a_part_modeled_inside_is_placed_and_named() {
    let mut m = moving();
    let leg = m.machine.leg.uuid();
    let place = json!({"action":"place_inline","inline_part":leg,"translation_mm":[0,60,0],"rotation_deg":[0,0,90]});
    let made = m.reverted(std::slice::from_ref(&place));
    let placed = made.instances().last().unwrap();
    assert_eq!(placed.source, m.machine.leg);
    assert_eq!(placed.placement.translation, [0., 60., 0.]);
    let rename = json!({"action":"rename_inline","inline_part":leg,"name":" Foot "});
    let made = m.reverted(std::slice::from_ref(&rename));
    assert_eq!(made.parts()[0].name, "Foot");
    let answer = m.answer(&rename);
    assert_eq!(answer["inline_part"]["name"], json!("Foot"));
    assert_eq!(answer["inline_part"]["placements"], json!(1));
    // The part itself stays as it is.
    let before = m.w.project.log().len();
    let door = m.machine.door.uuid();
    m.refused(json!({"action":"rename_inline","inline_part":door,"name":"Gate"}));
    m.refused(json!({"action":"place_inline","inline_part":door,"translation_mm":[0,0,0],"rotation_deg":[0,0,0]}));
    m.refused(json!({"action":"rename_inline","inline_part":leg,"name":"  "}));
    assert_eq!(m.w.project.log().len(), before);

    // One request places it and joins what it placed.
    let op = |edit: Value| json!({"op":"assembly_edit","document":m.machine.document,"edit":edit});
    let mut placed = op(place);
    placed["as"] = json!("second");
    let joint = json!({"action":"create_joint","first":{"ref":"second"},"second":machine::LEG,"kind":"rigid","axis":"z","flip":false});
    let ops = json!([placed, op(joint), op(rename)]);
    let before = m.stored();
    m.w.batch(m.machine.document.uuid(), &ops, false, Uuid::new_v4())
        .unwrap();
    let key = m.w.project.log().last().unwrap().key();
    m.w.undo_batch(key).unwrap();
    assert_eq!(m.stored(), before);
}

#[test]
fn a_part_of_another_document_is_neither_placed_nor_renamed() {
    let mut f = Fixture::new();
    let (other, _) = f.part(0.);
    let elsewhere = f.inline_part(other);
    let (document, data) = f.document::<AssemblyModule>();
    let name = "Elsewhere".into();
    f.change(
        data,
        Tx::AddInlinePart(InlinePart {
            data: elsewhere,
            name,
        }),
    );
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let part = elsewhere.uuid();
    for edit in [
        json!({"action":"rename_inline","inline_part":part,"name":"Mine"}),
        json!({"action":"place_inline","inline_part":part,"translation_mm":[0,0,0],"rotation_deg":[0,0,0]}),
    ] {
        let ops = json!([{"op":"assembly_edit","document":document,"edit":edit}]);
        let refused = w.batch(document.uuid(), &ops, false, Uuid::new_v4());
        assert!(refused.is_err(), "{ops}");
    }
}

#[test]
fn revert_leaves_what_the_designer_did_since() {
    // A name typed after the one of the request stays.
    let mut m = moving();
    let leg = m.machine.leg;
    let key = m.run(&[json!({"action":"rename_inline","inline_part":leg.uuid(),"name":"Foot"})]);
    let view = m.w.view();
    let stored = view
        .open_data_by_id::<AssemblyModule>(m.machine.data)
        .unwrap();
    m.w.manual(
        &stored,
        Tx::RenameInlinePart {
            data: leg,
            name: "Own".into(),
        },
    );
    assert_eq!(m.w.undo_batch(key), Err(Error::Stale));
    assert_eq!(m.stored().parts()[0].name, "Own");

    let mut m = moving();
    let before = m.stored();
    let key = m.run(&[flexible(true), swung(75.)]);
    let view = m.w.view();
    let stored = view
        .open_data_by_id::<AssemblyModule>(m.machine.data)
        .unwrap();
    m.w.manual(&stored, Tx::SetParameter(Parameter::new("own", "1 mm")));
    m.w.undo_batch(key).unwrap();
    assert_eq!(m.stored().instances(), before.instances());
    assert_eq!(m.stored().parameters().iter().count(), 1);
}
