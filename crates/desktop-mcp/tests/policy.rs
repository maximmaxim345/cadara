#![cfg(not(target_arch = "wasm32"))]

use desktop_mcp::policy::{client_name, text, Call, Error, Tool};
use serde_json::{json, Value};
use uuid::Uuid;

fn writing(mut args: Value) -> Value {
    args["grant"] = json!(Uuid::new_v4());
    args["revision"] = json!(Uuid::new_v4());
    args["request_id"] = json!(Uuid::new_v4());
    args
}

#[test]
fn the_window_accepts_only_the_listed_fields_of_the_named_operation() {
    let grant = Uuid::new_v4();
    let args = json!({"grant":grant});
    let call = Call::parse("documents", args.clone()).unwrap();
    assert_eq!(call.grant(), grant);
    assert_eq!(call.tool(), &Tool::Documents { offset: 0 });
    assert_eq!(call.edit(), None);
    for name in [
        "status",
        "merge",
        "export",
        "open_project",
        "create_branch",
        "transaction",
        "",
    ] {
        assert_eq!(Call::parse(name, args.clone()), Err(Error::Invalid));
    }
    for field in [
        "path",
        "role",
        "branch",
        "project",
        "user",
        "client",
        "tool",
        "request_id",
        "revision",
        "document",
    ] {
        let mut extra = args.clone();
        extra[field] = json!("secret");
        assert_eq!(Call::parse("documents", extra), Err(Error::Invalid));
    }
    for value in [
        Value::Null,
        json!(""),
        json!({}),
        json!({"grant":Uuid::nil()}),
        json!({"grant":1}),
    ] {
        assert_eq!(Call::parse("history", value), Err(Error::Invalid));
    }
    for offset in [
        json!(-1),
        json!(1.5),
        json!("0"),
        json!(1_000_001),
        json!(u64::MAX),
    ] {
        assert_eq!(
            Call::parse("branches", json!({"grant":grant,"offset":offset})),
            Err(Error::Invalid)
        );
    }
}

#[test]
fn only_writes_take_a_revision_and_retry_id() {
    let parameter =
        json!({"document":Uuid::new_v4(),"parameter":Uuid::new_v4(),"value":12.5,"unit":"mm"});
    let args = writing(parameter);
    let call = Call::parse("change_parameter", args.clone()).unwrap();
    assert!(call.tool().writes());
    assert!(call.edit().is_some());
    for field in [
        "revision",
        "request_id",
        "grant",
        "document",
        "parameter",
        "value",
        "unit",
    ] {
        let mut missing = args.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(Call::parse("change_parameter", missing).is_err());
    }
    assert!(Call::parse("preview_parameter", args.clone()).is_err());
    let mut read = args.clone();
    for field in ["revision", "request_id"] {
        read.as_object_mut().unwrap().remove(field);
    }
    assert!(Call::parse("preview_parameter", read).is_ok());
    for (field, bad) in [
        ("unit", json!("inch")),
        ("value", json!("12mm")),
        ("value", json!(1e80)),
        ("request_id", json!(Uuid::nil())),
        ("revision", Value::Null),
    ] {
        let mut invalid = args.clone();
        invalid[field] = bad;
        assert!(Call::parse("change_parameter", invalid).is_err());
    }
}

#[test]
fn create_document_requires_an_explicit_kind_and_write_authority() {
    let args = writing(json!({"name":"Écrou 1.5 (A)","kind":"assembly"}));
    for kind in ["part", "assembly", "drawing"] {
        let mut valid = args.clone();
        valid["kind"] = json!(kind);
        let call = Call::parse("create_document", valid).unwrap();
        assert!(call.tool().writes());
        assert!(call.edit().is_some());
    }
    for field in ["grant", "revision", "request_id", "name", "kind"] {
        let mut missing = args.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert_eq!(Call::parse("create_document", missing), Err(Error::Invalid));
    }
    for (field, value) in [
        ("kind", json!("project")),
        ("kind", json!("Assembly")),
        ("kind", json!(0)),
        ("kind", json!({"part":null})),
        ("document", json!(Uuid::new_v4())),
        ("branch", json!(Uuid::new_v4())),
        ("path", json!("/Other")),
        ("overwrite", json!(true)),
        ("open", json!(true)),
    ] {
        let mut invalid = args.clone();
        invalid[field] = value;
        assert_eq!(Call::parse("create_document", invalid), Err(Error::Invalid));
    }
}

