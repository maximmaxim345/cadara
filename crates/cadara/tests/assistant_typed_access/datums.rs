//! Datum planes, axes and points an assistant makes from picks, changes and reverts.
use super::{common, part_tree::Part, Window};
use desktop_mcp::policy::Error;
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::{Input, Number},
    operation::{
        datum::{DatumChange, DatumKind},
        datum_axis::DatumAxis,
        move_body::MoveBody,
        ModelingChange, ModelingOperation,
    },
    persistent_data::{Create, ModelingTransaction as Tx},
    placement::Placement,
};
use serde_json::{json, Value};
use uuid::Uuid;

/// A cube of 1 mm from the origin.
fn cube() -> Part {
    let mut f = common::Fixture::new();
    let at = f.part(0.);
    Part::new(&f, at)
}

fn page(part: &mut Part, query: &str) -> Value {
    let read = json!({"document":part.document,"query":query});
    part.window.call("geometry", read).unwrap()["result"].clone()
}

/// The pick of the one item of `query` whose center lies at `at`.
fn pick(page: &Value, at: [f64; 3]) -> Value {
    let near = |item: &&Value| {
        let center = item["centroid_mm"].as_array().unwrap().iter();
        center
            .zip(at)
            .all(|(x, y)| (x.as_f64().unwrap() - y).abs() < 1e-6)
    };
    let mut items = page["items"].as_array().unwrap().iter().filter(near);
    let found = items.next().expect("an item lies there");
    assert!(items.next().is_none());
    json!({"kind":"pick","pick":found["selection"]})
}

/// Commits one command with picks, which only hold while nothing changes.
fn commit(part: &mut Part, edits: &[Value]) -> Result<Value, Error> {
    let revision = json!({"document":part.document});
    let revision = part.window.call("snapshot", revision)?["revision"].clone();
    let ops: Vec<_> = edits
        .iter()
        .map(|edit| json!({"op":"part_edit","document":part.document,"edit":edit}))
        .collect();
    let batch = json!({"revision":revision,"request_id":Uuid::new_v4(),"operations":ops});
    let reply = part.window.call("batch", batch)?;
    Ok(reply["result"]["operations"][0].clone())
}

fn undo_last(window: &mut Window) {
    let key = window.project.log().last().unwrap().key();
    window.undo_batch(key).unwrap();
}

fn close(value: &Value, wanted: [f64; 3]) {
    let value = value
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap());
    let value: Vec<_> = value.collect();
    let near = value.iter().zip(wanted).all(|(x, y)| (x - y).abs() < 1e-9);
    assert!(near, "{value:?} is not {wanted:?}");
}

