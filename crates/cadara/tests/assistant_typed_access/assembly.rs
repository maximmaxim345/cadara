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
use modeling_module::expression::{
    parameter_value, Expression, Parameter, ParameterOverrides, Units,
};
use modeling_module::number::{Input, Number as PartNumber};
use modeling_module::operation::extrude::{ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::sketch::{DistanceAxis, SketchChange, SketchConstraint};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::PersistentData;
use module::DataSection;
use project::{DataId, DocumentId, LogKey};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

pub(super) fn assembly(w: &Window, data: DataId) -> Assembly {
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
        self.reverted_all(&[edit])
    }

    fn reverted_all(&mut self, edits: &[Value]) -> Assembly {
        reverted(&mut self.w, self.document, self.data, edits)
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
fn an_edit_that_asks_for_what_is_there_does_not_stop_the_others() {
    let mut p = pinned();
    let named = |instance: Uuid, name: &str| json!({"action":"rename_instance","instance":instance,"name":name});
    let same = named(LOOSE, "Spare");
    let made = p.reverted_all(&[same.clone(), same.clone()]);
    assert_eq!(made.instance(LOOSE).unwrap().name, "Spare");

    // The first one changes nothing and says so.
    deliver(&mut p.w, p.document, std::slice::from_ref(&same));
    let document = p.document;
    let op = |edit: &Value| json!({"op":"assembly_edit","document":document,"edit":edit});
    let other = op(&named(PIN, "Other"));
    let ops = json!([op(&same), other]);
    let answer = p.w.batch(document.uuid(), &ops, true, Uuid::new_v4());
    let rows = answer.unwrap()["result"]["operations"].clone();
    assert_eq!(rows[0]["unchanged"], json!(true), "{rows}");
    assert!(rows[0]["message"].is_string());
    assert!(rows[1]["unchanged"].is_null());

    // On its own there is nothing to save, and a name needs something to stand for.
    let mut stands = op(&same);
    stands["as"] = json!("spare");
    let before = p.w.project.log_len();
    for (ops, index) in [(json!([op(&same)]), 0), (json!([other, stands]), 1)] {
        let refused = p.w.batch(document.uuid(), &ops, false, Uuid::new_v4());
        assert!(
            matches!(&refused, Err(Error::Operation { index: at, .. }) if *at == index),
            "{refused:?}"
        );
    }
    assert_eq!(p.w.project.log_len(), before);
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
pub(super) struct Parameters {
    pub document: DocumentId,
    pub data: DataId,
    pub inside: DataId,
    pub gap: Uuid,
    pub w: Window,
}

pub(super) const PLATE: Uuid = Uuid::from_u128(10);
pub(super) const LEG: Uuid = Uuid::from_u128(11);
/// The extrude of the part inside.
pub(super) const CUBE: Uuid = Uuid::from_u128(2);
/// The sketch it extrudes.
pub(super) const SKETCH: Uuid = Uuid::from_u128(1);

pub(super) fn parameters() -> Parameters {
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
    pub fn part(&self) -> PersistentData {
        let view = self.w.view();
        let part = view.open_data_by_id::<ModelingModule>(self.inside);
        part.unwrap().persistent.clone()
    }

    /// Changes the Assembly like its panels do.
    pub fn around(&mut self, change: Tx) {
        let view = self.w.view();
        let stored = view.open_data_by_id::<AssemblyModule>(self.data).unwrap();
        self.w.manual(&stored, change);
    }

    /// Sets what [`LEG`] gives the parameters of its part.
    pub fn set_overrides(&mut self, values: ParameterOverrides) {
        let change = InstanceChange::SetOverrides(values);
        self.around(Tx::EditInstance { id: LEG, change });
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
pub(super) fn texts(part: &PersistentData) -> Vec<&str> {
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
fn a_removed_parameter_leaves_a_part_the_digits_it_built_with() {
    let mut p = parameters();
    let edit = json!({"action":"edit_parameter","parameter":p.gap,"expression":"10 mm / 7"});
    deliver(&mut p.w, p.document, &[edit]);
    let remove = json!({"action":"remove_parameter","parameter":p.gap});
    let (made, part) = p.reverted(std::slice::from_ref(&remove));
    let twice = made.parameters().iter().find(|p| p.name == "twice");
    let exact = "(1.4285714285714286 mm) * 2";
    assert_eq!(twice.unwrap().expression.text, exact);
    // A number reading no name any more keeps its value alone.
    assert_eq!(texts(&part), ["(1.428571429 mm) / 4"]);
    let ModelingOperation::Extrude(cube) = &(part.steps().iter())
        .find(|step| step.id == CUBE)
        .unwrap()
        .operation
    else {
        panic!("the cube is an Extrude");
    };
    let half = 1.428_571_429 / 2.;
    assert_eq!(cube.extent, ExtrudeExtent::Blind { depth: half });
    let overrides = &made.instance(LEG).unwrap().overrides;
    assert!(overrides
        .values()
        .all(|e| e.text == "(1.428571429 mm) + 2 mm"));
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
    // No step uses it yet, so no build fails when it loses what it reads.
    let late = ModelingTransaction::SetParameter(Parameter::new("late", "high"));
    p.w.manual(&part, late);
    let late = |p: &Parameters| {
        let outer = model_cache::outer_parameters(&p.w.view(), p.inside);
        let part = p.part();
        let value = parameter_value("late", &part.parameters().scoped(&outer));
        value.map(|value| value.value)
    };
    assert_eq!(late(&p), Ok(3.));
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale));
    assert_eq!(late(&p), Ok(3.));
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

/// Runs each of `edits` as a preview whose plan [`super::forged::assembly`] forges first.
pub(super) fn forged(w: &mut Window, document: DocumentId, edits: &[Value]) {
    for edit in edits {
        let ops = json!([{"op":"assembly_edit","document":document,"edit":edit}]);
        super::forged::ask(document.uuid());
        w.batch(document.uuid(), &ops, true, Uuid::new_v4())
            .unwrap_or_else(|e| panic!("{edit}: {e:?}"));
    }
}

#[test]
fn only_the_exact_plan_of_a_command_on_moving_parts_passes() {
    let mut m = moving();
    let document = m.machine.document;
    let edits = [
        flexible(true),
        json!({"action":"edit_link","link":LINK,"side":"second","per":2.5}),
        json!({"action":"use_teeth","link":LINK}),
        json!({"action":"other_face","joint":SEAT,"side":"first"}),
        json!({"action":"move","instance":DOOR,"translation_mm":[200,20,0],"rotation_deg":[0,0,0]}),
        json!({"action":"place_inline","inline_part":m.machine.leg.uuid(),"translation_mm":[0,60,0],"rotation_deg":[0,0,0]}),
    ];
    forged(&mut m.w, document, &edits);
    m.run(&[flexible(true)]);
    forged(&mut m.w, document, &[swung(75.), flexible(false)]);
}

#[test]
fn only_the_exact_plan_of_a_command_on_a_pattern_passes() {
    let mut p = pinned();
    let create = json!({"action":"create_linear_pattern","items":[LOOSE],"axis":"x","count":3,"spacing_mm":4});
    forged(&mut p.w, p.document, &[create]);
    let (row, copies) = p.row();
    let edits = [
        json!({"action":"edit_pattern","pattern":row,"count":6,"spacing_mm":7}),
        json!({"action":"leave_out_copies","pattern":row,"copies":[copies[1]]}),
        json!({"action":"take_out_copy","pattern":row,"copy":copies[0]}),
        json!({"action":"break_up_pattern","pattern":row}),
        json!({"action":"remove_pattern","pattern":row}),
        json!({"action":"set_expression","item":row,"field":"count","expression":"many"}),
    ];
    forged(&mut p.w, p.document, &edits);
}

#[test]
fn only_the_exact_plan_of_a_command_on_a_formula_passes() {
    let mut p = parameters();
    let edits = [
        json!({"action":"set_expression","item":PLATE,"field":"z_mm","expression":"gap"}),
        json!({"action":"clear_expression","item":LEG,"field":"y_mm"}),
        json!({"action":"add_parameter","name":"depth","expression":"gap / 2"}),
        json!({"action":"edit_parameter","parameter":p.gap,"expression":"6 mm"}),
        json!({"action":"rename_parameter","parameter":p.gap,"name":"space"}),
        json!({"action":"remove_parameter","parameter":p.gap}),
    ];
    forged(&mut p.w, p.document, &edits);
}

#[test]
fn a_parameter_raises_no_count_past_what_a_command_sets() {
    let mut p = pinned();
    let (row, _) = p.row();
    let many = assembly(&p.w, p.data)
        .parameters()
        .iter()
        .next()
        .unwrap()
        .id;
    let formula = json!({"action":"set_expression","item":row,"field":"count","expression":"many"});
    deliver(&mut p.w, p.document, &[formula]);
    let edit = |value: &str| json!({"action":"edit_parameter","parameter":many,"expression":value});
    let ops = json!([{"op":"assembly_edit","document":p.document,"edit":edit("101")}]);
    let refused = p.w.batch(p.document.uuid(), &ops, false, Uuid::new_v4());
    let refused = format!("{:?}", refused.unwrap_err());
    assert!(refused.contains("more than 100 places"), "{refused}");
    let made = p.reverted(edit("6"));
    assert_eq!(made.copies_of(row).unwrap().len(), 5);
}

#[test]
fn a_refused_parameter_says_why() {
    let mut p = parameters();
    for (edit, reason) in [
        (
            json!({"action":"add_parameter","name":"twice","expression":"1 mm"}),
            "already has",
        ),
        (
            json!({"action":"rename_parameter","parameter":p.gap,"name":"twice"}),
            "already has",
        ),
        (
            json!({"action":"add_parameter","name":"a b","expression":"1 mm"}),
            "starts with a letter",
        ),
        (
            json!({"action":"add_parameter","name":"mm","expression":"1 mm"}),
            "starts with a letter",
        ),
        (
            json!({"action":"edit_parameter","parameter":p.gap,"expression":"4 deg"}),
            "would measure something else",
        ),
    ] {
        let ops = json!([{"op":"assembly_edit","document":p.document,"edit":edit}]);
        let refused = p.w.batch(p.document.uuid(), &ops, false, Uuid::new_v4());
        let refused = format!("{:?}", refused.unwrap_err());
        assert!(refused.contains(reason), "{edit}: {refused}");
    }
}

/// [`parameters`] with a dimension in the sketch of the part inside that read `gap` and is gone.
/// Returns what brings it back.
fn with_a_deleted_dimension() -> (Parameters, ModelingTransaction) {
    let mut p = parameters();
    let view = p.w.view();
    let part = view.open_data_by_id::<ModelingModule>(p.inside).unwrap();
    let step = part
        .persistent
        .steps()
        .iter()
        .find(|step| step.id == SKETCH);
    let step = step.unwrap();
    let ModelingOperation::Sketch(sketch) = &step.operation else {
        unreachable!("the cube starts with a sketch");
    };
    let constraint = SketchConstraint::Distance {
        a: sketch.points[0].0,
        b: sketch.points[1].0,
        value: 1.,
        axis: DistanceAxis::Aligned,
    };
    let edit = |change| ModelingTransaction::Edit {
        step_id: step.id,
        change: ModelingChange::Sketch(change),
    };
    let back = edit(SketchChange::AddConstraint {
        id: GONE,
        constraint,
    });
    let reads = ModelingTransaction::SetExpression {
        step_id: step.id,
        input: Input::Dimension(GONE),
        expression: Some(Expression::new("gap / 4", Units::default())),
        settled: None,
    };
    let delete = edit(SketchChange::DeleteConstraint { id: GONE });
    for change in [back.clone(), reads, delete] {
        let view = p.w.view();
        let part = view.open_data_by_id::<ModelingModule>(p.inside).unwrap();
        p.w.manual(&part, change);
    }
    assert_eq!(texts(&p.part()), ["gap / 4", "gap / 4", "gap / 2"]);
    (p, back)
}

const GONE: Uuid = Uuid::from_u128(900);

/// [`parameters`] whose part inside reads `gap` only in the formula kept of a deleted dimension and
/// has a parameter `space` of its own.
pub(super) fn with_a_kept_formula() -> Parameters {
    let (mut p, _) = with_a_deleted_dimension();
    let part = p.part();
    let own = Parameter {
        expression: Expression::new("1 mm", Units::default()),
        ..part.parameters().iter().next().unwrap().clone()
    };
    let depth = ModelingTransaction::SetExpression {
        step_id: CUBE,
        input: Input::Number(PartNumber::Depth),
        expression: None,
        settled: None,
    };
    let mine = ModelingTransaction::SetParameter(Parameter::new("space", "9 mm"));
    let changes = [ModelingTransaction::SetParameter(own), depth, mine];
    typed_by_hand(&mut p.w, p.inside, changes);
    p.set_overrides(ParameterOverrides::new());
    assert_eq!(texts(&p.part()), ["1 mm", "9 mm", "gap / 4"]);
    p
}

#[test]
fn a_rename_leaves_a_kept_formula_that_would_find_a_parameter_of_the_part() {
    let mut p = with_a_kept_formula();
    let rename = json!({"action":"rename_parameter","parameter":p.gap,"name":"space"});
    let (_, part) = p.reverted(&[rename]);
    assert_eq!(part, p.part(), "the part keeps its formula");
}

#[test]
fn the_formula_of_a_deleted_dimension_follows_its_parameter() {
    let (mut p, back) = with_a_deleted_dimension();
    let edit = json!({"action":"edit_parameter","parameter":p.gap,"expression":"6 mm"});
    p.reverted(&[edit]);
    let remove = json!({"action":"remove_parameter","parameter":p.gap});
    let (_, part) = p.reverted(std::slice::from_ref(&remove));
    assert!(texts(&part).iter().all(|text| !text.contains("gap")));
    let rename = json!({"action":"rename_parameter","parameter":p.gap,"name":"space"});
    let (_, part) = p.reverted(std::slice::from_ref(&rename));
    assert_eq!(texts(&part), ["space / 4", "space / 4", "space / 2"]);
    forged(&mut p.w, p.document, &[rename.clone(), remove]);

    // The dimension comes back and reads the parameter by its new name.
    deliver(&mut p.w, p.document, &[rename]);
    let view = p.w.view();
    let part = view.open_data_by_id::<ModelingModule>(p.inside).unwrap();
    p.w.manual(&part, back);
    let part = p.part();
    let sketch = part.steps().iter().find(|step| step.id == SKETCH);
    assert_eq!(
        sketch
            .unwrap()
            .formula(&Input::Dimension(GONE))
            .unwrap()
            .text,
        "space / 4"
    );
    assert!((volume(&p) - 2.).abs() < 1e-9);
}

#[test]
fn a_part_with_nothing_but_the_formula_of_a_deleted_dimension_follows_too() {
    let (mut p, _) = with_a_deleted_dimension();
    let view = p.w.view();
    let part = view.open_data_by_id::<ModelingModule>(p.inside).unwrap();
    let own = part.persistent.parameters().iter().next().unwrap();
    let own = Parameter {
        expression: Expression::new("1 mm", Units::default()),
        ..own.clone()
    };
    let depth = ModelingTransaction::SetExpression {
        step_id: CUBE,
        input: Input::Number(PartNumber::Depth),
        expression: None,
        settled: None,
    };
    for change in [ModelingTransaction::SetParameter(own), depth] {
        let view = p.w.view();
        let part = view.open_data_by_id::<ModelingModule>(p.inside).unwrap();
        p.w.manual(&part, change);
    }
    assert_eq!(texts(&p.part()), ["1 mm", "gap / 4"]);
    let rename = json!({"action":"rename_parameter","parameter":p.gap,"name":"space"});
    let (_, part) = p.reverted(&[rename]);
    assert_eq!(texts(&part), ["1 mm", "space / 4"]);
    let remove = json!({"action":"remove_parameter","parameter":p.gap});
    p.reverted(&[remove]);
}

/// Applies `changes` to the part `data` as the designer does.
pub(super) fn typed_by_hand(
    w: &mut Window,
    data: DataId,
    changes: impl IntoIterator<Item = ModelingTransaction>,
) {
    for change in changes {
        let view = w.view();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        w.manual(&part, change);
    }
}

/// The dimension [`GONE`] on the first side of the square [`SKETCH`] of the part `data`: what adds
/// it, what makes it read `text` and what deletes it.
fn side(w: &Window, data: DataId, text: &str) -> [ModelingTransaction; 3] {
    let view = w.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut steps = part.persistent.steps().iter();
    let step = steps.find(|step| step.id == SKETCH).unwrap();
    let ModelingOperation::Sketch(sketch) = &step.operation else {
        unreachable!("the cube starts with a sketch");
    };
    let constraint = SketchConstraint::Distance {
        a: sketch.points[0].0,
        b: sketch.points[1].0,
        value: 1.,
        axis: DistanceAxis::Aligned,
    };
    let edit = |change| ModelingTransaction::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(change),
    };
    [
        edit(SketchChange::AddConstraint {
            id: GONE,
            constraint,
        }),
        ModelingTransaction::SetExpression {
            step_id: SKETCH,
            input: Input::Dimension(GONE),
            expression: Some(Expression::new(text, Units::default())),
            settled: None,
        },
        edit(SketchChange::DeleteConstraint { id: GONE }),
    ]
}

/// The volume of the part `data` built on its own with the parameters around it, and the errors.
fn built(w: &Window, data: DataId) -> (f64, Vec<String>) {
    let outer = model_cache::outer_parameters(&w.view(), data);
    let view = w.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut part = part.persistent.clone();
    for parameter in outer.iter() {
        if part.parameters().iter().all(|p| p.name != parameter.name) {
            part.apply(ModelingTransaction::SetParameter(parameter.clone()));
        }
    }
    let model = part.build();
    let errors = model.errors.iter().map(|e| format!("{e:?}")).collect();
    (model.shape.volume(), errors)
}

#[test]
fn a_removed_parameter_keeps_the_body_whichever_dimension_went_before() {
    let second = Uuid::from_u128(901);
    for gone in [GONE, second] {
        let mut p = parameters();
        let first = side(&p.w, p.inside, "gap / 2");
        let other = first.clone().map(|change| match change {
            ModelingTransaction::Edit {
                step_id,
                change: ModelingChange::Sketch(SketchChange::AddConstraint { constraint, .. }),
            } => {
                let SketchConstraint::Distance { b, value, axis, .. } = constraint else {
                    unreachable!("it is a distance");
                };
                let constraint = SketchConstraint::Distance {
                    a: b,
                    b: Uuid::from_u128(102),
                    value,
                    axis,
                };
                ModelingTransaction::Edit {
                    step_id,
                    change: ModelingChange::Sketch(SketchChange::AddConstraint {
                        id: second,
                        constraint,
                    }),
                }
            }
            ModelingTransaction::SetExpression {
                step_id,
                expression,
                settled,
                ..
            } => ModelingTransaction::SetExpression {
                step_id,
                input: Input::Dimension(second),
                expression,
                settled,
            },
            _ => ModelingTransaction::Edit {
                step_id: SKETCH,
                change: ModelingChange::Sketch(SketchChange::DeleteConstraint { id: second }),
            },
        });
        let [add, reads, delete] = first;
        let [add_other, reads_other, delete_other] = other;
        let delete = if gone == GONE { delete } else { delete_other };
        typed_by_hand(
            &mut p.w,
            p.inside,
            [add, reads, add_other, reads_other, delete],
        );
        let before = volume(&p);
        assert!((before - 2.).abs() > 0.1, "a side follows the parameter");
        let rename = json!({"action":"rename_parameter","parameter":p.gap,"name":"space"});
        p.reverted(std::slice::from_ref(&rename));
        assert!((volume(&p) - before).abs() < 1e-6);
        let remove = json!({"action":"remove_parameter","parameter":p.gap});
        p.reverted(std::slice::from_ref(&remove));
        assert!((volume(&p) - before).abs() < 1e-6);
        deliver(&mut p.w, p.document, &[rename, remove]);
        let after = volume(&p);
        assert!((after - before).abs() < 1e-6, "{after} is no {before}");
    }
}

#[test]
fn a_deleted_dimension_keeps_no_parameter_from_going_back() {
    let add = json!({"action":"add_parameter","name":"depth","expression":"1 mm"});
    for renamed in [false, true] {
        let mut p = parameters();
        let (edit, reads) = if renamed {
            let rename = json!({"action":"rename_parameter","parameter":p.gap,"name":"space"});
            (rename, "space / 4")
        } else {
            (add.clone(), "depth")
        };
        let key = deliver(&mut p.w, p.document, &[edit]);
        let changes = side(&p.w, p.inside, reads);
        let back = changes[0].clone();
        typed_by_hand(&mut p.w, p.inside, changes);
        let before = built(&p.w, p.inside);
        assert_eq!(before.1, [""; 0]);
        p.w.undo_batch(key).unwrap();
        assert_eq!(built(&p.w, p.inside), before, "{reads}");
        // The dimension comes back with its size and says that it finds no parameter.
        typed_by_hand(&mut p.w, p.inside, [back]);
        let (size, errors) = built(&p.w, p.inside);
        assert!((size - before.0).abs() < 1e-9, "{reads}: {size}");
        assert_eq!(errors.len(), 1, "{reads}: {errors:?}");
    }

    // One that a sketch builds with still keeps its parameter.
    let mut p = parameters();
    let key = deliver(&mut p.w, p.document, &[add]);
    let [new, reads, _] = side(&p.w, p.inside, "depth");
    typed_by_hand(&mut p.w, p.inside, [new, reads]);
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale));
}

#[test]
fn a_deleted_dimension_never_finds_another_parameter() {
    let (mut p, _) = with_a_deleted_dimension();
    // Only the formula of the deleted dimension reads `gap`.
    let part = p.part();
    let own = part.parameters().iter().next().unwrap();
    let own = Parameter {
        expression: Expression::new("1 mm", Units::default()),
        ..own.clone()
    };
    let depth = ModelingTransaction::SetExpression {
        step_id: CUBE,
        input: Input::Number(PartNumber::Depth),
        expression: None,
        settled: None,
    };
    let changes = [ModelingTransaction::SetParameter(own), depth];
    typed_by_hand(&mut p.w, p.inside, changes);
    let rename = json!({"action":"rename_parameter","parameter":p.gap,"name":"space"});
    let key = deliver(&mut p.w, p.document, &[rename]);
    let mine = ModelingTransaction::SetParameter(Parameter::new("gap", "9 mm"));
    typed_by_hand(&mut p.w, p.inside, [mine]);
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale));
}