#[test]
fn no_paths_control_characters_or_extreme_dimensions() {
    let args = writing(
        json!({"name":"Écrou 1.5 (A)","width_mm":0.001,"depth_mm":20,"height_mm":1_000_000}),
    );
    assert!(Call::parse("create_box", args.clone()).is_ok());
    for name in [
        "",
        "..",
        "/a",
        "b/c",
        "b\\c",
        "a:",
        "a\0",
        "a\nb",
        "a\u{202e}b",
        "a.",
        "a ",
        "a#",
        "file://",
        "~/x",
        &"a".repeat(81),
    ] {
        let mut invalid = args.clone();
        invalid["name"] = json!(name);
        assert!(Call::parse("create_box", invalid).is_err(), "{name:?}");
        let invalid = writing(json!({"name":name,"kind":"part"}));
        assert!(Call::parse("create_document", invalid).is_err(), "{name:?}");
    }
    for width in [-1., 0., 1e-8, 1_000_001.] {
        let mut invalid = args.clone();
        invalid["width_mm"] = json!(width);
        assert!(Call::parse("create_box", invalid).is_err());
    }
}

#[test]
fn comments_and_names_are_bounded_and_do_not_spoof_labels() {
    let args =
        writing(json!({"document":Uuid::new_v4(),"text":"Here\nthere","placement":Uuid::new_v4()}));
    assert!(Call::parse("start_thread", args.clone()).is_ok());
    for placement in [Value::Null, json!(Uuid::nil()), json!(42), json!([])] {
        let mut invalid = args.clone();
        invalid["placement"] = placement;
        assert!(Call::parse("start_thread", invalid).is_err());
    }
    for bad in ["", " \n ", "a\0b", "a\u{2066}b", &"x".repeat(1025)] {
        let mut invalid = args.clone();
        invalid["text"] = json!(bad);
        assert!(Call::parse("start_thread", invalid).is_err());
    }
    assert_eq!(client_name(" Example ").as_deref(), Some("Example"));
    for reported in [
        " ",
        "X\nID 123",
        "X\u{200b}Y",
        "X\u{202e}Y",
        &"a".repeat(65),
    ] {
        assert!(client_name(reported).is_none());
    }
    assert_eq!(text(&"é".repeat(2048)).chars().count(), 1024);
    assert_eq!(text("a\0b"), "a�b");
}

#[test]
fn image_is_a_read_of_one_document_without_camera_or_filename_controls() {
    let args = json!({"grant":Uuid::new_v4(),"document":Uuid::new_v4(),"section":"image"});
    assert!(!Call::parse("inspect", args.clone())
        .unwrap()
        .tool()
        .writes());
    for name in [
        "camera", "viewport", "path", "filename", "width", "height", "source",
    ] {
        let mut invalid = args.clone();
        invalid[name] = json!("secret");
        assert_eq!(Call::parse("inspect", invalid), Err(Error::Invalid));
    }
}

