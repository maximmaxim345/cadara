//! The commands on a part modeled in an Assembly. Each passes the window and reopening like one on a
//! Part document, writes nothing but that part, and Revert puts it back.
use super::{
    assembly::{
        assembly, forged, parameters, texts, typed_by_hand, with_a_kept_formula, Parameters, CUBE,
        LEG, PLATE, SKETCH,
    },
    common::Fixture,
    revert, AssemblyModule, Error, ModelingModule, UserId, Window,
};
use assembly_module::assembly::{AssemblyTransaction as Tx, InlinePart, InstanceChange};
use model_cache::ModelCache;
use modeling_module::{
    expression::{Expression, Parameter, ParameterOverrides, Units},
    number::{Input, Number},
    operation::{
        reference_image::ReferenceImage,
        sketch::{Plane, SketchPlane},
        ModelingOperation,
    },
    persistent_data::{Create, ModelingTransaction as Part, PersistentData, Rename},
    session_data::{Draft, DraftOrigin, SessionChange},
};
use project::{Change, ChangeBuilder, DataId, LogKey, ProjectSource};
use serde_json::{json, Value};
use uuid::Uuid;

/// Operations on the part inside, the first with the alias `a0` and so on.
fn ops(p: &Parameters, edits: &[(&str, Value)]) -> Vec<Value> {
    let ops = edits.iter().enumerate().map(|(i, (op, edit))| {
        json!({"op":op,"document":p.document,"inline_part":p.inside,"edit":edit,"as":format!("a{i}")})
    });
    ops.collect()
}

pub(super) fn on_assembly(p: &Parameters, edit: &Value) -> Value {
    json!({"op":"assembly_edit","document":p.document,"edit":edit})
}

/// Runs `ops` as one request, which stays known after reopening.
pub(super) fn deliver(p: &mut Parameters, ops: &[Value]) -> (Value, LogKey) {
    let request = Uuid::new_v4();
    let answer = p.w.batch(p.document.uuid(), &json!(ops), false, request);
    let answer = answer.unwrap_or_else(|e| panic!("{ops:?}: {e:?}"));
    let key = p.w.project.log().last().unwrap().key();
    p.w.reopen();
    assert!(revert::committed(&p.w.project, request), "{ops:?}");
    (answer["result"].clone(), key)
}

/// Runs `edits` on the part inside and takes them back. Returns the part they made.
fn reverted(p: &mut Parameters, edits: &[(&str, Value)]) -> PersistentData {
    let (part, around) = (p.part(), assembly(&p.w, p.data));
    let ops = ops(p, edits);
    let (answer, key) = deliver(p, &ops);
    for operation in answer["operations"].as_array().unwrap() {
        assert_eq!(operation["placements"], json!(1), "{edits:?}");
    }
    let made = p.part();
    assert_ne!(made, part, "{edits:?} changes nothing");
    assert_eq!(assembly(&p.w, p.data), around, "{edits:?}");
    p.w.undo_batch(key)
        .unwrap_or_else(|e| panic!("Revert of {edits:?}: {e:?}"));
    assert_eq!(p.part(), part, "Revert of {edits:?}");
    assert_eq!(assembly(&p.w, p.data), around, "Revert of {edits:?}");
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale), "a second Revert");
    made
}

/// Why `ops` are refused, which write nothing.
pub(super) fn refused(p: &mut Parameters, ops: &[Value]) -> Error {
    let before = p.w.project.log_len();
    let refused =
        p.w.batch(p.document.uuid(), &json!(ops), false, Uuid::new_v4());
    assert_eq!(p.w.project.log_len(), before);
    refused.map_or_else(|error| error, |done| panic!("{ops:?} passes: {done}"))
}

fn own(p: &Parameters) -> Parameter {
    let part = p.part();
    let own = part.parameters().iter().next().unwrap().clone();
    own
}

fn depth(expression: &str) -> (&'static str, Value) {
    let edit = json!({"action":"expression","step":CUBE,"field":"depth","unit":"mm",
        "expression":expression});
    ("part_edit", edit)
}

/// The first of the faces or edges that `args` asks for.
fn pick(p: &mut Parameters, query: &str, mut args: Value) -> Value {
    args["query"] = json!(query);
    args["document"] = json!(p.document);
    let answer = p.w.call("geometry", args).unwrap();
    answer["result"]["items"][0]["selection"].clone()
}

fn fillet(edge: &Value) -> (&'static str, Value) {
    let edit = json!({"action":"fillet","name":"Rim","radius_mm":0.1,"edges":[edge]});
    ("part_edit", edit)
}

#[test]
fn commands_model_a_part_inside_like_a_part() {
    let mut p = parameters();
    let own = own(&p).id;
    let one = |p: &mut Parameters, edit: Value| reverted(p, &[("part_edit", edit)]);
    let made = one(&mut p, json!({"action":"rename","step":CUBE,"name":"Body"}));
    assert_eq!(made.steps()[1].name, "Body");
    one(
        &mut p,
        json!({"action":"number","step":CUBE,"field":"depth","unit":"mm","value":3,
            "replace_expression":true}),
    );
    // Its formulas read its own parameters and those around it.
    for text in ["own * 2", "twice + own"] {
        let made = reverted(&mut p, &[depth(text)]);
        assert_eq!(texts(&made), ["gap / 4", text]);
    }
    let made = reverted(&mut p, &[depth("3 mm")]);
    assert_eq!(texts(&made), ["gap / 4"]);
    for (edit, expected) in [
        (
            json!({"action":"add_parameter","name":"late","expression":"twice / 2"}),
            vec!["gap / 4", "twice / 2", "gap / 2"],
        ),
        (
            json!({"action":"edit_parameter","parameter":own,"expression":"gap / 2"}),
            vec!["gap / 2", "gap / 2"],
        ),
    ] {
        assert_eq!(texts(&one(&mut p, edit)), expected);
    }

    let made = reverted(
        &mut p,
        &[
            (
                "sketch_edit",
                json!({"action":"create","name":"Outline","plane":"xy"}),
            ),
            (
                "sketch_edit",
                json!({"action":"round_profile","sketch":{"ref":"a0"},"x_mm":20,"y_mm":0,
                    "radius_mm":3}),
            ),
            (
                "part_edit",
                json!({"action":"extrude","name":"Pin","sketch":{"ref":"a0"},"mode":"new_body",
                    "depth_mm":5}),
            ),
            (
                "part_edit",
                json!({"action":"expression","step":{"ref":"a2"},"field":"depth","unit":"mm",
                    "expression":"gap"}),
            ),
            (
                "part_edit",
                json!({"action":"suppress","step":{"ref":"a2"},"suppressed":true}),
            ),
        ],
    );
    assert_eq!(made.steps().len(), 4);
    assert!(made.steps()[3].suppressed);

    let inside = p.inside;
    let edge = pick(&mut p, "edges", json!({"inline_part":inside}));
    let made = reverted(&mut p, &[fillet(&edge)]);
    assert_eq!(made.steps().len(), 3);
}