#[test]
fn a_part_takes_its_parameters_back_beside_a_deleted_dimension() {
    let part = || {
        let mut f = Fixture::new();
        let (document, data) = f.part(0.);
        let gap = Parameter::new("gap", "1 mm");
        f.modeling(data, ModelingTransaction::SetParameter(gap.clone()));
        let depth = ModelingTransaction::SetExpression {
            step_id: CUBE,
            input: Input::Number(PartNumber::Depth),
            expression: Some(Expression::new("gap * 2", Units::default())),
            settled: None,
        };
        f.modeling(data, depth);
        let w = Window::new(f.project().fork_replica(UserId::new()));
        (document, data, gap.id, w)
    };
    let deliver = |w: &mut Window, document: DocumentId, edit: Value| {
        let ops = json!([{"op":"part_edit","document":document,"edit":edit}]);
        w.batch(document.uuid(), &ops, false, Uuid::new_v4())
            .unwrap();
        w.project.log().last().unwrap().key()
    };
    let add = json!({"action":"add_parameter","name":"late","expression":"1 mm"});
    let rename = |gap: Uuid| json!({"action":"rename_parameter","parameter":gap,"name":"space"});
    let remove = |gap: Uuid| json!({"action":"remove_parameter","parameter":gap});

    // The designer deletes a dimension that read the parameter, before or after the edit.
    for (edit, reads, first) in [
        (add.clone(), "late", false),
        (rename(Uuid::nil()), "space", false),
        (rename(Uuid::nil()), "gap", true),
        (remove(Uuid::nil()), "gap", true),
    ] {
        let (document, data, gap, mut w) = part();
        let mut edit = edit;
        if edit.get("parameter").is_some() {
            edit["parameter"] = json!(gap);
        }
        let shown = format!("{edit} {reads}");
        let changes = side(&w, data, reads);
        let back = changes[0].clone();
        if first {
            typed_by_hand(&mut w, data, changes.clone());
        }
        let key = deliver(&mut w, document, edit);
        if !first {
            typed_by_hand(&mut w, data, changes);
        }
        let before = built(&w, data);
        assert_eq!(before.1, [""; 0], "{shown}");
        w.undo_batch(key)
            .unwrap_or_else(|e| panic!("{shown}: {e:?}"));
        assert_eq!(built(&w, data), before, "{shown}");
        typed_by_hand(&mut w, data, [back]);
        let (size, errors) = built(&w, data);
        assert!((size - before.0).abs() < 1e-9, "{shown}: {size}");
        assert!(errors.len() <= 1, "{shown}: {errors:?}");
        assert_eq!(errors.is_empty(), first, "{shown}: {errors:?}");
    }

    // A dimension that is still there keeps the new parameter.
    let (document, data, _, mut w) = part();
    let key = deliver(&mut w, document, add);
    let [new, reads, _] = side(&w, data, "late");
    typed_by_hand(&mut w, data, [new, reads]);
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
}

