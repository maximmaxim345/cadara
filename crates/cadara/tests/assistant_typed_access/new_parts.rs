//! A command that models a new part in an Assembly: what it writes, what Revert takes back and
//! when it refuses, and that no other write brings new data into a project.
use super::{
    assembly::{assembly, forged, parameters, texts, typed_by_hand, Parameters, LEG, PLATE},
    common::{instance, Fixture},
    explosion_history::content,
    inline_parts::{deliver, marked, on_assembly, refused},
    AssemblyModule, DrawingModule, Error, ModelingModule, Role, UserId, Window,
};
use annotations::{AnnotationsChange, Comment, Pin};
use assembly_module::assembly::{AssemblyTransaction as Tx, InlinePart, Instance, InstanceChange};
use desktop_mcp::policy::assembly_edit::{first_placement, MAX_INLINE_PARTS};
use drawing_module::{Direction, DrawingTransaction, Finite, Paper, Scale, Sheet, Shows, View};
use model_cache::ModelCache;
use modeling_module::{
    expression::Parameter,
    persistent_data::{ModelingTransaction as Part, PersistentData},
    placement::Placement,
};
use module::Module;
use occara::{
    geom::Point,
    shape::{Shape, Vertex},
};
use project::{Change, ChangeBuilder, DataId, DocumentId, LogKey, ModuleId};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

const NAME: &str = "Peg";

fn create() -> Value {
    json!({"action":"create_inline","name":NAME,"translation_mm":[0,80,0],"rotation_deg":[0,0,90]})
}

/// The operation that makes the part, which the others of its batch call `peg`.
fn new(p: &Parameters) -> Value {
    let mut op = on_assembly(p, &create());
    op["as"] = json!("peg");
    op
}

/// An operation on the part `peg`.
fn on_peg(p: &Parameters, op: &str, edit: &Value) -> Value {
    json!({"op":op,"document":p.document,"inline_part":{"ref":"peg"},"edit":edit})
}

/// Makes a part without a step. Returns it with the entry of the batch.
fn empty(p: &mut Parameters) -> (DataId, LogKey) {
    let op = new(p);
    let (answer, key) = deliver(p, &[op]);
    (made(&answer), key)
}

fn made(answer: &Value) -> DataId {
    let id = serde_json::from_value(answer["aliases"]["peg"]["id"].clone());
    DataId::from_uuid(id.unwrap())
}

fn part(w: &Window, id: DataId) -> Option<PersistentData> {
    let view = w.view();
    let part = view.open_data_by_id::<ModelingModule>(id);
    part.map(|part| part.persistent.clone())
}

/// The operations of a batch that makes a round peg as high as the parameter `gap`, places it a
/// second time and gives that placement another height.
fn whole(p: &Parameters) -> Vec<Value> {
    let brass = materials::built_in_named("Brass").unwrap().id;
    let named = |name: &str, mut op: Value| {
        op["as"] = json!(name);
        op
    };
    let part = |edit: Value| on_peg(p, "part_edit", &edit);
    let sketch = |edit: Value| on_peg(p, "sketch_edit", &edit);
    vec![
        new(p),
        named(
            "outline",
            sketch(json!({"action":"create","name":"Outline","plane":"xy"})),
        ),
        sketch(
            json!({"action":"round_profile","sketch":{"ref":"outline"},"x_mm":0,"y_mm":0,
            "radius_mm":3}),
        ),
        named(
            "body",
            part(
                json!({"action":"extrude","name":"Body","sketch":{"ref":"outline"},
                "mode":"new_body","depth_mm":5}),
            ),
        ),
        named(
            "height",
            part(json!({"action":"add_parameter","name":"height","expression":"gap * 3"})),
        ),
        part(
            json!({"action":"expression","step":{"ref":"body"},"field":"depth","unit":"mm",
            "expression":"height"}),
        ),
        part(json!({"action":"use_material","material":brass})),
        part(json!({"action":"set_material","body_steps":[{"ref":"body"}],"material":brass})),
        named(
            "second",
            on_assembly(
                p,
                &json!({"action":"place_inline","inline_part":{"ref":"peg"},
                "translation_mm":[0,120,0],"rotation_deg":[0,0,0]}),
            ),
        ),
        on_assembly(
            p,
            &json!({"action":"rename_inline","inline_part":{"ref":"peg"},"name":"Pin"}),
        ),
    ]
}

