#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;

use assembly_module::{
    assembly::{Assembly, AssemblyTransaction as Tx},
    build::BuiltAssembly,
    explosion::{Along, ExplodeStep, Explosion, ExplosionChange},
    AssemblyModule,
};
use design_commands::{
    assembly_edit::{
        first_explosion_step, Edit, Target, MAX_EXPLOSION_REFERENCES, MAX_EXPLOSION_STEPS,
        MAX_STEP_INSTANCES,
    },
    PlanError as Error, PAGE_SIZE,
};
use design_tools::assembly_edit::{self, validate_explosion, Plan};
use model_cache::{ModelCache, ViewParts};
use nalgebra::Vector3;
use project::{Change, ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
use serde_json::{json, Value};
use std::{collections::BTreeSet, sync::Arc};
use uuid::{uuid, Uuid};
use view_lines::{Direction, LineKind, ViewLine};

const ARM: Uuid = uuid!("d4da4a11-9887-4ab6-9481-e554ffbcc3cd");
const STOP: Uuid = uuid!("0b4c5ada-45b8-4bd6-bde4-10bc8bc6084f");
const VIEW: Uuid = Uuid::from_u128(10);
const SECOND: Uuid = Uuid::from_u128(11);

struct Hinge {
    project: Project,
    reg: ModuleRegistry,
    cache: ModelCache,
    doc: Uuid,
    data: DataId,
}

impl Hinge {
    fn open() -> Self {
        let reg = modules::registry();
        let project = Project::from_bytes(
            include_bytes!("../../cadara/tests/data/assembly-edit/hinge.bin"),
            &reg,
        )
        .unwrap();
        let view = project.create_view(&reg).unwrap();
        let owner = view.documents().find(|doc| doc.name() == "ZHinge").unwrap();
        Self {
            project,
            reg,
            cache: ModelCache::new(modules::kinds()),
            doc: owner.id.uuid(),
            data: owner.primary(),
        }
    }

    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&self.reg).unwrap())
    }

    fn assembly(&self) -> Assembly {
        self.view()
            .open_data_by_id::<AssemblyModule>(self.data)
            .unwrap()
            .persistent
            .clone()
    }

    fn built(&self) -> Arc<BuiltAssembly> {
        assembly_edit::build(&self.cache, &self.view(), self.data).unwrap()
    }

    fn lines(&self, explosion: Option<Uuid>) -> Arc<Vec<ViewLine>> {
        self.cache
            .drawing_projection(
                &self.view(),
                self.data,
                &ViewParts::OnSheet {
                    explosion,
                    left_out: BTreeSet::new(),
                    cut: None,
                },
                Direction::Front.frame(),
                false,
            )
            .unwrap()
    }

    fn inspect(&self, offset: usize) -> Value {
        assembly_edit::inspect(&self.project, &self.reg, &self.cache, self.doc, offset).unwrap()
    }

    fn plan(&self, edit: Value, seed: Uuid) -> Result<Plan, Error> {
        let edit: Edit = serde_json::from_value(edit).map_err(|_| Error::Invalid)?;
        assembly_edit::plan(&self.project, &self.reg, &self.cache, self.doc, &edit, seed)
    }

    fn record(&mut self, tx: Tx) {
        let mut cb = ChangeBuilder::from(self.view().as_ref());
        cb.push(Change::new_transaction::<AssemblyModule>(self.data, tx));
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn edit(&mut self, edit: Value, seed: Uuid) -> Value {
        let before = self.project.log_len();
        let planned = self.plan(edit, seed).unwrap();
        assert_eq!(self.project.log_len(), before);
        assert_eq!(planned.data, self.data);
        assert_eq!(planned.writes.len(), 1);
        assert_eq!(planned.result["id"], json!(planned.id));
        assert_eq!(planned.result["solved_placements"], json!([]));
        assert_eq!(planned.result["joints"], json!([]));
        let tx = planned.writes.into_iter().next().unwrap();
        assert!(matches!(tx, Tx::AddExplosion(_) | Tx::EditExplosion { .. }));
        self.record(tx);
        planned.result
    }

    fn reopen(&mut self) {
        let bytes = self.project.to_bytes(&self.reg).unwrap();
        self.project = Project::from_bytes(&bytes, &self.reg).unwrap();
        self.cache = ModelCache::new(modules::kinds());
    }
}