#[test]
fn a_parameter_a_sketch_without_a_solution_reads_names_its_part() {
    let mut p = parameters();
    let [add, reads, _] = side(&p.w, p.inside, "gap / 2");
    let fixed = [100, 101].map(|point| ModelingTransaction::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(SketchChange::SetPointFixed {
            id: Uuid::from_u128(point),
            fixed: true,
        }),
    });
    typed_by_hand(&mut p.w, p.inside, fixed.into_iter().chain([add, reads]));
    let edit = json!({"action":"remove_parameter","parameter":p.gap});
    let ops = json!([{"op":"assembly_edit","document":p.document,"edit":edit}]);
    let refused = p.w.batch(p.document.uuid(), &ops, false, Uuid::new_v4());
    let refused = refused.unwrap_err().to_string();
    let said =
        "A sketch in \"Leg\" reads this parameter and its sizes contradict each other. Ask the user";
    assert!(refused.contains(said), "{refused}");
}

/// Reads the part inside like the client does, through the window.
fn read(p: &mut Parameters, tool: &str, mut args: Value) -> Result<Value, Error> {
    args["document"] = json!(p.document);
    p.w.read(tool, args).map(|answer| answer["result"].clone())
}

#[test]
fn a_part_modeled_inside_is_read_like_a_part() {
    let mut p = parameters();
    let part = p.inside.uuid();
    let inspect = |p: &mut Parameters, section: &str| {
        read(p, "inspect", json!({"inline_part":part,"section":section})).unwrap()["items"].clone()
    };
    let steps = inspect(&mut p, "steps");
    assert_eq!(steps[0]["step"], json!(SKETCH));
    // The size reads the Assembly's `gap / 2`.
    let depth = &steps[1]["dimensions"][0];
    assert_eq!(depth["value"], json!(2.0));
    assert_eq!(depth["expression"], json!("gap / 2"));
    assert_eq!(steps[1]["input_error"], json!(false));
    let rows = inspect(&mut p, "parameters");
    let rows = rows.as_array().unwrap();
    let names: Vec<_> = rows
        .iter()
        .map(|r| (&r["name"], &r["of_assembly"], &r["value"]))
        .collect();
    let (yes, no) = (json!(true), Value::Null);
    let numbers = [
        json!("own"),
        json!("gap"),
        json!("twice"),
        json!(1.0),
        json!(4.0),
        json!(8.0),
    ];
    assert_eq!(
        names,
        [
            (&numbers[0], &no, &numbers[3]),
            (&numbers[1], &yes, &numbers[4]),
            (&numbers[2], &yes, &numbers[5]),
        ]
    );
    assert_eq!(inspect(&mut p, "geometry")[0]["bodies"], json!(1));
    assert_eq!(inspect(&mut p, "issues"), json!([]));
    assert_eq!(inspect(&mut p, "materials")[0]["in_project"], json!(false));
    assert!(inspect(&mut p, "image")["image_png"].is_null());

    let sketch = read(
        &mut p,
        "sketch",
        json!({"inline_part":part,"sketch":SKETCH}),
    )
    .unwrap();
    assert!(!sketch["items"].as_array().unwrap().is_empty(), "{sketch}");
    let image = json!({"inline_part":part,"sketch":SKETCH});
    let image = read(&mut p, "render_sketch", image).unwrap();
    assert_eq!(image["inline_part"], json!(part));
    let image = json!({"inline_part":part,"width_px":64,"height_px":64});
    assert!(read(&mut p, "render", image).unwrap()["image_png"].is_string());
}

