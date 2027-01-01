//! Exercise the typed commands against the geometry of individual placements.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;

use assembly_module::AssemblyModule;
use common::Fixture;
use design::inspection::{GeometryKey, Inspection, Item, Kind, Source};
use design_tools::PlanError;
use desktop_mcp::policy::{assembly_edit::Edit, Operation, Selection, SelectionKind};
use model_cache::ModelCache;
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::{Input, Number},
    persistent_data::ModelingTransaction,
    topo::name::{Fingerprint, SubshapeKind},
};
use project::{ChangeBuilder, DataId, DocumentId, Project};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;

const BASE: Uuid = Uuid::from_u128(10);
const ARM: Uuid = Uuid::from_u128(11);

struct Pair {
    f: Fixture,
    doc: DocumentId,
    data: DataId,
    part: DataId,
    cache: ModelCache,
    depth: Uuid,
    keys: BTreeMap<Uuid, GeometryKey>,
}

impl Pair {
    fn new() -> Self {
        let mut f = Fixture::new();
        let (_, part) = f.part(0.);
        let depth = Parameter::new("depth", "1 mm");
        f.modeling(part, ModelingTransaction::SetParameter(depth.clone()));
        f.modeling(
            part,
            ModelingTransaction::SetExpression {
                step_id: Uuid::from_u128(2),
                input: Input::Number(Number::Depth),
                expression: Some(Expression::new("depth", Units::default())),
                settled: None,
            },
        );
        let (doc, data) = f.document::<AssemblyModule>();
        let mut base = common::instance(BASE.as_u128(), part, 0.);
        base.grounded = true;
        f.change(
            data,
            assembly_module::assembly::AssemblyTransaction::AddInstance(base),
        );
        f.place(data, ARM.as_u128(), part, 10.);
        Self {
            f,
            doc,
            data,
            part,
            depth: depth.id,
            cache: ModelCache::new(modules::kinds()),
            keys: BTreeMap::new(),
        }
    }

    fn pick(
        &mut self,
        instance: Uuid,
        kind: SubshapeKind,
        choose: impl Fn(&Fingerprint) -> bool,
    ) -> Selection {
        let view = self.f.view();
        let source = Source::Occurrence(&[instance]);
        let inspected = Inspection::open(&view, &self.cache, self.doc, source).unwrap();
        let key = inspected
            .page(Kind::Topology(kind), 0)
            .unwrap()
            .0
            .into_iter()
            .find(|key| {
                let Item::Subshape { reference, .. } = inspected.resolve(key, key.kind()).unwrap()
                else {
                    panic!()
                };
                choose(&reference.fingerprint)
            })
            .unwrap();
        let id = Uuid::new_v4();
        self.keys.insert(id, key);
        Selection {
            id,
            snapshot: Uuid::from_u128(101),
            document: self.doc.uuid(),
            path: vec![instance],
            kind: match kind {
                SubshapeKind::Face => SelectionKind::Face,
                SubshapeKind::Edge => SelectionKind::Edge,
                SubshapeKind::Vertex => unreachable!(),
            },
        }
    }

    fn try_edit(&self, edit: Value) -> Result<design::assembly_edit::Plan, PlanError> {
        let edit: Edit = serde_json::from_value(edit).map_err(|_| PlanError::Invalid)?;
        let view = Arc::new(self.f.project().create_view(self.f.registry()).unwrap());
        design::assembly_edit::plan_selected(
            self.f.project(),
            self.f.registry(),
            &self.cache,
            self.doc.uuid(),
            &edit,
            Uuid::new_v4(),
            design::assembly_edit::Picked {
                view: &view,
                keys: &self.keys,
            },
        )
    }

    fn edit(&mut self, edit: Value) -> Value {
        let plan = self.try_edit(edit).unwrap();
        for change in plan.writes {
            self.f.change(self.data, change);
        }
        plan.result
    }

    fn extrude_input(&mut self, field: Number, text: &str, units: Units) {
        self.f.modeling(
            self.part,
            ModelingTransaction::SetExpression {
                step_id: Uuid::from_u128(2),
                input: Input::Number(field),
                expression: Some(Expression::new(text, units)),
                settled: None,
            },
        );
    }