/// The names of an Assembly reach its parts, and those of a part stay in it.
#[test]
fn a_part_inside_goes_by_a_name_of_its_assembly() {
    let mut p = parameters();
    let (part, around) = (p.part(), assembly(&p.w, p.data));
    let named = |name: &str, edit: &(&str, Value)| {
        json!({"op":edit.0,"document":p.document,"inline_part":{"ref":name},"edit":edit.1,
            "as":"deeper"})
    };
    let rename = on_assembly(
        &p,
        &json!({"action":"rename_inline","inline_part":p.inside,"name":"Stand"}),
    );
    let with = |name: &str, mut op: Value| {
        op["as"] = json!(name);
        op
    };
    let again = |name: &str| {
        let edit = json!({"action":"rename_inline","inline_part":{"ref":name},"name":"Foot"});
        on_assembly(&p, &edit)
    };
    let first = with("stand", rename);
    let good = [first.clone(), named("stand", &depth("gap")), again("stand")];
    let moved = json!({"action":"rename_instance","instance":LEG,"name":"Leg 1"});
    let placement = with("leg", on_assembly(&p, &moved));
    let of_part = [
        first.clone(),
        named("stand", &depth("gap")),
        again("deeper"),
    ];
    let own_name = [first.clone(), named("stand", &depth("gap")), {
        let mut late = named("deeper", &depth("gap * 2"));
        late["as"] = json!("later");
        late
    }];
    let unknown = [first, named("nothing", &depth("gap"))];
    let wrong_kind = [placement, named("leg", &depth("gap"))];
    let (_, key) = deliver(&mut p, &good);
    assert_eq!(texts(&p.part()), ["gap / 4", "gap"]);
    assert_eq!(assembly(&p.w, p.data).parts()[0].name, "Foot");
    p.w.undo_batch(key).unwrap();
    assert_eq!(p.part(), part);
    assert_eq!(assembly(&p.w, p.data), around);
    refused(&mut p, &of_part);
    refused(&mut p, &wrong_kind);
    for ops in [own_name.as_slice(), &unknown] {
        let said = refused(&mut p, ops).to_string();
        assert!(said.contains("no earlier operation"), "{said}");
    }
}

/// An edit of the Assembly and one of its part are two operations of a batch, and Revert takes
/// back both.
/// Its formulas and faces are those of the part, and the formulas also read the Assembly.
#[test]
fn an_image_in_a_part_inside_is_placed_like_in_a_part() {
    const PHOTO: Uuid = Uuid::from_u128(50);
    let mut p = parameters();
    let placed = ReferenceImage {
        image: project::AttachmentId::of(b"photo"),
        pixels: [400, 200],
        plane: SketchPlane::World(Plane::XY),
        center: [0.; 2],
        rotation_deg: 0.,
        width: 100.,
        flipped: false,
        opacity: 50.,
    };
    let create = Part::Create(Create {
        id: PHOTO,
        before: None,
        name: "Photo".into(),
        operation: ModelingOperation::ReferenceImage(placed),
        part_number: None,
        joins_touching: true,
        folder: None,
    });
    // 8 mm wide, by a parameter of the Assembly.
    let wide = Part::SetExpression {
        step_id: PHOTO,
        input: Input::Number(Number::Width),
        expression: Some(Expression::new("twice", Units::default())),
        settled: None,
    };
    let inside = p.inside;
    typed_by_hand(&mut p.w, inside, [create, wide]);
    let image = |part: &PersistentData| {
        let step = part.steps().iter().find(|s| s.id == PHOTO).unwrap();
        let ModelingOperation::ReferenceImage(image) = &step.operation else {
            unreachable!()
        };
        image.clone()
    };
    let edit = |more: Value| {
        let mut edit = json!({"action":"edit_reference_image","step":PHOTO});
        edit.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        ("part_edit", edit)
    };
    let made = reverted(&mut p, &[edit(json!({"x_mm":3,"opacity_percent":20}))]);
    assert_eq!((image(&made).center, image(&made).opacity), ([3., 0.], 20.));

    let two = json!({"first_px":[100,100],"second_px":[300,100],"distance_mm":6});
    let held = ops(&p, &[edit(json!({"calibrate":two}))]);
    assert!(refused(&mut p, &held).to_string().contains("formula"));
    let replaced = edit(json!({"calibrate":two,"replace_expression":true}));
    let made = image(&reverted(&mut p, &[replaced]));
    // The first point lay at -2 mm of an image 8 mm wide.
    assert!((made.width - 12.).abs() < 1e-9 && (made.center[0] - 1.).abs() < 1e-9);

    let face = pick(&mut p, "faces", json!({"inline_part":inside}));
    let onto = |face: Value| edit(json!({"plane":{"kind":"face","face":face}}));
    let made = reverted(&mut p, &[onto(face)]);
    assert!(matches!(image(&made).plane, SketchPlane::Face { .. }));

    // A pick on the Assembly is none on its part, and the Assembly itself has no image.
    let placed = pick(&mut p, "faces", json!({"path":[LEG]}));
    let ops_on_placed = ops(&p, &[onto(placed)]);
    refused(&mut p, &ops_on_placed);
    let (op, edit) = edit(json!({"x_mm":3}));
    let on_assembly = json!({"op":op,"document":p.document,"edit":edit});
    refused(&mut p, &[on_assembly]);
}