#[test]
fn datums_follow_picked_geometry_and_revert() {
    let mut part = cube();
    let before = part.part();
    let datum = |kind: &str, inputs: Value, more: Value| {
        let mut edit = json!({"action":"datum","name":"Guide","kind":kind,"inputs":inputs});
        edit.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        edit
    };
    let origin = json!({"kind":"plane","plane":"xy"});
    let top = [0.5, 0.5, 1.];
    let along = [0.5, 0., 1.];
    // Where each lies and the way it faces or runs. `None` for a point.
    for (query, build, place, way) in [
        (
            "faces",
            &(|p: &Value| {
                datum(
                    "offset_plane",
                    json!([pick(p, top)]),
                    json!({"offset_mm":2}),
                )
            }) as &dyn Fn(&Value) -> Value,
            None,
            Some([0., 0., 1.]),
        ),
        (
            "edges",
            &|p| {
                let line = pick(p, along);
                datum(
                    "angle_plane",
                    json!([origin, line]),
                    json!({"angle_deg":90}),
                )
            },
            None,
            None,
        ),
        (
            "vertices",
            &|p| {
                // Clockwise from above, so their order alone would face the plane down.
                let corners = [[1., 1., 1.], [1., 0., 1.], [0., 0., 1.]];
                let points: Vec<_> = corners.map(|at| pick(p, at)).into();
                datum("points_plane", json!(points), json!({}))
            },
            None,
            Some([0., 0., 1.]),
        ),
        (
            "vertices",
            &|p| {
                let corners = [[1., 1., 1.], [1., 0., 1.], [0., 0., 1.]];
                let points: Vec<_> = corners.map(|at| pick(p, at)).into();
                datum("points_plane", json!(points), json!({"flip":true}))
            },
            None,
            Some([0., 0., -1.]),
        ),
        (
            "vertices",
            &|p| {
                let ends = [[1., 1., 1.], [1., 0., 1.]].map(|at| pick(p, at));
                datum("points_axis", json!(ends), json!({}))
            },
            None,
            Some([0., -1., 0.]),
        ),
        (
            "vertices",
            &|p| datum("point", json!([pick(p, [1., 0., 1.])]), json!({})),
            Some([1., 0., 1.]),
            None,
        ),
        (
            "edges",
            &|p| {
                let lines = [along, [1., 0.5, 1.]].map(|at| pick(p, at));
                datum("lines_point", json!(lines), json!({}))
            },
            Some([1., 0., 1.]),
            None,
        ),
        (
            "faces",
            &|p| {
                let planes = [top, [0.5, 0., 0.5]].map(|at| pick(p, at));
                datum("planes_axis", json!(planes), json!({}))
            },
            None,
            None,
        ),
    ] {
        let picks = page(&mut part, query);
        let edit = build(&picks);
        let reply = commit(&mut part, std::slice::from_ref(&edit))
            .unwrap_or_else(|error| panic!("{edit}: {error}"));
        let made = page(&mut part, "datums")["items"][0].clone();
        assert_eq!(made["step"], reply["object"]);
        assert_eq!(made["type"], reply["datum"], "{edit}");
        if let Some(at) = place {
            close(&made["point_mm"], at);
        }
        if let Some(way) = way {
            let field = if made["type"] == "axis" {
                "direction"
            } else {
                "normal"
            };
            close(&made[field], way);
        }
        undo_last(&mut part.window);
        assert_eq!(part.part(), before, "{edit}");
    }

    // A flat face is no cylinder, and picks of another moment are refused.
    let faces = page(&mut part, "faces");
    let round = datum(
        "tangent_plane",
        json!([pick(&faces, top)]),
        json!({"angle_deg":0}),
    );
    assert!(commit(&mut part, &[round]).is_err());
    let offset = datum(
        "offset_plane",
        json!([pick(&faces, top)]),
        json!({"offset_mm":2}),
    );
    commit(&mut part, std::slice::from_ref(&offset)).unwrap();
    assert!(commit(&mut part, &[offset]).is_err());
}

#[test]
fn a_changed_datum_keeps_its_formula_and_reverts() {
    let mut part = cube();
    let plane = |plane: &str| json!({"kind":"plane","plane":plane});
    let (_, reply) = part
        .run(&[
            json!({"action":"datum","name":"Guide","kind":"offset_plane",
            "inputs":[plane("xy")],"offset_mm":5}),
        ])
        .unwrap();
    let datum: Uuid = serde_json::from_value(reply[0]["object"].clone()).unwrap();
    assert_eq!(reply[0]["datum"], "plane");
    let change = |kind: &str, inputs: Value| json!({"action":"edit_datum","step":datum,"kind":kind,"inputs":inputs});
    part.reverts(&[change("offset_plane", json!([plane("yz")]))]);
    part.reverts(&[change("midway_plane", json!([plane("yz"), plane("xy")]))]);
    // A step that is removed beside it takes another way back.
    let bar = part.part().steps()[1].id;
    part.reverts(&[
        json!({"action":"remove","step":bar}),
        change("offset_plane", json!([plane("yz")])),
    ]);

    let input = Input::Number(Number::Offset);
    let typed = |text: &str| Tx::SetExpression {
        step_id: datum,
        input,
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    };
    let mut given = change("offset_plane", json!([plane("yz")]));
    given["offset_mm"] = json!(8);
    // A sum without a parameter is a value like any other.
    part.by_hand(typed("2 * 3 mm"));
    part.reverts(std::slice::from_ref(&given));
    part.by_hand(Tx::SetParameter(Parameter {
        id: Uuid::new_v4(),
        ..Parameter::new("gap", "6 mm")
    }));
    part.by_hand(typed("gap"));
    assert!(part.run(&[given]).is_err(), "the formula stays");
    let (key, _) = part
        .run(&[change("offset_plane", json!([plane("xz")]))])
        .unwrap();
    let kept = part.part();
    let step = kept.steps().iter().find(|s| s.id == datum).unwrap();
    assert!(step.formula(&input).is_some());

    // The user moved the datum since.
    part.by_hand(Tx::Edit {
        step_id: datum,
        change: ModelingChange::Datum(DatumChange::SetOffset(1.)),
    });
    assert_eq!(part.window.undo_batch(key), Err(Error::Stale));
}

/// A datum made from picks and origin planes and axes, whose inputs change.
struct Datum {
    part: Part,
    kind: &'static str,
    step: Value,
}