/// One batch makes a part, models in it and places it, and Revert takes all of it back.
#[test]
fn one_request_makes_models_and_places_a_part() {
    let mut p = parameters();
    let (inside, around) = (p.part(), assembly(&p.w, p.data));
    let ops = whole(&p);
    let (answer, key) = deliver(&mut p, &ops);
    let peg = made(&answer);
    let placed = first_placement(peg.uuid());

    let after = assembly(&p.w, p.data);
    assert_eq!(after.parts().len(), around.parts().len() + 1);
    let listed = after.parts().last().unwrap();
    assert_eq!((listed.data, listed.name.as_str()), (peg, "Pin"));
    let first = after.instance(placed).unwrap();
    assert_eq!(
        (first.source, first.number, first.grounded),
        (peg, 1, false)
    );
    let at = Placement {
        translation: [0., 80., 0.],
        rotation_deg: [0., 0., 90.],
    };
    assert_eq!(first.placement, at);
    let pegs = after.instances().iter().filter(|i| i.source == peg);
    assert_eq!(pegs.count(), 2);
    let made = part(&p.w, peg).unwrap();
    assert_eq!(made.steps().len(), 2);
    assert_eq!(texts(&made), ["gap * 3", "height"]);
    assert_eq!(made.body_materials().len(), 1);
    assert_eq!(p.w.view().owner_of(peg), Some(p.document));
    assert_eq!(p.part(), inside);

    p.w.undo_batch(key).unwrap();
    assert_eq!(assembly(&p.w, p.data), around);
    assert_eq!(p.w.view().module_of(peg), None);
    assert_eq!(p.part(), inside);
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale), "a second Revert");
}

/// A part starts empty, which the answer says and which is no failure.
#[test]
fn a_part_starts_empty() {
    let mut p = parameters();
    let around = assembly(&p.w, p.data);
    let op = new(&p);
    let (answer, key) = deliver(&mut p, &[op]);
    let peg = made(&answer);
    let placed = first_placement(peg.uuid());
    let text = answer.to_string();
    assert!(text.contains("empty_part"), "{text}");
    assert!(!text.contains("\"error\""), "{text}");
    let row = &answer["operations"][0]["inline_part"];
    assert_eq!(row["instance"], json!(placed), "{answer}");
    assert_eq!(part(&p.w, peg), Some(PersistentData::default()));

    // It shows nothing yet, so nobody has a use for another placement.
    let again = json!({"action":"place_inline","inline_part":peg,"translation_mm":[0,0,0],
        "rotation_deg":[0,0,0]});
    let again = on_assembly(&p, &again);
    let said = refused(&mut p, &[again]).to_string();
    assert!(said.contains("placement"), "{said}");

    // Everything else can go on.
    let shift = json!({"action":"move","instance":LEG,"translation_mm":[9,8,0],
        "rotation_deg":[0,0,0]});
    let shift = on_assembly(&p, &shift);
    let (_, moved) = deliver(&mut p, &[shift]);
    p.w.undo_batch(moved).unwrap();
    p.w.undo_batch(key).unwrap();
    assert_eq!(assembly(&p.w, p.data), around);
    assert_eq!(p.w.view().module_of(peg), None);
}

/// The operations that draw a round outline in the part `peg` and extrude it, both by the name of
/// the sketch.
fn modeled_later(p: &Parameters, peg: DataId, sketch: &Value) -> [Value; 3] {
    let on = |op: &str, edit: Value| json!({"op":op,"document":p.document,"inline_part":peg,"edit":edit});
    let mut outline = on(
        "sketch_edit",
        json!({"action":"create","name":"Outline","plane":"xy"}),
    );
    outline["as"] = json!("outline");
    [
        outline,
        on(
            "sketch_edit",
            json!({"action":"round_profile","sketch":{"ref":"outline"},"x_mm":0,"y_mm":0,
            "radius_mm":3}),
        ),
        on(
            "part_edit",
            json!({"action":"extrude","name":"Body","sketch":sketch,"mode":"new_body",
            "depth_mm":5}),
        ),
    ]
}