#[test]
fn one_request_edits_an_assembly_and_a_part_inside() {
    let mut p = parameters();
    let (part, around) = (p.part(), assembly(&p.w, p.data));
    let rename = json!({"action":"rename_parameter","parameter":p.gap,"name":"space"});
    let add = json!({"action":"add_parameter","name":"late","expression":"7 mm"});
    let edits = [
        ops(&p, &[depth("gap")]),
        vec![on_assembly(&p, &rename), on_assembly(&p, &add)],
        ops(&p, &[depth("late + space")]),
    ];
    let mut ops = edits.concat();
    // Aliases are the names of one request.
    ops[3]["as"] = json!("last");
    let (_, key) = deliver(&mut p, &ops);
    assert_eq!(texts(&p.part()), ["space / 4", "late + space"]);
    p.w.undo_batch(key).unwrap();
    assert_eq!(p.part(), part);
    assert_eq!(assembly(&p.w, p.data), around);
}

#[test]
fn an_edit_of_a_part_inside_reaches_every_placement() {
    let mut p = parameters();
    let own = own(&p).id;
    let before = assembly(&p.w, p.data);
    for (id, text) in [(20, None), (21, Some("9 mm"))] {
        let mut item = before.instance(LEG).unwrap().clone();
        item.id = Uuid::from_u128(id);
        item.overrides = text
            .map(|text| (own, Expression::new(text, Units::default())))
            .into_iter()
            .collect();
        let view = p.w.view();
        let stored = view.open_data_by_id::<AssemblyModule>(p.data).unwrap();
        p.w.manual(&stored, Tx::AddInstance(item));
    }
    let around = assembly(&p.w, p.data);
    let ops = ops(&p, &[depth("own")]);
    let (answer, _) = deliver(&mut p, &ops);
    assert_eq!(answer["operations"][0]["placements"], json!(3));
    // The overrides stay, and none of them is in the part.
    assert_eq!(assembly(&p.w, p.data), around);
    assert_eq!(texts(&p.part()), ["gap / 4", "own"]);
}

#[test]
fn a_part_inside_takes_no_name_of_the_assembly() {
    let mut p = parameters();
    let own_id = own(&p).id;
    let add = |name: &str| json!({"action":"add_parameter","name":name,"expression":"1 mm"});
    let rename = |name: &str| json!({"action":"rename_parameter","parameter":own_id,"name":name});
    for (edit, name) in [
        (add("gap"), "gap"),
        (add("twice"), "twice"),
        (rename("twice"), "twice"),
    ] {
        let ops = ops(&p, &[("part_edit", edit)]);
        let said = refused(&mut p, &ops).to_string();
        let named = format!("The assembly around this part has a parameter named \"{name}\".");
        assert!(said.contains(&named), "{said}");
    }
    // Also one the same request gives the Assembly.
    let mut late = vec![on_assembly(&p, &add("late"))];
    late.extend(ops(&p, &[("part_edit", add("late"))]));
    let said = refused(&mut p, &late).to_string();
    assert!(said.contains("\"late\""), "{said}");

    // One hidden by hand can be edited and leave, and comes back with Revert.
    p.set_overrides(ParameterOverrides::new());
    let mine = Parameter::new("gap", "2 mm");
    typed_by_hand(&mut p.w, p.inside, [Part::SetParameter(mine.clone())]);
    for edit in [
        json!({"action":"edit_parameter","parameter":mine.id,"expression":"3 mm"}),
        json!({"action":"rename_parameter","parameter":mine.id,"name":"mine"}),
        json!({"action":"remove_parameter","parameter":mine.id}),
    ] {
        reverted(&mut p, &[("part_edit", edit)]);
    }
}

#[test]
fn revert_gives_a_part_inside_no_name_the_assembly_took_since() {
    for rename in [true, false] {
        let mut p = parameters();
        // Without an override, a parameter can leave the part.
        p.set_overrides(ParameterOverrides::new());
        let own = own(&p).id;
        let edit = if rename {
            json!({"action":"rename_parameter","parameter":own,"name":"mine"})
        } else {
            json!({"action":"remove_parameter","parameter":own})
        };
        let ops = ops(&p, &[("part_edit", edit)]);
        let (_, key) = deliver(&mut p, &ops);
        p.around(Tx::SetParameter(Parameter::new("own", "9 mm")));
        let part = p.part();
        assert_eq!(p.w.undo_batch(key), Err(Error::Stale), "{rename}");
        assert_eq!(p.part(), part);
    }
}

/// A name that was hidden before does not cover for one that Revert would hide.
#[test]
fn revert_looks_at_every_name_it_gives_a_part_inside() {
    let mut p = parameters();
    p.set_overrides(ParameterOverrides::new());
    let hidden = Parameter::new("gap", "2 mm");
    typed_by_hand(&mut p.w, p.inside, [Part::SetParameter(hidden.clone())]);
    let rename = |id: Uuid, name: &str| {
        let edit = json!({"action":"rename_parameter","parameter":id,"name":name});
        ("part_edit", edit)
    };
    let edits = [rename(own(&p).id, "other"), rename(hidden.id, "mine")];
    reverted(&mut p, &edits);
    let ops = ops(&p, &edits);
    let (_, key) = deliver(&mut p, &ops);
    p.around(Tx::SetParameter(Parameter::new("own", "9 mm")));
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale));
}

