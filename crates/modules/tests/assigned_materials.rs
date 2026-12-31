//! A body's material in a project of the app's registry: it undoes as a change of its Part, two
//! peers setting one body end equal with one review item, deleting a material clears it in one
//! change that one Undo takes back, a dropped assignment competes with one a peer sets, and a
//! build of the modeling module's version before refuses a project holding any of these
//! (`docs/specs/materials.md` sections 1 to 3).

use materials::{built_in_named, library, library_id, plan_delete, plan_use};
use modeling_module::body::BodyId;
use modeling_module::fields::{body_material_target, plan_clear_material};
use modeling_module::persistent_data::{
    BodyEntry, ClearBody, ModelingTransaction, SetBodyMaterial,
};
use modeling_module::ModelingModule;
use module::Module;
use project::{BranchId, ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView, UserId};
use std::marker::PhantomData;
use uuid::Uuid;

fn pla() -> Uuid {
    built_in_named("PLA").expect("a built in").id
}

fn steel() -> Uuid {
    built_in_named("Steel").expect("a built in").id
}

fn body(n: u128) -> BodyId {
    BodyId {
        step: Uuid::from_u128(n),
        seed: None,
        index: 0,
    }
}

/// A project with one Part, whose library holds PLA and Steel.
fn project(reg: &ModuleRegistry) -> (Project, DataId) {
    let mut project = Project::new();
    let view = project.create_view(reg).expect("an empty project replays");
    let mut cb = ChangeBuilder::from(&view);
    let part = view
        .create_document::<ModelingModule>(&mut cb, "/Part".try_into().expect("a valid path"))
        .primary;
    project
        .apply_changes(cb, reg)
        .expect("the document applies");
    let lib = library_id(&project);
    for material in [pla(), steel()] {
        write(&mut project, reg, lib, |view, cb| {
            plan_use(view, lib, material, cb).expect("a built in");
        });
    }
    (project, part)
}

fn write(
    project: &mut Project,
    reg: &ModuleRegistry,
    scope: DataId,
    plan: impl FnOnce(&ProjectView, &mut ChangeBuilder),
) {
    let view = project.create_view(reg).expect("replays");
    let mut cb = ChangeBuilder::from(&view);
    plan(&view, &mut cb);
    project
        .apply_changes_in(cb, scope, reg)
        .expect("planned changes apply");
}

fn assign(project: &mut Project, reg: &ModuleRegistry, part: DataId, id: BodyId, material: Uuid) {
    write(project, reg, part, |view, cb| {
        view.open_data_by_id::<ModelingModule>(part)
            .expect("the part")
            .apply_persistent(
                ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
                    id,
                    material: Some(material),
                }),
                cb,
            );
    });
}

fn drop_entry(project: &mut Project, reg: &ModuleRegistry, part: DataId, id: BodyId) {
    let entry = BodyEntry::Material;
    write(project, reg, part, |view, cb| {
        view.open_data_by_id::<ModelingModule>(part)
            .expect("the part")
            .apply_persistent(ModelingTransaction::ClearBody(ClearBody { id, entry }), cb);
    });
}

fn stored(
    project: &Project,
    reg: &ModuleRegistry,
    part: DataId,
    id: &BodyId,
) -> Option<Option<Uuid>> {
    let view = project.create_view(reg).expect("replays");
    view.open_data_by_id::<ModelingModule>(part)
        .expect("the part")
        .persistent
        .stored_material(id)
}

#[test]
fn an_assignment_undoes_in_its_part_and_leaves_the_library() {
    let reg = modules::registry();
    let (mut project, part) = project(&reg);
    assign(&mut project, &reg, part, body(1), pla());
    assert_eq!(stored(&project, &reg, part, &body(1)), Some(Some(pla())));
    project.undo_in(part);
    assert_eq!(stored(&project, &reg, part, &body(1)), None);
    let view = project.create_view(&reg).expect("replays");
    let lib = library(&view, library_id(&project)).expect("created");
    assert!(lib.get(pla()).is_some_and(|m| !m.deleted));
}

