//! The commands that modify a sketch only take what belongs to the sketch they name.
use super::{common::Fixture, *};
use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use modeling_module::{
    expression::{Expression, Parameter, Units},
    inputs::{NoProject, ProjectInputs},
    number::Input,
    operation::{
        sketch::{Point2D, Sketch, SketchChange, SketchEntity, SketchPoint, X_AXIS},
        sketch_pattern::{PatternKind, PatternRow, PatternValue, SketchPattern},
        sketch_text::{SketchFont, TextChange},
        ModelingChange, ModelingOperation,
    },
    persistent_data::{ModelingTransaction, PersistentData},
};
use module::DataSection;
use project::Attachment;

/// The two sketch steps. The first only has points, with the ids of items of the second, so that
/// an alias of it names something the second sketch has as well.
const FIRST: Uuid = Uuid::from_u128(1);
const SECOND: Uuid = Uuid::from_u128(2);

/// What the commands name in the second sketch.
const LONE: Uuid = Uuid::from_u128(10);
const CORNER: Uuid = Uuid::from_u128(12);
const LINE: Uuid = Uuid::from_u128(15);
const FREE_CIRCLE: Uuid = Uuid::from_u128(25);
const SIZED_CIRCLE: Uuid = Uuid::from_u128(22);
const PATTERN: Uuid = Uuid::from_u128(30);
const FILLET: Uuid = Uuid::from_u128(31);
const TEXT: Uuid = Uuid::from_u128(32);

fn sketch() -> Sketch {
    let id = Uuid::from_u128;
    drawn(&[
        (10, json!({"action":"point","xy_mm":[-50,0]})),
        (11, json!({"action":"point","xy_mm":[0,0]})),
        (12, json!({"action":"point","xy_mm":[40,0]})),
        (13, json!({"action":"point","xy_mm":[40,30]})),
        (14, json!({"action":"point","xy_mm":[0,30]})),
        (15, json!({"action":"line","start":id(11),"end":id(12)})),
        (16, json!({"action":"line","start":id(12),"end":id(13)})),
        (17, json!({"action":"line","start":id(13),"end":id(14)})),
        (20, json!({"action":"circle","center":id(11),"radius_mm":5})),
        (21, json!({"action":"circle","center":id(14),"radius_mm":3})),
        (22, json!({"action":"circle","center":id(10),"radius_mm":5})),
        (25, json!({"action":"circle","center":id(10),"radius_mm":8})),
        (
            23,
            json!({"action":"constrain","relation":{"kind":"radius","entity":id(20),"radius_mm":5}}),
        ),
        (
            24,
            json!({"action":"constrain","relation":{"kind":"equal_radius","a":id(20),"b":id(22)}}),
        ),
        (
            30,
            json!({"action":"pattern","curves":[id(21)],"layout":{"kind":"offset","distance_mm":1}}),
        ),
        (
            31,
            json!({"action":"corner","corners":[id(13)],"shape":{"kind":"fillet","radius_mm":2}}),
        ),
        (
            32,
            json!({"action":"text","curve":LINE,"content":"Lid","height_mm":4}),
        ),
    ])
}

/// The sketch that `edits` draw, each with its seed.
pub(super) fn drawn(edits: &[(u128, Value)]) -> Sketch {
    let mut part = PersistentData::default();
    let create = json!({"action":"create","name":"Profile","plane":"xy"});
    for (seed, mut edit) in [(1, create)].into_iter().chain(edits.iter().cloned()) {
        if seed != 1 {
            edit["sketch"] = json!(FIRST);
        }
        if edit["action"] == "point" {
            edit["fixed"] = json!(false);
        }
        let read = serde_json::from_value(edit.clone()).unwrap();
        let model = part.build();
        let seed = Uuid::from_u128(seed);
        let (writes, ..) = design::sketch_edit::plan(&part, &model, &read, seed)
            .unwrap_or_else(|e| panic!("{e:?} {edit}"));
        for tx in writes {
            part.apply(tx);
        }
    }
    let ModelingOperation::Sketch(sketch) = &part.steps()[0].operation else {
        panic!("the step is a sketch");
    };
    sketch.clone()
}

/// Fixed points with the ids of what the commands name, the second sketch among them.
fn namesakes() -> Sketch {
    let ids = [
        SECOND,
        LONE,
        CORNER,
        LINE,
        FREE_CIRCLE,
        SIZED_CIRCLE,
        PATTERN,
        FILLET,
        TEXT,
    ];
    let mut sketch = Sketch::default();
    for (at, id) in (0_u8..).zip(ids) {
        let point = SketchPoint {
            pos: Point2D::new(5. * f64::from(at), 0.),
            fixed: true,
        };
        sketch.points.push((id, point));
    }
    sketch
}