impl Datum {
    /// Makes one of `kind` from the inputs that `inputs` finds in the Part.
    fn new(
        mut part: Part,
        kind: &'static str,
        more: &Value,
        inputs: impl Fn(&mut Part) -> Value,
    ) -> Self {
        let mut edit = json!({"action":"datum","name":"Guide","kind":kind});
        edit["inputs"] = inputs(&mut part);
        for (key, value) in more.as_object().unwrap() {
            edit[key] = value.clone();
        }
        let step = commit(&mut part, &[edit]).unwrap()["object"].clone();
        Self { part, kind, step }
    }

    fn change(&mut self, more: &Value, inputs: impl Fn(&mut Part) -> Value) -> Result<(), Error> {
        let mut edit = json!({"action":"edit_datum","step":self.step,"kind":self.kind});
        edit["inputs"] = inputs(&mut self.part);
        for (key, value) in more.as_object().unwrap() {
            edit[key] = value.clone();
        }
        commit(&mut self.part, &[edit]).map(|_| ())
    }

    /// Where it lies, and the way it faces or runs.
    fn lies(&mut self) -> [Value; 2] {
        let page = page(&mut self.part, "datums");
        let [item] = &page["items"].as_array().unwrap()[..] else {
            panic!("{page} is not one datum");
        };
        let way = if item["type"] == "axis" {
            "direction"
        } else {
            "normal"
        };
        [item["origin_mm"].clone(), item[way].clone()]
    }

    fn way(&mut self) -> Value {
        let [_, way] = self.lies();
        way
    }
}

fn corners(at: impl Into<Vec<[f64; 3]>>) -> impl Fn(&mut Part) -> Value {
    let at = at.into();
    move |part| {
        let page = page(part, "vertices");
        at.iter().map(|at| pick(&page, *at)).collect()
    }
}

fn picks(query: &str, at: [f64; 3]) -> impl Fn(&mut Part) -> Value + '_ {
    move |part| json!([pick(&page(part, query), at)])
}

fn plane(plane: &str) -> Value {
    json!({"kind":"plane","plane":plane})
}

#[test]
fn a_changed_datum_keeps_the_way_it_faced() {
    let none = json!({});
    for (flip, side) in [(false, 1.), (true, -1.)] {
        let flipped = json!({ "flip": flip });
        let top = [[1., 0., 1.], [1., 1., 1.], [0., 0., 1.]];
        let mut datum = Datum::new(cube(), "points_plane", &flipped, corners(top));
        close(&datum.way(), [0., 0., side]);
        // In another order, which alone would face it the other way.
        let other = [[1., 1., 1.], [1., 0., 1.], [0., 1., 1.]];
        datum.change(&none, corners(other)).unwrap();
        close(&datum.way(), [0., 0., side]);
        datum.change(&json!({"flip":true}), corners(top)).unwrap();
        close(&datum.way(), [0., 0., -side]);

        let on = |axis: &'static str, at: [f64; 3]| {
            move |part: &mut Part| {
                let point = pick(&page(part, "vertices"), at);
                json!([{"kind":"axis","axis":axis}, point])
            }
        };
        let kind = "line_and_point_plane";
        let mut datum = Datum::new(cube(), kind, &flipped, on("x", [0., 1., 0.]));
        close(&datum.way(), [0., 0., side]);
        datum.change(&none, on("y", [1., 0., 0.])).unwrap();
        close(&datum.way(), [0., 0., side]);

        let of = |planes: [&'static str; 2]| move |_: &mut Part| json!(planes.map(plane));
        let mut datum = Datum::new(cube(), "planes_axis", &flipped, of(["xy", "xz"]));
        close(&datum.way(), [side, 0., 0.]);
        datum.change(&none, of(["xz", "xy"])).unwrap();
        close(&datum.way(), [side, 0., 0.]);
    }
}

#[test]
fn a_changed_two_point_axis_keeps_the_way_it_ran() {
    let ends = [[1., 1., 1.], [1., 0., 1.]];
    let flip = json!({"flip":true});
    let mut axis = Datum::new(cube(), "points_axis", &flip, corners(ends));
    close(&axis.way(), [0., 1., 0.]);

    let mut axis = Datum::new(cube(), "points_axis", &json!({}), corners(ends));
    close(&axis.way(), [0., -1., 0.]);
    // The user presses Flip in the dialog.
    let step: Uuid = serde_json::from_value(axis.step.clone()).unwrap();
    let held = axis.part.part();
    let held = held.steps().iter().find(|s| s.id == step).unwrap();
    let ModelingOperation::Datum(mut turned) = held.operation.clone() else {
        panic!("the step is a datum");
    };
    let DatumKind::Axis(DatumAxis::Points { flip: way, .. }) = &mut turned.kind else {
        panic!("the datum is an axis through points");
    };
    *way = true;
    axis.part.by_hand(Tx::Edit {
        step_id: step,
        change: ModelingChange::Datum(DatumChange::SetKind(Box::new(turned.kind))),
    });
    close(&axis.way(), [0., 1., 0.]);
    // Its second point moves, named in the same order.
    let lower = corners([[1., 1., 1.], [1., 0., 0.]]);
    axis.change(&json!({}), lower).unwrap();
    let half = std::f64::consts::FRAC_1_SQRT_2;
    close(&axis.way(), [0., half, half]);
    axis.change(&flip, corners(ends)).unwrap();
    close(&axis.way(), [0., -1., 0.]);
}

