//! The checks of plan step 38 on real projects: a saved library opens alike elsewhere, peers that
//! add and edit materials offline keep each other's work, and a copy keeps its library
//! (`docs/specs/materials.md` sections 2 and 3, `docs/specs/saved-format.md` section 14.6).

use materials::{
    built_in_named, check_edit, library, library_id, plan_add, plan_delete, plan_edit, plan_use,
    InvalidValue, Library, Material, MaterialChange,
};
use project::{
    fixed, BranchId, ChangeBuilder, DataId, ModuleRegistry, Project, ProjectSource, ProjectView,
    UserId, VersionError,
};
use uuid::{uuid, Uuid};

const BLUE: Uuid = uuid!("b1be0000-0000-4000-8000-000000000001");
const RED: Uuid = uuid!("b1be0000-0000-4000-8000-000000000002");
/// A data of a Part, whose tab an edit is undone in.
const PART: Uuid = uuid!("da7a0000-0000-4000-8000-0000000000aa");

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    materials::register(&mut reg);
    reg
}

fn built_in(name: &str) -> Uuid {
    built_in_named(name).expect("a built in material").id
}

/// Applies what `plan` writes in one entry of `scope`, the library's own when `None`.
fn write(
    project: &mut Project,
    reg: &ModuleRegistry,
    scope: Option<DataId>,
    plan: impl FnOnce(&ProjectView, DataId, &mut ChangeBuilder),
) {
    let id = library_id(project);
    let view = project.create_view(reg).expect("the project replays");
    let mut cb = ChangeBuilder::from(&view);
    plan(&view, id, &mut cb);
    project
        .apply_changes_in(cb, scope.unwrap_or(id), reg)
        .expect("planned changes apply");
}

fn use_material(project: &mut Project, reg: &ModuleRegistry, material: Uuid) {
    write(project, reg, None, |view, id, cb| {
        plan_use(view, id, material, cb).expect("a known material");
    });
}

fn add_own(project: &mut Project, reg: &ModuleRegistry, id: Uuid, name: &str) {
    write(project, reg, None, |view, lib, cb| {
        plan_add(view, lib, Material::new(id, name), cb).expect("a free name");
    });
}

fn edit(project: &mut Project, reg: &ModuleRegistry, material: Uuid, change: MaterialChange) {
    write(
        project,
        reg,
        Some(DataId::from_uuid(PART)),
        |view, id, cb| {
            plan_edit(view, id, material, change, cb).expect("a held material");
        },
    );
}

fn library_of(project: &Project, reg: &ModuleRegistry) -> Option<Library> {
    let view = project.create_view(reg).expect("the project replays");
    library(&view, library_id(project)).cloned()
}

/// The data of the Materials module a project holds.
fn libraries(project: &Project, reg: &ModuleRegistry) -> usize {
    let view = project.create_view(reg).expect("the project replays");
    view.data_ids()
        .filter(|id| view.module_of(*id) == Some(fixed::MATERIALS_MODULE))
        .count()
}

/// A project holding two built in materials, one of its own, an edit and a delete.
fn stocked(reg: &ModuleRegistry) -> Project {
    let mut project = Project::new();
    use_material(&mut project, reg, built_in("PLA"));
    use_material(&mut project, reg, built_in("Steel"));
    add_own(&mut project, reg, BLUE, "Blue PLA");
    edit(
        &mut project,
        reg,
        built_in("PLA"),
        MaterialChange::SetDensity(Some(1250.0)),
    );
    write(
        &mut project,
        reg,
        Some(DataId::from_uuid(PART)),
        |view, id, cb| {
            plan_delete(view, id, built_in("Steel"), cb).expect("held");
        },
    );
    project
}

#[test]
fn opening_a_project_writes_no_library() {
    let reg = registry();
    let project = Project::new();
    let bytes = project.to_bytes(&reg).expect("saves");
    let opened = Project::from_bytes(&bytes, &reg).expect("opens");
    assert!(library_of(&opened, &reg).is_none());
    assert_eq!(opened.log().len(), 0, "opening and viewing write nothing");
    assert_eq!(libraries(&opened, &reg), 0);
}