/// [`LEG`] sets `own` by a formula that reads the `gap` of the part, where the Assembly has a
/// `gap` too. Returns the one of the part.
fn read_by_a_placement(p: &mut Parameters) -> Parameter {
    let mine = Parameter::new("gap", "1 mm");
    typed_by_hand(&mut p.w, p.inside, [Part::SetParameter(mine.clone())]);
    let set = assembly(&p.w, p.data)
        .instance(LEG)
        .unwrap()
        .overrides
        .clone();
    assert_eq!(set[&own(p).id].text, "gap + 2 mm");
    mine
}

#[test]
fn a_name_a_placement_reads_stays_in_a_part_inside() {
    let mut p = parameters();
    let mine = read_by_a_placement(&mut p);
    let rename = json!({"action":"rename_parameter","parameter":mine.id,"name":"mine"});
    let remove = json!({"action":"remove_parameter","parameter":mine.id});
    let why = "sets a value for this part that reads its parameter \"gap\".";
    for edit in [&rename, &remove] {
        let ops = ops(&p, &[("part_edit", edit.clone())]);
        let said = refused(&mut p, &ops).to_string();
        assert!(said.contains("The placement \"Leg\" in \""), "{said}");
        assert!(said.contains(why), "{said}");
    }
    // With a value that does not read it, the name can go.
    let plain =
        json!({"action":"set_override","instance":LEG,"parameter":own(&p).id,"expression":"3 mm"});
    let mut first = vec![on_assembly(&p, &plain)];
    first.extend(ops(&p, &[("part_edit", rename)]));
    deliver(&mut p, &first);
    reverted(&mut p, &[("part_edit", remove)]);
}

/// The Assembly gets the name only after the part lost it, and the request changes the value or the
/// placement in between, so comparing them before and after it would show nothing.
#[test]
fn a_name_a_placement_reads_stays_whatever_else_a_request_does() {
    let rename =
        |id: Uuid, name: &str| json!({"action":"rename_parameter","parameter":id,"name":name});
    let set = |p: &Parameters, text: &str| json!({"action":"set_override","instance":LEG,"parameter":own(p).id,"expression":text});
    for case in [
        "another name in the value is renamed",
        "another name in the value is removed",
        "the Assembly has no such name yet",
        "the placements are copies of a pattern that goes",
        "the value is set in the same request",
        "another parameter of the part takes the name",
    ] {
        let mut p = parameters();
        let mine = read_by_a_placement(&mut p).id;
        let wide = Parameter::new("wide", "7 mm");
        typed_by_hand(&mut p.w, p.inside, [Part::SetParameter(wide.clone())]);
        let gap = p.gap;
        let twice = assembly(&p.w, p.data).parameters()[1].clone();
        assert_eq!(twice.name, "twice");
        let around = |p: &Parameters, edits: Vec<Value>| -> Vec<Value> {
            edits.iter().map(|edit| on_assembly(p, edit)).collect()
        };
        let leaves = ops(&p, &[("part_edit", rename(mine, "mine"))]);
        let away = around(&p, vec![rename(gap, "aside")]);
        let back = around(&p, vec![rename(gap, "gap")]);
        let detour = [&away[..], &leaves, &back].concat();
        let both = Expression::new("gap + twice", Units::default());
        let both = [(own(&p).id, both)].into();
        let request = match case {
            "another name in the value is renamed" => {
                p.set_overrides(both);
                let other = around(&p, vec![rename(twice.id, "double")]);
                [away, leaves, other, back].concat()
            }
            "another name in the value is removed" => {
                p.set_overrides(both);
                let remove = json!({"action":"remove_parameter","parameter":twice.id});
                [away, leaves, around(&p, vec![remove]), back].concat()
            }
            "the Assembly has no such name yet" => {
                p.set_overrides(ParameterOverrides::new());
                deliver(&mut p, &away);
                p.set_overrides(both);
                let add = json!({"action":"add_parameter","name":"gap","expression":"9 mm"});
                let other = around(&p, vec![add, rename(twice.id, "double")]);
                [leaves, other].concat()
            }
            "the placements are copies of a pattern that goes" => {
                let row = json!({"action":"create_linear_pattern","items":[LEG],"axis":"y","count":3,"spacing_mm":40});
                let row = around(&p, vec![row]);
                deliver(&mut p, &row);
                let row = assembly(&p.w, p.data).patterns()[0].id;
                let apart = json!({"action":"break_up_pattern","pattern":row});
                let first = around(&p, vec![apart, set(&p, "3 mm")]);
                [first, detour].concat()
            }
            "the value is set in the same request" => {
                p.set_overrides(ParameterOverrides::new());
                [around(&p, vec![set(&p, "gap + 2 mm")]), detour].concat()
            }
            _ => {
                let mut takes = ops(&p, &[("part_edit", rename(wide.id, "gap"))]);
                takes[0]["as"] = json!("taken");
                [away, leaves, takes, back].concat()
            }
        };
        let said = refused(&mut p, &request).to_string();
        let why = "sets a value for this part that reads its parameter \"gap\".";
        assert!(said.contains(why), "{case}: {said}");
    }
}

/// The same holds for a Part document, which an Assembly of another document places.
#[test]
fn a_name_a_placement_reads_stays_in_a_part_document() {
    let mut f = Fixture::new();
    let (whole, plain) = f.part(0.);
    let (document, data) = f.document::<AssemblyModule>();
    let parameters = [("gap", "1 mm"), ("wide", "7 mm"), ("own", "1 mm")];
    let [gap, wide, own] = parameters.map(|(name, text)| Parameter::new(name, text));
    for parameter in [&gap, &wide, &own] {
        f.modeling(plain, Part::SetParameter(parameter.clone()));
    }
    f.place(data, 10, plain, 0.);
    let value = Expression::new("gap + 2 mm", Units::default());
    let change = InstanceChange::SetOverrides([(own.id, value)].into());
    f.change(data, Tx::EditInstance { id: PLATE, change });
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let edit = |edit: Value| json!({"op":"part_edit","document":whole,"edit":edit});
    let rename = |id: Uuid, name: &str| {
        edit(json!({"action":"rename_parameter","parameter":id,"name":name}))
    };
    let remove = edit(json!({"action":"remove_parameter","parameter":gap.id}));
    let takes = rename(wide.id, "gap");
    let name = w
        .view()
        .open_document(document)
        .unwrap()
        .name()
        .into_owned();
    let why = format!("in \"{name}\" sets a value for this part that reads its parameter \"gap\".");
    for request in [
        json!([rename(gap.id, "mine")]),
        json!([rename(gap.id, "mine"), takes]),
        json!([remove, takes]),
    ] {
        let said = w.batch(whole.uuid(), &request, false, Uuid::new_v4());
        let said = said.unwrap_err().to_string();
        assert!(said.contains(&why), "{said}");
    }
    let plain = json!({"op":"assembly_edit","document":document,"edit":
        {"action":"set_override","instance":PLATE,"parameter":own.id,"expression":"wide - 4 mm"}});
    let request = json!([plain, rename(gap.id, "mine")]);
    w.batch(whole.uuid(), &request, false, Uuid::new_v4())
        .unwrap();
}

