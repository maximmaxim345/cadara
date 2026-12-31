//! Every change of a part, an assembly and a drawing has its entries for the review of a merge
//! (`docs/specs/history-semantics.md` section 6), read from the log that holds one of each kind
//! (`crates/cadara/tests/every_change.rs`).

#[path = "common/peers.rs"]
mod peers;

use assembly_module::AssemblyModule;
use drawing_module::{
    Cut, Direction, Drawing, DrawingModule, DrawingTransaction, Finite, Paper, PartsTable, Scale,
    Sheet, Shows, Side, View,
};
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_text::{SketchFont, SketchText, TextAlign, TextPlace};
use modeling_module::ModelingModule;
use module::{DataSection, Module};
use peers::{hexagon, POLYGON};
use project::{EditsObjects, FieldWrite, FieldWrites};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

const LOG: &str = include_str!("../../cadara/tests/data/every-change/log.jsonl");

/// Changes that set no field, so a review has nothing to choose for them. What they change
/// stands beside the other branch's change or takes it away, which the review tells, or it is
/// how a sketch is drawn, where the later one holds.
const NO_FIELD: &[&str] = &[
    "Create",
    "Delete",
    "Reorder",
    "RenameBody",
    "ClearBody Name",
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
    "Edit Loft SetMakesPlanes",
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
    "Edit Sketch DeletePattern",
    "Edit Sketch DeletePolygon",
    "Edit Sketch BreakPolygon",
    "Edit Sketch SetFillet",
    "Edit Sketch DeleteFillet",
    "Edit Sketch ReleaseFillet",
    "Edit Sketch SetConstraint",
    "Edit Sketch SetFromCircle",
    "Edit Sketch KeepSize",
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
    "AddMotionLink",
    "RemoveMotionLink",
    "AddFile",
    "AddSheet",
    "RemoveSheet",
    "MoveSheet",
    "AddView",
    "RemoveView",
    "AddDimension",
    "RemoveDimension",
    "AddNote",
    "RemoveNote",
    "AddPartsTable",
    "RemovePartsTable",
    // The later one gets the next free number.
    "EditPartsTable GiveNumbers",
];

