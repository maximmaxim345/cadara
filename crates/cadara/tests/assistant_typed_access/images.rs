//! Placing the person's reference image, its two point calibration and the way back.
use super::{common, part_tree::Part, Window};
use desktop_mcp::policy::{Error, Role};
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::{Input, Number},
    operation::{
        reference_image::{MovedImage, ReferenceImage, ReferenceImageChange},
        sketch::{Plane, SketchPlane},
        ModelingChange, ModelingOperation,
    },
    persistent_data::ModelingTransaction as Tx,
};
use project::{Attachment, AttachmentId, UserId};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

const PHOTO: Uuid = Uuid::from_u128(50);

/// A cube of 1 mm from the origin and an image of 400 x 200 pixels on the XY plane, 100 mm wide.
fn traced() -> (common::Fixture, Part) {
    let mut f = common::Fixture::new();
    let at = f.part(0.);
    let image = f.attach(Arc::new(Attachment::new(vec![1, 2, 3])));
    let placed = ReferenceImage {
        image,
        pixels: [400, 200],
        plane: SketchPlane::World(Plane::XY),
        center: [10., 20.],
        rotation_deg: 0.,
        width: 100.,
        flipped: false,
        opacity: 50.,
    };
    f.step(
        at.1,
        PHOTO.as_u128(),
        ModelingOperation::ReferenceImage(placed),
    );
    let part = Part::new(&f, at);
    (f, part)
}

fn image(part: &Part) -> ReferenceImage {
    let part = part.part();
    let step = part.steps().iter().find(|s| s.id == PHOTO).unwrap();
    let ModelingOperation::ReferenceImage(image) = &step.operation else {
        unreachable!()
    };
    image.clone()
}

fn change(more: &Value) -> Value {
    let mut edit = json!({"action":"edit_reference_image","step":PHOTO});
    for (key, value) in more.as_object().unwrap() {
        edit[key] = value.clone();
    }
    edit
}

fn near(found: [f64; 2], wanted: [f64; 2]) {
    let away = (found[0] - wanted[0]).hypot(found[1] - wanted[1]);
    assert!(away < 1e-9, "{found:?} is not {wanted:?}");
}

/// Types `text` for a number of the image.
fn typed(part: &mut Part, number: Number, text: &str) {
    part.by_hand(Tx::SetExpression {
        step_id: PHOTO,
        input: Input::Number(number),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    });
}

#[test]
fn an_image_is_placed_like_in_its_dialog_and_reverts() {
    let (_, mut part) = traced();
    let before = image(&part);
    for more in [
        json!({"x_mm":-3}),
        json!({"rotation_deg":-30,"opacity_percent":0}),
        json!({"width_mm":80,"flipped":true}),
        json!({"plane":{"kind":"origin","plane":"yz"}}),
        json!({"calibrate":{"first_px":[0,0],"second_px":[400,0],"distance_mm":250}}),
    ] {
        part.reverts(&[change(&more)]);
        // A removed step beside it takes another way back.
        let bar = part.part().steps()[1].id;
        part.reverts(&[json!({"action":"remove","step":bar}), change(&more)]);
    }
    let all = json!({"x_mm":1,"y_mm":2,"rotation_deg":45,"width_mm":60,"opacity_percent":80,
        "flipped":true,"plane":{"kind":"origin","plane":"xz"}});
    let (key, reply) = part.run(&[change(&all)]).unwrap();
    let after = image(&part);
    let wanted = ReferenceImage {
        plane: SketchPlane::World(Plane::XZ),
        center: [1., 2.],
        rotation_deg: 45.,
        width: 60.,
        flipped: true,
        opacity: 80.,
        ..before
    };
    assert_eq!(after, wanted);
    assert_eq!(
        reply[0],
        json!({"object":PHOTO,"x_mm":1.,"y_mm":2.,"rotation_deg":45.,"width_mm":60.,
            "height_mm":30.,"opacity_percent":80.,"flipped":true})
    );
    // The person moved it since.
    by_hand(&mut part, ReferenceImageChange::SetWidth(5.));
    assert_eq!(part.window.undo_batch(key), Err(Error::Stale));
}

fn by_hand(part: &mut Part, change: ReferenceImageChange) {
    part.by_hand(Tx::Edit {
        step_id: PHOTO,
        change: ModelingChange::ReferenceImage(change),
    });
}