#[test]
fn revert_takes_no_name_from_a_part_inside_that_a_placement_reads() {
    let mut p = parameters();
    let late = json!({"action":"add_parameter","name":"late","expression":"1 mm"});
    let ops = ops(&p, &[("part_edit", late)]);
    let (_, key) = deliver(&mut p, &ops);
    let formula = Expression::new("late + 2 mm", Units::default());
    let own = own(&p).id;
    p.set_overrides([(own, formula)].into());
    p.around(Tx::SetParameter(Parameter::new("late", "9 mm")));
    let part = p.part();
    assert_eq!(p.w.undo_batch(key), Err(Error::Stale));
    assert_eq!(p.part(), part);
}

/// A pattern gets back a formula that asks for more copies by now, since its parameter grew.
#[test]
fn revert_keeps_the_pattern_limit_when_a_parameter_grew() {
    for inline in [true, false] {
        let mut f = Fixture::new();
        let (whole, plain) = f.part(0.);
        let (document, data) = f.document::<AssemblyModule>();
        let inside = f.inline_part(document);
        let name = "Leg".into();
        f.change(data, Tx::AddInlinePart(InlinePart { data: inside, name }));
        f.place(data, 10, inside, 0.);
        let count = Parameter::new("n", "3");
        f.change(data, Tx::SetParameter(count.clone()));
        f.modeling(plain, Part::SetParameter(count.clone()));
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let doc = if inline { document } else { whole };
        let run = |w: &mut Window, edits: &[Value]| {
            let ops = edits.iter().enumerate().map(|(i, edit)| {
                let mut op =
                    json!({"op":"part_edit","document":doc,"edit":edit,"as":format!("a{i}")});
                if inline {
                    op["inline_part"] = json!(inside);
                }
                op
            });
            let ops = ops.collect::<Vec<_>>();
            let done = w.batch(doc.uuid(), &json!(ops), false, Uuid::new_v4());
            let row = done.unwrap()["result"]["aliases"]["a0"]["id"].clone();
            (row, w.project.log().last().unwrap().key())
        };
        let array = json!({"action":"linear_pattern","name":"Array","source":"body","step":CUBE,
            "axis":"x","count":3,"spacing_mm":4});
        let reads = json!({"action":"expression","step":{"ref":"a0"},"field":"count",
            "unit":"count","expression":"n"});
        let (row, _) = run(&mut w, &[array, reads]);
        let plainly = json!({"action":"number","step":row,"field":"count","unit":"count",
            "value":4,"replace_expression":true});
        let (_, key) = run(&mut w, &[plainly]);
        let many = Parameter {
            expression: Expression::new("300", Units::default()),
            ..count
        };
        if inline {
            let view = w.view();
            let stored = view.open_data_by_id::<AssemblyModule>(data).unwrap();
            w.manual(&stored, Tx::SetParameter(many));
        } else {
            typed_by_hand(&mut w, plain, [Part::SetParameter(many)]);
        }
        let undone = w.undo_batch(key);
        assert!(
            matches!(undone, Err(Error::Limit(limit)) if limit.most == 256),
            "{inline}"
        );
    }
}

#[test]
fn picks_in_a_part_inside_go_stale_with_an_edit_of_the_assembly() {
    let mut p = parameters();
    let inside = p.inside;
    let edge = pick(&mut p, "edges", json!({"inline_part":inside}));
    let wider = json!({"action":"edit_parameter","parameter":p.gap,"expression":"5 mm"});
    let wider = on_assembly(&p, &wider);
    let round = ops(&p, &[fillet(&edge)]).remove(0);
    let said = refused(&mut p, &[wider.clone(), round.clone()]).to_string();
    assert!(
        said.contains("read the picks again after the assembly edit"),
        "{said}"
    );
    let name = (
        "part_edit",
        json!({"action":"rename","step":CUBE,"name":"Body"}),
    );
    let named = ops(&p, &[name, fillet(&edge)]);
    let said = refused(&mut p, &named).to_string();
    assert!(said.contains("already changed the Part"), "{said}");
    // A pick in the other part is none of this one.
    let other = pick(&mut p, "edges", json!({"path":[PLATE]}));
    let other = ops(&p, &[fillet(&other)]);
    refused(&mut p, &other);

    let (part, around) = (p.part(), assembly(&p.w, p.data));
    let (_, key) = deliver(&mut p, &[round, wider]);
    assert_eq!(p.part().steps().len(), 3);
    p.w.undo_batch(key).unwrap();
    assert_eq!((p.part(), assembly(&p.w, p.data)), (part, around));
}