/// Revert of the request that gave an empty part its first body leaves it empty again, however
/// the part came and wherever its sketch was drawn.
#[test]
fn revert_takes_the_first_body_of_a_part_back() {
    for by_hand in [false, true] {
        let mut p = parameters();
        let peg = if by_hand {
            let view = p.w.view();
            let mut cb = ChangeBuilder::from(&view);
            let at = Placement::default();
            let made = assembly_module::new_inline_part(&view, &mut cb, p.data, at).unwrap();
            p.w.project.apply_changes(cb, &modules::registry()).unwrap();
            made
        } else {
            empty(&mut p).0
        };
        let around = assembly(&p.w, p.data);
        let steps = |p: &Parameters| part(&p.w, peg).unwrap().steps().len();

        // The sketch and the body in one request.
        let ops = modeled_later(&p, peg, &json!({"ref":"outline"}));
        let (_, both) = deliver(&mut p, &ops);
        assert_eq!(steps(&p), 2);
        p.w.undo_batch(both).unwrap();
        assert_eq!(part(&p.w, peg), Some(PersistentData::default()));

        // The sketch first and the body in a request of its own.
        let (answer, _) = deliver(&mut p, &ops[..2]);
        let drawn = part(&p.w, peg);
        let sketch = &answer["aliases"]["outline"]["id"];
        let ops = modeled_later(&p, peg, sketch);
        let (_, body) = deliver(&mut p, &ops[2..]);
        assert_eq!(steps(&p), 2);
        p.w.undo_batch(body).unwrap();
        assert_eq!(steps(&p), 1);
        assert_eq!(part(&p.w, peg), drawn);
        assert_eq!(assembly(&p.w, p.data), around);
    }
}

/// Reverts the batch that gave an empty part its first body, after `later` was done to that part.
/// `extra` are more operations of that batch.
fn first_body(later: Later, extra: &[(&str, Value)]) -> (Parameters, DataId, Result<(), Error>) {
    let mut p = parameters();
    let (peg, _) = empty(&mut p);
    let mut ops = modeled_later(&p, peg, &json!({"ref":"outline"})).to_vec();
    ops.extend(extra.iter().map(|(op, edit)| match *op {
        "assembly_edit" => on_assembly(&p, edit),
        op => json!({"op":op,"document":p.document,"inline_part":peg,"edit":edit}),
    }));
    let (_, key) = deliver(&mut p, &ops);
    later(&mut p, peg);
    let before = p.w.project.log_len();
    let reverted = p.w.undo_batch(key).map(|_| ());
    assert_eq!(reverted.is_err(), p.w.project.log_len() == before);
    (p, peg, reverted)
}

/// Draws the round edge of the body of `peg` in a sketch above it.
fn project_body(p: &mut Parameters, peg: DataId) {
    let on = json!({"op":"sketch_edit","document":p.document,"inline_part":peg});
    let sketch = |edit: Value| {
        let mut op = on.clone();
        op["edit"] = edit;
        op
    };
    let mut above = sketch(json!({"action":"create","name":"Above","plane":"xy","offset_mm":5}));
    above["as"] = json!("above");
    let (answer, _) = deliver(p, &[above]);
    let page = json!({"query":"edges","document":p.document,"inline_part":peg});
    let page = p.w.call("geometry", page).unwrap();
    let mut edges = page["result"]["items"].as_array().unwrap().iter();
    // The way around, not the seam that stands on the plane.
    let round = edges.find(|edge| edge["length_mm"].as_f64() > Some(10.));
    let project = json!({"action":"project","sketch":answer["aliases"]["above"]["id"],
        "picks":[round.unwrap()["selection"]]});
    deliver(p, &[sketch(project)]);
}

/// What needs the first body of a part keeps it, also when it came after that body.
#[test]
fn revert_keeps_the_first_body_that_something_later_needs() {
    let edits: &[(&str, Later)] = &[
        ("another placement", |p, peg| {
            p.around(Tx::AddInstance(second(peg)));
        }),
        ("a drawing of the part", |p, peg| draw(p, peg)),
        ("a joint on its placement", |p, peg| {
            let peg = first_placement(peg.uuid());
            let joint = json!({"action":"create_joint","first":peg,"second":LEG,"kind":"rigid",
                "axis":"z","flip":false});
            let joint = on_assembly(p, &joint);
            deliver(p, &[joint]);
        }),
        ("its assembly in another one", |p, _| {
            outer(p, "/outer", p.data);
        }),
        ("a sketch that projects it", project_body),
    ];
    for (what, edit) in edits {
        let (p, peg, reverted) = first_body(*edit, &[]);
        assert!(reverted.is_err(), "{what}");
        assert!(part(&p.w, peg).unwrap().steps().len() >= 2, "{what}");
    }
}

