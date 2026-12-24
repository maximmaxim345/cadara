//! Every change of a part and an assembly has its entries for the review of a merge
//! (`docs/specs/history-semantics.md` section 6), read from the log that holds one of each kind
//! (`crates/cadara/tests/every_change.rs`).

use assembly_module::AssemblyModule;
use modeling_module::ModelingModule;
use module::{DataSection, Module};
use project::{FieldWrite, FieldWrites};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const LOG: &str = include_str!("../../cadara/tests/data/every-change/log.jsonl");

/// Changes that set no field, so a review has nothing to choose for them. What they change
/// stands beside the other branch's change, or the later one holds.
const NO_FIELD: &[&str] = &[
    "Create",
    "Delete",
    "Reorder",
    "RenameBody",
    "RenameParameter",
    "DeleteParameter",
    "ReplaceReferences",
    "MarkPieces",
    "Group",
    "RenameFolder",
    "Ungroup",
    "MoveFolder",
    "Edit ToChamfer",
    "Edit ToFillet",
    "Edit Fillet AddSet",
    "Edit Fillet RemoveSet",
    "Edit Extrude SetOwnsFaces",
    "Edit Revolve SetOwnsFaces",
    "Edit Loft SetOwnsFaces",
    "Edit Sketch AddPoint",
    "Edit Sketch MovePoint",
    "Edit Sketch SetPointFixed",
    "Edit Sketch DeletePoint",
    "Edit Sketch AddEntity",
    "Edit Sketch DeleteEntity",
    "Edit Sketch SetEntity",
    "Edit Sketch AddConstraint",
    "Edit Sketch DeleteConstraint",
    "Edit Sketch SetConstruction",
    "Edit Sketch SetDriven",
    "Edit Sketch SetAutomatic",
    "Edit Sketch PlaceDimension",
    "Edit Sketch SetDistanceAxis",
    "Edit Sketch DeletePattern",
    "Edit Sketch DeletePolygon",
    "Edit Sketch BreakPolygon",
    "Edit Sketch SetFillet",
    "Edit Sketch DeleteFillet",
    "Edit Sketch ReleaseFillet",
    "Edit Sketch SetConstraint",
    "Edit Sketch SettleCopies",
    "Edit Sketch AddSplinePoint",
    "Edit Sketch RemoveSplinePoint",
    "Edit Sketch SetSplineHandle",
    "Edit Sketch SetSplineClosed",
    "AddInstance",
    "RemoveInstance",
    "AddJoint",
    "RemoveJoint",
    "AddInlinePart",
    "RemoveInlinePart",
    "AddPattern",
    "RemovePattern",
    "AddExplosion",
    "RemoveExplosion",
];

/// Changes whose value no words fit, such as a picked axis, which a review names by its branch.
const NO_WORDS: &[&str] = &[
    "SetBodyMaterial",
    "Edit Chamfer SetSides",
    "Edit Coil SetAxis",
    "Edit Combine SetTarget",
    "Edit Extrude SetEndsOnPlane",
    "Edit Extrude SetFacesOriented",
    "Edit Hole SetConcentric",
    "Edit Move SetBody",
    "Edit Revolve SetAxis",
    "Edit Sweep SetGuide",
    // These name the placed part they are on, which the log has not.
    "EditJoint SetFirst",
    "EditJoint SetSecond",
    "EditPattern SetAxis",
];

/// The variant a value of an enum has, with what it holds.
fn variant(value: &Value) -> (&str, &Value) {
    match value {
        Value::Object(map) => map.iter().next().map(|(k, v)| (k.as_str(), v)),
        value => value.as_str().map(|name| (name, &Value::Null)),
    }
    .expect("an enum is a name or an object with one")
}

/// `args` by the names of its variants down to the change it makes, such as `Edit Hole SetKind`.
fn kind(args: &Value) -> String {
    let (name, inner) = variant(args);
    let Some(change) = inner.get("change") else {
        return name.to_string();
    };
    let (step, change) = variant(change);
    match change {
        Value::Object(_) | Value::String(_) if name == "Edit" => {
            format!("{name} {step} {}", variant(change).0)
        }
        _ => format!("{name} {step}"),
    }
}

/// The transactions of `M` in the log.
fn transactions<M: Module>() -> Vec<Value> {
    let module = M::uuid().to_string();
    let entries = LOG
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    let changes = entries.flat_map(|entry| {
        let changes = entry["payload"]["Changes"].as_array();
        changes.cloned().unwrap_or_default()
    });
    changes
        .filter_map(|change| {
            let args = &change.get("Transaction")?["args"];
            (args["module"] == module).then(|| args["data"].clone())
        })
        .collect()
}