#[test]
fn a_command_names_the_part_inside_that_it_edits() {
    let mut f = Fixture::new();
    let (document, data) = f.document::<AssemblyModule>();
    let [inside, beside, loose] = [0; 3].map(|_| f.inline_part(document));
    for part in [inside, beside] {
        let name = "Leg".into();
        f.change(data, Tx::AddInlinePart(InlinePart { data: part, name }));
    }
    let (whole, plain) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let edits = [
        (
            "part_edit",
            json!({"action":"rename","step":CUBE,"name":"Body"}),
        ),
        (
            "sketch_edit",
            json!({"action":"point","sketch":SKETCH,"xy_mm":[3,4]}),
        ),
    ];
    let mut run = |document: project::DocumentId, part: Option<DataId>, op: &Value| {
        let mut op = op.clone();
        op["document"] = json!(document);
        if let Some(part) = part {
            op["inline_part"] = json!(part);
        }
        let len = w.project.log_len();
        let done = w.batch(document.uuid(), &json!([op]), false, Uuid::new_v4());
        assert_eq!(done.is_ok(), w.project.log_len() > len);
        done
    };
    for (op, edit) in edits {
        let op = json!({"op":op,"edit":edit});
        for (document, part) in [
            (document, None),
            (document, Some(plain)),
            (document, Some(data)),
            (document, Some(loose)),
            (whole, Some(plain)),
            (whole, Some(inside)),
        ] {
            assert!(run(document, part, &op).is_err(), "{op} on {part:?}");
        }
        let nil = DataId::from_uuid(Uuid::nil());
        assert_eq!(run(document, Some(nil), &op), Err(Error::Invalid));
        run(document, Some(inside), &op).unwrap();
        run(whole, None, &op).unwrap();
    }
    let units = json!({"op":"part_edit","edit":{"action":"set_units","length":"in","angle":"rad"}});
    let said = run(document, Some(inside), &units).unwrap_err().to_string();
    assert!(said.contains("in the units of the assembly"), "{said}");
    // An alias belongs to the part it was given in.
    let made = json!({"op":"sketch_edit","document":document,"inline_part":inside,"as":"new",
        "edit":{"action":"create","name":"New","plane":"xy"}});
    let used = json!({"op":"sketch_edit","document":document,"inline_part":beside,
        "edit":{"action":"point","sketch":{"ref":"new"},"xy_mm":[3,4]}});
    let ops = json!([made, used]);
    let refused = w.batch(document.uuid(), &ops, false, Uuid::new_v4());
    let unknown = Error::input(design_tools::commands::NAME_UNKNOWN);
    assert_eq!(refused, Err(unknown.at(1)));
}

/// No plan both writes the Assembly and models in its part, whichever of the two was asked for.
#[test]
fn a_forged_plan_never_reaches_an_assembly_and_its_part() {
    let mut p = parameters();
    let own = own(&p).id;
    let edits = [
        (
            "part_edit",
            json!({"action":"rename","step":CUBE,"name":"Body"}),
        ),
        depth("gap"),
        (
            "part_edit",
            json!({"action":"edit_parameter","parameter":own,"expression":"2 mm"}),
        ),
        (
            "sketch_edit",
            json!({"action":"point","sketch":SKETCH,"xy_mm":[3,4]}),
        ),
    ];
    for op in ops(&p, &edits) {
        super::forged::ask(p.document.uuid());
        let done =
            p.w.batch(p.document.uuid(), &json!([op]), true, Uuid::new_v4());
        done.unwrap_or_else(|e| panic!("{op}: {e:?}"));
    }
    let edits = [
        json!({"action":"rename_parameter","parameter":p.gap,"name":"space"}),
        json!({"action":"remove_parameter","parameter":p.gap}),
        json!({"action":"edit_parameter","parameter":p.gap,"expression":"5 mm"}),
        json!({"action":"rename_inline","inline_part":p.inside,"name":"Foot"}),
        json!({"action":"move","instance":LEG,"translation_mm":[9,8,0],"rotation_deg":[0,0,0]}),
    ];
    forged(&mut p.w, p.document, &edits);
}

