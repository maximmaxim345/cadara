use design_tools::commands::{
    part_edit::{Edit, ScaleCenter},
    schema,
    sketch_edit::Target,
};
use serde_json::json;
use uuid::Uuid;

#[test]
fn different_aliases_and_explicit_ids_must_still_resolve_to_distinct_steps() {
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    for input in [
        json!({"action":"loft","name":"Reducer","mode":"new_body",
            "sections":[{"ref":"first"},{"ref":"second"}]}),
        json!({"action":"combine","name":"Fuse","mode":"add","keep_tools":false,
            "target_step":a,"tool_steps":[{"ref":"second"}]}),
        json!({"action":"combine","name":"Cut","mode":"subtract","keep_tools":true,
            "target_step":Uuid::new_v4(),"tool_steps":[{"ref":"first"},{"ref":"second"}]}),
        json!({"action":"scale","name":"Resize","center":"bodies","factor":2,
            "body_steps":[{"ref":"first"},{"ref":"second"}]}),
    ] {
        let mut edit: Edit = serde_json::from_value(input).unwrap();
        assert!(edit.valid());
        assert!(!edit.clone().resolve(|_| None));
        assert!(!edit.clone().resolve(|_| Some(Uuid::nil())));
        assert!(!edit.clone().resolve(|_| Some(a)));
        assert!(edit.resolve(|alias| Some(if alias == "first" { a } else { b })));
        assert!(edit.valid());
    }
}

#[test]
fn native_callers_cannot_submit_nonfinite_transforms() {
    let body = Target::Id(Uuid::new_v4());
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let movement = Edit::Move {
            name: "Shift".into(),
            body_step: body.clone(),
            translation_mm: [1., x, 0.],
            more_body_steps: vec![],
            rotation_deg: [0.; 3],
            pivot: None,
        };
        let scale = Edit::Scale {
            name: "Resize".into(),
            body_steps: vec![body.clone()],
            factor: x,
            center: ScaleCenter::Origin,
        };
        for mut edit in [movement, scale] {
            assert!(!edit.valid());
            assert!(!edit.resolve(|_| None));
        }
    }
}

#[test]
fn solid_references_never_accept_selection_handles_or_private_body_ids() {
    let id = Uuid::new_v4();
    for target in [
        json!({"snapshot":Uuid::new_v4(),"document":Uuid::new_v4(),"id":id,"kind":"body","path":[]}),
        json!({"step":id,"seed":null,"index":0}),
        json!({"ref":"body","step":id}),
    ] {
        for input in [
            json!({"action":"loft","name":"Loft","sections":[id,target],"mode":"new_body"}),
            json!({"action":"combine","name":"Cut","target_step":id,"tool_steps":[target],
                "mode":"subtract","keep_tools":true}),
            json!({"action":"move","name":"Shift","body_step":target,"translation_mm":[0,1,0]}),
            json!({"action":"scale","name":"Scale","body_steps":[target],"factor":2,"center":"origin"}),
        ] {
            assert!(
                serde_json::from_value::<Edit>(input.clone()).is_err(),
                "{input}"
            );
        }
    }
}

#[test]
fn each_published_mode_and_center_is_a_string_only() {
    let part = schema::part();
    let actions = part["properties"]["edit"]["oneOf"].as_array().unwrap();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    for (field, mut input) in [
        (
            "mode",
            json!({"action":"loft","name":"Loft","sections":[a,b]}),
        ),
        (
            "mode",
            json!({"action":"combine","name":"Join","target_step":a,
            "tool_steps":[b],"keep_tools":false}),
        ),
        (
            "center",
            json!({"action":"scale","name":"Scale","body_steps":[a],"factor":2}),
        ),
    ] {
        let action = actions
            .iter()
            .find(|action| action["properties"]["action"]["const"] == input["action"])
            .unwrap();
        let choices = &action["properties"][field];
        assert_eq!(choices["type"], "string");
        for choice in choices["enum"].as_array().unwrap() {
            input[field] = choice.clone();
            assert!(serde_json::from_value::<Edit>(input.clone())
                .unwrap()
                .valid());
            input[field] = json!({(choice.as_str().unwrap()):null});
            assert!(
                serde_json::from_value::<Edit>(input.clone()).is_err(),
                "{input}"
            );
        }
    }
}
