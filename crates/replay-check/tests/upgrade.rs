//! Two copies of a project saved before modeling version 2, the baseline `settled-sketch`,
//! upgraded on their own and taking the same new changes, hold equal entries on every
//! platform and on the web, bit for bit, and merge (`docs/specs/saved-format.md` section 13).
//!
//! `data/upgraded/settled-sketch.log` is a copy upgraded natively by this test. A native run
//! with `CADARA_RECORD=1` (`CADARA_RECORD=1 cargo nextest run -p replay-check --test upgrade`)
//! writes it and then fails, so a recording run never passes. `tests/replay.rs` checks that
//! the copy replays to its record.

use assembly_module::AssemblyModule;
use modeling_module::expression::{parameter_literal, Expression, Parameter, Units};
use modeling_module::number::Input;
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
};
use modeling_module::operation::sketch_pattern::{AngleSpread, PatternKind, SketchPattern};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::ModelingModule;
use module::Module;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project};
use serde_json::Value;
use std::io::Read;
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

const BASELINE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../cadara/tests/data/baselines/settled-sketch.cadara"
));
const UPGRADED: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/upgraded/settled-sketch.log"
));

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(0x5e77_1ed0_0000 + n)
}

const SKETCH: Uuid = id(1);
const CENTER: Uuid = id(10);
const SOURCE: Uuid = id(11);
const CIRCLE: Uuid = id(20);
const LENGTH: Uuid = id(30);
const RADIUS: Uuid = id(31);

fn baseline_log() -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(BASELINE)).expect("a zip archive");
    let mut log = Vec::new();
    zip.by_name("project.log")
        .expect("the archive holds a project")
        .read_to_end(&mut log)
        .expect("the project unpacks");
    log
}

fn part(project: &Project, reg: &ModuleRegistry) -> DataId {
    let view = project.create_view(reg).expect("the copy replays");
    let id = view
        .open_data_by_type::<ModelingModule>()
        .next()
        .expect("the baseline holds a part")
        .id;
    id
}

fn persistent(project: &Project, reg: &ModuleRegistry, data: DataId) -> PersistentData {
    let view = project.create_view(reg).expect("the copy replays");
    view.open_data_by_id::<ModelingModule>(data)
        .expect("the part is there")
        .persistent
        .clone()
}

/// Records `txs` as one change of `data`, as the app does: each that solves a sketch stores
/// what the solve settled on.
fn commit(
    project: &mut Project,
    reg: &ModuleRegistry,
    data: DataId,
    txs: Vec<ModelingTransaction>,
) {
    let view = project.create_view(reg).expect("the copy replays");
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .expect("the part is there");
    let mut cb = ChangeBuilder::from(&part);
    for tx in part.persistent.settled(txs) {
        part.apply_persistent(tx, &mut cb);
    }
    project.apply_changes(cb, reg).expect("the change applies");
}

/// A circle on a free point dimensioned from a fixed one, in a circular pattern of five.
fn patterned_sketch() -> Sketch {
    let mut sketch = Sketch::default();
    for (point, x, y, fixed) in [(CENTER, 0.0, 0.0, true), (SOURCE, 10.0, 0.5, false)] {
        sketch.apply_change(SketchChange::AddPoint {
            id: point,
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed,
            },
        });
    }
    sketch.apply_change(SketchChange::AddEntity {
        id: CIRCLE,
        entity: SketchEntity::Circle {
            center: SOURCE,
            radius: 1.0,
        },
    });
    sketch.apply_change(SketchChange::AddConstraint {
        id: LENGTH,
        constraint: SketchConstraint::Distance {
            a: CENTER,
            b: SOURCE,
            value: 10.0,
            axis: DistanceAxis::Aligned,
        },
    });
    sketch.apply_change(SketchChange::AddConstraint {
        id: RADIUS,
        constraint: SketchConstraint::Radius {
            entity: CIRCLE,
            value: 1.0,
        },
    });
    sketch.apply_change(SketchChange::SetPattern {
        id: id(40),
        pattern: SketchPattern {
            sources: vec![CIRCLE],
            kind: PatternKind::Circular {
                center: CENTER,
                count: 5,
                angle: 360f64.to_radians(),
                spread: AngleSpread::Total,
            },
        },
    });
    sketch
}

fn typed(input: Uuid, text: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: SKETCH,
        input: Input::Dimension(input),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    }
}

/// The baseline opened by this build, then new changes as the app records them, each its own
/// entry: a patterned sketch, a parameter its length reads, deleting the parameter, which
/// solves the sketch, and a plain radius, which solves it again.
fn upgraded(reg: &ModuleRegistry) -> Project {
    wasm_libc::init();
    let mut project = Project::from_bytes(&baseline_log(), reg).expect("the baseline loads");
    let data = part(&project, reg);
    let create = ModelingTransaction::Create(Create {
        id: SKETCH,
        before: None,
        name: "Sketch 2".into(),
        operation: ModelingOperation::Sketch(patterned_sketch()),
        part_number: None,
    });
    let parameter = ModelingTransaction::SetParameter(Parameter {
        id: id(50),
        name: "r".into(),
        expression: Expression::new("12 mm", Units::default()),
    });
    for txs in [vec![create], vec![parameter, typed(LENGTH, "r * 2")]] {
        commit(&mut project, reg, data, txs);
    }
    let value = parameter_literal("r", persistent(&project, reg, data).parameters());
    let delete = ModelingTransaction::DeleteParameter {
        name: "r".into(),
        value,
        settled: None,
    };
    commit(&mut project, reg, data, vec![delete]);
    commit(&mut project, reg, data, vec![typed(RADIUS, "3.5")]);
    project
}

