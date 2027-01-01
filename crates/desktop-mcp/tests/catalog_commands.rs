//! The catalog describes the editor commands and cannot fall behind them.
#![cfg(not(target_arch = "wasm32"))]

use design_commands::{assembly_edit, drawing_edit, part_edit, schema, sketch_edit, Exposure};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const CATALOGS: [(&str, &str, &str); 4] = [
    (
        "sketch",
        "sketch_edit",
        include_str!("../catalog/sketch.json"),
    ),
    ("part", "part_edit", include_str!("../catalog/part.json")),
    (
        "assembly",
        "assembly_edit",
        include_str!("../catalog/assembly.json"),
    ),
    (
        "drawing",
        "drawing_edit",
        include_str!("../catalog/drawing.json"),
    ),
];

/// Point to whole editors, which have rows of their own: from the Part to the one of sketches, and
/// from the Assembly to both for a Part modeled in it.
const WHOLE_EDITORS: [&str; 2] = ["part.edit_sketch", "assembly.edit_in_place"];

/// Every command by its full name, a relation in place of the command that
/// takes it.
fn commands() -> BTreeMap<String, Exposure> {
    let mut all = BTreeMap::new();
    for action in part_edit::Action::ALL {
        all.insert(format!("part_edit.{}", action.name()), action.exposure());
    }
    for action in assembly_edit::Action::ALL {
        all.insert(
            format!("assembly_edit.{}", action.name()),
            action.exposure(),
        );
    }
    for action in drawing_edit::Action::ALL {
        all.insert(format!("drawing_edit.{}", action.name()), action.exposure());
    }
    for action in sketch_edit::Action::ALL {
        if *action == sketch_edit::Action::Constrain {
            for relation in sketch_edit::RelationKind::ALL {
                let name = format!("sketch_edit.constrain.{}", relation.name());
                all.insert(name, action.exposure());
            }
        } else {
            all.insert(format!("sketch_edit.{}", action.name()), action.exposure());
        }
    }
    all
}

/// The commands each row names, by the full name.
fn rows() -> Vec<(String, Vec<String>)> {
    let mut rows = Vec::new();
    for (group, editor, source) in CATALOGS {
        let catalog: Value = serde_json::from_str(source).unwrap();
        assert_eq!(catalog["name"], group);
        for row in catalog["actions"].as_array().unwrap() {
            let id = row["id"].as_str().unwrap();
            let Some(names) = row.get("commands") else {
                assert!(
                    row["tool"] != "batch" || WHOLE_EDITORS.contains(&id),
                    "{id} does not say which commands it stands for"
                );
                continue;
            };
            assert!(
                row.get("tool").is_none() && row.get("requires").is_none(),
                "{id} repeats what its commands say"
            );
            let names: Vec<_> = (names.as_array().unwrap().iter())
                .map(|name| {
                    let name = name.as_str().unwrap();
                    let other = CATALOGS
                        .iter()
                        .any(|(_, editor, _)| name.starts_with(&format!("{editor}.")));
                    if other {
                        name.to_owned()
                    } else {
                        format!("{editor}.{name}")
                    }
                })
                .collect();
            assert!(!names.is_empty(), "{id}");
            rows.push((id.to_owned(), names));
        }
    }
    rows
}

#[test]
fn every_open_command_has_a_row_and_every_row_names_open_commands() {
    let commands = commands();
    let rows = rows();
    for (id, names) in &rows {
        for name in names {
            match commands.get(name) {
                Some(Exposure::Open) => {}
                Some(Exposure::Reserved(reason)) => panic!("{id} offers {name}: {reason}"),
                None => panic!("{id} names the unknown command {name}"),
            }
        }
    }
    let named: BTreeSet<_> = rows.iter().flat_map(|(_, names)| names).collect();
    let missing: Vec<_> = commands
        .iter()
        .filter(|(name, exposure)| exposure.is_open() && !named.contains(name))
        .map(|(name, _)| name)
        .collect();
    assert!(missing.is_empty(), "No catalog row names {missing:?}");
}

fn actions(schema: &Value) -> Vec<String> {
    let edit = &schema["properties"]["edit"];
    let variants = edit["oneOf"].as_array().unwrap();
    let name = |v: &Value| v["properties"]["action"]["const"].as_str().unwrap().into();
    variants.iter().map(name).collect()
}

#[test]
fn the_schemas_offer_exactly_the_open_commands() {
    macro_rules! open {
        ($editor:ident) => {{
            let open = $editor::Action::ALL.iter();
            let open = open.filter(|a| a.exposure().is_open());
            open.map(|a| a.name()).collect::<Vec<_>>()
        }};
    }
    assert_eq!(actions(&schema::part()), open!(part_edit));
    assert_eq!(actions(&schema::sketch()), open!(sketch_edit));
    assert_eq!(actions(&schema::assembly()), open!(assembly_edit));
    assert_eq!(actions(&schema::drawing()), open!(drawing_edit));

    let sketch = schema::sketch();
    let constrain = sketch["properties"]["edit"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["properties"]["action"]["const"] == "constrain")
        .unwrap();
    let relations: Vec<_> = constrain["properties"]["relation"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["properties"]["kind"]["const"].as_str().unwrap())
        .collect();
    let kinds = sketch_edit::RelationKind::ALL.iter();
    assert_eq!(relations, kinds.map(|k| k.name()).collect::<Vec<_>>());
}

#[test]
fn a_reserved_command_leaves_the_schema() {
    let mut schema = schema::part();
    let mut open = actions(&schema);
    let reserved = open.remove(0);
    let edit = &mut schema["properties"]["edit"];
    schema::without(edit, std::slice::from_ref(&reserved));
    assert_eq!(actions(&schema), open);
    // An edit without a readable action must not slip through the filter.
    let mut odd = json!({"oneOf":[{"properties":{}}]});
    schema::without(&mut odd, &[reserved]);
    assert_eq!(odd["oneOf"], json!([]));
}