/// So does a formula that reads a parameter of the same request, in that part or in another.
#[test]
fn revert_keeps_the_first_body_with_a_parameter_that_a_later_formula_reads() {
    let width = json!({"action":"add_parameter","name":"width","expression":"3 mm"});
    let edits: &[(&str, &str, Later)] = &[
        ("in the part", "part_edit", |p, peg| {
            let late = Parameter::new("late", "width * 2");
            typed_by_hand(&mut p.w, peg, [Part::SetParameter(late)]);
        }),
        ("in another part", "assembly_edit", |p, _| {
            let late = Parameter::new("late", "width * 2");
            typed_by_hand(&mut p.w, p.inside, [Part::SetParameter(late)]);
        }),
    ];
    for (what, op, edit) in edits {
        let extra = [(*op, width.clone())];
        let (p, peg, reverted) = first_body(*edit, &extra);
        assert!(reverted.is_err(), "{what}");
        assert_eq!(part(&p.w, peg).unwrap().steps().len(), 2, "{what}");
        let (_, _, alone) = first_body(|_, _| {}, &extra);
        alone.unwrap_or_else(|e| panic!("{what}, not read: {e:?}"));
    }
}

/// What has no use for the first body of a part does not hold it, though it is newer than the body.
#[test]
fn revert_takes_the_first_body_back_after_something_else() {
    let edits: &[(&str, Later)] = &[
        ("a comment on the assembly", |p, _| {
            comment(p, p.data, annotations::Target::Whole);
        }),
        ("a comment on another placement", |p, _| {
            comment(p, p.data, annotations::Target::Placement(LEG));
        }),
        ("a named view", |p, _| {
            let shown = content(&p.w, p.data, None);
            let reg = modules::registry();
            let (doc, data) = (p.document, p.data);
            render_setup::save_view(&mut p.w.project, &reg, doc, data, shown).unwrap();
        }),
        ("a new part", |p, _| add_document::<ModelingModule>(p)),
        ("a new assembly", |p, _| add_document::<AssemblyModule>(p)),
        ("a drawing of another part", |p, _| draw(p, p.inside)),
        ("another empty part", |p, _| {
            empty(p);
        }),
    ];
    for (what, edit) in edits {
        let (p, peg, reverted) = first_body(*edit, &[]);
        reverted.unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(part(&p.w, peg), Some(PersistentData::default()), "{what}");
    }
}

fn add_document<M: Module>(p: &mut Parameters) {
    let view = p.w.view();
    let mut cb = ChangeBuilder::from(&view);
    let _ = view.create_document::<M>(&mut cb, "/later".try_into().unwrap());
    p.w.project.apply_changes(cb, &modules::registry()).unwrap();
}

/// The first thing in an Assembly stays where it is, as in the panel.
#[test]
fn the_first_part_of_an_assembly_is_grounded() {
    let mut f = Fixture::new();
    let (document, data) = f.document::<AssemblyModule>();
    let outer = f.document::<AssemblyModule>();
    f.place(outer.1, 10, data, 0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"assembly_edit","document":document,"edit":create()}]);
    w.batch(document.uuid(), &ops, false, Uuid::new_v4())
        .unwrap();
    let key = w.project.log().last().unwrap().key();
    let made = assembly(&w, data);
    assert!(made.instances()[0].grounded);
    w.undo_batch(key).unwrap();
    assert!(assembly(&w, data).instances().is_empty());
}

/// Something a person does after the batch that made the part `peg`.
type Later = fn(&mut Parameters, DataId);

fn comment(p: &mut Parameters, data: DataId, on: annotations::Target) {
    let change = AnnotationsChange::AddThread {
        thread: Uuid::new_v4(),
        pin: Pin { data, on },
        comment: Comment::new(p.w.project.user(), 1, "Too thin".into()),
    };
    let reg = modules::registry();
    annotations::write_change(&mut p.w.project, &reg, p.document, change).unwrap();
}