#[test]
fn two_peers_setting_one_body_end_equal_with_the_higher_key_and_one_review_item() {
    let reg = modules::registry();
    let (base, part) = project(&reg);
    let mut a = base.fork_replica(UserId::new());
    let mut b = base.fork_replica(UserId::new());
    assign(&mut a, &reg, part, body(1), pla());
    assign(&mut b, &reg, part, body(1), steel());
    let mut merged = [a.fork_replica(a.user()), b.fork_replica(b.user())];
    merged[0].merge_remote(&b, &reg).expect("merges");
    merged[1].merge_remote(&a, &reg).expect("merges");
    let kept = stored(&merged[0], &reg, part, &body(1));
    assert_eq!(kept, stored(&merged[1], &reg, part, &body(1)));
    for peer in &merged {
        let items = peer.review_items(&reg, BranchId::main()).expect("reviews");
        assert_eq!(items.len(), 1, "two materials of one body compete");
        let item = &items[0];
        assert_eq!(item.data, part);
        assert_eq!(item.target, body_material_target(&body(1)));
        let (_, newest) = item.alternatives.last().expect("two alternatives");
        assert_eq!(item.current.as_ref(), Some(newest), "the higher key wins");
        assert_eq!(
            kept.flatten().map(|m| m.to_string()),
            newest.as_str().map(str::to_string)
        );
    }
}

#[test]
fn a_dropped_assignment_undoes_and_competes_with_one_a_peer_sets() {
    let reg = modules::registry();
    let (mut base, part) = project(&reg);
    assign(&mut base, &reg, part, body(1), pla());
    drop_entry(&mut base, &reg, part, body(1));
    assert_eq!(stored(&base, &reg, part, &body(1)), None);
    base.undo_in(part);
    assert_eq!(stored(&base, &reg, part, &body(1)), Some(Some(pla())));

    let mut a = base.fork_replica(UserId::new());
    let mut b = base.fork_replica(UserId::new());
    drop_entry(&mut a, &reg, part, body(1));
    assign(&mut b, &reg, part, body(1), steel());
    let mut merged = [a.fork_replica(a.user()), b.fork_replica(b.user())];
    merged[0].merge_remote(&b, &reg).expect("merges");
    merged[1].merge_remote(&a, &reg).expect("merges");
    // One peer keeps the dropped entry, the other one the material.
    for (peer, kept) in merged.iter_mut().zip([None, Some(steel())]) {
        let items = peer.review_items(&reg, BranchId::main()).expect("reviews");
        let [item] = items.as_slice() else {
            panic!("one item for the body: {items:?}");
        };
        assert_eq!(item.target, body_material_target(&body(1)));
        let as_material = |value: &serde_json::Value| value.as_str()?.parse::<Uuid>().ok();
        let mut sides = item.alternatives.iter();
        let (_, value) = sides
            .find(|(_, value)| as_material(value) == kept)
            .expect("both sides are there to choose");
        peer.choose(&reg, item, value)
            .expect("the item is as shown");
        assert_eq!(stored(peer, &reg, part, &body(1)), kept.map(Some));
    }
}

#[test]
fn two_peers_setting_different_bodies_keep_both_without_review() {
    let reg = modules::registry();
    let (base, part) = project(&reg);
    let mut a = base.fork_replica(UserId::new());
    let b = {
        let mut b = base.fork_replica(UserId::new());
        assign(&mut b, &reg, part, body(2), steel());
        b
    };
    assign(&mut a, &reg, part, body(1), pla());
    a.merge_remote(&b, &reg).expect("merges");
    assert_eq!(stored(&a, &reg, part, &body(1)), Some(Some(pla())));
    assert_eq!(stored(&a, &reg, part, &body(2)), Some(Some(steel())));
    assert!(a
        .review_items(&reg, BranchId::main())
        .expect("reviews")
        .is_empty());
}

#[test]
fn deleting_a_used_material_clears_its_bodies_in_one_change_one_undo_takes_back() {
    let reg = modules::registry();
    let (mut project, part) = project(&reg);
    let view = project.create_view(&reg).expect("replays");
    let mut cb = ChangeBuilder::from(&view);
    let other = view
        .create_document::<ModelingModule>(&mut cb, "/Other".try_into().expect("a valid path"))
        .primary;
    project
        .apply_changes(cb, &reg)
        .expect("the document applies");
    assign(&mut project, &reg, part, body(1), pla());
    assign(&mut project, &reg, other, body(5), pla());
    assign(&mut project, &reg, other, body(6), steel());

    let lib = library_id(&project);
    let mut cleared = Vec::new();
    write(&mut project, &reg, part, |view, cb| {
        plan_delete(view, lib, pla(), cb).expect("held");
        cleared = plan_clear_material(view, pla(), cb);
    });
    let mut both = vec![part, other];
    both.sort();
    assert_eq!(cleared, both, "the Delete names every Part using it");
    assert_eq!(stored(&project, &reg, part, &body(1)), Some(None));
    assert_eq!(stored(&project, &reg, other, &body(5)), Some(None));
    assert_eq!(stored(&project, &reg, other, &body(6)), Some(Some(steel())));

    project.undo_in(part);
    assert_eq!(stored(&project, &reg, part, &body(1)), Some(Some(pla())));
    assert_eq!(stored(&project, &reg, other, &body(5)), Some(Some(pla())));
    let view = project.create_view(&reg).expect("replays");
    let lib = library(&view, lib).expect("created");
    assert!(lib.get(pla()).is_some_and(|m| !m.deleted));
}