#[test]
fn a_tangent_plane_moves_to_another_cylinder() {
    let mut rods = cube();
    let id = rods.document.uuid();
    let mut ops = vec![];
    for (sketch, center, x) in [("s", "c", 10), ("t", "d", 30)] {
        let on = json!({ "ref": sketch });
        ops.extend([
            json!({"op":"sketch_edit","document":id,"as":sketch,"edit":
                {"action":"create","name":sketch,"plane":"xy"}}),
            json!({"op":"sketch_edit","document":id,"as":center,"edit":
                {"action":"point","sketch":on,"xy_mm":[x,0]}}),
            json!({"op":"sketch_edit","document":id,"edit":
                {"action":"circle","sketch":on,"center":{"ref":center},"radius_mm":2}}),
            json!({"op":"part_edit","document":id,"edit":
                {"action":"extrude","name":"Rod","sketch":on,"mode":"new_body","depth_mm":5}}),
        ]);
    }
    let ops = json!(ops);
    rods.window.batch(id, &ops, false, Uuid::new_v4()).unwrap();
    let round = |x: f64, base: Option<&'static str>| {
        move |part: &mut Part| {
            let face = pick(&page(part, "faces"), [x, 0., 2.5]);
            let base = base.map(plane);
            json!([face].into_iter().chain(base).collect::<Vec<_>>())
        }
    };
    let angle = json!({"angle_deg":30});
    let mut datum = Datum::new(rods, "tangent_plane", &angle, round(10., None));
    for more in [json!({}), json!({"flip":true})] {
        datum.change(&more, round(30., None)).unwrap();
        let [there, way] = datum.lies();
        datum.change(&json!({}), round(10., None)).unwrap();
        let [here, kept] = datum.lies();
        let numbers =
            |value: &Value| -> [f64; 3] { serde_json::from_value(value.clone()).unwrap() };
        close(&kept, numbers(&way));
        let [x, y, z] = numbers(&there);
        close(&here, [x - 20., y, z]);
        // It touches the rod, which has a radius of 2 mm.
        let (at, normal) = (numbers(&here), numbers(&kept));
        let apart = (at[0] - 10.).mul_add(normal[0], at[1] * normal[1]);
        assert!((apart.abs() - 2.).abs() < 1e-9, "{apart}");
    }
    let kept = datum.lies();
    // The plane an angle starts at runs along its cylinder.
    assert!(datum.change(&json!({}), round(10., Some("xy"))).is_err());
    assert_eq!(datum.lies(), kept);
    datum.change(&json!({}), round(10., Some("yz"))).unwrap();
    assert_ne!(datum.lies(), kept);
}

/// Moves the cube as the user does with the Move step.
fn moved(part: &mut Part, translation: [f64; 3], rotation_deg: [f64; 3]) -> Uuid {
    let body = part.part().build().bodies[0].id.clone();
    let id = Uuid::new_v4();
    part.by_hand(Tx::Create(Create {
        id,
        before: None,
        name: "Move".into(),
        operation: ModelingOperation::Move(MoveBody {
            body: Some(body),
            placement: Placement {
                translation,
                rotation_deg,
            },
            ..MoveBody::default()
        }),
        part_number: None,
        joins_touching: false,
        folder: None,
    }));
    id
}

fn refused(datum: &mut Datum, more: &Value, why: &str, inputs: impl Fn(&mut Part) -> Value) {
    let before = datum.part.part();
    let refusal = datum.change(more, inputs).unwrap_err().to_string();
    assert!(refusal.contains(why), "{refusal}");
    assert_eq!(datum.part.part(), before);
}