/// A new Drawing with a view of `source`.
fn draw(p: &mut Parameters, source: DataId) {
    let view = p.w.view();
    let mut cb = ChangeBuilder::from(&view);
    let path = "/drawing".try_into().unwrap();
    let drawing = view.create_document::<DrawingModule>(&mut cb, path).primary;
    p.w.project.apply_changes(cb, &modules::registry()).unwrap();
    let sheet = Sheet::new("Sheet 1", Paper::A4, Scale::FULL);
    let shown = View::new(Shows::Model {
        source,
        direction: Direction::Front,
        at: [Finite::ZERO; 2],
        explosion: None,
        left_out: [].into(),
    });
    let add = DrawingTransaction::AddView {
        sheet: sheet.id,
        view: shown,
    };
    for change in [DrawingTransaction::AddSheet(sheet), add] {
        let view = p.w.view();
        let stored = view.open_data_by_id::<DrawingModule>(drawing).unwrap();
        p.w.manual(&stored, change);
    }
}

/// A new Assembly that places `source` 200 mm further along x.
fn outer(p: &mut Parameters, path: &str, source: DataId) -> (DocumentId, DataId) {
    let view = p.w.view();
    let mut cb = ChangeBuilder::from(&view);
    let made = view.create_document::<AssemblyModule>(&mut cb, path.try_into().unwrap());
    let made = (made.id, made.primary);
    p.w.project.apply_changes(cb, &modules::registry()).unwrap();
    let view = p.w.view();
    let stored = view.open_data_by_id::<AssemblyModule>(made.1).unwrap();
    let place = Tx::AddInstance(instance(700, source, 200.));
    p.w.manual(&stored, place);
    made
}

/// A placement of `peg` as it comes, but for its ID.
fn second(peg: DataId) -> Instance {
    instance(600, peg, 0.)
}

#[test]
fn revert_keeps_a_part_that_a_later_edit_builds_on() {
    let edits: &[(&str, Later)] = &[
        ("a parameter in it", |p, peg| {
            let add = Part::SetParameter(Parameter::new("late", "1 mm"));
            typed_by_hand(&mut p.w, peg, [add]);
        }),
        ("another placement", |p, peg| {
            p.around(Tx::AddInstance(second(peg)));
        }),
        ("another placement that is gone", |p, peg| {
            let item = second(peg);
            let id = item.id;
            p.around(Tx::AddInstance(item));
            p.around(Tx::RemoveInstance(id));
        }),
        ("a move", |p, peg| {
            let id = first_placement(peg.uuid());
            let change = InstanceChange::SetGrounded(true);
            p.around(Tx::EditInstance { id, change });
        }),
        ("a name", |p, data| {
            let name = "Dowel".into();
            p.around(Tx::RenameInlinePart { data, name });
        }),
        ("a drawing", |p, peg| {
            draw(p, peg);
        }),
        ("a comment on it", |p, peg| {
            comment(p, peg, annotations::Target::Whole);
        }),
        ("a comment on its placement", |p, peg| {
            let on = annotations::Target::Placement(first_placement(peg.uuid()));
            comment(p, p.data, on);
        }),
        ("a request of the assistant", |p, peg| {
            let edit = json!({"action":"create","name":"Outline","plane":"xy"});
            let op = json!({"op":"sketch_edit","document":p.document,"inline_part":peg,
                "edit":edit});
            let (_, key) = deliver(p, &[op]);
            assert_eq!(part(&p.w, peg).unwrap().steps().len(), 1);
            // Also once it was reverted itself, as Undo of that brings it back.
            p.w.undo_batch(key).unwrap();
            assert!(part(&p.w, peg).unwrap().steps().is_empty());
        }),
        ("its removal", |p, peg| {
            p.around(Tx::RemoveInstance(first_placement(peg.uuid())));
            p.around(Tx::RemoveInlinePart(peg));
        }),
    ];
    for (what, edit) in edits {
        let mut p = parameters();
        let (peg, key) = empty(&mut p);
        edit(&mut p, peg);
        let (around, kept) = (assembly(&p.w, p.data), part(&p.w, peg));
        assert_eq!(p.w.undo_batch(key), Err(Error::Stale), "{what}");
        assert_eq!(assembly(&p.w, p.data), around, "{what}");
        assert_eq!(part(&p.w, peg), kept, "{what}");
    }
}