/// `M` as the build before its last version registered it.
#[derive(Clone, Default, Debug)]
struct Before<M>(PhantomData<M>);

impl<M: Module> Module for Before<M> {
    type PersistentData = M::PersistentData;
    type PersistentUserData = M::PersistentUserData;
    type SessionData = M::SessionData;
    type SharedData = M::SharedData;

    fn name() -> String {
        M::name()
    }

    fn uuid() -> Uuid {
        M::uuid()
    }

    fn version() -> u32 {
        M::version() - 1
    }
}

#[test]
fn a_build_before_refuses_a_project_holding_an_assignment_or_a_dropped_one() {
    let reg = modules::registry();
    let (mut project, part) = project(&reg);
    assign(&mut project, &reg, part, body(1), pla());
    refused_by_the_build_before(&project, &reg);
    drop_entry(&mut project, &reg, part, body(1));
    refused_by_the_build_before(&project, &reg);
}

fn refused_by_the_build_before(project: &Project, reg: &ModuleRegistry) {
    let bytes = project.to_bytes(reg).expect("the project saves");

    let mut older = ModuleRegistry::new();
    older.register::<Before<ModelingModule>>();
    older.register_references::<assembly_module::AssemblyModule>();
    let error = Project::from_bytes(&bytes, &older).expect_err("an older build refuses it");
    assert_eq!(error.to_string(), project::format::NEWER_CADARA);
    materials::register(&mut older);
    assert!(Project::from_bytes(&bytes, &older).is_err());
    assert!(Project::from_bytes(&bytes, reg).is_ok());
}

fn baseline(name: &str) -> Vec<u8> {
    use std::io::Read;
    let path = format!(
        "{}/../cadara/tests/data/baselines/{name}.cadara",
        env!("CARGO_MANIFEST_DIR")
    );
    let file = std::fs::File::open(path).expect("the baseline exists");
    let mut zip = zip::ZipArchive::new(file).expect("a zip archive");
    let mut log = Vec::new();
    zip.by_name("project.log")
        .expect("the archive holds a project")
        .read_to_end(&mut log)
        .expect("the project unpacks");
    log
}

#[test]
fn a_project_saved_before_opens_with_no_material_on_any_body() {
    let reg = modules::registry();
    let project = Project::from_bytes(&baseline("example-desk-lamp"), &reg).expect("it opens");
    let view = project.create_view(&reg).expect("it replays");
    let parts: Vec<_> = view.open_data_by_type::<ModelingModule>().collect();
    assert!(!parts.is_empty());
    for part in parts {
        let json = serde_json::to_value(part.persistent).expect("serializes");
        assert!(json.get("body_materials").is_none());
    }
}

#[test]
fn a_saved_project_resolves_own_inherited_and_cleared_materials_as_saved() {
    use modeling_module::persistent_data::BodyMaterial;
    let reg = modules::registry();
    let project = Project::from_bytes(&baseline("body-materials"), &reg).expect("it opens");
    let view = project.create_view(&reg).expect("it replays");
    let part = view
        .open_data_by_type::<ModelingModule>()
        .next()
        .expect("the baseline holds a Part");
    let library = library(&view, library_id(&project)).expect("the library was created");
    let resin = library
        .materials()
        .iter()
        .find(|m| m.name == "Shop resin")
        .map(|m| m.id)
        .expect("the project added Shop resin");
    let built = part.persistent.build();
    let resolved: Vec<_> = built
        .bodies
        .iter()
        .map(|b| {
            (
                b.default_name(),
                part.persistent.body_material(&built, &b.id),
            )
        })
        .collect();
    let part_1 = built.bodies[0].id.clone();
    assert_eq!(
        resolved,
        [
            ("Part 1".to_string(), BodyMaterial::Own(Some(pla()))),
            ("Part 2".to_string(), BodyMaterial::Own(None)),
            ("Part 3".to_string(), BodyMaterial::Own(Some(resin))),
            (
                "Part 4".to_string(),
                BodyMaterial::Inherited {
                    from: part_1,
                    material: Some(pla()),
                },
            ),
        ]
    );
    assert!(library.get(steel()).is_some_and(|m| m.deleted));
}