#[test]
fn the_first_use_creates_the_library_at_its_fixed_id_and_later_uses_add_to_it() {
    let reg = registry();
    let mut project = Project::new();
    use_material(&mut project, &reg, built_in("PLA"));
    use_material(&mut project, &reg, built_in("PLA"));
    use_material(&mut project, &reg, built_in("Steel"));
    assert_eq!(
        library_id(&project),
        fixed::fixed_id(project.root(), None, fixed::MATERIAL_LIBRARY)
    );
    assert_eq!(libraries(&project, &reg), 1);
    let lib = library_of(&project, &reg).expect("created on first use");
    let names: Vec<_> = lib.materials().iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["PLA", "Steel"], "a second use adds nothing");
}

#[test]
fn a_saved_library_opens_the_same_in_another_project() {
    let reg = registry();
    let project = stocked(&reg);
    let bytes = project.to_bytes(&reg).expect("saves");
    let elsewhere = Project::from_bytes(&bytes, &reg).expect("opens");
    assert_eq!(library_id(&elsewhere), library_id(&project));
    let lib = library_of(&elsewhere, &reg).expect("the library travels in the log");
    assert_eq!(Some(&lib), library_of(&project, &reg).as_ref());
    assert_eq!(lib.materials().len(), 3);
    assert_eq!(
        lib.get(built_in("PLA")).and_then(|m| m.density),
        Some(1250.0)
    );
    assert!(lib.get(built_in("Steel")).is_some_and(|m| m.deleted));
    assert_eq!(lib.get(BLUE).map(|m| m.name.as_str()), Some("Blue PLA"));
    assert_eq!(
        elsewhere.to_bytes(&reg).expect("saves again"),
        bytes,
        "opening and saving changes no byte"
    );
}

#[test]
fn an_edit_undoes_in_the_tab_it_was_made_in_and_the_add_stays() {
    let reg = registry();
    let mut project = Project::new();
    use_material(&mut project, &reg, built_in("PLA"));
    edit(
        &mut project,
        &reg,
        built_in("PLA"),
        MaterialChange::SetDensity(Some(1300.0)),
    );
    project.undo_in(DataId::from_uuid(PART));
    let lib = library_of(&project, &reg).expect("held");
    assert_eq!(
        lib.get(built_in("PLA")).and_then(|m| m.density),
        Some(1240.0)
    );
    project.undo_in(DataId::from_uuid(PART));
    project.undo();
    assert!(
        library_of(&project, &reg).is_some_and(|l| l.get(built_in("PLA")).is_some()),
        "no Undo of a tab or the project removes a definition"
    );
}

/// Two replicas of one project, and two more that receive their entries in either order.
fn exchange(a: &Project, b: &Project, base: &Project, reg: &ModuleRegistry) -> [Project; 4] {
    let mut a_first = base.fork_replica(UserId::new());
    let mut b_first = base.fork_replica(UserId::new());
    for (into, first, second) in [(&mut a_first, a, b), (&mut b_first, b, a)] {
        for from in [first, second] {
            let delivery = into.receive(from.log(), reg);
            assert_eq!(delivery.refused, 0);
        }
        assert!(into.waiting().next().is_none());
    }
    let mut a = a.fork_replica(a.user());
    let mut b_copy = b.fork_replica(b.user());
    a.merge_remote(b, reg).expect("merges");
    b_copy.merge_remote(&a, reg).expect("merges");
    [a, b_copy, a_first, b_first]
}

fn assert_one_library(peers: &[Project], reg: &ModuleRegistry) -> Library {
    let first = library_of(&peers[0], reg).expect("the library exists");
    for peer in peers {
        assert_eq!(
            libraries(peer, reg),
            1,
            "one library, its id comes from the project"
        );
        assert_eq!(library_of(peer, reg).as_ref(), Some(&first));
    }
    first
}