fn create() -> Value {
    json!({"action":"create_explosion","name":"  Hinge open  ","instances":[ARM,STOP],"translation_mm":[-3,4,0]})
}

fn add() -> Value {
    json!({"action":"add_step","explosion":VIEW,"instances":[ARM],"translation_mm":[70,0,20]})
}

fn replace(step: Uuid) -> Value {
    json!({"action":"edit_step","explosion":VIEW,"step":step,"instances":[STOP],"translation_mm":[0,0,-12]})
}

#[test]
fn exploded_drawing_moves_the_selected_parts_in_assembly_axes_and_keeps_the_solved_pose() {
    let mut h = Hinge::open();
    let joint = h.assembly().joints()[0].id;
    let drive = h
        .plan(
            json!({"action":"drive_joint","joint":joint,"field":"angle_deg","value":35.}),
            Uuid::nil(),
        )
        .unwrap();
    for tx in drive.writes {
        h.record(tx);
    }
    let original = h.assembly();
    let assembled = h.built().places();
    let together = h.lines(None);
    let first = first_explosion_step(VIEW);
    let preview = h.plan(create(), VIEW).unwrap();
    assert_eq!(preview.writes, h.plan(create(), VIEW).unwrap().writes);
    assert_eq!(preview.changed_ids, BTreeSet::from([VIEW, first]));
    assert_eq!(h.assembly(), original);
    let created = h.edit(create(), VIEW);
    assert_eq!(created["id"], json!(VIEW));
    assert_eq!(created["explosion"], json!(VIEW));
    assert_eq!(created["step"], json!(first));
    assert_eq!(created["trails"], true);
    let added = h.edit(add(), SECOND);
    assert_eq!(added["id"], json!(SECOND));
    assert_eq!(added["step"], json!(SECOND));
    assert_eq!(added["step_count"], 2);
    let stored = h.assembly();
    let view = stored.explosion(VIEW).unwrap();
    assert_eq!(view.name, "Hinge open");
    assert_eq!(view.steps[0].id, first);
    assert_eq!(view.steps[0].instances, BTreeSet::from([ARM, STOP]));
    assert_eq!(view.steps[1].id, SECOND);
    h.reopen();
    assert_eq!(h.assembly(), stored);
    assert_eq!(stored.instances(), original.instances());
    assert_eq!(stored.joints(), original.joints());
    let built = h.built();
    assert_eq!(built.places(), assembled);
    let (apart, trails) = built.apart(view);
    assert_eq!(trails.len(), 2);
    for part in apart {
        let delta = part.placement.translation.vector - assembled[&part.id].translation.vector;
        let expected = match part.id {
            ARM => [67., 4., 20.],
            STOP => [-3., 4., 0.],
            _ => [0.; 3],
        };
        assert!((delta - Vector3::from(expected)).norm() < 1e-8);
        assert_eq!(part.placement.rotation, assembled[&part.id].rotation);
    }
    assert_eq!(h.lines(None), together);
    let shown = h.lines(Some(VIEW));
    assert!(shown.iter().any(|line| line.kind == LineKind::Trail));
    let right = |lines: &[ViewLine]| {
        lines
            .iter()
            .filter(|l| l.kind != LineKind::Trail)
            .flat_map(|l| l.curve.points(0.01))
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max)
    };
    assert!(right(&shown) > right(&together) + 40.);
    assert!(h
        .view()
        .open_data_by_id::<AssemblyModule>(h.data)
        .unwrap()
        .session_data
        .exploded
        .is_none());
}