/// Comments in the Assembly `at` on the face at the point `on`, as a click there does.
fn comment_on_face(p: &mut Parameters, at: (DocumentId, DataId), on: [f64; 3]) {
    let view = Arc::new(p.w.view());
    let model = ModelCache::new(modules::kinds())
        .built(&view, at.1)
        .unwrap();
    let point = Shape::from_vertex(&Vertex::from_point(&Point::new(on[0], on[1], on[2])));
    let mut faces = model.shape.faces().map(|face| Shape::from_face(&face));
    let face = faces.find(|face| face.distance(&point).is_some_and(|d| d.value < 1e-6));
    let named = model.names.reference(&face.unwrap(), &model.shape).unwrap();
    let pin = annotations::pin_on_part(&view, at.1, &model, &named, on).unwrap();
    assert_eq!(pin.data, at.1);
    let change = AnnotationsChange::AddThread {
        thread: Uuid::new_v4(),
        pin,
        comment: Comment::new(p.w.project.user(), 1, "Too thin".into()),
    };
    let reg = modules::registry();
    annotations::write_change(&mut p.w.project, &reg, at.0, change).unwrap();
}

/// A comment written in an Assembly further out is on the part as well.
#[test]
fn revert_keeps_a_part_with_a_comment_from_an_outer_assembly() {
    for depth in [1, 2] {
        // The top of the first peg, and that of the part placed by hand.
        for (on, kept) in [([0., 80., 12.], true), ([50.5, 8.5, 2.], false)] {
            let mut p = parameters();
            let mut at = (p.document, p.data);
            for level in 0..depth {
                at = outer(&mut p, &format!("/outer {level}"), at.1);
            }
            let ops = whole(&p);
            let (answer, key) = deliver(&mut p, &ops);
            let peg = made(&answer);
            let further = 200. * f64::from(depth);
            comment_on_face(&mut p, at, [on[0] + further, on[1], on[2]]);
            let revert = p.w.undo_batch(key);
            if kept {
                assert_eq!(revert, Err(Error::Stale), "depth {depth}");
            } else {
                revert.unwrap();
            }
            assert_eq!(part(&p.w, peg).is_some(), kept, "depth {depth}");
        }
    }
}

/// What a person took back can come again with Redo, so the part has to stay for it.
#[test]
fn revert_keeps_a_part_that_a_redo_would_build_on() {
    let mut p = parameters();
    let (peg, key) = empty(&mut p);
    p.around(Tx::AddInstance(second(peg)));
    p.w.project.undo();
    let instances = assembly(&p.w, p.data).instances().len();
    assert_eq!(instances, 3);
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale));
}

#[test]
fn revert_leaves_what_is_beside_the_part_alone() {
    let edits: &[(&str, Later)] = &[
        ("another part", |p, _| {
            empty(p);
        }),
        ("a parameter", |p, _| {
            p.around(Tx::SetParameter(Parameter::new("late", "1 mm")));
        }),
        ("another move", |p, _| {
            let change = InstanceChange::SetGrounded(true);
            p.around(Tx::EditInstance { id: PLATE, change });
        }),
        ("a comment on another placement", |p, _| {
            comment(p, p.data, annotations::Target::Placement(LEG));
        }),
        ("a drawing of another part", |p, _| {
            draw(p, p.inside);
        }),
    ];
    for (what, edit) in edits {
        let mut p = parameters();
        let (peg, key) = empty(&mut p);
        edit(&mut p, peg);
        let after = assembly(&p.w, p.data);
        p.w.undo_batch(key)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(p.w.view().module_of(peg), None, "{what}");
        let left = assembly(&p.w, p.data);
        assert_eq!(left.parts().len() + 1, after.parts().len(), "{what}");
        assert_eq!(left.instances().len() + 1, after.instances().len());
        assert_eq!(left.parameters(), after.parameters(), "{what}");
        assert_eq!(left.instance(PLATE), after.instance(PLATE), "{what}");
    }
}