#[test]
fn two_peers_adding_materials_offline_keep_both_in_both_delivery_orders() {
    let reg = registry();
    let base = Project::new();
    let mut a = base.fork_replica(UserId::new());
    let mut b = base.fork_replica(UserId::new());
    use_material(&mut a, &reg, built_in("Steel"));
    add_own(&mut a, &reg, RED, "Red PLA");
    add_own(&mut b, &reg, BLUE, "Blue PLA");
    let peers = exchange(&a, &b, &base, &reg);
    let lib = assert_one_library(&peers, &reg);
    for id in [built_in("Steel"), RED, BLUE] {
        assert!(lib.get(id).is_some(), "{id} kept");
    }
    for peer in &peers {
        assert!(peer
            .review_items(&reg, BranchId::main())
            .expect("reviews")
            .is_empty());
    }
}

#[test]
fn two_peers_adding_one_built_in_end_with_one_material() {
    let reg = registry();
    let base = Project::new();
    let mut a = base.fork_replica(UserId::new());
    let mut b = base.fork_replica(UserId::new());
    use_material(&mut a, &reg, built_in("PLA"));
    use_material(&mut b, &reg, built_in("PLA"));
    edit(
        &mut b,
        &reg,
        built_in("PLA"),
        MaterialChange::SetDensity(Some(1230.0)),
    );
    let peers = exchange(&a, &b, &base, &reg);
    let lib = assert_one_library(&peers, &reg);
    assert_eq!(lib.materials().len(), 1);
    assert_eq!(
        lib.get(built_in("PLA")).and_then(|m| m.density),
        Some(1230.0),
        "the edit of one side lands whatever the order of the adds"
    );
    for peer in &peers {
        assert!(peer
            .review_items(&reg, BranchId::main())
            .expect("reviews")
            .is_empty());
    }
}

/// A and B holding PLA, after the exchange of its first use.
fn sharing_pla(reg: &ModuleRegistry) -> (Project, Project, Project) {
    let mut base = Project::new();
    use_material(&mut base, reg, built_in("PLA"));
    let a = base.fork_replica(UserId::new());
    let b = base.fork_replica(UserId::new());
    (base, a, b)
}

#[test]
fn two_peers_editing_different_fields_of_one_material_keep_both() {
    let reg = registry();
    let (base, mut a, mut b) = sharing_pla(&reg);
    let pla = built_in("PLA");
    edit(&mut a, &reg, pla, MaterialChange::SetDensity(Some(1250.0)));
    edit(
        &mut b,
        &reg,
        pla,
        MaterialChange::SetBaseColor([0.1, 0.2, 0.7]),
    );
    let peers = exchange(&a, &b, &base, &reg);
    let lib = assert_one_library(&peers, &reg);
    let held = lib.get(pla).expect("held");
    assert_eq!(held.density, Some(1250.0));
    assert_eq!(held.look.base_color, [0.1, 0.2, 0.7]);
    for peer in &peers {
        assert!(peer
            .review_items(&reg, BranchId::main())
            .expect("reviews")
            .is_empty());
    }
}

#[test]
fn two_peers_setting_one_field_end_equal_with_the_higher_key_and_one_review_item() {
    let reg = registry();
    let (base, mut a, mut b) = sharing_pla(&reg);
    let pla = built_in("PLA");
    edit(&mut a, &reg, pla, MaterialChange::SetDensity(Some(1250.0)));
    edit(&mut b, &reg, pla, MaterialChange::SetDensity(Some(1230.0)));
    let peers = exchange(&a, &b, &base, &reg);
    let lib = assert_one_library(&peers, &reg);
    for peer in &peers {
        let items = peer.review_items(&reg, BranchId::main()).expect("reviews");
        assert_eq!(items.len(), 1, "two densities compete like any field");
        let item = &items[0];
        assert_eq!(item.data, library_id(peer));
        assert_eq!(item.target, materials::target(pla, "density"));
        assert_eq!(item.alternatives.len(), 2);
        let (_, newest) = item.alternatives.last().expect("two alternatives");
        assert_eq!(item.current.as_ref(), Some(newest), "the higher key wins");
        assert_eq!(
            lib.get(pla).and_then(|m| m.density),
            newest.as_f64(),
            "the library shows the kept value"
        );
    }
}