#[test]
fn an_extrusion_distance_cannot_select_another_operation_direction_or_unit() {
    let args = json!({"document":Uuid::new_v4(),"step":Uuid::new_v4(),"distance_mm":15.0});
    for name in ["preview_extrude", "change_extrude"] {
        let writing_edit = name == "change_extrude";
        let mut valid = writing(args.clone());
        if !writing_edit {
            assert_eq!(Call::parse(name, valid.clone()), Err(Error::Invalid));
            for field in ["revision", "request_id"] {
                valid.as_object_mut().unwrap().remove(field);
            }
        }
        for distance in [0.001, 15.0, 1_000_000.0] {
            valid["distance_mm"] = json!(distance);
            let call = Call::parse(name, valid.clone()).unwrap();
            assert_eq!(call.tool().writes(), writing_edit);
            assert_eq!(call.edit().is_some(), writing_edit);
        }
        for field in valid.as_object().unwrap().keys() {
            let mut missing = valid.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert_eq!(Call::parse(name, missing), Err(Error::Invalid));
        }
        for distance in [
            json!(0),
            json!(-1),
            json!(0.00099),
            json!(1_000_000.01),
            json!(1e80),
            json!("20 mm"),
            json!([]),
            Value::Null,
        ] {
            let mut bad = valid.clone();
            bad["distance_mm"] = distance;
            assert_eq!(Call::parse(name, bad), Err(Error::Invalid));
        }
        for field in ["document", "step"] {
            for id in [
                json!(Uuid::nil()),
                json!(12),
                json!("invalid"),
                json!([]),
                Value::Null,
            ] {
                let mut bad = valid.clone();
                bad[field] = id;
                assert_eq!(Call::parse(name, bad), Err(Error::Invalid));
            }
        }
        for field in [
            "branch",
            "mode",
            "unit",
            "depth",
            "direction",
            "faces",
            "taper",
            "expression",
            "extent",
            "parameter",
        ] {
            let mut bad = valid.clone();
            bad[field] = json!("override");
            assert_eq!(Call::parse(name, bad), Err(Error::Invalid));
        }
    }
    for distance in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert!(!desktop_mcp::policy::valid_distance_mm(distance));
    }
}

#[test]
fn batches_accept_only_complete_typed_operations_and_scoped_picks() {
    let doc = Uuid::new_v4();
    let grant = Uuid::new_v4();
    let pick = json!({"snapshot":Uuid::new_v4(),"document":doc,"kind":"step","id":Uuid::new_v4(),"path":[]});
    let op =
        json!({"op":"change_extrude","document":doc,"step":pick,"distance_mm":1.0,"as":"height"});
    let args = writing(json!({"operations":[op],"preview":true}));
    assert!(Call::parse("batch", args.clone()).is_ok());
    for (field, value) in [
        ("snapshot", json!(Uuid::nil())),
        ("id", json!(Uuid::nil())),
        ("document", json!(Uuid::new_v4())),
        ("kind", json!("face")),
        ("path", json!([doc])),
        ("branch", json!(doc)),
    ] {
        let mut bad = args.clone();
        bad["operations"][0]["step"][field] = value;
        assert_eq!(Call::parse("batch", bad), Err(Error::Invalid));
    }
    for (field, value) in [
        ("as", Value::Null),
        ("as", json!("x".repeat(65))),
        ("step", json!({"ref":"a","kind":"step"})),
        ("op", json!("import")),
        ("amount", json!(1)),
        ("distance_mm", json!(0.0)),
    ] {
        let mut bad = args.clone();
        bad["operations"][0][field] = value;
        assert_eq!(Call::parse("batch", bad), Err(Error::Invalid));
    }
    for count in [0, 257] {
        assert_eq!(
            Call::parse(
                "batch",
                writing(json!({"operations":vec![op.clone();count]}))
            ),
            Err(Error::Invalid)
        );
    }
    assert_eq!(
        Call::parse(
            "stage_chunk",
            writing(json!({"index":256,"operations":[op]}))
        ),
        Err(Error::Invalid)
    );
    assert!(matches!(
        Call::parse("snapshot", json!({"grant":grant,"document":doc,"offset":1})),
        Err(Error::Input(why)) if why.starts_with("offset needs the snapshot")
    ));
    assert!(Call::parse(
        "snapshot",
        json!({"grant":grant,"document":doc,"offset":1,"snapshot":Uuid::new_v4()})
    )
    .is_ok());
}

#[test]
fn drawing_and_step_continuations_require_a_snapshot() {
    let grant = Uuid::new_v4();
    let document = Uuid::new_v4();
    let snapshot = Uuid::new_v4();
    for tool in ["drawing_items", "snapshot"] {
        let first = json!({"grant":grant,"document":document});
        assert!(Call::parse(tool, first.clone()).is_ok());
        let mut next = first;
        next["offset"] = json!(32);
        assert!(matches!(
            Call::parse(tool, next.clone()),
            Err(Error::Input(why)) if why.starts_with("offset needs the snapshot")
        ));
        next["snapshot"] = json!(snapshot);
        assert!(Call::parse(tool, next.clone()).is_ok());
        for (field, invalid) in [
            ("snapshot", json!(Uuid::nil())),
            ("document", json!(Uuid::nil())),
            ("offset", json!(1_000_001)),
            ("lookup", json!(Uuid::nil())),
        ] {
            let mut bad = next.clone();
            bad[field] = invalid;
            assert_eq!(Call::parse(tool, bad), Err(Error::Invalid));
        }
    }
}