#[test]
fn editing_the_first_step_preserves_the_next_one_and_the_view_id_through_undo_and_reopen() {
    let mut h = Hinge::open();
    h.edit(create(), VIEW);
    h.edit(add(), SECOND);
    let before = h.assembly();
    let first = first_explosion_step(VIEW);
    let result = h.edit(replace(first), Uuid::nil());
    assert_eq!(result["id"], json!(first));
    assert_eq!(result["changed_ids"], json!(BTreeSet::from([VIEW, first])));
    let edited = h.assembly();
    let view = edited.explosion(VIEW).unwrap();
    assert_eq!(view.steps[0].id, first);
    assert_eq!(view.steps[0].instances, BTreeSet::from([STOP]));
    assert_eq!(view.steps[1], before.explosion(VIEW).unwrap().steps[1]);
    h.project.undo();
    assert_eq!(h.assembly(), before);
    h.project.redo();
    assert_eq!(h.assembly(), edited);
    let result = h.edit(
        json!({"action":"rename_explosion","explosion":VIEW,"name":" Raised stop "}),
        Uuid::nil(),
    );
    assert_eq!(result["changed_ids"], json!([VIEW]));
    let result = h.edit(
        json!({"action":"set_trails","explosion":VIEW,"trails":false}),
        Uuid::nil(),
    );
    assert_eq!(result["trails"], false);
    assert!(h
        .lines(Some(VIEW))
        .iter()
        .all(|l| l.kind != LineKind::Trail));
    let removed = h.edit(
        json!({"action":"remove_step","explosion":VIEW,"step":SECOND}),
        Uuid::nil(),
    );
    assert_eq!(removed["step"], json!(SECOND));
    assert_eq!(removed["step_count"], 1);
    assert_eq!(
        removed["changed_ids"],
        json!(BTreeSet::from([VIEW, SECOND]))
    );
    h.reopen();
    let rows = h.inspect(0);
    let rows = rows["items"].as_array().unwrap();
    let entries: Vec<_> = rows
        .iter()
        .filter(|r| r["explosion"] == json!(VIEW))
        .collect();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["name"], "Raised stop");
    assert_eq!(entries[0]["trails"], false);
    assert_eq!(entries[0]["step_count"], 1);
    assert_eq!(entries[1]["step"], json!(first));
    assert_eq!(entries[1]["instances"], json!([STOP]));
    assert_eq!(entries[1]["translation_mm"], json!([0., 0., -12.]));
    assert_eq!(entries[1]["instances_truncated"], false);
    assert_eq!(entries[1]["references_complete"], true);
    assert_ne!(h.lines(Some(VIEW)), h.lines(None));
}

#[test]
fn a_step_cannot_silently_drop_a_failed_source_or_explode_a_single_placement() {
    let mut h = Hinge::open();
    let mut missing = h.assembly().instance(STOP).unwrap().clone();
    missing.id = Uuid::new_v4();
    missing.source = DataId::from_uuid(Uuid::new_v4());
    let mut partial = create();
    partial["instances"] = json!([ARM, missing.id]);
    h.record(Tx::AddInstance(missing));
    let before = h.project.log_len();
    assert!(matches!(h.plan(partial, VIEW), Err(Error::Design(_))));
    assert_eq!(h.project.log_len(), before);

    for instance in h.assembly().instances() {
        if instance.id != ARM {
            h.record(Tx::RemoveInstance(instance.id));
        }
    }
    assert_eq!(h.built().places().len(), 1);
    let mut single = create();
    single["instances"] = json!([ARM]);
    assert!(matches!(h.plan(single, VIEW), Err(Error::Design(_))));
    assert!(h.assembly().explosions().is_empty());
}

#[test]
fn an_incomplete_nested_placement_cannot_be_moved_or_carried_over_from_a_saved_view() {
    let mut f = common::Fixture::new();
    let (_, solid) = f.part(0.);
    let (_, empty) = f.document::<modeling_module::ModelingModule>();
    let nested = f.assembly();
    f.place(nested, 21, solid, 0.);
    f.place(nested, 22, empty, 3.);
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 31, nested, 0.);
    f.place(assembly, 32, solid, 10.);
    f.change(assembly, common::pulled_apart(VIEW, 31, [3., 0., 0.]));
    let cache = ModelCache::new(modules::kinds());
    let plan = |input| {
        let edit: Edit = serde_json::from_value(input).unwrap();
        assembly_edit::plan(f.project(), f.registry(), &cache, doc.uuid(), &edit, SECOND)
    };
    let mut new = create();
    new["instances"] = json!([Uuid::from_u128(31)]);
    assert!(matches!(plan(new), Err(Error::Design(_))));
    let mut append = add();
    append["instances"] = json!([Uuid::from_u128(32)]);
    assert!(matches!(plan(append), Err(Error::Design(_))));
}