#[test]
fn a_choice_settles_the_competing_densities() {
    let reg = registry();
    let (base, mut a, mut b) = sharing_pla(&reg);
    let pla = built_in("PLA");
    edit(&mut a, &reg, pla, MaterialChange::SetDensity(Some(1250.0)));
    edit(&mut b, &reg, pla, MaterialChange::SetDensity(Some(1230.0)));
    let [mut merged, ..] = exchange(&a, &b, &base, &reg);
    let item = merged
        .review_items(&reg, BranchId::main())
        .expect("reviews")
        .remove(0);
    merged
        .choose(&reg, &item, &serde_json::json!(1240.0))
        .expect("the item is current");
    assert!(merged
        .review_items(&reg, BranchId::main())
        .expect("reviews")
        .is_empty());
    let lib = library_of(&merged, &reg).expect("held");
    assert_eq!(lib.get(pla).and_then(|m| m.density), Some(1240.0));
}

#[test]
fn a_copy_under_a_new_id_keeps_its_library() {
    let reg = registry();
    let project = stocked(&reg);
    let mut copy = project.as_new_project();
    assert_ne!(copy.uuid(), project.uuid());
    assert_eq!(library_id(&copy), library_id(&project), "the root stays");
    assert_eq!(library_of(&copy, &reg), library_of(&project, &reg));
    use_material(&mut copy, &reg, built_in("Brass"));
    assert_eq!(
        libraries(&copy, &reg),
        1,
        "the copy adds to the library it holds"
    );
    let bytes = copy.to_bytes(&reg).expect("saves");
    let reopened = Project::from_bytes(&bytes, &reg).expect("opens");
    let lib = library_of(&reopened, &reg).expect("held");
    assert_eq!(lib.materials().len(), 4);
}

#[test]
fn an_exported_archive_imports_with_its_library() {
    let reg = registry();
    let project = stocked(&reg);
    let archive = storage::files::archive_project(
        &project.to_bytes(&reg).expect("saves"),
        std::iter::empty(),
    )
    .expect("archives");
    let unpacked = storage::files::unarchive_project(&archive).expect("unpacks");
    let imported =
        storage::files::deserialize_project(&unpacked.project_file, &reg).expect("opens");
    assert_eq!(library_id(&imported), library_id(&project));
    assert_eq!(library_of(&imported, &reg), library_of(&project, &reg));
}

#[test]
fn a_build_without_the_module_refuses_the_project_and_writes_nothing() {
    let reg = registry();
    let bytes = stocked(&reg).to_bytes(&reg).expect("saves");
    let older = ModuleRegistry::new();
    assert!(matches!(
        Project::from_bytes(&bytes, &older),
        Err(project::FromBytesError::Version(VersionError::Unknown(m))) if m == fixed::MATERIALS_MODULE
    ));
    let mut mine = Project::new();
    let theirs = Project::from_bytes(&bytes, &reg).expect("opens with the module");
    assert!(
        mine.merge_remote(&theirs, &older).is_err(),
        "merging refuses the unknown module"
    );
    assert!(mine.log().is_empty());
}

#[test]
fn a_write_checks_its_values() {
    let reg = registry();
    let mut project = Project::new();
    use_material(&mut project, &reg, built_in("PLA"));
    add_own(&mut project, &reg, BLUE, "Blue PLA");
    let id = library_id(&project);
    let view = project.create_view(&reg).expect("replays");
    let mut cb = ChangeBuilder::from(&view);
    let pla = built_in("PLA");
    let refused = [
        MaterialChange::SetName("Blue PLA".into()),
        MaterialChange::SetName("  ".into()),
        MaterialChange::SetDensity(Some(0.0)),
        MaterialChange::SetDensity(Some(50_001.0)),
        MaterialChange::SetBaseColor([0.5, 1.1, 0.5]),
        MaterialChange::SetBaseMetalness(-0.1),
        MaterialChange::SetSpecularRoughness(f64::NAN),
    ];
    for change in refused {
        assert!(
            plan_edit(&view, id, pla, change.clone(), &mut cb).is_err(),
            "{change:?}"
        );
    }
    assert!(plan_edit(
        &view,
        id,
        pla,
        MaterialChange::SetName("PLA".into()),
        &mut cb
    )
    .is_ok());
    assert!(plan_edit(&view, id, RED, MaterialChange::SetDensity(None), &mut cb).is_err());
    assert!(plan_add(&view, id, Material::new(RED, "Blue PLA"), &mut cb).is_err());
    assert!(plan_add(&view, id, Material::new(pla, "Mine"), &mut cb).is_err());
    assert!(plan_use(&view, id, RED, &mut cb).is_err());
    assert!(plan_delete(&view, id, RED, &mut cb).is_err());
}

