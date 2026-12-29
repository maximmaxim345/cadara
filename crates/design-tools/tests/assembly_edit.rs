#![cfg(not(target_arch = "wasm32"))]

use design_tools::assembly_edit;
use design_tools::commands as wire;
use wire::assembly_edit as assembly_wire;

use assembly_edit::{plan, Plan};
use assembly_module::{assembly::Assembly, AssemblyModule};
use assembly_wire::Edit;
use design_tools::PlanError as Error;
use model_cache::ModelCache;
use project::{Change, ChangeBuilder, DocumentId, ModuleRegistry, Project};
use serde_json::{json, Value};
use uuid::{uuid, Uuid};

const ARM: Uuid = uuid!("d4da4a11-9887-4ab6-9481-e554ffbcc3cd");
const STOP: Uuid = uuid!("0b4c5ada-45b8-4bd6-bde4-10bc8bc6084f");

struct Hinge {
    project: Project,
    registry: ModuleRegistry,
    cache: ModelCache,
    document: Uuid,
}

impl Hinge {
    // Desktop-created fixture with a grounded base below the arm, a 0 to
    // 90 degree hinge and a grounded stop at y=22 mm.
    fn open() -> Self {
        let registry = modules::registry();
        let project = Project::from_bytes(
            include_bytes!("../../cadara/tests/data/assembly-edit/hinge.bin"),
            &registry,
        )
        .unwrap();
        let document = project
            .create_view(&registry)
            .unwrap()
            .documents()
            .find(|d| d.name() == "ZHinge")
            .unwrap()
            .id
            .uuid();
        Self {
            project,
            registry,
            cache: ModelCache::new(modules::kinds()),
            document,
        }
    }

    fn assembly(&self) -> Assembly {
        let view = self.project.create_view(&self.registry).unwrap();
        let data = view
            .open_document(DocumentId::from_uuid(self.document))
            .unwrap()
            .primary();
        view.open_data_by_id::<AssemblyModule>(data)
            .unwrap()
            .persistent
            .clone()
    }

    fn try_edit(&self, input: Value) -> Result<Plan, Error> {
        let edit: Edit = serde_json::from_value(input).map_err(|_| Error::Invalid)?;
        plan(
            &self.project,
            &self.registry,
            &self.cache,
            self.document,
            &edit,
            Uuid::new_v4(),
        )
    }

    fn edit(&mut self, input: Value) -> Value {
        let before = self.project.log_len();
        let plan = self.try_edit(input).unwrap();
        assert_eq!(before, self.project.log_len());
        let view = self.project.create_view(&self.registry).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        for tx in plan.writes {
            cb.push(Change::new_transaction::<AssemblyModule>(plan.data, tx));
        }
        self.project.apply_changes(cb, &self.registry).unwrap();
        plan.result
    }

    fn reopen(&mut self) {
        let bytes = self.project.to_bytes(&self.registry).unwrap();
        self.project = Project::from_bytes(&bytes, &self.registry).unwrap();
        self.cache = ModelCache::new(modules::kinds());
    }
}

fn drive(joint: Uuid, value: f64) -> Value {
    json!({"action":"drive_joint","joint":joint,"field":"angle_deg","value":value,"check_pair":[ARM,STOP]})
}

fn near(value: &Value, expected: f64) {
    assert!(
        (value.as_f64().unwrap() - expected).abs() < 1e-6,
        "{value} != {expected}"
    );
}

#[test]
fn existing_hinge_reaches_limits_and_rebuilds_after_reopen() {
    let mut h = Hinge::open();
    let joint = h.assembly().joints()[0].id;
    let zero = h.edit(drive(joint, 0.));
    near(&zero["comparison"]["gap_mm"], 401_f64.sqrt());
    let mid = h.edit(drive(joint, 45.));
    near(&mid["comparison"]["gap_mm"], 13.14213562373095);
    let at = h.edit(drive(joint, 120.));
    near(&at["motion"]["requested"], 120.);
    near(&at["motion"]["reached"], 90.);
    near(&at["comparison"]["volume_mm3"], 4.);
    assert_eq!(at["joints"][0]["moving_instance"], json!(ARM));
    assert!(at["changed_ids"].as_array().unwrap().contains(&json!(ARM)));
    h.edit(
        json!({"action":"set_limit","joint":joint,"field":"angle_deg","bound":"max","value":60.}),
    );
    h.reopen();
    let stored = h.assembly();
    let hinge = stored.joint(joint).unwrap();
    assert_eq!(hinge.limits.angle.max, Some(60.));
    near(&json!(hinge.angle_deg), 60.);
    h.edit(json!({"action":"ground","instance":STOP,"grounded":false}));
    h.edit(json!({"action":"move","instance":STOP,"translation_mm":[0.,23.,0.]}));
    h.edit(json!({"action":"ground","instance":STOP,"grounded":true}));
    h.edit(json!({"action":"clear_limit","joint":joint,"field":"angle_deg","bound":"max"}));
    h.reopen();
    let contact = h.edit(drive(joint, 90.));
    assert_eq!(contact["comparison"]["status"], "contact");
}