    fn inspect(&self) -> Vec<Value> {
        let bytes = self.f.project().to_bytes(self.f.registry()).unwrap();
        let reopened = Project::from_bytes(&bytes, self.f.registry()).unwrap();
        let page = design::assembly_edit::inspect(
            &reopened,
            self.f.registry(),
            &ModelCache::new(modules::kinds()),
            self.doc.uuid(),
            0,
        )
        .unwrap();
        page["items"].as_array().unwrap().clone()
    }
}

fn joint(picks: &[Selection]) -> Value {
    json!({"action":"create_joint","first":ARM,"second":BASE,"kind":"cylindrical","axis":"z","flip":false,"picks":picks})
}

#[test]
fn picked_faces_solve_in_local_frames_and_can_be_repicked() {
    let mut pair = Pair::new();
    let top = pair.pick(BASE, SubshapeKind::Face, |f| f.centroid[2] > 0.99);
    let bottom = pair.pick(ARM, SubshapeKind::Face, |f| f.centroid[2] < 0.01);
    // Order intentionally reversed. A pick names its placement.
    let result = pair.edit(joint(&[top, bottom]));
    let id = &result["id"];
    let rows = pair.inspect();
    let joint = rows.iter().find(|row| row["joint"] == *id).unwrap();
    assert_eq!(joint["first"]["kind"], "face_center");
    assert_eq!(joint["second"]["kind"], "face_center");
    let arm = rows
        .iter()
        .find(|row| row["instance"] == json!(ARM))
        .unwrap();
    for (v, expected) in arm["solved"]["translation_mm"]
        .as_array()
        .unwrap()
        .iter()
        .zip([0., 0., 1.])
    {
        assert!((v.as_f64().unwrap() - expected).abs() < 1e-6);
    }
    let repick = |picks: &[Selection]| json!({"action":"repick_snap","side":"first","joint":id,"instance":ARM,"picks":picks});
    let origin = pair.edit(repick(&[]));
    assert_eq!(origin["joints"][0]["first"]["kind"], "origin");
    let end = pair.pick(ARM, SubshapeKind::Face, |f| f.centroid[0] > 0.99);
    let moved = pair.edit(repick(&[end]));
    assert_eq!(moved["joints"][0]["first"]["kind"], "face_center");
    assert_eq!(moved["joints"][0]["second"], joint["second"]);
    assert_eq!(moved["joints"][0]["axis"], "z");
    assert_eq!(moved["joints"][0]["flip"], false);
}

#[test]
fn one_pick_keeps_the_other_origin_and_repick_preserves_manual_alignment() {
    let mut pair = Pair::new();
    let mut base = pair.pick(BASE, SubshapeKind::Face, |f| f.centroid[2] > 0.99);
    let arm = pair.pick(ARM, SubshapeKind::Face, |f| f.centroid[2] > 0.99);
    base.snapshot = Uuid::new_v4();
    assert!(matches!(
        pair.try_edit(joint(&[base, arm])),
        Err(PlanError::Invalid)
    ));

    let face = pair.pick(BASE, SubshapeKind::Face, |f| f.centroid[2] > 0.99);
    let mut create = joint(&[face]);
    create["axis"] = json!("x");
    create["flip"] = json!(true);
    let result = pair.edit(create);
    let before = &result["joints"][0];
    assert_eq!(before["first"]["kind"], "origin");
    assert_eq!(before["second"]["kind"], "face_center");
    let end = pair.pick(ARM, SubshapeKind::Face, |f| f.centroid[0] > 0.99);
    let changed = pair.edit(json!({
        "action":"repick_snap","side":"first","joint":result["id"],"instance":ARM,"picks":[end]
    }));
    let after = &changed["joints"][0];
    assert_eq!(after["first"]["kind"], "face_center");
    assert_eq!(after["second"], before["second"]);
    assert_eq!(after["axis"], "x");
    assert_eq!(after["flip"], true);
}