/// Whether History takes `writes` for those of a request, and what Revert says to them.
pub(super) fn marked(p: &Parameters, writes: &[Change]) -> (bool, Result<(), Error>) {
    let request = Uuid::new_v4();
    let project = &p.w.project;
    let author = revert::typed_author(project.uuid(), project.current_branch(), request);
    let mut w = Window::new(project.fork_replica(author));
    let mut cb = ChangeBuilder::from(&w.project);
    for write in writes {
        cb.push(write.clone());
    }
    w.project.apply_changes(cb, &modules::registry()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    (revert::committed(&w.project, request), w.undo_batch(key))
}

#[test]
fn history_takes_no_forged_edit_of_a_part_inside() {
    let p = parameters();
    let modeled = |tx| Change::new_transaction::<ModelingModule>(p.inside, tx);
    let around = |tx| Change::new_transaction::<AssemblyModule>(p.data, tx);
    let name = modeled(Part::Rename(Rename {
        id: CUBE,
        new_name: "Body".into(),
    }));
    let read = |text: &str| Part::SetExpression {
        step_id: CUBE,
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    };
    let renamed = around(Tx::RenameParameter {
        from: "gap".into(),
        to: "space".into(),
    });
    let part = p.part();
    let texts = part.outer_replaced("gap", "space").into_iter();
    let texts: Vec<_> = texts.map(modeled).collect();
    assert_eq!(texts.len(), 2);

    let [renamed, name, thicker] = [renamed, name, modeled(read("space * 2"))].map(|w| vec![w]);
    let accepted = [
        vec![modeled(read("gap"))],
        [&renamed[..], &texts, &name].concat(),
        [&name[..], &renamed, &texts].concat(),
        [&renamed[..], &texts, &thicker].concat(),
    ];
    for writes in accepted {
        assert_eq!(marked(&p, &writes), (true, Ok(())), "{writes:?}");
    }
    let other = [around(Tx::RenameParameter {
        from: "twice".into(),
        to: "double".into(),
    })];
    let refused = [
        // A step modeled in the place of a text the rename has to write, or before the last one.
        [&renamed[..], &name, &texts].concat(),
        [&renamed[..], &texts[..1], &name].concat(),
        [&renamed[..], &thicker].concat(),
        // Two parameter edits, of which the first misses a text.
        [&renamed[..], &texts[..1], &other, &name].concat(),
        // An edit of the Assembly alone that misses one.
        [&renamed[..], &texts[..1]].concat(),
    ];
    for writes in refused {
        assert_eq!(
            marked(&p, &writes),
            (false, Err(Error::Denied)),
            "{writes:?}"
        );
    }
}

/// An earlier build saved the rename alone for a part whose kept formula it leaves as it is. A part
/// with a formula in use that would read its own parameter gets no such rename.
/// Makes `gap` an area of the width `w` of the Assembly, which a part inside reads by the names of
/// its own, and gives the part a `w` of its own with the formula `own`. Takes out what reads `gap`.
fn with_an_area(p: &mut Parameters, own: &str) -> Uuid {
    let set = |text: &str| Expression::new(text, Units::default());
    p.set_overrides(ParameterOverrides::default());
    let change = InstanceChange::SetExpression(assembly_module::number::Number::Position(1), None);
    p.around(Tx::EditInstance { id: LEG, change });
    p.around(Tx::SetParameter(Parameter::new("w", "3 mm")));
    let around = assembly(&p.w, p.data);
    let gap = around.parameters().iter().find(|held| held.id == p.gap);
    p.around(Tx::SetParameter(Parameter {
        expression: set("w * w"),
        ..gap.unwrap().clone()
    }));
    let inner = p.part().parameters().iter().next().unwrap().clone();
    let width = Parameter::new("w", own);
    let id = width.id;
    let still = Part::SetExpression {
        step_id: CUBE,
        input: Input::Number(Number::Depth),
        expression: None,
        settled: None,
    };
    let inner = Parameter {
        expression: set("1 mm"),
        ..inner
    };
    let changes = [Part::SetParameter(inner), Part::SetParameter(width), still];
    typed_by_hand(&mut p.w, p.inside, changes);
    id
}

#[test]
fn a_parameter_without_a_value_in_a_part_inside_that_reads_it_stays() {
    let mut p = parameters();
    with_an_area(&mut p, "gap / 1 mm");
    let remove = json!({"action":"remove_parameter","parameter":p.gap});
    let remove = on_assembly(&p, &remove);
    // The part reads `gap` as `w * w`, and its own `w` reads `gap`.
    assert_eq!(
        refused(&mut p, std::slice::from_ref(&remove)),
        Error::Denied
    );

    // Once the part reads something else the parameter goes, and comes back.
    let own = (p.part().parameters().iter())
        .find(|own| own.name == "w")
        .unwrap()
        .clone();
    let expression = Expression::new("2 mm", Units::default());
    let own = Part::SetParameter(Parameter { expression, ..own });
    typed_by_hand(&mut p.w, p.inside, [own]);
    let before = (assembly(&p.w, p.data), p.part());
    let (_, key) = deliver(&mut p, &[remove]);
    p.w.undo_batch(key).unwrap();
    assert_eq!((assembly(&p.w, p.data), p.part()), before);
}

#[test]
fn a_parameter_without_a_value_in_an_override_that_reads_it_stays() {
    let mut p = parameters();
    let width = with_an_area(&mut p, "2 mm");
    let read = Expression::new("gap / 1 mm", Units::default());
    p.set_overrides([(width, read)].into());
    let remove = json!({"action":"remove_parameter","parameter":p.gap});
    let remove = on_assembly(&p, &remove);
    let why = refused(&mut p, &[remove]);
    assert!(
        matches!(&why, Error::Design(why) if why.contains("override")),
        "{why:?}"
    );
}

#[test]
fn history_knows_a_rename_that_leaves_a_kept_formula() {
    let mut p = with_a_kept_formula();
    let rename = Tx::RenameParameter {
        from: "gap".into(),
        to: "space".into(),
    };
    let saved = [Change::new_transaction::<AssemblyModule>(p.data, rename)];
    assert_eq!(marked(&p, &saved), (true, Ok(())));
    let depth = Part::SetExpression {
        step_id: CUBE,
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new("gap / 2", Units::default())),
        settled: None,
    };
    typed_by_hand(&mut p.w, p.inside, [depth]);
    assert_eq!(marked(&p, &saved), (false, Err(Error::Denied)));
}

/// Data of the Assembly document that the Assembly does not list as a part stays out of reach of
/// Revert. History looks for the Assembly only where it replays the writes, not for a parameter.
#[test]
fn revert_takes_no_edit_of_data_that_is_no_part_of_its_assembly() {
    let mut p = parameters();
    let view = p.w.view();
    let mut cb = ChangeBuilder::from(&view);
    let owner = view.open_document(p.document).unwrap();
    let loose = owner.create_data::<ModelingModule>(&mut cb).id;
    p.w.project.apply_changes(cb, &modules::registry()).unwrap();
    let add = Part::SetParameter(Parameter::new("late", "1 mm"));
    typed_by_hand(&mut p.w, loose, [add]);
    let edit = |data| {
        let view = p.w.view();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let old = part.persistent.parameters().iter().next().unwrap().clone();
        let expression = Expression::new("2 mm", Units::default());
        let tx = Part::SetParameter(Parameter { expression, ..old });
        Change::new_transaction::<ModelingModule>(data, tx)
    };
    assert_eq!(marked(&p, &[edit(p.inside)]), (true, Ok(())));
    assert_eq!(marked(&p, &[edit(loose)]), (true, Err(Error::Stale)));
    let formula = Part::SetExpression {
        step_id: CUBE,
        input: Input::Number(Number::Depth),
        expression: None,
        settled: None,
    };
    let replayed = [Change::new_transaction::<ModelingModule>(loose, formula)];
    assert_eq!(marked(&p, &replayed), (false, Err(Error::Denied)));
}