/// The saved JSON of `project`.
fn saved(project: &Project, reg: &ModuleRegistry) -> Value {
    let bytes = project.to_bytes(reg).expect("the copy saves");
    serde_json::from_slice(&project::format::decode(&bytes).expect("a CADara file"))
        .expect("the body is JSON")
}

/// The entries of `saved`, each without its wall clock, its session and those its `seen` names,
/// which differ by copy.
fn entries(saved: &Value) -> Vec<String> {
    saved["log"]
        .as_array()
        .expect("a log")
        .iter()
        .map(|entry| {
            let mut entry = entry.clone();
            let fields = entry.as_object_mut().expect("an entry is a map");
            fields.remove("session");
            fields.remove("wall_clock");
            for key in fields
                .get_mut("seen")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                key.as_array_mut().expect("a key is a pair").truncate(1);
            }
            serde_json::to_string(&entry).expect("JSON serializes")
        })
        .collect()
}

/// Whether `value` holds everything `part` holds, with maybe more fields in its maps.
fn holds(value: &Value, part: &Value) -> bool {
    match (value, part) {
        (Value::Object(value), Value::Object(part)) => part
            .iter()
            .all(|(key, field)| value.get(key).is_some_and(|v| holds(v, field))),
        (Value::Array(value), Value::Array(part)) => {
            value.len() == part.len() && value.iter().zip(part).all(|(v, p)| holds(v, p))
        }
        (value, part) => value == part,
    }
}

fn recorded(reg: &ModuleRegistry) -> Project {
    wasm_libc::init();
    Project::from_bytes(UPGRADED, reg).expect("the upgraded copy loads")
}

#[wasm_bindgen_test(unsupported = test)]
fn an_upgraded_copy_writes_the_entries_of_the_recorded_copy() {
    let reg = modules::registry();
    let copy = upgraded(&reg);
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1") {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/upgraded/settled-sketch.log"
        );
        std::fs::write(path, copy.to_bytes(&reg).expect("the copy saves"))
            .expect("the record is writable");
        panic!("Wrote settled-sketch.log, run again without CADARA_RECORD to check it.");
    }
    let copy = saved(&copy, &reg);
    let other = saved(&recorded(&reg), &reg);
    let baseline: Value =
        serde_json::from_slice(&project::format::decode(&baseline_log()).expect("a CADara file"))
            .expect("the body is JSON");
    assert_eq!(copy["modules"], other["modules"]);
    let current = [
        (
            ModelingModule::uuid().to_string(),
            ModelingModule::version(),
        ),
        (
            AssemblyModule::uuid().to_string(),
            AssemblyModule::version(),
        ),
    ];
    assert!(copy["modules"]
        .as_object()
        .expect("module versions")
        .iter()
        .all(|(id, v)| current
            .iter()
            .any(|(own, version)| own == id && v == version)));

    let (copy, other, old) = (entries(&copy), entries(&other), entries(&baseline));
    assert_eq!(copy.len(), other.len());
    for (index, (a, b)) in copy.iter().zip(&other).enumerate() {
        assert_eq!(a, b, "entry {index} differs");
    }
    // Saving writes the old entries with the fields added since, at their defaults.
    for (index, (old, now)) in old.iter().zip(&copy).enumerate() {
        let (old, now): (Value, Value) = (
            serde_json::from_str(old).expect("JSON"),
            serde_json::from_str(now).expect("JSON"),
        );
        assert!(
            holds(&now, &old),
            "entry {index} changed: {old} became {now}"
        );
        assert!(
            !now.to_string().contains("\"settled\""),
            "entry {index} took a solve"
        );
    }
    let new = copy[old.len()..].join("\n");
    assert_eq!(new.matches("\"settled\"").count(), 2, "{new}");
    let deleted = format!(r#""settled":[{{"points":[["{SOURCE}","#);
    assert!(
        new.contains(&deleted),
        "the delete stores the moved point: {new}"
    );
    let sized = format!(r#""radii":[["{CIRCLE}","#);
    assert!(new.contains(&sized), "the radius stores the circle: {new}");
}

#[wasm_bindgen_test(unsupported = test)]
fn two_upgraded_copies_merge_into_one_part() {
    let reg = modules::registry();
    let (mut here, mut there) = (upgraded(&reg), recorded(&reg));
    let data = part(&here, &reg);
    let alone = persistent(&here, &reg, data);
    assert_eq!(alone, persistent(&there, &reg, data));

    let copy = Project::from_bytes(&here.to_bytes(&reg).expect("the copy saves"), &reg)
        .expect("the copy loads");
    here.merge_remote(&there, &reg).expect("the copies merge");
    there.merge_remote(&copy, &reg).expect("the copies merge");
    let merged = persistent(&here, &reg, data);
    assert_eq!(
        serde_json::to_string(&merged).expect("JSON serializes"),
        serde_json::to_string(&persistent(&there, &reg, data)).expect("JSON serializes"),
        "both merge orders give the same bits"
    );
    assert_eq!(
        merged.steps().len(),
        alone.steps().len(),
        "both copies created the same sketch, which it holds once"
    );
    let sketch = |pd: &PersistentData| {
        let step = pd
            .steps()
            .iter()
            .find(|s| s.id == SKETCH)
            .expect("the sketch");
        let ModelingOperation::Sketch(sketch) = &step.operation else {
            panic!("a sketch");
        };
        sketch.clone()
    };
    let sketch = sketch(&merged);
    let source = sketch.point_position(SOURCE).expect("the source point");
    assert!((source.distance(Point2D::new(0.0, 0.0)) - 24.0).abs() < 1e-9);
    assert_eq!(
        sketch.points.len(),
        2 + 4,
        "the source, the center and four copies"
    );
    assert!(merged.build().errors.is_empty());
}