/// Changes whose value no words fit, such as a picked axis, which a review names by its branch.
const NO_WORDS: &[&str] = &[
    "SetBodyMaterial",
    "ClearBody Material",
    "Edit Chamfer SetSides",
    "Edit Coil SetAxis",
    "Edit Combine SetTarget",
    "Edit Extrude SetEndsOnPlane",
    "Edit Extrude SetFacesOriented",
    "Edit Hole SetConcentric",
    "Edit Move SetBody",
    "Edit Revolve SetAxis",
    "Edit MoveFace SetAxis",
    "Edit Sweep SetGuide",
    // These name the placed part they are on, which the log has not.
    "EditJoint SetFirst",
    "EditJoint SetSecond",
    "EditPattern SetAxis",
    // The review reads these names from the project.
    "EditView SetSource",
    "EditView SetExplosion",
    "EditView SetCutLine",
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
    if let ("ClearBody", Some(entry)) = (name, inner["entry"].as_str()) {
        return format!("{name} {entry}");
    }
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

/// What the sketch of [`made`] holds, by the change of it that sets a field.
const IN_SKETCH: [(&str, u128); 4] = [
    ("SetCircleRadius", 0x702),
    ("SetDistanceAxis", 0x703),
    ("SetConstraintValue", 0x703),
    ("SetPolygon", POLYGON.as_u128()),
];

const TEXT: Uuid = Uuid::from_u128(0x705);

/// The changes that draw them.
fn drawn() -> Vec<SketchChange> {
    let [circle, dimension] = [0x702, 0x703].map(Uuid::from_u128);
    let [a, b] = [0x700, 0x701].map(Uuid::from_u128);
    let point = |id, x| SketchChange::AddPoint {
        id,
        point: SketchPoint {
            pos: Point2D::new(x, 0.0),
            fixed: false,
        },
    };
    let entity = SketchEntity::Circle {
        center: a,
        radius: 2.0,
    };
    let constraint = SketchConstraint::Distance {
        a,
        b,
        value: 5.0,
        axis: DistanceAxis::Aligned,
    };
    let mut drawn = vec![
        point(a, 0.0),
        point(b, 5.0),
        SketchChange::AddEntity { id: circle, entity },
        SketchChange::AddConstraint {
            id: dimension,
            constraint,
        },
    ];
    let line = Uuid::from_u128(0x704);
    let entity = SketchEntity::Line { start: a, end: b };
    drawn.push(SketchChange::AddEntity { id: line, entity });
    let text = SketchEntity::Text(Box::new(SketchText {
        on: line,
        content: "Lid".into(),
        font: SketchFont::default(),
        height: 5.0,
        align: TextAlign::Left,
        stands: TextPlace::OnLine,
        mirrored: false,
        turned: false,
    }));
    drawn.push(SketchChange::AddEntity {
        id: TEXT,
        entity: text,
    });
    drawn.extend(hexagon());
    drawn
}

/// Data holding one object of each kind the log makes, with the id of each by the operation of
/// a step or the transaction that adds it. The sketch has what [`IN_SKETCH`] names, and the
/// fillet a further set.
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
    let is_set = |args: &&Value| !args["Edit"]["change"]["Fillet"]["AddSet"].is_null();
    let set = log.iter().find(is_set);
    let id = set.map(|args| args["Edit"]["change"]["Fillet"]["AddSet"]["id"].clone());
    ids.extend(id.map(|id| ("AddSet".to_string(), id)));
    let set = set.map(|args| aimed(args, &ids));
    let drawn = ids.get("Sketch").into_iter().flat_map(|sketch| {
        let edit =
            move |change| json!({ "Edit": { "step_id": sketch, "change": { "Sketch": change } } });
        drawn().into_iter().map(edit)
    });
    for args in set.into_iter().chain(drawn) {
        data.apply(read::<M>(args));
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
        "ReplaceFile" => ("id", "AddFile".into()),
        name => match name.strip_prefix("Edit") {
            Some(object) => ("id", format!("Add{object}")),
            None => return args,
        },
    };
    if let Some(made) = ids.get(&kind) {
        inner[id] = made.clone();
    }
    let Some(change) = inner.get_mut("change").and_then(|c| c.get_mut(&kind)) else {
        return args;
    };
    for (name, id) in IN_SKETCH {
        if let Some(change) = change.get_mut(name) {
            change["id"] = json!(Uuid::from_u128(id));
        }
    }
    if let Some(change) = change.get_mut("SetText") {
        change["entity"] = json!(TEXT);
    }
    for name in ["SetEdgesOf", "SetRadiusOf", "SetEnd", "SetEndRadius"] {
        // An end of another step names no set.
        if let Some(set) = change.get_mut(name).and_then(|c| c.get_mut("set")) {
            *set = ids["AddSet"].clone();
        }
    }
    args
}

/// `args` for a step of `ids` that has the number it types.
fn typed<M: EditsObjects>(mut args: Value, data: &Data<M>, ids: &BTreeMap<String, Value>) -> Value {
    if let Some(inner) = args.get_mut("SetExpression") {
        let has = |id: &&Value| M::exists(data, &json!({ "step": id, "input": inner["input"] }));
        if let Some(id) = ids.values().find(has) {
            inner["step_id"] = id.clone();
        }
    }
    args
}

/// What a review of `write`, which `data` just took, has no entry for. Puts `kind` into
/// `wordless` when no words fit the value.
fn lacking<M: FieldWrites>(
    kind: &str,
    data: &Data<M>,
    write: &FieldWrite,
    wordless: &mut BTreeSet<String>,
) -> Option<String> {
    let FieldWrite { target, value } = write;
    if M::field_name(data, target).is_none() {
        return Some(format!("no label for {target} in `describe.rs`"));
    }
    // One code reads and writes all numbers, and the log types some that nothing in it has.
    if target.get("input").is_some() && M::field_value(data, target, value).is_none() {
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
    if M::value_text(data, target, &held).is_some() {
        return None;
    }
    wordless.insert(kind.to_string());
    (!NO_WORDS.contains(&kind)).then(|| format!("no text for a value of {target} in `describe.rs`"))
}

/// The changes of `M` without a field, or whose field a review can not name, read or write.
fn missing<M: FieldWrites + EditsObjects>(wordless: &mut BTreeSet<String>) -> BTreeSet<String> {
    let log = transactions::<M>();
    let (made, ids) = made::<M>(&log);
    let missing = log.iter().filter_map(|args| {
        let kind = kind(args);
        let args = read::<M>(typed::<M>(aimed(args, &ids), &made, &ids));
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
                    .find_map(|write| lacking::<M>(&kind, &data, write, wordless))?
            }
        };
        Some(format!("{kind}: {lacks}"))
    });
    missing.collect()
}