#[test]
fn geometry_queries_require_consistent_units_of_selection_and_paging() {
    let grant = Uuid::new_v4();
    let document = Uuid::new_v4();
    let snapshot = Uuid::new_v4();
    let pick = json!({"snapshot":snapshot,"document":document,"kind":"face","id":Uuid::new_v4(),"path":[]});
    let parse = |fields: Value| {
        let mut args = json!({"grant":grant,"document":document});
        args.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        Call::parse("geometry", args)
    };
    for query in [
        "bodies",
        "faces",
        "edges",
        "vertices",
        "datums",
        "lost",
        "dependencies",
        "diagnostics",
    ] {
        let read = parse(json!({"query":query})).unwrap();
        assert!(!read.tool().writes());
        assert_eq!(read.edit(), None);
        assert!(parse(json!({"query":query,"snapshot":snapshot,"offset":32})).is_ok());
    }
    assert!(parse(json!({"query":"regions","sketch":Uuid::new_v4()})).is_ok());
    assert!(parse(json!({"query":"dependents","step":Uuid::new_v4()})).is_ok());
    assert!(parse(json!({"query":"measure","snapshot":snapshot,"first":pick})).is_ok());
    for bad in [
        json!({"query":"regions"}),
        json!({"query":"dependents"}),
        json!({"query":"dependents","step":Uuid::nil()}),
        json!({"query":"dependencies","step":Uuid::new_v4()}),
        json!({"query":"edges","offset":32}),
        json!({"query":"measure","first":pick}),
        json!({"query":"properties","snapshot":snapshot,"first":pick}),
        json!({"query":"measure","snapshot":Uuid::new_v4(),"first":pick}),
        json!({"query":"measure","snapshot":snapshot,"first":pick,"path":[Uuid::new_v4()]}),
        json!({"query":"measure","snapshot":snapshot,"first":pick,"document":Uuid::new_v4()}),
        json!({"query":"measure","snapshot":snapshot,"second":pick}),
        json!({"query":"vertices","path":[Uuid::nil()]}),
        json!({"query":"faces","snapshot":snapshot,"first":pick}),
    ] {
        // Each names the field, unless an ID is empty.
        assert_eq!(parse(bad).unwrap_err().code(), "invalid");
    }
}

#[test]
fn a_geometry_filter_takes_what_its_query_lists() {
    let [grant, document, step] = [(); 3].map(|()| Uuid::new_v4());
    let parse = |query: &str, filter: Value| {
        let args = json!({"grant":grant,"document":document,"query":query,"filter":filter});
        Call::parse("geometry", args)
    };
    for (query, filter) in [
        ("edges", json!({"type":"circle","radius_mm":4})),
        ("edges", json!({"step":step,"body_step":step,"type":"line"})),
        ("faces", json!({"type":"cylinder","radius_mm":4.5})),
        ("vertices", json!({"body_step":step})),
        ("bodies", json!({"step":step})),
    ] {
        assert!(parse(query, filter.clone()).is_ok(), "{query} {filter}");
    }
    for (query, filter, named) in [
        (
            "lost",
            json!({"step":step}),
            "No other query takes a filter",
        ),
        (
            "vertices",
            json!({"type":"line"}),
            "step and body_step for vertices",
        ),
        (
            "edges",
            json!({"type":"cylinder"}),
            "filter.type of an edge",
        ),
        ("faces", json!({"type":"circle"}), "of a face plane"),
        ("faces", json!({"type":"plane","radius_mm":4}), "radius_mm"),
    ] {
        let refused = parse(query, filter.clone());
        assert!(
            matches!(&refused, Err(Error::Input(why)) if why.contains(named)),
            "{query} {filter}: {refused:?}"
        );
    }
    let unknown = parse("faces", json!({"kind":"plane"}));
    assert_eq!(unknown.unwrap_err().code(), "invalid");
}