type Data<M> = <M as Module>::PersistentData;

fn read<M: Module>(args: Value) -> <Data<M> as DataSection>::Args {
    serde_json::from_value(args).unwrap()
}

/// Data holding one object of each kind the log makes, with the id of each by the operation of
/// a step or the transaction that adds it.
fn made<M: Module>(log: &[Value]) -> (Data<M>, BTreeMap<String, Value>) {
    let mut data = Data::<M>::default();
    let mut ids = BTreeMap::new();
    for args in log {
        let (name, inner) = variant(args);
        let (kind, id) = match name {
            "Create" => (variant(&inner["operation"]).0, "id"),
            "AddInlinePart" => (name, "data"),
            name if name.starts_with("Add") => (name, "id"),
            _ => continue,
        };
        if !ids.contains_key(kind) {
            ids.insert(kind.to_string(), inner[id].clone());
            data.apply(read::<M>(args.clone()));
        }
    }
    (data, ids)
}

/// `args` for the object of its kind among `ids`, as those the log changes can be gone.
fn aimed(args: &Value, ids: &BTreeMap<String, Value>) -> Value {
    let mut args = args.clone();
    let name = variant(&args).0.to_string();
    let inner = &mut args[&name];
    let (id, kind) = match name.as_str() {
        "Edit" => ("step_id", variant(&inner["change"]).0.to_string()),
        "Suppress" => ("step_id", "Sketch".into()),
        "Rename" => ("id", "Sketch".into()),
        "RenameInlinePart" => ("data", "AddInlinePart".into()),
        name => match name.strip_prefix("Edit") {
            Some(object) => ("id", format!("Add{object}")),
            None => return args,
        },
    };
    if let Some(made) = ids.get(&kind) {
        inner[id] = made.clone();
    }
    args
}

/// What a review of `write`, which `data` just took, has no entry for.
fn lacking<M: FieldWrites>(kind: &str, data: &Data<M>, write: &FieldWrite) -> Option<String> {
    let FieldWrite { target, value } = write;
    if M::field_name(data, target).is_none() {
        return Some(format!("no label for {target} in `describe.rs`"));
    }
    // One code reads and writes all numbers, and what lies inside a step may not be there.
    if ["input", "sketch", "set"].map(|key| target.get(key)) != [None; 3] {
        return None;
    }
    let Some(held) = M::field_value(data, target, value) else {
        return Some(format!("`field_value` does not read {target}"));
    };
    let writes = M::write_field(data, target, &held).map(|args| M::field_writes(&args));
    let sets = writes.is_some_and(|writes| writes.iter().any(|write| write.target == *target));
    if !sets {
        return Some(format!("`write_field` does not set {target}"));
    }
    let words = M::value_text(data, target, &held).is_some();
    (!words && !NO_WORDS.contains(&kind))
        .then(|| format!("no text for a value of {target} in `describe.rs`"))
}

/// The changes of `M` without a field, or whose field a review can not name, read or write.
fn missing<M: FieldWrites>() -> BTreeSet<String> {
    let log = transactions::<M>();
    let (made, ids) = made::<M>(&log);
    let missing = log.iter().filter_map(|args| {
        let kind = kind(args);
        let args = read::<M>(aimed(args, &ids));
        let writes = M::field_writes(&args);
        let lacks = match (writes.is_empty(), NO_FIELD.contains(&kind.as_str())) {
            (true, true) => return None,
            (true, false) => "`field_writes` has no field for it".to_string(),
            (false, true) => "it sets a field, so take it off `NO_FIELD`".to_string(),
            (false, false) => {
                let mut data = made.clone();
                data.apply(args);
                writes
                    .iter()
                    .find_map(|write| lacking::<M>(&kind, &data, write))?
            }
        };
        Some(format!("{kind}: {lacks}"))
    });
    missing.collect()
}

#[test]
fn a_review_can_name_read_and_write_what_every_change_sets() {
    let mut missing = missing::<ModelingModule>();
    missing.append(&mut self::missing::<AssemblyModule>());
    let missing: Vec<String> = missing.into_iter().collect();
    assert!(
        missing.is_empty(),
        "These changes need an entry for the review of a merge:\n{}",
        missing.join("\n")
    );
}