/// What a person has open in a part inside stays as in a Part document, and so does their Undo.
#[test]
fn an_edit_of_a_part_inside_leaves_an_open_draft_alone() {
    let mut f = Fixture::new();
    let (whole, plain) = f.part(0.);
    let (document, data) = f.document::<AssemblyModule>();
    let inside = f.inline_part(document);
    let name = "Leg".into();
    f.change(data, Tx::AddInlinePart(InlinePart { data: inside, name }));
    f.place(data, 10, inside, 0.);
    let mut reverts = Vec::new();
    for (document, part, inline) in [(whole, plain, None), (document, inside, Some(inside))] {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let stored = |w: &Window| {
            let view = w.view();
            let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
            (part.persistent.clone(), part.session_data.draft.clone())
        };
        let mine = Rename {
            id: SKETCH,
            new_name: "Mine".into(),
        };
        let view = w.view();
        let mut cb = ChangeBuilder::from(&view);
        let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
        data.apply_persistent(Part::Rename(mine), &mut cb);
        // A workspace writes into the Undo history of the part.
        let reg = modules::registry();
        w.project.apply_changes_in(cb, part, &reg).unwrap();
        let draft = Draft {
            item: stored(&w).0.steps()[1].clone(),
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        };
        let view = w.view();
        let mut cb = ChangeBuilder::from(&view);
        view.open_data_by_id::<ModelingModule>(part)
            .unwrap()
            .apply_session(SessionChange::OpenDraft(draft.clone()), &mut cb);
        w.project.apply_changes(cb, &modules::registry()).unwrap();

        // The assistant edits the step that is open.
        let mut op = json!({"op":"part_edit","document":document,"edit":{
            "action":"number","step":CUBE,"field":"depth","unit":"mm","value":3}});
        if let Some(part) = inline {
            op["inline_part"] = json!(part);
        }
        w.batch(document.uuid(), &json!([op]), false, Uuid::new_v4())
            .unwrap();
        let key = w.project.log().last().unwrap().key();
        let revert = |w: &Window| {
            let project = w.project.fork_replica(UserId::new());
            let cache = ModelCache::new(modules::kinds());
            revert::proposal(project, key, &cache).map(|entries| entries.len())
        };
        let mut reverted = vec![revert(&w)];
        let (after, open) = stored(&w);
        assert_ne!(after.steps()[1], draft.item);
        assert_eq!(open.as_ref(), Some(&draft));
        // Undo takes back what the person did last, not what the assistant did.
        assert!(w.project.can_undo_in(part));
        w.project.undo_in(part);
        let (undone, open) = stored(&w);
        assert_eq!(undone.steps()[0].name, "Step 1");
        assert_eq!(undone.steps()[1], after.steps()[1]);
        assert_eq!(open.as_ref(), Some(&draft));
        reverted.push(revert(&w));
        reverts.push(reverted);
    }
    assert_eq!(reverts[0][0], Ok(2));
    assert_eq!(reverts[0], reverts[1]);
}

/// The material of the one body of the part inside, if it has an entry for it.
fn given(p: &Parameters) -> Option<Option<Uuid>> {
    let part = p.part();
    let given = part.body_materials().first().map(|(_, material)| *material);
    given
}

fn listed(p: &Parameters, material: Uuid) -> bool {
    let (view, id) = (p.w.view(), materials::library_id(&p.w.project));
    let library = materials::library(&view, id);
    library.is_some_and(|library| library.listed().any(|held| held.id == material))
}

/// Runs `edits` on the part inside, which leave the Assembly around it alone.
fn on_materials(p: &mut Parameters, edits: &[Value]) -> (Value, LogKey) {
    let around = assembly(&p.w, p.data);
    let edits: Vec<_> = edits.iter().map(|e| ("part_edit", e.clone())).collect();
    let ops = ops(p, &edits);
    let done = deliver(p, &ops);
    assert_eq!(done.0["affected_documents"], json!([p.document]));
    assert_eq!(assembly(&p.w, p.data), around);
    done
}

#[test]
fn a_part_inside_takes_and_loses_a_material() {
    let mut p = parameters();
    let brass = materials::built_in_named("Brass").unwrap().id;
    let give =
        |material: Value| json!({"action":"set_material","body_steps":[CUBE],"material":material});
    let part = p.part();

    let used = json!({"action":"use_material","material":brass});
    let (_, key) = on_materials(&mut p, &[used, give(json!(brass))]);
    assert!(listed(&p, brass));
    assert_eq!(given(&p), Some(Some(brass)));
    assert_eq!(p.part().steps(), part.steps());
    p.w.undo_batch(key).unwrap();
    assert_eq!(p.part(), part);
    // A material that came in stays, as after a batch on a Part document.
    assert!(listed(&p, brass));

    let added = json!({"action":"add_material","name":"Frosted"});
    let (answer, _) = on_materials(&mut p, &[added, give(json!({"ref":"a0"}))]);
    let frosted: Uuid = serde_json::from_value(answer["aliases"]["a0"]["id"].clone()).unwrap();
    assert_eq!(given(&p), Some(Some(frosted)));

    let made = p.part();
    let deleted = json!({"action":"delete_material","material":frosted});
    let (_, key) = on_materials(&mut p, &[deleted]);
    assert!(!listed(&p, frosted));
    assert_eq!(given(&p), Some(None));
    p.w.undo_batch(key).unwrap();
    assert!(listed(&p, frosted));
    assert_eq!(p.part(), made);
}

#[test]
fn a_command_on_materials_names_a_part_that_is_there() {
    const NOT_INSIDE: &str = "models no part with this inline_part ID";
    let mut p = parameters();
    let brass = materials::built_in_named("Brass").unwrap().id;
    let edit = json!({"action":"use_material","material":brass});
    let op = json!({"op":"part_edit","document":p.document,"edit":edit});
    let error = refused(&mut p, std::slice::from_ref(&op));
    assert!(format!("{error:?}").contains("is no Part"), "{error:?}");
    for part in [json!(Uuid::new_v4()), json!(p.data)] {
        let mut op = op.clone();
        op["inline_part"] = part;
        let error = refused(&mut p, &[op]);
        assert!(format!("{error:?}").contains(NOT_INSIDE), "{error:?}");
    }
    assert!(!listed(&p, brass));
}