#[test]
fn a_pick_a_later_step_moved_does_not_go_into_an_earlier_datum() {
    let none = json!({});
    let offset = json!({"offset_mm":5});
    let moves = "A later step moves or changes";
    let on = |_: &mut Part| json!([plane("xy")]);
    let mut datum = Datum::new(cube(), "offset_plane", &offset, on);
    moved(&mut datum.part, [0., 0., 10.], [0.; 3]);
    let top = picks("faces", [0.5, 0.5, 11.]);
    refused(&mut datum, &none, moves, &top);
    // Behind that step the face lies where the assistant saw it.
    let last = json!({"action":"reorder","step":datum.step});
    datum.part.run(&[last]).unwrap();
    datum.change(&none, &top).unwrap();
    let [at, way] = datum.lies();
    close(&way, [0., 0., 1.]);
    assert!((at[2].as_f64().unwrap() - 16.).abs() < 1e-9, "{at}");

    // An edge and corners of a cube that is turned around later.
    let mut axis = Datum::new(cube(), "line_axis", &none, picks("edges", [0.5, 0., 1.]));
    let turned = moved(&mut axis.part, [0.; 3], [0., 0., 180.]);
    refused(&mut axis, &none, moves, picks("edges", [-0.5, -1., 1.]));
    let mut ends = Datum::new(
        cube(),
        "points_axis",
        &none,
        corners([[1., 1., 1.], [1., 0., 1.]]),
    );
    moved(&mut ends.part, [0.; 3], [0., 0., 180.]);
    let there = corners([[-1., -1., 1.], [-1., 0., 1.]]);
    refused(&mut ends, &none, moves, there);

    // A suppressed step moves nothing.
    axis.part.by_hand(Tx::Suppress {
        step_id: turned,
        suppressed: true,
    });
    let other = picks("edges", [0.5, 1., 1.]);
    axis.change(&none, other).unwrap();
}

#[test]
fn a_datum_takes_a_face_a_later_step_only_cuts_into() {
    let none = json!({});
    let offset = json!({"offset_mm":5});
    let on = |_: &mut Part| json!([plane("xy")]);
    let mut datum = Datum::new(cube(), "offset_plane", &offset, on);
    let drill = json!({"action":"through_hole","name":"Drill","plane":"xy",
        "centers_mm":[[0.25,0.25]],"diameter_mm":0.2});
    datum.part.run(&[drill]).unwrap();
    // The hole takes a bit of the top face, whose middle moves a little.
    let area = std::f64::consts::PI * 0.01;
    let middle = area.mul_add(-0.25, 0.5) / (1. - area);
    datum
        .change(&none, picks("faces", [middle, middle, 1.]))
        .unwrap();
    let [at, way] = datum.lies();
    close(&way, [0., 0., 1.]);
    assert!((at[2].as_f64().unwrap() - 6.).abs() < 1e-9, "{at}");

    // The wall of the hole comes after the datum.
    let mut axis = Datum {
        kind: "line_axis",
        ..datum
    };
    let wall = picks("faces", [0.25, 0.25, 0.5]);
    refused(&mut axis, &none, "A later step makes", wall);
}

#[test]
fn a_datum_reads_steps_and_sketches_of_the_same_batch() {
    let mut part = cube();
    let id = part.document.uuid();
    let named = |alias: &str| json!({ "ref": alias });
    let start = |datum: Value| {
        json!([
            {"op":"sketch_edit","document":id,"as":"sketch","edit":
                {"action":"create","name":"Holes","plane":"xy"}},
            {"op":"sketch_edit","document":id,"as":"corner","edit":
                {"action":"point","sketch":named("sketch"),"xy_mm":[3,4]}},
            {"op":"part_edit","document":id,"as":"low","edit":
                {"action":"datum","name":"Low","kind":"offset_plane","offset_mm":2,
                    "inputs":[{"kind":"plane","plane":"xy"}]}},
            {"op":"part_edit","document":id,"edit":datum},
        ])
    };
    let item = |sketch: &str, item: &str| {
        json!({"action":"datum","name":"Corner","kind":"point",
            "inputs":[{"kind":"sketch_item","sketch":named(sketch),"item":named(item)}]})
    };
    let on = json!({"action":"datum","name":"High","kind":"offset_plane","offset_mm":2,
        "inputs":[{"kind":"datum","step":named("low")}]});
    let mut batch = |datum: Value| part.window.batch(id, &start(datum), true, Uuid::new_v4());
    batch(item("sketch", "corner")).unwrap();
    batch(on).unwrap();
    for wrong in [
        item("corner", "corner"),
        item("sketch", "low"),
        item("low", "corner"),
    ] {
        assert!(batch(wrong.clone()).is_err(), "{wrong}");
    }
}