#[test]
fn a_circular_rim_tracks_the_resized_placement() {
    use modeling_module::{
        operation::{
            extrude::ExtrudeExtent,
            hole::{Hole, HoleKind},
            sketch::{Plane, Point2D, SketchPlane},
            ModelingOperation,
        },
        topo::name::GeometryKey as Surface,
    };
    let mut pair = Pair::new();
    pair.f.step(
        pair.part,
        3,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.5, 0.5)],
            kind: HoleKind::Simple { diameter: 0.2 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            size: None,
            thread: None,
            concentric: None,
            along: None,
            cylinder: None,
        }),
    );
    let rim = pair.pick(BASE, SubshapeKind::Edge, |f| {
        matches!(f.geometry, Surface::Circle { .. }) && f.centroid[2] > 0.99
    });
    let wall = pair.pick(ARM, SubshapeKind::Face, |f| {
        matches!(f.geometry, Surface::Cylinder { .. })
    });
    let result = pair.edit(joint(&[wall, rim]));
    let screw = &result["joints"][0];
    assert_eq!(screw["first"]["kind"], "cylinder_axis");
    assert_eq!(screw["second"]["kind"], "circle_center");
    pair.edit(
        json!({"action":"set_override","instance":BASE,"parameter":pair.depth,"expression":"4 mm"}),
    );
    let rows = pair.inspect();
    let moved = rows
        .iter()
        .find(|row| row["joint"] == result["id"])
        .unwrap();
    assert!(moved["error"].is_null());
    assert_eq!(moved["snaps_found_by_position"], json!([]));
    for side in ["first", "second"] {
        let center = &moved[side]["frame"]["translation_mm"];
        assert!((center[2].as_f64().unwrap() - 4.).abs() < 1e-6);
    }
}

#[test]
fn a_bad_pick_never_joins_the_origins_instead() {
    let mut pair = Pair::new();
    let pick = pair.pick(ARM, SubshapeKind::Face, |_| true);
    let line = pair.pick(ARM, SubshapeKind::Edge, |_| true);
    let before = pair.f.project().log_len();
    let mut other = pick.clone();
    other.path = vec![BASE];
    for wrong in [
        vec![other],
        vec![pick.clone(), pick.clone()],
        vec![Selection {
            path: vec![ARM, BASE],
            ..pick.clone()
        }],
        vec![Selection {
            document: Uuid::new_v4(),
            ..pick.clone()
        }],
        vec![Selection {
            id: Uuid::new_v4(),
            ..pick.clone()
        }],
        vec![Selection {
            kind: SelectionKind::Edge,
            ..pick.clone()
        }],
        vec![line],
    ] {
        assert!(pair.try_edit(joint(&wrong)).is_err(), "{wrong:?}");
    }
    assert_eq!(pair.f.project().log_len(), before);
    pair.edit(json!({"action":"move","instance":ARM,"translation_mm":[3,4,5]}));
    assert!(matches!(
        pair.try_edit(joint(&[pick])),
        Err(PlanError::Stale)
    ));
}

#[test]
fn a_grounded_override_changes_only_one_placement_and_can_be_reset() {
    let mut pair = Pair::new();
    let parameter = pair.depth;
    let set = |expression: &str| json!({"action":"set_override","instance":BASE,"parameter":parameter,"expression":expression});
    let reset = json!({"action":"reset_override","instance":BASE,"parameter":parameter});
    let check = |pair: &Pair, height: f64| {
        let model = pair.cache.built(&pair.f.view(), pair.data).unwrap();
        assert_eq!(model.occurrences.len(), 2);
        for o in &model.occurrences {
            let expected = if o.id == BASE { height } else { 1. };
            assert!((o.source.shape.volume() - expected).abs() < 1e-6);
        }
    };
    pair.edit(set("4 mm"));
    check(&pair, 4.);
    let rows = pair.inspect();
    let entry = rows
        .iter()
        .find(|row| row["override_of"] == json!(BASE))
        .unwrap();
    assert_eq!(entry["parameter"], json!(parameter));
    assert_eq!(entry["expression"], "4 mm");
    assert_eq!(entry["length_unit"], "mm");
    assert_eq!(entry["angle_unit"], "°");
    for invalid in ["", "2 deg", "no_such_parameter", "1000001 mm", "0 mm"] {
        assert!(pair.try_edit(set(invalid)).is_err(), "{invalid}");
    }
    assert!(pair
        .try_edit(json!({"action":"reset_override","instance":BASE,"parameter":Uuid::new_v4()}))
        .is_err());
    check(&pair, 4.);
    pair.edit(reset.clone());
    check(&pair, 1.);
    assert!(pair.try_edit(reset).is_err());
    assert!(pair
        .inspect()
        .iter()
        .all(|row| row.get("override_of").is_none()));
}