#[test]
fn stale_references_colliding_ids_and_no_ops_cannot_change_the_project() {
    let mut h = Hinge::open();
    h.edit(create(), VIEW);
    let other = Uuid::new_v4();
    h.edit(create(), other);
    let first = first_explosion_step(VIEW);
    let original = h.project.to_bytes(&h.reg).unwrap();
    for id in [Uuid::nil(), VIEW, ARM, first, h.assembly().joints()[0].id] {
        assert!(matches!(h.plan(add(), id), Err(Error::Invalid)));
        assert!(matches!(h.plan(create(), id), Err(Error::Invalid)));
    }
    for edit in [
        replace(first_explosion_step(other)),
        replace(Uuid::new_v4()),
        json!({"action":"remove_step","explosion":VIEW,"step":ARM}),
        json!({"action":"set_trails","explosion":ARM,"trails":false}),
        json!({"action":"add_step","explosion":VIEW,"instances":[ARM,first],"translation_mm":[1,2,3]}),
        json!({"action":"add_step","explosion":other,"instances":[h.assembly().joints()[0].id],"translation_mm":[1,2,3]}),
    ] {
        assert!(
            matches!(h.plan(edit.clone(), SECOND), Err(Error::Stale)),
            "{edit}"
        );
    }
    for edit in [
        json!({"action":"remove_step","explosion":VIEW,"step":first}),
        json!({"action":"set_trails","explosion":VIEW,"trails":true}),
        json!({"action":"rename_explosion","explosion":VIEW,"name":"Hinge open"}),
        json!({"action":"edit_step","explosion":VIEW,"step":first,"instances":[STOP,ARM],"translation_mm":[-3,4,0]}),
    ] {
        assert!(
            matches!(
                h.plan(edit.clone(), SECOND),
                Err(Error::Design(_) | Error::Unchanged(_))
            ),
            "{edit}"
        );
    }
    assert_eq!(h.project.to_bytes(&h.reg).unwrap(), original);
}

#[test]
fn aliases_resolve_every_target_and_cannot_repeat_a_placement() {
    let mut h = Hinge::open();
    h.edit(create(), VIEW);
    h.edit(add(), SECOND);
    let mut edit: Edit = serde_json::from_value(json!({
        "action":"edit_step","explosion":{"ref":"apart"},"step":{"ref":"side"},
        "instances":[{"ref":"arm"},{"ref":"stop"}],"translation_mm":[3,4,0]
    }))
    .unwrap();
    assert!(edit.valid());
    assert!(!edit.clone().resolve(|_| None));
    assert!(!edit.clone().resolve(|_| Some(ARM)));
    assert!(edit.resolve(|name| match name {
        "apart" => Some(VIEW),
        "side" => Some(SECOND),
        "arm" => Some(ARM),
        "stop" => Some(STOP),
        _ => None,
    }));
    let result =
        assembly_edit::plan(&h.project, &h.reg, &h.cache, h.doc, &edit, Uuid::nil()).unwrap();
    let [Tx::EditExplosion {
        id,
        change: ExplosionChange::SetSteps(steps),
    }] = result.writes.as_slice()
    else {
        panic!("one edit to the stored step list")
    };
    assert_eq!(*id, VIEW);
    assert_eq!(steps[1].id, SECOND);
    assert_eq!(steps[1].instances, BTreeSet::from([ARM, STOP]));
    assert_eq!(steps[1].along, Along::of_assembly([0.6, 0.8, 0.]));
    assert_eq!(steps[1].distance, 5.);
}