/// Each command with one of its targets, which it names by `target`.
fn commands(target: impl Fn(Uuid) -> Value) -> Vec<(Uuid, Value)> {
    let fillet = json!({"kind":"fillet","radius_mm":3});
    let offset = json!({"kind":"offset","distance_mm":2});
    vec![
        (LONE, json!({"action":"delete","geometry":[target(LONE)]})),
        (
            FREE_CIRCLE,
            json!({"action":"resize","entity":target(FREE_CIRCLE),"radius_mm":4}),
        ),
        (
            LINE,
            json!({"action":"pattern","curves":[target(LINE)],"layout":offset}),
        ),
        (
            PATTERN,
            json!({"action":"edit_pattern","pattern":target(PATTERN),"layout":offset}),
        ),
        (
            CORNER,
            json!({"action":"corner","corners":[target(CORNER)],"shape":fillet}),
        ),
        (
            FILLET,
            json!({"action":"edit_corner","fillet":target(FILLET),"shape":fillet}),
        ),
        (
            FILLET,
            json!({"action":"release_corner","fillet":target(FILLET)}),
        ),
        (
            LONE,
            json!({"action":"transform","geometry":[target(LONE)],"move_mm":[1,1]}),
        ),
        (
            LONE,
            json!({"action":"transform","geometry":[target(LONE)],"move_mm":[1,1],"copy":true}),
        ),
        (
            SIZED_CIRCLE,
            json!({"action":"driven_dimension","measure":{"kind":"radius","entity":target(SIZED_CIRCLE)}}),
        ),
        (
            LINE,
            json!({"action":"text","curve":target(LINE),"content":"Top","height_mm":4}),
        ),
        (
            TEXT,
            json!({"action":"edit_text","text":target(TEXT),"content":"Base"}),
        ),
    ]
}

/// A Part with both sketches.
fn opened() -> (Window, Uuid) {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    for (id, sketch) in [(1, namesakes()), (2, sketch())] {
        f.step(data, id, ModelingOperation::Sketch(sketch));
    }
    let w = Window::new(f.project().fork_replica(UserId::new()));
    (w, doc.uuid())
}

