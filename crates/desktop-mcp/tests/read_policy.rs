//! A design check is a read. Writing one file still needs the desktop's approval.
#![cfg(not(target_arch = "wasm32"))]

use desktop_mcp::policy::{Call, Error, ExportFormat, Tool};
use serde_json::{json, Value};
use uuid::Uuid;

#[test]
fn checking_a_part_with_or_without_a_trial_never_requests_an_edit() {
    let (grant, document) = (Uuid::new_v4(), Uuid::new_v4());
    for parameter in [None, Some(Uuid::new_v4())] {
        let mut args = json!({"grant":grant,"document":document});
        if let Some(id) = parameter {
            args["parameter"] = json!(id);
        }
        let call = Call::parse("check_design", args).unwrap();
        assert_eq!(call.grant(), grant);
        assert_eq!(
            call.tool(),
            &Tool::CheckDesign {
                document,
                parameter
            }
        );
        assert!(!call.tool().writes());
        assert_eq!(call.edit(), None);
    }
}

#[test]
fn design_checks_take_only_named_non_nil_ids() {
    let args = json!({"grant":Uuid::new_v4(),"document":Uuid::new_v4(),"parameter":Uuid::new_v4()});
    let invalid = |bad: Value| {
        assert_eq!(
            Call::parse("check_design", bad.clone()),
            Err(Error::Invalid),
            "{bad}"
        );
    };
    invalid(json!([args["grant"], args["document"], args["parameter"]]));
    for key in ["grant", "document", "parameter"] {
        if key != "parameter" {
            let mut missing = args.clone();
            missing.as_object_mut().unwrap().remove(key);
            invalid(missing);
        }
        for id in [
            Value::Null,
            json!(Uuid::nil()),
            json!("length"),
            json!(1),
            json!([Uuid::new_v4()]),
            json!(vec![1; 16]),
            json!({"ref":"width"}),
        ] {
            let mut bad = args.clone();
            bad[key] = id;
            invalid(bad);
        }
    }
    for (key, value) in [
        ("role", json!("main")),
        ("project", json!(Uuid::new_v4())),
        ("branch", json!(Uuid::new_v4())),
        ("revision", json!(Uuid::new_v4())),
        ("request_id", json!(Uuid::new_v4())),
        ("tool", json!("change_parameter")),
        ("value", json!(12)),
        ("unit", json!("mm")),
        ("percent", json!(50)),
        ("operations", json!([])),
        ("history", json!(true)),
        ("lock", json!(true)),
        ("path", json!("part.step")),
        ("upload", json!("data")),
    ] {
        let mut bad = args.clone();
        bad[key] = value;
        invalid(bad);
    }
}

#[test]
fn export_requests_keep_the_format_document_and_revision_together() {
    let (grant, document, revision) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for (name, format) in [
        ("step", ExportFormat::Step),
        ("pdf", ExportFormat::Pdf),
        ("stl", ExportFormat::Stl),
        ("3mf", ExportFormat::ThreeMf),
        ("obj", ExportFormat::Obj),
    ] {
        assert_eq!(json!(format), name);
        let args = json!({"grant":grant,"document":document,"format":name,"revision":revision});
        let call = Call::parse("request_export", args.clone()).unwrap();
        assert_eq!(call.grant(), grant);
        assert_eq!(
            call.tool(),
            &Tool::RequestExport {
                document,
                format,
                revision
            }
        );
        assert!(!call.tool().writes());
        assert_eq!(call.edit(), None);
        for key in ["grant", "document", "format", "revision"] {
            let mut missing = args.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert_eq!(Call::parse("request_export", missing), Err(Error::Invalid));
        }
        for key in ["grant", "document", "revision"] {
            let mut nil = args.clone();
            nil[key] = json!(Uuid::nil());
            assert_eq!(Call::parse("request_export", nil), Err(Error::Invalid));
        }
        for key in ["path", "destination", "overwrite", "request_id", "handle"] {
            let mut extra = args.clone();
            extra[key] = json!(Uuid::new_v4());
            assert_eq!(Call::parse("request_export", extra), Err(Error::Invalid));
        }
        let retarget = json!({"grant":grant,"handle":Uuid::new_v4(),"format":name});
        assert_eq!(Call::parse("export_file", retarget), Err(Error::Invalid));
    }
}

#[test]
fn export_formats_are_exact_strings_only() {
    for format in [
        json!("STL"),
        json!("threemf"),
        json!("three_mf"),
        json!(".obj"),
        json!("obj "),
        json!("part.3mf"),
        json!("zip"),
        json!("cadara"),
        json!({"step":null}),
        json!({"pdf":null}),
        json!({"stl":null}),
        json!({"3mf":null}),
        json!({"obj":null}),
        json!(["step", "obj"]),
        json!(3),
        Value::Null,
    ] {
        let args = json!({"grant":Uuid::new_v4(),"document":Uuid::new_v4(),
            "format":format,"revision":Uuid::new_v4()});
        assert_eq!(
            Call::parse("request_export", args),
            Err(Error::Invalid),
            "{format}"
        );
    }
}

#[test]
fn only_reads_of_a_part_name_one_modeled_in_an_assembly() {
    let (document, part) = (Uuid::new_v4(), Uuid::new_v4());
    let reads = |id: &Value| {
        [
            ("sketch", json!({"sketch":Uuid::new_v4()})),
            ("render_sketch", json!({"sketch":Uuid::new_v4()})),
            ("render", json!({})),
            ("geometry", json!({"query":"faces"})),
        ]
        .into_iter()
        .chain(
            [
                "steps",
                "parameters",
                "materials",
                "geometry",
                "issues",
                "image",
            ]
            .map(|section| ("inspect", json!({"section":section}))),
        )
        .map(|(tool, mut args)| {
            args["grant"] = json!(Uuid::new_v4());
            args["document"] = json!(document);
            args["inline_part"] = id.clone();
            (tool, args)
        })
        .collect::<Vec<_>>()
    };
    let refused = |tool: &str, args: &Value, why: &str| {
        let said = Call::parse(tool, args.clone());
        assert!(
            matches!(&said, Err(Error::Input(said)) if said.starts_with(why)),
            "{tool} {args}: {said:?}"
        );
    };
    for (tool, args) in reads(&json!(part)) {
        let call = Call::parse(tool, args.clone()).unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        assert!(!call.tool().writes());
        // What only a whole document has is not read of a part in it.
        let mut whole = args.clone();
        match tool {
            "inspect" => {
                for section in ["comments", "items", "assembly", "drawing"] {
                    whole["section"] = json!(section);
                    refused(tool, &whole, "inline_part goes with the sections steps");
                }
            }
            "render" => {
                whole["explosion"] = json!(Uuid::new_v4());
                assert_eq!(Call::parse(tool, whole), Err(Error::Invalid));
            }
            "geometry" => {
                whole["path"] = json!([Uuid::new_v4()]);
                refused(tool, &whole, "path leads to a placed component");
            }
            _ => {}
        }
    }
    for id in [Value::Null, json!(Uuid::nil()), json!("Leg"), json!([part])] {
        for (tool, args) in reads(&id) {
            assert_eq!(Call::parse(tool, args), Err(Error::Invalid), "{tool} {id}");
        }
    }
    // The writes and checks of a whole document take none.
    for tool in ["check_design", "snapshot", "drawing_items"] {
        let args = json!({"grant":Uuid::new_v4(),"document":document,"inline_part":part});
        assert_eq!(Call::parse(tool, args), Err(Error::Invalid), "{tool}");
    }
}