#[test]
fn failures_preserve_the_existing_assembly() {
    let h = Hinge::open();
    let before = h.assembly();
    let joint = before.joints()[0].id;
    for edit in [
        json!({"action":"move","instance":STOP,"translation_mm":[0.,23.,0.]}),
        json!({"action":"move","instance":ARM,"rotation_deg":[0.,0.,23.]}),
        json!({"action":"set_limit","joint":joint,"field":"angle_deg","bound":"max","value":-1.}),
        json!({"action":"set_limit","joint":joint,"field":"offset_mm","bound":"max","value":1.}),
        json!({"action":"insert","source_document":h.document,"translation_mm":[0.,0.,0.],"rotation_deg":[0.,0.,0.]}),
        json!({"action":"drive_joint","joint":joint,"field":"angle_deg","value":2.,"transaction":{}}),
        drive(STOP, 10.),
    ] {
        assert!(h.try_edit(edit.clone()).is_err(), "{edit}");
        assert_eq!(h.assembly(), before);
    }
}

#[test]
fn read_pose_ids_and_sample_discrete_positions_without_writing() {
    let h = Hinge::open();
    let before = h.project.to_bytes(&h.registry).unwrap();
    let page = assembly_edit::inspect(&h.project, &h.registry, &h.cache, h.document, 0).unwrap();
    let rows = page["items"].as_array().unwrap();
    let joint = rows.iter().find(|r| r.get("joint").is_some()).unwrap();
    assert_eq!(joint["limits"]["angle_deg"]["max"], 90.);
    let arm = rows.iter().find(|r| r["instance"] == json!(ARM)).unwrap();
    let stop = rows.iter().find(|r| r["instance"] == json!(STOP)).unwrap();
    assert_eq!(stop["solved"]["translation_mm"], json!([0., 22., 0.]));
    assert_eq!(joint["moving_instance"], arm["instance"]);
    let mut query: assembly_wire::Sample = serde_json::from_value(json!({
        "joint":joint["joint"],"field":"angle_deg","values":[0.,45.,90.,120.,0.],
        "check_pair":[arm["instance"],stop["instance"]]
    }))
    .unwrap();
    let run = |query: &assembly_wire::Sample| {
        assembly_edit::sample(&h.project, &h.registry, &h.cache, h.document, query)
    };
    let response = run(&query).unwrap();
    assert_eq!(response["continuous"], false);
    let samples = response["samples"].as_array().unwrap();
    near(&samples[0]["comparison"]["gap_mm"], 401_f64.sqrt());
    near(&samples[1]["motion"]["reached"], 45.);
    near(&samples[2]["comparison"]["volume_mm3"], 4.);
    near(&samples[3]["motion"]["reached"], 90.);
    assert_eq!(samples[0], samples[4]);
    query.values = vec![0.; assembly_wire::MAX_SAMPLES + 1];
    assert_eq!(run(&query), Err(Error::Invalid));
    assert_eq!(before, h.project.to_bytes(&h.registry).unwrap());
}

impl Hinge {
    fn new_assembly(&mut self) {
        let view = self.project.create_view(&self.registry).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        self.document = view
            .create_document::<AssemblyModule>(&mut cb, "/Mechanism".try_into().unwrap())
            .id
            .uuid();
        self.project.apply_changes(cb, &self.registry).unwrap();
    }

    fn insert(&mut self, source: &str) -> Uuid {
        let view = self.project.create_view(&self.registry).unwrap();
        let doc = view.documents().find(|d| d.name() == source).unwrap().id;
        let result = self.edit(json!({"action":"insert","source_document":doc,
             "translation_mm":[0.,0.,0.],"rotation_deg":[0.,0.,0.]}));
        serde_json::from_value(result["id"].clone()).unwrap()
    }
}