#[test]
fn an_edit_of_a_built_in_the_library_lacks_is_checked_before_the_copy() {
    let reg = registry();
    let mut project = Project::new();
    add_own(&mut project, &reg, BLUE, "Blue PLA");
    let id = library_id(&project);
    let view = project.create_view(&reg).expect("replays");
    let steel = built_in("Steel");
    assert_eq!(
        check_edit(
            &view,
            id,
            steel,
            &MaterialChange::SetDensity(Some(99_999.0))
        ),
        Err(InvalidValue::Density)
    );
    assert_eq!(
        check_edit(
            &view,
            id,
            steel,
            &MaterialChange::SetName("Blue PLA ".into())
        ),
        Err(InvalidValue::NameTaken("Blue PLA".into()))
    );
    assert_eq!(
        check_edit(&view, id, steel, &MaterialChange::SetDensity(Some(7900.0))),
        Ok(())
    );
    let fresh = Project::new();
    let view = fresh.create_view(&reg).expect("replays");
    assert_eq!(
        check_edit(
            &view,
            library_id(&fresh),
            steel,
            &MaterialChange::SetBaseMetalness(2.0)
        ),
        Err(InvalidValue::Metalness),
        "a project without a library checks too"
    );
}

#[test]
fn a_name_is_stored_without_its_outer_spaces() {
    let reg = registry();
    let mut project = Project::new();
    add_own(&mut project, &reg, BLUE, " Blue PLA ");
    edit(
        &mut project,
        &reg,
        BLUE,
        MaterialChange::SetName("Shop blue  ".into()),
    );
    let id = library_id(&project);
    let view = project.create_view(&reg).expect("replays");
    let lib = library(&view, id).expect("created");
    assert_eq!(lib.get(BLUE).map(|m| m.name.as_str()), Some("Shop blue"));
    let mut cb = ChangeBuilder::from(&view);
    assert!(
        plan_add(&view, id, Material::new(RED, "Shop blue "), &mut cb).is_err(),
        "a name with a space beside a held one is taken"
    );
}

#[test]
fn a_built_in_copied_by_another_version_keeps_the_values_of_the_lower_key() {
    let reg = registry();
    let base = Project::new();
    let mut a = base.fork_replica(UserId::new());
    let mut b = base.fork_replica(UserId::new());
    let pla = built_in("PLA");
    // A build whose built in list has PLA at another density.
    write(&mut a, &reg, None, |view, id, cb| {
        let mut other = built_in_named("PLA").expect("built in").material();
        other.density = Some(1300.0);
        if view.module_of(id).is_none() {
            cb.push(project::Change::EnsureData {
                id,
                module: fixed::MATERIALS_MODULE,
                owner: None,
                purpose: fixed::MATERIAL_LIBRARY.to_string(),
            });
        }
        cb.push(
            project::Change::new_transaction::<materials::MaterialsModule>(
                id,
                materials::LibraryChange::Add(other),
            ),
        );
    });
    use_material(&mut b, &reg, pla);
    let last_key = |p: &Project| p.log().last().expect("written").key();
    let lower = if last_key(&a) < last_key(&b) {
        1300.0
    } else {
        1240.0
    };
    let peers = exchange(&a, &b, &base, &reg);
    let lib = assert_one_library(&peers, &reg);
    assert_eq!(lib.get(pla).and_then(|m| m.density), Some(lower));
    for peer in &peers {
        assert!(peer
            .review_items(&reg, BranchId::main())
            .expect("reviews")
            .is_empty());
    }
    let saved = Project::from_bytes(&peers[0].to_bytes(&reg).expect("saves"), &reg).expect("opens");
    assert_eq!(
        library_of(&saved, &reg).and_then(|l| l.get(pla).and_then(|m| m.density)),
        Some(lower),
        "opening never reads the app's list again"
    );
}