#[test]
fn a_read_of_a_part_inside_names_one_of_that_assembly() {
    let mut f = Fixture::new();
    let (document, data) = f.document::<AssemblyModule>();
    let inside = f.inline_part(document);
    let (other, other_data) = f.document::<AssemblyModule>();
    let elsewhere = f.inline_part(other);
    let (whole, plain) = f.part(0.);
    // Its data belongs to the Assembly, which does not list it as a part.
    let loose = f.inline_part(document);
    for (assembly, part) in [(data, inside), (other_data, elsewhere)] {
        let name = "Leg".into();
        f.change(assembly, Tx::AddInlinePart(InlinePart { data: part, name }));
    }
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let calls = [
        ("inspect", json!({"section":"steps"})),
        ("inspect", json!({"section":"geometry"})),
        ("sketch", json!({"sketch":SKETCH})),
        ("render_sketch", json!({"sketch":SKETCH})),
        ("render", json!({"width_px":64,"height_px":64})),
        ("geometry", json!({"query":"faces"})),
    ];
    for (tool, args) in calls {
        let mut read = |document: DocumentId, part: Uuid| {
            let mut args = args.clone();
            args["document"] = json!(document);
            args["inline_part"] = json!(part);
            w.read(tool, args)
        };
        read(document, inside.uuid()).unwrap_or_else(|e| panic!("{tool}: {e:?}"));
        for (document, part) in [
            (document, elsewhere),
            (document, plain),
            (document, data),
            (document, loose),
            (whole, plain),
            (whole, inside),
        ] {
            let Err(Error::Input(why)) = read(document, part.uuid()) else {
                panic!("{tool} reads {part:?}")
            };
            assert!(
                why.contains("models no part with this inline_part ID"),
                "{why}"
            );
        }
        assert_eq!(read(document, Uuid::nil()), Err(Error::Invalid));
    }
}