#[test]
fn build_a_hinge_in_a_blank_assembly_and_preserve_the_released_pose() {
    let mut h = Hinge::open();
    h.new_assembly();
    let base = h.insert("Base");
    let arm = h.insert("Arm");
    assert!(h.assembly().instance(base).unwrap().grounded);
    assert!(!h.assembly().instance(arm).unwrap().grounded);
    let new_joint = json!({"action":"create_joint","first":arm,"second":base,
        "kind":"revolute","axis":"z","flip":true});
    h.edit(json!({"action":"move","instance":arm,"translation_mm":[3.,0.,0.]}));
    h.edit(json!({"action":"ground","instance":arm,"grounded":true}));
    assert!(
        matches!(h.try_edit(new_joint.clone()),Err(Error::Design(reason)) if reason.contains("Unground"))
    );
    h.edit(json!({"action":"ground","instance":arm,"grounded":false}));
    let created = h.edit(new_joint);
    let joint = created["id"].clone();
    for (bound, value) in [("min", 0.), ("max", 90.)] {
        h.edit(json!({"action":"set_limit","joint":joint,"field":"angle_deg","bound":bound,"value":value}));
    }
    let stop = h.insert("Stop");
    h.edit(json!({"action":"move","instance":stop,"translation_mm":[0.,22.,0.]}));
    h.edit(json!({"action":"ground","instance":stop,"grounded":true}));
    let result = h.edit(
        json!({"action":"drive_joint","joint":joint,"field":"angle_deg","value":120.,
        "check_pair":[arm,stop]}),
    );
    near(&result["motion"]["reached"], 90.);
    near(&result["comparison"]["volume_mm3"], 4.);
    h.reopen();
    let removed = h.edit(json!({"action":"remove_joint","joint":joint}));
    assert!(removed["changed_ids"].as_array().unwrap().contains(&joint));
    h.reopen();
    let stored = h.assembly();
    let angle = stored.instance(arm).unwrap().placement.rotation_deg[2];
    assert!((angle - 90.).abs() < 1e-6);
    assert!(stored.joints().is_empty());
}

#[test]
fn a_linked_screw_keeps_multiple_turns_and_stops_at_the_slide_limit() {
    let mut h = Hinge::open();
    h.new_assembly();
    let base = h.insert("Base");
    let arm = h.insert("Arm");
    let screw = h.edit(json!({"action":"create_joint","first":arm,"second":base,
        "kind":"cylindrical","axis":"z","flip":true}))["id"]
        .clone();
    h.edit(
        json!({"action":"set_limit","joint":screw,"field":"offset_mm","bound":"max","value":3.}),
    );
    let link = h.edit(
        json!({"action":"create_link","sides":[{"joint":screw,"field":"angle_deg","per":360.},
        {"joint":screw,"field":"offset_mm","per":2.}],"reversed":false}),
    )["id"]
        .clone();
    h.reopen();
    let result =
        h.edit(json!({"action":"drive_joint","joint":screw,"field":"angle_deg","value":900.}));
    near(&result["motion"]["reached"], 540.);
    near(&result["joints"][0]["offset_mm"], 3.);
    h.reopen();
    near(&json!(h.assembly().joints()[0].angle_deg), 540.);
    h.edit(json!({"action":"reverse_link","link":link}));
    let result =
        h.edit(json!({"action":"drive_joint","joint":screw,"field":"angle_deg","value":900.}));
    near(&result["motion"]["reached"], 900.);
    near(&result["joints"][0]["offset_mm"], 1.);
    let removed = h
        .try_edit(json!({"action":"remove_link","link":link}))
        .unwrap();
    assert!(removed.changed_ids.contains(&removed.id));
    assert!(matches!(
        h.try_edit(json!({"action":"remove_link","link":arm})),
        Err(Error::Stale)
    ));
    let result = h.edit(json!({"action":"remove_instance","instance":arm}));
    assert!(result["changed_ids"].as_array().unwrap().contains(&link));
    assert!(h.assembly().motion_links().is_empty());
}