/// A drawing with one of everything, with the ids of what an edit names.
fn drawn_sheet() -> (Drawing, BTreeMap<&'static str, Vec<Uuid>>) {
    let id = Uuid::from_u128;
    let place = [Finite::ZERO; 2];
    let end = |x: f64| [Finite::try_from(x).unwrap(), Finite::ZERO];
    let mut sheet = Sheet::new("Sheet 1", Paper::A4, Scale::FULL);
    sheet.id = id(0x801);
    let views = [
        Shows::Model {
            source: serde_json::from_value(json!(id(0x800))).unwrap(),
            direction: Direction::Front,
            at: place,
            explosion: None,
            left_out: BTreeSet::new(),
        },
        Shows::Side {
            of: id(0x802),
            side: Side::Right,
            gap: Finite::ZERO,
        },
        Shows::Section {
            of: id(0x802),
            letter: "A".into(),
            cut: Cut::along([end(-10.0), end(10.0)]),
            at: place,
        },
    ];
    let mut drawing = Drawing::default();
    drawing.apply(DrawingTransaction::AddSheet(sheet));
    for (shows, view_id) in views.into_iter().zip(0x802..) {
        let mut view = View::new(shows);
        view.id = id(view_id);
        let sheet = id(0x801);
        drawing.apply(DrawingTransaction::AddView { sheet, view });
    }
    let table = PartsTable::new(id(0x807), id(0x802));
    drawing.apply(DrawingTransaction::AddPartsTable(Box::new(table)));
    let ids = [
        ("EditSheet", vec![id(0x801)]),
        ("EditView", [0x802, 0x803, 0x804].map(id).to_vec()),
        ("EditDimension", vec![id(0x805)]),
        ("EditNote", vec![id(0x806)]),
        ("EditPartsTable", vec![id(0x807)]),
    ];
    for args in transactions::<DrawingModule>() {
        let (name, inner) = variant(&args);
        let mut inner = inner.clone();
        match name {
            "AddDimension" => {
                inner["id"] = json!(id(0x805));
                inner["view"] = json!(id(0x802));
            }
            "AddNote" => {
                inner["note"]["id"] = json!(id(0x806));
                inner["sheet"] = json!(id(0x801));
            }
            _ => continue,
        }
        drawing.apply(read::<DrawingModule>(json!({ name: inner })));
    }
    (drawing, ids.into_iter().collect())
}

/// [`missing`] for drawings, whose edits each go to the view that has the field.
fn missing_of_drawings(wordless: &mut BTreeSet<String>) -> BTreeSet<String> {
    let (made, ids) = drawn_sheet();
    let missing = transactions::<DrawingModule>()
        .into_iter()
        .filter_map(|args| {
            let kind = kind(&args);
            let (name, inner) = variant(&args);
            let aimed: Vec<Value> = ids.get(name).map_or_else(
                || vec![args.clone()],
                |ids| {
                    let to = |id| {
                        let mut inner = inner.clone();
                        inner["id"] = json!(id);
                        json!({ name: inner })
                    };
                    ids.iter().map(to).collect()
                },
            );
            let lacks = |args: &Value| {
                let args = read::<DrawingModule>(args.clone());
                let writes = DrawingModule::field_writes(&args);
                match (writes.is_empty(), NO_FIELD.contains(&kind.as_str())) {
                    (true, true) => return None,
                    (true, false) => return Some("`field_writes` has no field for it".into()),
                    (false, true) => {
                        return Some("it sets a field, so take it off `NO_FIELD`".into())
                    }
                    (false, false) => {}
                }
                let mut data = made.clone();
                data.apply(args);
                let mut lacks = writes.iter();
                lacks.find_map(|write| lacking::<DrawingModule>(&kind, &data, write, wordless))
            };
            let lacks: Option<Vec<String>> = aimed.iter().map(lacks).collect();
            Some(format!("{kind}: {}", lacks?.join(", ")))
        });
    missing.collect()
}

#[test]
fn a_review_can_name_read_and_write_what_every_change_sets() {
    let mut wordless = BTreeSet::new();
    let mut missing = missing::<ModelingModule>(&mut wordless);
    missing.append(&mut self::missing::<AssemblyModule>(&mut wordless));
    missing.append(&mut missing_of_drawings(&mut wordless));
    let read = NO_WORDS.iter().filter(|kind| !wordless.contains(**kind));
    missing.extend(read.map(|kind| format!("{kind}: it has words, so take it off `NO_WORDS`")));
    let missing: Vec<String> = missing.into_iter().collect();
    assert!(
        missing.is_empty(),
        "These changes need an entry for the review of a merge:\n{}",
        missing.join("\n")
    );
}