#[test]
fn only_the_exact_plan_of_a_new_part_passes() {
    let mut p = parameters();
    forged(&mut p.w, p.document, &[create()]);
}

/// The writes of a new part `peg` of the kind `module` in `owner`.
fn writes(p: &Parameters, peg: DataId, module: ModuleId, owner: Option<DocumentId>) -> [Change; 3] {
    let around = |tx| Change::new_transaction::<AssemblyModule>(p.data, tx);
    let name = NAME.into();
    [
        Change::CreateData {
            id: peg,
            module,
            owner,
        },
        around(Tx::AddInlinePart(InlinePart { data: peg, name })),
        around(Tx::AddInstance(Instance {
            id: first_placement(peg.uuid()),
            ..second(peg)
        })),
    ]
}

/// A forged entry of a request that brings in data in any other way is none of a request.
#[test]
fn history_takes_no_forged_new_part() {
    let p = parameters();
    let peg = DataId::from_uuid(Uuid::from_u128(500));
    let modeling = ModuleId::from_module::<ModelingModule>();
    let owner = Some(p.document);
    let good = writes(&p, peg, modeling, owner);
    let modeled = |data| {
        let add = Part::SetParameter(Parameter::new("late", "1 mm"));
        Change::new_transaction::<ModelingModule>(data, add)
    };
    assert_eq!(marked(&p, &good), (true, Ok(())));
    let whole = [&good[..], &[modeled(peg)]].concat();
    assert_eq!(marked(&p, &whole), (true, Ok(())));

    let [data, listed, placed] = good.clone();
    let (view, other) = (p.w.view(), DataId::from_uuid(Uuid::from_u128(501)));
    let elsewhere = view.documents().find(|d| d.id != p.document).unwrap().id;
    let around = |tx| Change::new_transaction::<AssemblyModule>(p.data, tx);
    let name = || NAME.to_owned();
    let list = |data| around(Tx::AddInlinePart(InlinePart { data, name: name() }));
    let mut named = second(peg);
    named.name = "Mine".into();
    let mut nowhere = second(peg);
    nowhere.id = Uuid::nil();
    let unnamed = |name: &str| {
        let name = name.into();
        around(Tx::AddInlinePart(InlinePart { data: peg, name }))
    };
    let refused = [
        vec![data.clone()],
        vec![listed.clone()],
        vec![listed.clone(), placed.clone()],
        vec![data.clone(), listed.clone()],
        vec![data.clone(), placed.clone(), listed.clone()],
        vec![listed.clone(), data.clone(), placed.clone()],
        vec![data.clone(), modeled(peg), listed.clone(), placed.clone()],
        vec![data.clone(), list(other), placed.clone()],
        vec![
            data.clone(),
            listed.clone(),
            around(Tx::AddInstance(second(p.inside))),
        ],
        vec![data.clone(), listed.clone(), around(Tx::AddInstance(named))],
        // An existing part a second time.
        vec![list(p.inside)],
        [&good[..], &[list(p.inside)]].concat(),
        [&good[..], &good[..]].concat(),
        writes(&p, peg, ModuleId::from_module::<AssemblyModule>(), owner).to_vec(),
        writes(&p, peg, modeling, Some(elsewhere)).to_vec(),
        writes(&p, peg, modeling, None).to_vec(),
        writes(&p, DataId::from_uuid(Uuid::nil()), modeling, owner).to_vec(),
        vec![data.clone(), unnamed(""), placed.clone()],
        vec![data.clone(), unnamed(" "), placed.clone()],
        vec![
            data.clone(),
            listed.clone(),
            around(Tx::AddInstance(nowhere)),
        ],
        [&good[..], &[Change::DeleteData(p.inside)]].concat(),
        vec![Change::DeleteData(p.inside)],
    ];
    for writes in refused {
        let (known, revert) = marked(&p, &writes);
        assert!(!known, "{writes:?}");
        assert_eq!(revert, Err(Error::Denied), "{writes:?}");
    }
}