#[test]
fn existing_joint_changes_kind_axis_and_flip_and_rejects_unavailable_motion() {
    let mut h = Hinge::open();
    let joint = h.assembly().joints()[0].id;
    let set_kind = |kind: &str| json!({"action":"change_joint_kind","joint":joint,"kind":kind});
    h.edit(set_kind("rigid"));
    assert!(matches!(
        h.try_edit(drive(joint, 60.)),
        Err(Error::Design(_))
    ));
    h.edit(set_kind("slider"));
    let flipped = h.edit(json!({"action":"flip_joint","joint":joint}));
    assert_eq!(flipped["joints"][0]["flip"], false);
    let at = h.edit(json!({"action":"drive_joint","joint":joint,"field":"offset_mm","value":2.}));
    near(&at["motion"]["reached"], 2.);
    let at = h.edit(json!({"action":"set_axis","joint":joint,"axis":"x"}));
    assert_eq!(at["joints"][0]["axis"], "x");
    near(&at["joints"][0]["offset_mm"], 2.);
    h.edit(set_kind("planar"));
    let limit = |field: &str, bound: &str, value: f64| json!({"action":"set_limit","joint":joint,"field":field,"bound":bound,"value":value});
    for field in ["first_across_mm", "second_across_mm"] {
        h.edit(limit(field, "min", 3.));
        h.edit(limit(field, "max", 3.));
        let reached =
            h.edit(json!({"action":"drive_joint","joint":joint,"field":field,"value":15.}));
        near(&reached["motion"]["reached"], 3.);
    }
    h.edit(set_kind("ball"));
    assert!(matches!(
        h.try_edit(limit("tilt_deg", "min", 5.)),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        h.try_edit(limit("tilt_deg", "max", 181.)),
        Err(Error::Invalid)
    ));
    h.edit(limit("tilt_deg", "max", 30.));
    let tilted =
        h.edit(json!({"action":"drive_joint","joint":joint,"field":"tilt_deg","value":61.}));
    near(&tilted["motion"]["reached"], 30.);
    let aimed =
        h.edit(json!({"action":"drive_joint","joint":joint,"field":"direction_deg","value":45.}));
    near(&aimed["motion"]["reached"], 45.);
}

#[test]
fn aliases_are_resolved_by_the_batch_then_checked_against_the_current_document() {
    let h = Hinge::open();
    let joint = h.assembly().joints()[0].id;
    let mut command: Edit = serde_json::from_value(json!({
        "action":"drive_joint","joint":{"ref":"hinge"},"field":"angle_deg","value":25.,
        "check_pair":[{"ref":"arm"},{"ref":"stop"}]
    }))
    .unwrap();
    let prepare = |edit: &Edit| {
        plan(
            &h.project,
            &h.registry,
            &h.cache,
            h.document,
            edit,
            Uuid::nil(),
        )
    };
    assert!(matches!(prepare(&command), Err(Error::Invalid)));
    assert!(!command.clone().resolve(|_| None));
    assert!(command.resolve(|name| match name {
        "hinge" => Some(joint),
        "arm" => Some(ARM),
        "stop" => Some(STOP),
        _ => None,
    }));
    let first = prepare(&command).unwrap();
    let second = prepare(&command).unwrap();
    assert_eq!(first.writes, second.writes);
    assert_eq!(first.result, second.result);
    assert_eq!(first.id, joint);
    assert!(first.changed_ids.contains(&ARM));
    near(&first.result["motion"]["reached"], 25.);
    let mut stale = drive(joint, 25.);
    stale["check_pair"] = json!([ARM, joint]);
    assert!(matches!(h.try_edit(stale), Err(Error::Stale)));
    assert!(matches!(h.try_edit(drive(ARM, 25.)), Err(Error::Stale)));
    let wrong = Uuid::new_v4();
    assert!(matches!(
        plan(
            &h.project,
            &h.registry,
            &h.cache,
            wrong,
            &command,
            Uuid::nil()
        ),
        Err(Error::Stale)
    ));
}

#[test]
fn a_new_placement_uses_only_the_issued_id_and_rejects_reuse() {
    let h = Hinge::open();
    let view = h.project.create_view(&h.registry).unwrap();
    let source = view.documents().find(|d| d.name() == "Arm").unwrap().id;
    let command = serde_json::from_value(json!({"action":"insert","source_document":source,
          "translation_mm":[3.,4.,5.],"rotation_deg":[10.,20.,30.]}))
    .unwrap();
    let prepare = |id| plan(&h.project, &h.registry, &h.cache, h.document, &command, id);
    let id = Uuid::new_v4();
    let first = prepare(id).unwrap();
    assert_eq!(first.id, id);
    assert_eq!(first.writes, prepare(id).unwrap().writes);
    assert!(matches!(prepare(ARM), Err(Error::Invalid)));
    assert!(matches!(prepare(Uuid::nil()), Err(Error::Invalid)));
}

