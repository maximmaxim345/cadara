//! `sorted_json` writes the bytes a tree of the value would.

use serde::Serialize;
use storage::sorted_json::to_string;

#[derive(Serialize)]
struct Nested {
    z: Option<Box<Nested>>,
    zz: f64,
    b: Vec<Kind>,
    a: String,
    empty: Vec<()>,
    ab: (),
}

#[derive(Serialize)]
enum Kind {
    Unit,
    Pair(i64, f64),
    Fields { y: bool, x: u64 },
    One(std::collections::BTreeMap<String, Kind>),
}

fn nested(depth: usize) -> Nested {
    let texts = [
        "",
        "plain",
        r#"a "quoted" {"b":[1,2]} \\"#,
        "ends in \\",
        "zwölf, \u{1f600}\n\t\u{1}",
    ];
    let map = [("z", Kind::Unit), ("a", Kind::One([].into()))];
    Nested {
        z: (depth > 0).then(|| Box::new(nested(depth - 1))),
        zz: [0.1 + 0.2, -0.0, 1e300, f64::NAN, 5e-324][depth % 5],
        b: vec![
            Kind::Unit,
            Kind::Pair(i64::MIN, -1.5),
            Kind::Fields {
                y: true,
                x: u64::MAX,
            },
            Kind::One(map.map(|(key, kind)| (key.to_string(), kind)).into()),
        ],
        a: texts[depth % 5].into(),
        empty: vec![],
        ab: (),
    }
}

#[test]
fn it_writes_what_a_tree_of_the_value_writes() {
    for depth in 0..12 {
        let value = nested(depth);
        let tree = serde_json::to_value(&value).unwrap().to_string();
        assert_eq!(to_string(&value).unwrap(), tree);
    }
}

#[test]
fn a_value_that_is_no_object_stays() {
    for (value, text) in [
        (serde_json::json!(7), "7"),
        (serde_json::json!(null), "null"),
        (serde_json::json!("{"), r#""{""#),
        (serde_json::json!([]), "[]"),
        (serde_json::json!({}), "{}"),
        (serde_json::json!([[{}], {"a": {}}]), r#"[[{}],{"a":{}}]"#),
    ] {
        assert_eq!(to_string(&value).unwrap(), text);
    }
}