#[test]
fn typed_moves_are_bounded_by_vector_length_and_require_explicit_units_and_distinct_parts() {
    let valid = |value| serde_json::from_value::<Edit>(value).is_ok_and(|edit| edit.valid());
    for translation_mm in [
        [0., 0., 0.],
        [0., 0., -0.0009],
        [800_000., -800_000., 0.],
        [f64::NAN, 1., 2.],
        [1., f64::INFINITY, 2.],
        [1., 2., f64::NEG_INFINITY],
        [f64::MAX, 0., 1.],
    ] {
        let move_step = Edit::AddStep {
            explosion: Target::Id(VIEW),
            instances: vec![Target::Id(ARM)],
            translation_mm,
        };
        assert!(!move_step.valid(), "{translation_mm:?}");
    }
    for amount in [0.001, -1_000_000.] {
        let mut command = add();
        command["translation_mm"] = json!([0, amount, 0]);
        assert!(valid(command));
    }
    for (field, value) in [
        ("name", json!("  ")),
        ("name", json!("hidden\u{200b}")),
        ("name", json!("x".repeat(1025))),
        ("instances", json!([])),
        ("instances", json!([ARM, ARM])),
        ("instances", json!([Uuid::nil()])),
        ("instances", json!([{"ref":"a"},{"ref":"a"}])),
        ("instances", json!([{"ref":"a"},"wrong"])),
        ("instances", json!([[ARM, STOP]])),
        ("translation_mm", json!([1., 2.])),
        ("translation_mm", json!([1., 2., 3., 4.])),
        ("translation_mm", json!(["3 in", 2., 3.])),
        ("rotation_deg", json!([0, 0, 30])),
        ("evenly", json!(true)),
        ("id", json!(VIEW)),
        ("trails", json!(false)),
    ] {
        let mut command = create();
        command[field] = value;
        assert!(!valid(command.clone()), "{command}");
    }
    let mut command = create();
    command.as_object_mut().unwrap().remove("translation_mm");
    command["translation"] = json!([1, 0, 0]);
    assert!(!valid(command));
    let instances: Vec<_> = (0..=MAX_STEP_INSTANCES).map(|_| Uuid::new_v4()).collect();
    let mut command = add();
    command["instances"] = json!(instances);
    assert!(!valid(command.clone()));
    command["instances"] = json!(&instances[..MAX_STEP_INSTANCES]);
    assert!(valid(command));
    let schema = design_commands::schema::assembly();
    let variants = schema["properties"]["edit"]["oneOf"].as_array().unwrap();
    for action in ["create_explosion", "add_step", "edit_step"] {
        let op = variants
            .iter()
            .find(|v| v["properties"]["action"]["const"] == action)
            .unwrap();
        let parts = &op["properties"]["instances"];
        assert_eq!(parts["minItems"], 1);
        assert_eq!(parts["maxItems"], MAX_STEP_INSTANCES);
        assert_eq!(parts["uniqueItems"], true);
        let movement = &op["properties"]["translation_mm"];
        assert_eq!(movement["minItems"], 3);
        assert_eq!(movement["maxItems"], 3);
        assert_eq!(movement["not"]["const"], json!([0, 0, 0]));
        assert_eq!(movement["items"]["minimum"], -1_000_000);
        assert_eq!(movement["items"]["maximum"], 1_000_000);
        assert!(movement["description"]
            .as_str()
            .unwrap()
            .contains("0.001 to 1,000,000 mm"));
    }
}

fn stored_view(count: usize) -> Explosion {
    Explosion {
        id: VIEW,
        name: "Cover".to_owned(),
        trails: true,
        steps: (0..count)
            .map(|_| ExplodeStep {
                id: Uuid::new_v4(),
                instances: BTreeSet::from([ARM, STOP]),
                along: Along::of_assembly([0., 1., 0.]),
                distance: 4.,
                evenly: false,
            })
            .collect(),
    }
}