#[test]
fn solve_together_upgrades_a_legacy_hinge_once() {
    use assembly_module::{assembly::AssemblyTransaction, joint::JointChange};
    let mut h = Hinge::open();
    let joint = h.assembly().joints()[0].id;
    let view = h.project.create_view(&h.registry).unwrap();
    let data = view
        .open_document(DocumentId::from_uuid(h.document))
        .unwrap()
        .primary();
    let mut cb = ChangeBuilder::from(&view);
    cb.push(Change::new_transaction::<AssemblyModule>(
        data,
        AssemblyTransaction::EditJoint {
            id: joint,
            change: JointChange::SetTogether(false),
        },
    ));
    h.project.apply_changes(cb, &h.registry).unwrap();
    h.reopen();
    assert!(!h.assembly().solves_together());
    let upgrade = json!({"action":"solve_together","joint":joint});
    h.edit(upgrade.clone());
    h.reopen();
    assert!(h.assembly().solves_together());
    assert!(matches!(h.try_edit(upgrade), Err(Error::Design(_))));
}

#[path = "../../desktop-mcp/src/server/tools/assembly_edit.rs"]
mod assembly_schema;

#[test]
fn schema_targets_and_sample_bounds_match_the_domain_parser() {
    let schema = assembly_schema::schema();
    assert_eq!(schema["properties"]["op"]["const"], "assembly_edit");
    let actions = schema["properties"]["edit"]["oneOf"].as_array().unwrap();
    let action = |name: &str| {
        actions
            .iter()
            .find(|action| action["properties"]["action"]["const"] == name)
            .unwrap()
    };
    assert_eq!(
        action("drive_joint")["properties"]["check_pair"]["maxItems"],
        2
    );
    assert_eq!(action("create_link")["properties"]["sides"]["minItems"], 2);
    assert_eq!(
        assembly_schema::sample_schema()["properties"]["values"]["maxItems"],
        assembly_wire::MAX_SAMPLES
    );
    for command in [
        json!({"action":"set_axis","joint":{"ref":"a","id":ARM},"axis":"x"}),
        json!({"action":"drive_joint","joint":{"ref":""},"field":"angle_deg","value":2.}),
        json!({"action":"drive_joint","joint":ARM,"field":"angle_rad","value":2.}),
        json!({"action":"move","instance":ARM}),
        json!({"action":"create_joint","first":ARM,"second":ARM,"axis":"z","kind":"rigid","flip":true}),
        json!({"action":"create_link","sides":[{"joint":ARM,"field":"offset_mm","per":0.},{"joint":STOP,"field":"angle_deg","per":1.}],"reversed":false}),
        json!({"action":"create_link","sides":[{"joint":ARM,"field":"angle_deg","per":90.},{"joint":ARM,"field":"angle_deg","per":1.}],"reversed":true}),
    ] {
        assert!(
            !serde_json::from_value::<Edit>(command.clone()).is_ok_and(|edit| edit.valid()),
            "{command}"
        );
    }
}

#[test]
fn a_designers_draft_and_hidden_stop_stay_private() {
    use assembly_module::{
        joint::JointChange,
        session::SessionChange,
        tool::{self, ItemTool},
    };
    let mut h = Hinge::open();
    let joint = h.assembly().joints()[0].id;
    let view = h.project.create_view(&h.registry).unwrap();
    let data = view
        .open_document(DocumentId::from_uuid(h.document))
        .unwrap()
        .primary();
    let owner = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    let mut cb = ChangeBuilder::from(&owner);
    tool::record(
        ItemTool::of(&owner).open_joint(joint, None).unwrap(),
        &owner,
        &mut cb,
    );
    owner.apply_session(
        SessionChange::EditDraft(assembly_module::assembly::AssemblyTransaction::EditJoint {
            id: joint,
            change: JointChange::SetAngle(35.),
        }),
        &mut cb,
    );
    owner.apply_session(SessionChange::ToggleHidden(STOP), &mut cb);
    h.project.apply_changes(cb, &h.registry).unwrap();
    let session = || {
        h.project
            .create_view(&h.registry)
            .unwrap()
            .open_data_by_id::<AssemblyModule>(data)
            .unwrap()
            .session_data
            .clone()
    };
    let draft = session();
    assert!(draft.draft.is_some());
    assert!(draft.hidden.contains(&STOP));
    let pose = h.try_edit(drive(joint, 90.)).unwrap();
    near(&pose.result["comparison"]["volume_mm3"], 4.);
    assert_eq!(draft, session());
}