#[test]
fn an_assembly_takes_256_parts_of_its_own() {
    let mut p = parameters();
    let view = p.w.view();
    let mut cb = ChangeBuilder::from(&view);
    let owner = view.open_document(p.document).unwrap();
    let stored = view.open_data_by_id::<AssemblyModule>(p.data).unwrap();
    for i in 1..MAX_INLINE_PARTS - 1 {
        let data = owner.create_data::<ModelingModule>(&mut cb).id;
        let name = format!("Part {i}");
        stored.apply_persistent(Tx::AddInlinePart(InlinePart { data, name }), &mut cb);
    }
    p.w.project.apply_changes(cb, &modules::registry()).unwrap();
    empty(&mut p);
    let parts = assembly(&p.w, p.data).parts().len();
    assert_eq!(parts, MAX_INLINE_PARTS);
    let op = new(&p);
    let said = refused(&mut p, &[op]).to_string();
    assert!(said.contains("256 parts"), "{said}");
}

#[test]
fn a_new_part_needs_an_assembly_and_a_name() {
    let mut p = parameters();
    let blank = |name: &str| {
        let mut edit = create();
        edit["name"] = json!(name);
        on_assembly(&p, &edit)
    };
    let mut bad = vec![blank(""), blank("  ")];
    let view = p.w.view();
    let plate = assembly(&p.w, p.data).instance(PLATE).unwrap().source;
    let mut op = new(&p);
    op["document"] = json!(view.owner_of(plate));
    bad.push(op);
    bad.push(new(&p));
    let mut batches: Vec<_> = bad.into_iter().map(|op| vec![op]).collect();
    let again = new(&p);
    batches.last_mut().unwrap().push(again);
    for ops in batches {
        refused(&mut p, &ops);
    }
}

/// The name of a new part stands for the part and neither for its placement nor for a document.
/// The answer says so and names what to use, also for the ID of a part.
#[test]
fn a_part_is_neither_its_placement_nor_a_document() {
    let mut p = parameters();
    let placement = "Use the instance from the result";
    let document = "Use place_inline";
    let edits = |part: &Value| {
        [
            (
                json!({"action":"ground","instance":part,"grounded":true}),
                placement,
            ),
            (
                json!({"action":"rename_instance","instance":part,"name":"First"}),
                placement,
            ),
            (
                json!({"action":"move","instance":part,"translation_mm":[1,0,0],
                "rotation_deg":[0,0,0]}),
                placement,
            ),
            (
                json!({"action":"create_linear_pattern","items":[part],"axis":"x","count":3,
                "spacing_mm":4}),
                placement,
            ),
            (
                json!({"action":"insert","source_document":part,"translation_mm":[1,0,0],
                "rotation_deg":[0,0,0]}),
                document,
            ),
        ]
    };
    for (edit, says) in edits(&json!({"ref":"peg"})) {
        let ops = [new(&p), on_assembly(&p, &edit)];
        let said = refused(&mut p, &ops).to_string();
        assert!(said.contains(says), "{edit}: {said}");
    }
    for (edit, says) in edits(&json!(p.inside)) {
        let op = on_assembly(&p, &edit);
        let said = refused(&mut p, &[op]).to_string();
        assert!(said.contains(says), "{edit}: {said}");
    }
}

/// A grant to read makes no part, and one on a branch of its own makes it there alone.
#[test]
fn a_new_part_stays_within_the_grant() {
    let mut p = parameters();
    let around = assembly(&p.w, p.data);
    let document = p.document.uuid();
    let ops = json!(whole(&p));
    let mut viewer = Window::with_role(p.w.project.fork_replica(UserId::new()), Role::View);
    let len = viewer.project.log_len();
    let done = viewer.batch(document, &ops, false, Uuid::new_v4());
    assert_eq!(done, Err(Error::ReadOnly));
    assert_eq!(viewer.project.log_len(), len);

    p.w = Window::with_role(p.w.project.fork_replica(UserId::new()), Role::Own);
    let branch = p.w.auth.get(p.w.channel).unwrap().target.branch;
    let done = p.w.batch(document, &ops, false, Uuid::new_v4()).unwrap();
    let peg = made(&done["result"]);
    assert_eq!(assembly(&p.w, p.data), around);
    assert_eq!(p.w.view().module_of(peg), None);
    let reg = modules::registry();
    let there = p.w.project.create_view_at(&reg, branch, u64::MAX).unwrap();
    let there = there.open_data_by_id::<AssemblyModule>(p.data).unwrap();
    assert_eq!(there.persistent.parts().last().unwrap().data, peg);
}