#[test]
fn revert_keeps_whatever_the_person_changed_since() {
    let moved = |center| {
        ReferenceImageChange::MoveNumbers(MovedImage {
            center,
            rotation_deg: None,
        })
    };
    for change_since in [
        moved([Some(77.), None]),
        moved([None, Some(77.)]),
        ReferenceImageChange::SetOpacity(11.),
        ReferenceImageChange::SetFlipped(true),
        ReferenceImageChange::SetPlane(Box::new(SketchPlane::World(Plane::YZ))),
    ] {
        let (_, mut part) = traced();
        let (key, _) = part.run(&[change(&json!({"x_mm":4}))]).unwrap();
        by_hand(&mut part, change_since);
        let held = image(&part);
        assert_eq!(part.window.undo_batch(key), Err(Error::Stale));
        assert_eq!(image(&part), held);
    }
}

#[test]
fn a_plan_that_does_more_to_an_image_than_asked_is_refused() {
    let (mut f, part) = traced();
    let at = part.document;
    let data = f.view().open_document(at).unwrap().primary();
    f.step(data, 51, ModelingOperation::ReferenceImage(image(&part)));
    let mut part = Part::new(&f, (at, data));
    let before = part.part();
    for marker in ["opacity", "place", "y", "other"] {
        let edit = change(&json!({"x_mm":4}));
        let output = format!("tamper_image_{marker}");
        let ops = json!([{"op":"part_edit","document":at,"as":output,"edit":edit}]);
        let done = part.window.batch(at.uuid(), &ops, false, Uuid::new_v4());
        assert!(done.is_err(), "{marker}");
        assert_eq!(part.part(), before);
    }
    part.run(&[change(&json!({"x_mm":4}))]).unwrap();
}

#[test]
fn two_points_and_their_distance_size_the_image_around_the_first() {
    let (_, mut part) = traced();
    let (first, second) = ([100., 50.], [130., 90.]);
    let calibrate = |distance: f64| json!({"calibrate":{"first_px":first,"second_px":second,"distance_mm":distance}});
    let mut more = calibrate(40.);
    // The turn and the mirroring of the same command come first.
    more["rotation_deg"] = json!(33);
    more["flipped"] = json!(true);
    let turned = ReferenceImage {
        rotation_deg: 33.,
        flipped: true,
        ..image(&part)
    };
    part.reverts(&[change(&more)]);
    part.run(&[change(&more)]).unwrap();
    let sized = image(&part);
    let [a, b] = [first, second].map(|at| sized.at_pixel(at));
    assert!(((a[0] - b[0]).hypot(a[1] - b[1]) - 40.).abs() < 1e-9);
    near(a, turned.at_pixel(first));
    assert_eq!((sized.pixels, sized.image), (turned.pixels, turned.image));

    for wrong in [
        json!({"calibrate":{"first_px":[0,0],"second_px":[401,0],"distance_mm":5}}),
        json!({"calibrate":{"first_px":[5,5],"second_px":[5.5,5],"distance_mm":5}}),
        json!({"calibrate":{"first_px":[0,0],"second_px":[1,0],"distance_mm":1_000_000}}),
    ] {
        assert!(part.run(&[change(&wrong)]).is_err(), "{wrong}");
    }
    // The points say where it lies and how large it is.
    let mut twice = calibrate(5.);
    twice["width_mm"] = json!(4);
    assert!(part.run(&[change(&twice)]).is_err());
    assert_eq!(image(&part), sized);
}

#[test]
fn a_formula_stays_unless_the_command_replaces_it() {
    let (_, mut part) = traced();
    part.by_hand(Tx::SetParameter(Parameter {
        id: Uuid::new_v4(),
        ..Parameter::new("wide", "50 mm")
    }));
    typed(&mut part, Number::Width, "wide");
    let held = part.part();
    for more in [
        json!({"width_mm":70}),
        json!({"calibrate":{"first_px":[0,0],"second_px":[400,0],"distance_mm":70}}),
    ] {
        assert!(part.run(&[change(&more)]).is_err());
        assert_eq!(part.part(), held);
        let mut replaced = more;
        replaced["replace_expression"] = json!(true);
        part.reverts(&[change(&replaced)]);
        let (key, _) = part.run(&[change(&replaced)]).unwrap();
        // The points were read off the image 50 mm wide that the formula made.
        assert!((image(&part).width - 70.).abs() < 1e-9);
        part.window.undo_batch(key).unwrap();
        assert!(part.part().same_by_body(&held));
    }
    // What has no formula changes, and the formula stays.
    part.run(&[change(&json!({"x_mm":0,"opacity_percent":20}))])
        .unwrap();
    let step = |part: &Part| {
        let part = part.part();
        part.steps().iter().find(|s| s.id == PHOTO).unwrap().clone()
    };
    assert!(step(&part).formula(&Input::Number(Number::Width)).is_some());

    // The command for one number of a step knows the same fields.
    part.reverts(&[
        json!({"action":"number","step":PHOTO,"field":"opacity","value":35,"unit":"percent"}),
    ]);
}

