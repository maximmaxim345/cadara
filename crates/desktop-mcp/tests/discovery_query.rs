#![cfg(not(target_arch = "wasm32"))]

#[path = "../src/server/discovery/query.rs"]
mod query;

use desktop_mcp::policy::{Call, Error};
use query::{input, parse, Query};
use serde_json::{json, Value};
use uuid::Uuid;

#[test]
fn the_window_rejects_capabilities_even_with_a_valid_grant() {
    let arguments = json!({"grant":Uuid::new_v4()});
    assert!(Call::parse("documents", arguments.clone()).is_ok());
    assert_eq!(Call::parse("capabilities", arguments), Err(Error::Invalid));
}

#[test]
fn empty_arguments_and_single_selectors_choose_the_requested_description() {
    assert_eq!(parse(json!({})), Some(Query::Overview));
    assert_eq!(
        parse(json!({"group":"part"})),
        Some(Query::Group {
            group: "part".into(),
            offset: 0,
        })
    );
    assert_eq!(
        parse(json!({"tool":"change_extrude"})),
        Some(Query::Tool("change_extrude".into()))
    );
    assert_eq!(
        parse(json!({"guide":"design_2d"})),
        Some(Query::Guide("design_2d".into()))
    );
}

#[test]
fn only_groups_accept_a_bounded_integer_offset() {
    for offset in [0, 7, 1_000_000] {
        assert_eq!(
            parse(json!({"offset":offset,"group":"part"})),
            Some(Query::Group {
                group: "part".into(),
                offset,
            })
        );
    }
    for offset in [
        json!(-1),
        json!(1_000_001),
        json!(u64::MAX),
        json!(1.5),
        json!(1.0),
        json!("0"),
        json!(false),
        json!(null),
        json!([]),
        json!({}),
    ] {
        assert_eq!(parse(json!({"group":"part","offset":offset})), None);
    }
    for arguments in [
        json!({"offset":0}),
        json!({"tool":"status","offset":0}),
        json!({"guide":"design","offset":0}),
        json!({"tool":"status","offset":null}),
    ] {
        assert_eq!(parse(arguments), None);
    }
}

#[test]
fn unknown_fields_and_mixed_queries_never_fall_back_to_an_overview() {
    for arguments in [
        Value::Null,
        json!(false),
        json!(0),
        json!("part"),
        json!([]),
        json!({"Group":"part"}),
        json!({"grant":"access"}),
        json!({"tool":"status","project":null}),
        json!({"group":"part","offset":0,"path":"a"}),
        json!({"group":"part","guide":"design"}),
        json!({"group":"part","tool":"inspect"}),
        json!({"tool":"inspect","guide":"design"}),
        json!({"group":"part","tool":null}),
    ] {
        assert_eq!(parse(arguments), None);
    }
}

#[test]
fn all_selectors_require_a_short_ascii_identifier() {
    for field in ["group", "tool", "guide"] {
        for name in ["a", "a_2", &"z".repeat(64)] {
            assert!(parse(json!({(field):name})).is_some());
        }
        for name in [
            json!(null),
            json!(1),
            json!(true),
            json!(["part"]),
            json!({"name":"part"}),
            json!(""),
            json!("a".repeat(65)),
            json!("_part"),
            json!("2d"),
            json!("Part"),
            json!("pArt"),
            json!("pärt"),
            json!("part.step"),
            json!("part-step"),
            json!("part/step"),
            json!("part "),
            json!("part\n"),
            json!("part\0"),
        ] {
            assert_eq!(parse(json!({(field):name})), None);
        }
    }
}

#[test]
fn action_names_require_a_guide_and_no_other_selectors() {
    assert_eq!(
        parse(json!({"guide":"part","action":"extrude"})),
        Some(Query::Action {
            guide: "part".into(),
            action: "extrude".into()
        })
    );
    for bad in [
        json!({"action":"line"}),
        json!({"group":"sketch","action":"line"}),
        json!({"guide":"part","action":null}),
        json!({"guide":"part","action":"extrude","offset":0}),
        json!({"guide":"part","action":"a".repeat(65)}),
        json!({"guide":"part","action":"Extrude"}),
    ] {
        assert_eq!(parse(bad), None);
    }
}

#[test]
fn only_sketch_constrain_accepts_a_relation_name() {
    let request = |relation| json!({"guide":"sketch","action":"constrain","relation":relation});
    for kind in ["tangent", "equal_distance", "a_2", &"z".repeat(64)] {
        assert_eq!(
            parse(request(json!(kind))),
            Some(Query::Relation(kind.to_owned()))
        );
    }
    for bad in [
        json!(null),
        json!(false),
        json!(1),
        json!(["tangent"]),
        json!({"kind":"tangent"}),
        json!(""),
        json!("t".repeat(65)),
        json!("_tangent"),
        json!("1tangent"),
        json!("Tangent"),
        json!("tángent"),
        json!("kind.tangent"),
        json!("tangent/oneOf"),
        json!("/properties/edit/oneOf/0"),
        json!("tangent "),
        json!("tangent\n"),
        json!("tangent\0"),
    ] {
        assert_eq!(parse(request(bad)), None);
    }
}

#[test]
fn a_misplaced_relation_never_falls_back_to_a_broader_query() {
    for bad in [
        json!({"relation":"tangent"}),
        json!({"guide":"sketch","relation":"tangent"}),
        json!({"action":"constrain","relation":"tangent"}),
        json!({"group":"sketch","relation":"tangent"}),
        json!({"tool":"sketch","relation":"tangent"}),
        json!({"guide":"part","action":"constrain","relation":"tangent"}),
        json!({"guide":"sketch","action":"line","relation":"tangent"}),
        json!({"guide":"sketch","action":"constrain","kind":"tangent"}),
        json!({"guide":"sketch","action":"constrain","path":"relation.kind"}),
    ] {
        assert_eq!(parse(bad), None);
    }
    for extra in ["tool", "group", "grant", "offset", "path", "unknown"] {
        assert_eq!(
            parse(json!({"guide":"sketch","action":"constrain","relation":"tangent",(extra):null})),
            None
        );
    }
}

#[test]
fn a_reserved_constrain_leaves_no_relation_to_ask_for() {
    let with = input(&["sketch"], Some(&[json!("tangent")]));
    assert_eq!(with["properties"]["relation"]["enum"], json!(["tangent"]));
    let choices = |input: &Value| input["oneOf"].as_array().unwrap().clone();
    let without = input(&["sketch"], None);
    assert!(without["properties"].get("relation").is_none());
    let left = choices(&without);
    assert_eq!(left.len(), choices(&with).len() - 1);
    assert!(!json!(left).to_string().contains("relation"));
}