#[test]
fn a_later_edit_names_what_a_modify_command_made_or_changed() {
    let (mut w, doc) = opened();
    let len = w.project.log_len();
    let item = || json!({"ref":"item"});
    let fillet = json!({"kind":"fillet","radius_mm":3});
    let offset = json!({"kind":"offset","distance_mm":2});
    let cases = [
        (
            json!({"action":"transform","geometry":[LINE],"move_mm":[1,60],"copy":true}),
            json!({"action":"construction","entity":item(),"construction":true}),
            true,
        ),
        (
            json!({"action":"transform","geometry":[LONE],"move_mm":[1,1]}),
            json!({"action":"move_point","point":item(),"xy_mm":[-52,2]}),
            true,
        ),
        (
            json!({"action":"pattern","curves":[LINE],"layout":offset}),
            json!({"action":"edit_pattern","pattern":item(),
                "layout":{"kind":"offset","distance_mm":3}}),
            true,
        ),
        (
            json!({"action":"pattern","curves":[LINE],"layout":offset}),
            json!({"action":"delete","geometry":[item()]}),
            true,
        ),
        (
            json!({"action":"corner","corners":[CORNER],"shape":fillet}),
            json!({"action":"release_corner","fillet":item()}),
            true,
        ),
        (
            json!({"action":"text","curve":LINE,"content":"Top","height_mm":4}),
            json!({"action":"edit_text","text":item(),"content":"Base"}),
            true,
        ),
        (
            json!({"action":"resize","entity":FREE_CIRCLE,"radius_mm":4}),
            json!({"action":"construction","entity":item(),"construction":true}),
            true,
        ),
        (
            json!({"action":"driven_dimension","measure":{"kind":"radius","entity":SIZED_CIRCLE}}),
            json!({"action":"remove_constraint","constraint":item()}),
            true,
        ),
        // A dimension is no geometry, and what is gone has no name.
        (
            json!({"action":"driven_dimension","measure":{"kind":"radius","entity":SIZED_CIRCLE}}),
            json!({"action":"delete","geometry":[item()]}),
            false,
        ),
        (
            json!({"action":"delete","geometry":[LONE]}),
            json!({"action":"move_point","point":item(),"xy_mm":[-52,2]}),
            false,
        ),
        (
            json!({"action":"delete","geometry":[PATTERN]}),
            json!({"action":"edit_pattern","pattern":item(),"layout":offset}),
            false,
        ),
        (
            json!({"action":"release_corner","fillet":FILLET}),
            json!({"action":"edit_corner","fillet":item(),"shape":fillet}),
            false,
        ),
    ];
    for (mut first, mut later, binds) in cases {
        first["sketch"] = json!(SECOND);
        later["sketch"] = json!(SECOND);
        let ops = json!([
            {"op":"sketch_edit","document":doc,"as":"item","edit":first},
            {"op":"sketch_edit","document":doc,"edit":later},
            // What is made and deleted again would leave no change.
            {"op":"sketch_edit","document":doc,"edit":{"action":"point","sketch":SECOND,
                "xy_mm":[-70,9]}},
        ]);
        let ran = w.batch(doc, &ops, true, Uuid::new_v4());
        if binds {
            assert!(ran.is_ok(), "{first} {later}: {ran:?}");
        } else {
            // The plan of the second edit misses the item, or its name is of another kind.
            let refused = [Error::Stale, Error::Invalid].map(|e| Err(e.at(1)));
            assert!(refused.contains(&ran), "{first} {later}: {ran:?}");
        }
    }
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn modify_commands_refuse_the_wrong_sketch_and_the_items_of_another() {
    let (mut w, doc) = opened();
    let len = w.project.log_len();
    let release =
        |sketch: Uuid, id: Uuid| json!({"action":"release_fix","sketch":sketch,"geometry":id});
    let mut run = |first: Value, sketch: Value, mut edit: Value| {
        edit["sketch"] = sketch;
        let ops = json!([
            {"op":"sketch_edit","document":doc,"as":"item","edit":first},
            {"op":"sketch_edit","document":doc,"edit":edit},
        ]);
        w.batch(doc, &ops, true, Uuid::new_v4())
    };
    for (_, edit) in commands(|id| json!(id)) {
        let first = release(FIRST, SECOND);
        let own = run(first.clone(), json!(SECOND), edit.clone());
        assert!(own.is_ok(), "{edit}: {own:?}");
        // A point is no sketch, though a step has its id.
        let point = run(first.clone(), json!({"ref":"item"}), edit.clone());
        let refused = point.unwrap_err();
        assert!(
            refused.to_string().contains("A step takes a step"),
            "{edit}"
        );
        for sketch in [doc, Uuid::from_u128(77)] {
            let foreign = run(first.clone(), json!(sketch), edit.clone());
            assert!(foreign.is_err(), "{edit}");
        }
    }
    for (id, edit) in commands(|_| json!({"ref":"item"})) {
        // An alias of the other sketch names an item this one has too.
        let other = run(release(FIRST, id), json!(SECOND), edit.clone());
        assert!(
            other
                .unwrap_err()
                .to_string()
                .contains("A step takes a step"),
            "{edit}"
        );
        let first = if [LONE, CORNER].contains(&id) {
            let xy = if id == LONE { [-51., 1.] } else { [41., 0.] };
            json!({"action":"move_point","sketch":SECOND,"point":id,"xy_mm":xy})
        } else if [LINE, FREE_CIRCLE, SIZED_CIRCLE].contains(&id) {
            json!({"action":"construction","sketch":SECOND,"entity":id,"construction":true})
        } else if id == PATTERN {
            json!({"action":"edit_pattern","sketch":SECOND,"pattern":id,
                "layout":{"kind":"offset","distance_mm":3}})
        } else if id == FILLET {
            json!({"action":"edit_corner","sketch":SECOND,"fillet":id,
                "shape":{"kind":"fillet","radius_mm":4}})
        } else {
            json!({"action":"edit_text","sketch":SECOND,"text":id,"content":"First"})
        };
        let own = run(first, json!(SECOND), edit.clone());
        assert!(own.is_ok(), "{edit}: {own:?}");
    }
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn no_parameter_takes_a_pattern_of_a_sketch_past_the_limit() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let mut row = Sketch::default();
    for n in 0_u8..99 {
        let [center, circle] = [100, 300].map(|from| Uuid::from_u128(from + u128::from(n)));
        let point = SketchPoint {
            pos: Point2D::new(5. * f64::from(n), 0.),
            fixed: true,
        };
        row.points.push((center, point));
        let radius = 1.;
        row.entities
            .push((circle, SketchEntity::Circle { center, radius }));
        row.construction.push(circle);
    }
    let sources = row.entities.iter().map(|(id, _)| *id).collect();
    let first = PatternRow {
        direction: X_AXIS,
        count: 2,
        spacing: 1.,
    };
    let kind = PatternKind::Linear {
        first,
        second: None,
    };
    let pattern = SketchPattern::new(sources, kind);
    row.patterns.push((PATTERN, pattern));
    f.step(data, 1, ModelingOperation::Sketch(row));
    // Only a body can be placed.
    f.cube(data, 0., 2);
    let copies = Parameter::new("copies", "2");
    f.part_change(data, ModelingTransaction::SetParameter(copies.clone()));
    let count = Input::SketchPattern {
        pattern: PATTERN,
        value: PatternValue::Count,
    };
    let formula = ModelingTransaction::SetExpression {
        step_id: FIRST,
        input: count,
        expression: Some(Expression::new("copies", Units::default())),
        settled: None,
    };
    f.part_change(data, formula);
    let (assembly, places) = f.document::<AssemblyModule>();
    let instance = Uuid::from_u128(10);
    f.place(places, 10, data, 0.);

    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let part = |to: &str| {
        json!([{"op":"part_edit","document":doc,"edit":{"action":"edit_parameter",
            "parameter":copies.id,"expression":to}}])
    };
    let placed = |to: &str| {
        json!([{"op":"assembly_edit","document":assembly,"edit":{"action":"set_override",
            "instance":instance,"parameter":copies.id,"expression":to}}])
    };
    let len = w.project.log_len();
    for (document, ops) in [(doc, part("400")), (assembly, placed("400"))] {
        let ran = w.batch(document.uuid(), &ops, false, Uuid::new_v4());
        assert!(
            matches!(&ran, Err(Error::Operation { index: 0, source })
                if matches!(&**source, Error::Design(reason) if reason.contains("4000 curves"))),
            "{ops}: {ran:?}"
        );
    }
    assert_eq!(w.project.log_len(), len);
    w.batch(assembly.uuid(), &placed("4"), false, Uuid::new_v4())
        .unwrap();
    w.batch(doc.uuid(), &part("3"), false, Uuid::new_v4())
        .unwrap();
    let key = w.project.log().last().unwrap().key();
    // A placement a user filled up stays editable where it makes no more copies.
    let fill = |to: &str| AssemblyTransaction::EditInstance {
        id: instance,
        change: InstanceChange::SetOverrides(
            [(copies.id, Expression::new(to, Units::default()))].into(),
        ),
    };
    let view = w.view();
    w.manual(
        &view.open_data_by_id::<AssemblyModule>(places).unwrap(),
        fill("42"),
    );
    w.batch(assembly.uuid(), &placed("41"), false, Uuid::new_v4())
        .unwrap();
    w.undo_batch(key).unwrap();
}

#[test]
fn a_text_in_a_font_file_of_the_project_turns_about_its_middle_and_names_missing_letters() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    f.step(data, 1, ModelingOperation::Sketch(sketch()));
    let font = include_bytes!("../../../sketch-text/fonts/FiraSans-SemiBold.ttf");
    let font = f.attach(Arc::new(Attachment::new(font.to_vec())));
    f.part_change(
        data,
        ModelingTransaction::Edit {
            step_id: FIRST,
            change: ModelingChange::Sketch(SketchChange::SetText {
                entity: TEXT,
                change: TextChange::Font(SketchFont::File {
                    file: font,
                    name: "Brand.ttf".into(),
                }),
            }),
        },
    );
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let mut run = |edit: Value| {
        let ops = json!([{"op":"sketch_edit","document":doc,"edit":edit}]);
        let reply = w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
        (reply["result"]["operations"][0].clone(), w.view())
    };
    let middle = |view: &ProjectView, picks: &[Uuid]| {
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let ModelingOperation::Sketch(sketch) = &part.persistent.steps()[0].operation else {
            panic!("the step is a sketch");
        };
        let [middle, line] = [view as &dyn ProjectInputs, &NoProject]
            .map(|inputs| sketch.middle_of(picks, inputs).unwrap());
        assert!(middle.distance(line) > 1., "the letters count");
        middle
    };
    let (reply, view) =
        run(json!({"action":"edit_text","sketch":FIRST,"text":TEXT,"content":"Lid \u{2603}"}));
    let notice = reply["notice"].as_str().unwrap();
    assert!(
        notice.contains("Brand.ttf") && notice.contains("U+2603"),
        "{notice}"
    );
    let before = middle(&view, &[LINE, TEXT]);
    let (reply, view) = run(json!({"action":"transform","sketch":FIRST,
        "geometry":[LINE,TEXT],"copy":true,"angle_deg":180}));
    let copies: Vec<Uuid> = reply["copies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|copy| serde_json::from_value(copy["copy"].clone()).unwrap())
        .collect();
    assert!(before.distance(middle(&view, &copies)) < 1e-9);
}