#[test]
fn an_image_lies_on_a_face_that_was_there_before_it() {
    let (_, mut part) = traced();
    let top = |part: &mut Part, height: f64| {
        let read = json!({"document":part.document,"query":"faces"});
        let page = part.window.call("geometry", read).unwrap()["result"].clone();
        let faces = page["items"].as_array().unwrap().iter();
        let mut at = faces.filter(|face| {
            let center = face["centroid_mm"].as_array().unwrap();
            (center[2].as_f64().unwrap() - height).abs() < 1e-6
        });
        at.next().expect("a face lies there")["selection"].clone()
    };
    let onto = |part: &mut Part, face: Value| {
        let revision = json!({"document":part.document});
        let revision = part.window.call("snapshot", revision)?["revision"].clone();
        let edit = change(&json!({"plane":{"kind":"face","face":face}}));
        let ops = json!([{"op":"part_edit","document":part.document,"edit":edit}]);
        let batch = json!({"revision":revision,"request_id":Uuid::new_v4(),"operations":ops});
        part.window.call("batch", batch)
    };
    let before = part.part();
    let face = top(&mut part, 1.);
    onto(&mut part, face).unwrap();
    assert!(matches!(image(&part).plane, SketchPlane::Face { .. }));
    let key = part.window.project.log().last().unwrap().key();
    part.window.undo_batch(key).unwrap();
    assert_eq!(part.part(), before);

    // A later step moves the top, and a datum made later isn't there yet either.
    let step = part.part().steps()[1].id;
    let sketch = part.part().steps()[0].id;
    let (_, made) = part
        .run(&[
            json!({"action":"extrude","name":"Higher","sketch":sketch,"mode":"add","depth_mm":3}),
            json!({"action":"datum","name":"Late","kind":"offset_plane",
                "inputs":[{"kind":"plane","plane":"xy"}],"offset_mm":5}),
        ])
        .unwrap();
    let datum = &made[1]["object"];
    let face = top(&mut part, 3.);
    assert!(onto(&mut part, face).is_err());
    let on_datum = change(&json!({"plane":{"kind":"datum","step":datum}}));
    assert!(part.run(std::slice::from_ref(&on_datum)).is_err());
    assert_eq!(image(&part).plane, SketchPlane::World(Plane::XY));
    part.run(&[json!({"action":"reorder","step":datum,"before":step})])
        .unwrap();
    part.reverts(&[on_datum]);
}

#[test]
fn view_only_may_not_place_an_image_and_no_field_names_a_file() {
    let (f, mut part) = traced();
    let edit = change(&json!({"x_mm":4}));
    let ops = json!([{"op":"part_edit","document":part.document,"edit":edit}]);
    let project = f.project().fork_replica(UserId::new());
    let mut viewer = Window::with_role(project, Role::View);
    let length = viewer.project.log_len();
    let refused = viewer.batch(part.document.uuid(), &ops, false, Uuid::new_v4());
    assert_eq!(refused, Err(Error::ReadOnly));
    assert_eq!(viewer.project.log_len(), length);

    for more in [
        json!({"image":AttachmentId::of(b"other")}),
        json!({"pixels":[10,10]}),
        json!({}),
    ] {
        assert!(part.run(&[change(&more)]).is_err(), "{more}");
    }
    // Another step takes no place of an image.
    let mut other = edit;
    other["step"] = json!(part.part().steps()[1].id);
    assert!(part.run(&[other]).is_err());
}

#[test]
fn inspect_says_where_the_image_lies() {
    let (_, mut part) = traced();
    let steps = part.inspect("steps");
    let rows = steps["items"].as_array().unwrap();
    let row = rows.iter().find(|row| row["step"] == json!(PHOTO)).unwrap();
    assert_eq!(
        row["image"],
        json!({"pixels":[400,200],"flipped":false,"plane":{"kind":"world","plane":"xy"},"plane_offset_mm":0.,"height_mm":50.}),
        "{row}"
    );
    let dimensions = row["dimensions"].to_string();
    for field in ["x", "y", "rotation", "width", "opacity"] {
        assert!(
            dimensions.contains(&format!("\"field\":\"{field}\"")),
            "{field}: {dimensions}"
        );
    }
    let file = AttachmentId::of(&[1, 2, 3]);
    assert!(!steps.to_string().contains(&format!("{file:?}")));
}