#[test]
fn an_override_formula_must_name_units_when_the_depth_reader_would_use_inches() {
    use modeling_module::expression::LengthUnit;

    let mut pair = Pair::new();
    pair.f.modeling(
        pair.part,
        ModelingTransaction::SetParameter(Parameter::new("copies", "2")),
    );
    let parameter = pair.depth;
    let set = |expression: &str| json!({"action":"set_override","instance":BASE,"parameter":parameter,"expression":expression});
    let depth = |pair: &Pair| {
        // The extrusion starts with a unit square, so the volume gives its depth in mm.
        let model = pair.cache.built(&pair.f.view(), pair.data).unwrap();
        let base = model.occurrences.iter().find(|o| o.id == BASE).unwrap();
        base.source.shape.volume()
    };
    pair.edit(set("copies + 1"));
    assert!((depth(&pair) - 3.).abs() < 1e-6);
    pair.edit(json!({"action":"reset_override","instance":BASE,"parameter":parameter}));

    pair.extrude_input(
        Number::Depth,
        "depth",
        Units {
            length: LengthUnit::Inch,
            ..Units::default()
        },
    );
    // The fitter can store the literal as 4 mm. The bare formula would give 76.2 mm.
    pair.edit(set("4"));
    assert!((depth(&pair) - 4.).abs() < 1e-6);
    let before = pair.f.project().log_len();
    assert!(matches!(
        pair.try_edit(set("copies + 1")),
        Err(PlanError::Design(message)) if message.contains("unit explicitly")
    ));
    assert_eq!(pair.f.project().log_len(), before);
    assert!((depth(&pair) - 4.).abs() < 1e-6);

    pair.edit(set("(copies + 1) mm"));
    assert!((depth(&pair) - 3.).abs() < 1e-6);
    let row = pair
        .inspect()
        .into_iter()
        .find(|r| r["override_of"] == json!(BASE))
        .unwrap();
    assert_eq!(row["expression"], "(copies + 1) mm");
    pair.edit(set("(copies + 1) in"));
    assert!((depth(&pair) - 76.2).abs() < 1e-6);
}

// The Part starts with no reader of span. The returned transaction connects
// it to the extrusion through the depth parameter.
fn unused_span() -> (Pair, Uuid, ModelingTransaction) {
    use modeling_module::expression::LengthUnit;

    let mut pair = Pair::new();
    let span = Parameter::new("span", "2 mm");
    let id = span.id;
    for p in [Parameter::new("copies", "2"), span] {
        pair.f
            .modeling(pair.part, ModelingTransaction::SetParameter(p));
    }
    pair.extrude_input(
        Number::Depth,
        "depth",
        Units {
            length: LengthUnit::Inch,
            ..Units::default()
        },
    );
    let read = ModelingTransaction::SetParameter(Parameter {
        id: pair.depth,
        ..Parameter::new("depth", "span")
    });
    (pair, id, read)
}

#[test]
fn restoring_a_reader_cannot_change_another_override_from_millimeters_to_inches() {
    let (mut pair, span, read) = unused_span();
    pair.f.modeling(pair.part, read);
    let depth = pair.depth;
    let set = |parameter: Uuid, expression: &str| json!({"action":"set_override","instance":BASE,"parameter":parameter,"expression":expression});
    let reset = json!({"action":"reset_override","instance":BASE,"parameter":depth});
    pair.edit(set(depth, "4 mm"));
    for bare in ["copies + 1", "3"] {
        pair.edit(set(span, bare));
        let before = pair.f.project().log_len();
        for edit in [reset.clone(), set(depth, "span")] {
            assert!(
                matches!(pair.try_edit(edit), Err(PlanError::Design(message))
                if message.contains("unit explicitly")),
                "{bare}"
            );
        }
        assert_eq!(pair.f.project().log_len(), before);
    }
    pair.edit(set(span, "(copies + 1) mm"));
    pair.edit(reset);
    let model = pair.cache.built(&pair.f.view(), pair.data).unwrap();
    let base = model.occurrences.iter().find(|o| o.id == BASE).unwrap();
    assert!((base.source.shape.volume() - 3.).abs() < 1e-6);
}