#[test]
fn inspect_pages_steps_in_order_without_copying_an_unbounded_desktop_list() {
    let mut h = Hinge::open();
    let view = stored_view(MAX_EXPLOSION_STEPS);
    let ids: Vec<_> = view.steps.iter().map(|s| json!(s.id)).collect();
    h.record(Tx::AddExplosion(view));
    let before = h.project.to_bytes(&h.reg).unwrap();
    assert!(matches!(h.plan(add(), SECOND), Err(e) if e.is_too_large()));
    let mut offset = 0;
    let mut seen = Vec::new();
    loop {
        let page = h.inspect(offset);
        let rows = page["items"].as_array().unwrap();
        assert!(rows.len() <= PAGE_SIZE);
        seen.extend(rows.iter().filter_map(|row| row.get("step").cloned()));
        let Some(next) = page["next_offset"].as_u64() else {
            break;
        };
        assert_eq!(next, (offset + PAGE_SIZE) as u64);
        offset += PAGE_SIZE;
    }
    assert_eq!(seen, ids);
    assert_eq!(before, h.project.to_bytes(&h.reg).unwrap());

    let mut oversized = stored_view(1);
    oversized.id = Uuid::new_v4();
    oversized.steps[0]
        .instances
        .extend((0..MAX_STEP_INSTANCES).map(|_| Uuid::new_v4()));
    let step = oversized.steps[0].id;
    assert!(validate_explosion(&oversized, &h.built().model)
        .unwrap_err()
        .is_too_large());
    h.record(Tx::AddExplosion(oversized));
    let last = h.inspect(offset);
    let row = last["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["step"] == json!(step))
        .unwrap();
    assert_eq!(
        row["instances"].as_array().unwrap().len(),
        MAX_STEP_INSTANCES
    );
    assert_eq!(row["instance_count"], MAX_STEP_INSTANCES + 2);
    assert_eq!(row["instances_truncated"], true);
    assert_eq!(row["references_complete"], false);
    assert!(row["translation_mm"].is_null());
}

#[test]
fn repeated_moves_count_toward_the_view_limit_and_replacing_a_step_frees_space() {
    let mut h = Hinge::open();
    let mut members = BTreeSet::from([ARM, STOP]);
    for id in 20..23 {
        let mut copy = h.assembly().instance(STOP).unwrap().clone();
        copy.id = Uuid::from_u128(id);
        members.insert(copy.id);
        h.record(Tx::AddInstance(copy));
    }
    let mut view = stored_view(MAX_EXPLOSION_REFERENCES / members.len());
    for step in &mut view.steps {
        step.instances.clone_from(&members);
    }
    let first = view.steps[0].id;
    assert_eq!(
        view.steps.len() * members.len(),
        MAX_EXPLOSION_REFERENCES - 1
    );
    h.record(Tx::AddExplosion(view));
    h.edit(add(), SECOND);
    let full = h.assembly();
    assert!(matches!(
        h.plan(add(), Uuid::new_v4()),
        Err(e) if e.is_too_large()
    ));
    assert_eq!(h.assembly(), full);
    h.edit(replace(first), Uuid::nil());
    h.edit(add(), Uuid::new_v4());
}

#[test]
fn ambiguous_partial_or_damaged_stored_steps_are_refused_before_rewriting_the_list() {
    let mut h = Hinge::open();
    let built = h.built();
    let check = |view: &Explosion| validate_explosion(view, &built.model);
    let mut view = stored_view(2);
    view.steps[1].id = view.steps[0].id;
    assert_eq!(check(&view), Err(Error::Invalid));
    let mut view = stored_view(1);
    view.steps[0].distance = f64::NAN;
    assert_eq!(check(&view), Err(Error::Invalid));
    view.steps[0].distance = 10.;
    view.steps[0].along.direction = [0.; 3];
    assert!(matches!(check(&view), Err(Error::Input(_))));
    view.steps[0].along.direction = [1., 0., 0.];
    view.steps[0].along.of = Some(Uuid::new_v4());
    assert_eq!(check(&view), Err(Error::Stale));
    let mut view = stored_view(MAX_EXPLOSION_REFERENCES / MAX_STEP_INSTANCES + 1);
    for step in &mut view.steps {
        step.instances = (0..MAX_STEP_INSTANCES).map(|_| Uuid::new_v4()).collect();
    }
    assert!(check(&view).unwrap_err().is_too_large());
    let mut view = stored_view(1);
    view.steps[0].instances.insert(Uuid::new_v4());
    assert_eq!(check(&view), Err(Error::Stale));
    h.record(Tx::AddExplosion(view));
    assert!(matches!(h.plan(add(), SECOND), Err(Error::Stale)));
    let page = h.inspect(0);
    let row = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row.get("step").is_some())
        .unwrap();
    assert_eq!(row["instances_truncated"], false);
    assert_eq!(row["references_complete"], false);
    assert!(row["translation_mm"].is_null());
}

#[test]
fn part_relative_and_evenly_spaced_steps_are_not_flattened_to_translations() {
    let mut h = Hinge::open();
    let mut view = stored_view(2);
    view.steps[0].along.of = Some(ARM);
    view.steps[1].evenly = true;
    h.record(Tx::AddExplosion(view.clone()));
    validate_explosion(&view, &h.built().model).unwrap();
    for step in &view.steps {
        assert!(matches!(
            h.plan(replace(step.id), Uuid::nil()),
            Err(Error::Design(_))
        ));
    }
    h.edit(add(), SECOND);
    let updated = h.assembly();
    assert_eq!(updated.explosion(VIEW).unwrap().steps[..2], view.steps);
    let page = h.inspect(0);
    let rows = page["items"].as_array().unwrap();
    let row = |index: usize| {
        rows.iter()
            .find(|r| r["step"] == json!(view.steps[index].id))
            .unwrap()
    };
    assert_eq!(row(0)["direction_of"], json!(ARM));
    assert_eq!(row(1)["evenly"], true);
    assert!(row(1)["translation_mm"].is_null());
}