#[test]
fn picks_in_a_part_inside_measure_among_themselves() {
    let mut p = parameters();
    let part = p.inside.uuid();
    let faces = |p: &mut Parameters, args: Value| {
        let mut args = args;
        args["query"] = json!("faces");
        args["document"] = json!(p.document);
        p.w.call("geometry", args).unwrap()
    };
    let inside = faces(&mut p, json!({"inline_part":part}));
    let snapshot = &inside["snapshot"];
    let pick = |answer: &Value, n: usize| answer["result"]["items"][n]["selection"].clone();
    let placed = faces(&mut p, json!({"path":[PLATE],"snapshot":snapshot}));
    let measure = |p: &mut Parameters, part: Option<Uuid>, first: &Value, second: &Value| {
        let mut args = json!({"query":"measure","snapshot":snapshot,"first":first,"second":second});
        if let Some(part) = part {
            args["inline_part"] = json!(part);
        }
        read(p, "geometry", args)
    };
    let (one, two, plate) = (pick(&inside, 0), pick(&inside, 1), pick(&placed, 0));
    let answer = measure(&mut p, Some(part), &one, &two).unwrap();
    assert!(!answer["quantities"].as_array().unwrap().is_empty());
    // Its coordinates are not those of the Assembly.
    for (part, first, second) in [
        (None, &one, &two),
        (Some(part), &one, &plate),
        (Some(part), &plate, &one),
        (None, &plate, &one),
    ] {
        let Err(Error::Design(why)) = measure(&mut p, part, first, second) else {
            panic!("{first} and {second} measured")
        };
        assert!(why.contains("another part"), "{why}");
    }
    // A filter and a later page read the part too, and its faces keep their selections.
    let part_faces = |p: &mut Parameters, more: Value| {
        let mut args = json!({"inline_part":part,"snapshot":snapshot});
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        faces(p, args)["result"]["items"].clone()
    };
    let all = &inside["result"]["items"];
    let extrude = json!({"filter":{"body_step":all[0]["body_step"],"type":"plane"}});
    assert_eq!(&part_faces(&mut p, extrude), all);
    let round = json!({"filter":{"type":"cylinder"}});
    assert_eq!(part_faces(&mut p, round), json!([]));
    assert_eq!(part_faces(&mut p, json!({"offset":1}))[0], all[1]);
    let through = json!({"inline_part":part,"query":"faces","path":[LEG]});
    let refused = read(&mut p, "geometry", through);
    assert!(
        matches!(&refused, Err(Error::Input(why)) if why.contains("leave path out")),
        "{refused:?}"
    );
}
