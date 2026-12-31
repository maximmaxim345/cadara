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