#[test]
fn a_source_edit_cannot_activate_an_inch_reader_for_a_bare_placement_formula() {
    use design_tools::dependencies::{dependents, report, DependencyError};

    let (mut pair, parameter, read) = unused_span();
    let set = |expression: &str| json!({"action":"set_override","instance":BASE,"parameter":parameter,"expression":expression});
    pair.edit(set("copies + 1"));
    let before = pair.f.view();
    pair.f.modeling(pair.part, read);
    let active = pair.f.view();
    let built = pair.cache.built(&active, pair.data).unwrap();
    let base = built.occurrences.iter().find(|o| o.id == BASE).unwrap();
    assert!((base.source.shape.volume() - 76.2).abs() < 1e-6);
    let trial = report(&pair.cache, &before, &active).unwrap();
    assert_eq!(
        trial.introduced,
        [json!({"document":pair.doc,"kind":"override"})]
    );
    assert!(matches!(dependents(&pair.cache, &before, &active),
        Err(DependencyError::Plan(PlanError::Design(message))) if message.contains("override")));
    pair.edit(set("(copies + 1) mm"));
    assert!(dependents(&pair.cache, &active, &pair.f.view()).is_ok());
}

#[test]
fn an_override_formula_cannot_silently_turn_degrees_into_radians() {
    use modeling_module::expression::AngleUnit;

    let mut pair = Pair::new();
    let slope = Parameter::new("slope", "1 deg");
    let parameter = slope.id;
    for p in [slope, Parameter::new("copies", "2")] {
        pair.f
            .modeling(pair.part, ModelingTransaction::SetParameter(p));
    }
    pair.extrude_input(
        Number::Taper,
        "slope",
        Units {
            angle: AngleUnit::Radian,
            ..Units::default()
        },
    );
    // Both 0.2 degrees and 0.2 radians make a valid taper.
    let set = |expression: &str| json!({"action":"set_override","instance":BASE,"parameter":parameter,"expression":expression});
    assert!(matches!(
        pair.try_edit(set("copies / 10")),
        Err(PlanError::Design(message)) if message.contains("unit explicitly")
    ));
    pair.edit(set("(copies / 10) deg"));
    pair.edit(set("(copies / 10) rad"));
}

#[test]
fn a_refused_formula_says_which_numbers_and_parameters_there_are() {
    use assembly_module::assembly::AssemblyTransaction;

    let mut pair = Pair::new();
    let gap = AssemblyTransaction::SetParameter(Parameter::new("gap", "3 mm"));
    pair.f.change(pair.data, gap);
    let set = |field: &str| json!({"action":"set_expression","item":ARM,"field":field,"expression":"gap"});
    let why = pair.try_edit(set("spacing_mm")).err().unwrap().to_string();
    assert!(why.contains("x_mm") && !why.contains("spacing_mm"), "{why}");

    // A Part with a document of its own reads nothing of the Assembly.
    let over = |to: &str| json!({"action":"set_override","instance":BASE,"parameter":pair.depth,"expression":to});
    let other = pair.try_edit(over("gab")).err().unwrap().to_string();
    let named = pair.try_edit(over("gap * 2")).err().unwrap().to_string();
    assert!(
        named.contains("Assembly") && !other.contains("Assembly"),
        "{named} {other}"
    );
}

#[test]
fn inspection_preserves_the_units_of_a_saved_placement_override() {
    use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
    use modeling_module::expression::{AngleUnit, LengthUnit};

    let mut pair = Pair::new();
    let units = Units {
        length: LengthUnit::Inch,
        angle: AngleUnit::Radian,
    };
    let expression = Expression::new("10 mm + 1", units);
    pair.f.change(
        pair.data,
        AssemblyTransaction::EditInstance {
            id: BASE,
            change: InstanceChange::SetOverrides(BTreeMap::from([(pair.depth, expression)])),
        },
    );
    let rows = pair.inspect();
    let entry = rows
        .iter()
        .find(|row| row["override_of"] == json!(BASE))
        .unwrap();
    assert_eq!(entry["parameter"], json!(pair.depth));
    assert_eq!(entry["expression"], "10 mm + 1");
    assert_eq!(entry["length_unit"], "in");
    assert_eq!(entry["angle_unit"], "rad");

    // The unit square extrudes by 10 mm plus one inch.
    let model = pair.cache.built(&pair.f.view(), pair.data).unwrap();
    let base = model.occurrences.iter().find(|o| o.id == BASE).unwrap();
    assert!((base.source.shape.volume() - 35.4).abs() < 1e-6);
}

#[test]
fn renames_use_batch_aliases_and_do_not_change_motion() {
    let pair = Pair::new();
    let op = |edit: Value, output: Option<&str>| Operation::AssemblyEdit {
        document: pair.doc.uuid(),
        edit: serde_json::from_value(edit).unwrap(),
        output: output.map(str::to_owned),
    };
    let actions = [
        op(joint(&[]), Some("shaft")),
        op(
            json!({"action":"rename_instance","instance":ARM,"name":" Arm "}),
            None,
        ),
        op(
            json!({"action":"rename_joint","joint":{"ref":"shaft"},"name":"Screw"}),
            None,
        ),
        op(
            json!({"action":"create_link","sides":[{"joint":{"ref":"shaft"},"field":"angle_deg","per":360},{"joint":{"ref":"shaft"},"field":"offset_mm","per":2}],"reversed":false}),
            Some("ratio"),
        ),
        op(
            json!({"action":"rename_link","link":{"ref":"ratio"},"name":"Pitch"}),
            None,
        ),
    ];
    let (_, groups) = design::batch::plan_checked(
        pair.f.project(),
        pair.f.registry(),
        &pair.cache,
        &actions,
        false,
        &std::collections::BTreeMap::new(),
        |_, _, _, _| Ok(()),
    )
    .unwrap();
    let mut project = pair.f.project().fork_replica(pair.f.project().user());
    let mut changes = ChangeBuilder::from(&*pair.f.view());
    for change in groups.into_iter().flatten() {
        changes.push(change);
    }
    project.apply_changes(changes, pair.f.registry()).unwrap();
    let rows = design::assembly_edit::inspect(
        &project,
        pair.f.registry(),
        &pair.cache,
        pair.doc.uuid(),
        0,
    )
    .unwrap();
    let rows = rows["items"].as_array().unwrap();
    assert_eq!(rows[1]["name"], "Arm");
    assert_eq!(rows[2]["name"], "Screw");
    assert_eq!(rows[3]["name"], "Pitch");
    assert_eq!(rows[3]["sides"][1]["per"], 2.);
    assert!(pair
        .try_edit(json!({"action":"rename_instance","instance":ARM,"name":"  "}))
        .is_err());
    assert!(pair
        .try_edit(json!({"action":"rename_instance","instance":ARM,"name":"a\nb"}))
        .is_err());
    assert!(pair
        .try_edit(json!({"action":"rename_joint","joint":ARM,"name":"No joint"}))
        .is_err());
    assert!(pair
        .try_edit(json!({"action":"rename_instance","instance":ARM,"name":"Arm","transaction":{}}))
        .is_err());
}

#[test]
fn resetting_an_unused_parameter_must_not_close_a_cycle() {
    let mut pair = Pair::new();
    let a = Parameter::new("width", "10 mm");
    let b = Parameter::new("height", "width");
    for parameter in [&a, &b] {
        pair.f.modeling(
            pair.part,
            ModelingTransaction::SetParameter(parameter.clone()),
        );
    }
    let set = |p: &Parameter, text: &str| json!({"action":"set_override","instance":BASE,"parameter":p.id,"expression":text});
    let reset = |p: &Parameter| json!({"action":"reset_override","instance":BASE,"parameter":p.id});
    pair.edit(set(&b, "20 mm"));
    pair.edit(set(&a, "height"));
    assert!(pair.try_edit(reset(&b)).is_err());
    pair.edit(reset(&a));
    pair.edit(reset(&b));
}
