//! The one data without a document that commands may write: what fits it, whom it reaches and how
//! a change of it is taken back.
#[path = "../../model-cache/tests/common/mod.rs"]
mod common;

use assembly_module::AssemblyModule;
use common::Fixture;
use design_tools::{dependencies::dependents, BranchLibrary, LibraryWrite};
use materials::{
    built_in_named, plan_delete, plan_edit, plan_use, LibraryChange, Material, MaterialChange,
    MaterialsModule,
};
use model_cache::ModelCache;
use modeling_module::{
    body::BodyId,
    persistent_data::{ModelingTransaction, SetBodyMaterial},
    ModelingModule,
};
use project::{fixed, Change, ChangeBuilder, DataId, Project, ProjectView};
use uuid::Uuid;

fn view(project: &Project) -> ProjectView {
    project.create_view(&modules::registry()).unwrap()
}

/// Writes what `plan` makes of the library and returns the view after it.
fn write(
    project: &mut Project,
    plan: impl FnOnce(&ProjectView, DataId, &mut ChangeBuilder),
) -> ProjectView {
    let before = view(project);
    let mut cb = ChangeBuilder::from(&before);
    plan(&before, materials::library_id(project), &mut cb);
    project.apply_changes(cb, &modules::registry()).unwrap();
    view(project)
}

fn built_in(name: &str) -> Uuid {
    built_in_named(name).unwrap().id
}

fn use_it(project: &mut Project, name: &str) -> ProjectView {
    write(project, |view, library, cb| {
        plan_use(view, library, built_in(name), cb).unwrap();
    })
}

fn add(id: DataId) -> Change {
    let blue = Material::new(Uuid::from_u128(7), "Blue");
    Change::new_transaction::<MaterialsModule>(id, LibraryChange::Add(blue))
}

fn ensure(id: DataId, purpose: &str) -> Change {
    let (module, _) = fixed::known_purpose(purpose).unwrap();
    Change::EnsureData {
        id,
        module,
        owner: None,
        purpose: purpose.into(),
    }
}

#[test]
fn only_the_library_of_the_project_fits() {
    let mut f = Fixture::new();
    let (document, part) = f.part(0.);
    let mut project = f.project().fork_replica(project::UserId::new());
    let library = BranchLibrary::of(&project);
    let id = library.id();
    let first = ensure(id, fixed::MATERIAL_LIBRARY);
    assert_eq!(library.write(&first), Some(LibraryWrite::Create));
    let added = add(id);
    assert!(matches!(
        library.write(&added),
        Some(LibraryWrite::Change(LibraryChange::Add(_)))
    ));

    let elsewhere = DataId::from_uuid(Uuid::new_v4());
    let info = project.fixed_id(None, fixed::PROJECT_INFO);
    let branches = project.fixed_id(None, fixed::BRANCH_LIST);
    for other in [
        add(elsewhere),
        add(part),
        ensure(elsewhere, fixed::MATERIAL_LIBRARY),
        ensure(info, fixed::PROJECT_INFO),
        ensure(branches, fixed::BRANCH_LIST),
        ensure(id, fixed::PROJECT_INFO),
        Change::EnsureData {
            id,
            module: fixed::MATERIALS_MODULE,
            owner: Some(document),
            purpose: fixed::MATERIAL_LIBRARY.into(),
        },
        Change::CreateData {
            id,
            module: fixed::MATERIALS_MODULE,
            owner: None,
        },
        Change::DeleteData(id),
        Change::MoveData {
            id,
            new_owner: Some(document),
        },
        Change::new_transaction::<ModelingModule>(
            id,
            ModelingTransaction::SetUnits(modeling_module::expression::Units::default()),
        ),
    ] {
        assert_eq!(library.write(&other), None, "{other:?}");
    }

    let before = view(&project);
    assert!(!library.exists(&before));
    assert_eq!(library.read(&before).unwrap().materials(), []);
    assert_eq!(BranchLibrary::at(&before, id), None);
    let after = use_it(&mut project, "PLA");
    assert_eq!(BranchLibrary::at(&after, id), Some(library));
    assert_eq!(library.read(&after).unwrap().materials().len(), 1);
    for data in [part, info, branches, elsewhere] {
        assert_eq!(BranchLibrary::at(&after, data), None);
    }
}

#[test]
fn every_branch_has_its_own() {
    let mut project = Fixture::new()
        .project()
        .fork_replica(project::UserId::new());
    let main = project.current_branch();
    use_it(&mut project, "PLA");
    let reg = modules::registry();
    let own = project::BranchId::new();
    project.create_branch(own, "Own", &reg).unwrap();
    let library = BranchLibrary::of(&project);
    let there = use_it(&mut project, "Steel");
    assert_eq!(library.read(&there).unwrap().materials().len(), 2);

    project.switch_branch(main);
    assert_eq!(BranchLibrary::of(&project), library, "the ID is the same");
    let here = library.read(&view(&project)).unwrap();
    assert_eq!(here.materials().len(), 1);
    assert!(here.get(built_in("Steel")).is_none());
}

#[test]
fn a_material_reaches_the_parts_that_have_it_and_who_shows_them() {
    let mut f = Fixture::new();
    let (with, part) = f.part(0.);
    let (_, without) = f.part(0.);
    let (shows, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 10, part, 0.);
    let (_, other) = f.document::<AssemblyModule>();
    f.place(other, 11, without, 0.);
    let mut project = f.project().fork_replica(project::UserId::new());
    let library = BranchLibrary::of(&project);
    let [pla, steel] = ["PLA", "Steel"].map(built_in);
    let empty = view(&project);
    let used = use_it(&mut project, "PLA");
    assert!(library.users(&empty, &used).is_empty(), "nobody has it");
    use_it(&mut project, "Steel");
    let given = write(&mut project, |_, _, cb| {
        let id = BodyId {
            step: Uuid::from_u128(2),
            seed: None,
            index: 0,
        };
        let set = SetBodyMaterial {
            id,
            material: Some(pla),
        };
        cb.push(Change::new_transaction::<ModelingModule>(
            part,
            ModelingTransaction::SetBodyMaterial(set),
        ));
    });

    let density = |material| {
        move |view: &ProjectView, library: DataId, cb: &mut ChangeBuilder| {
            let change = MaterialChange::SetDensity(Some(2000.));
            plan_edit(view, library, material, change, cb).unwrap();
        }
    };
    let other_changed = write(&mut project, density(steel));
    assert!(library.users(&given, &other_changed).is_empty());
    let changed = write(&mut project, density(pla));
    let users = library.users(&other_changed, &changed);
    assert_eq!(users, [part, assembly].into());

    // The documents a write touches come from here too, though the library belongs to none.
    let cache = ModelCache::new(modules::kinds());
    let [before, after] = [other_changed, changed].map(std::sync::Arc::new);
    let (touched, diagnostics) = dependents(&cache, &before, &after).unwrap();
    assert_eq!(touched, [with, shows].into());
    assert!(diagnostics.is_empty());
}

#[test]
fn what_takes_a_change_back_leaves_added_materials() {
    let mut project = Fixture::new()
        .project()
        .fork_replica(project::UserId::new());
    let library = BranchLibrary::of(&project);
    let empty = view(&project);
    let before = use_it(&mut project, "PLA");
    assert_eq!(library.undo(&empty, &before), Some(Vec::new()));
    let pla = built_in("PLA");
    let after = write(&mut project, |view, library, cb| {
        plan_use(view, library, built_in("Steel"), cb).unwrap();
        plan_edit(
            view,
            library,
            pla,
            MaterialChange::SetName("Dust".into()),
            cb,
        )
        .unwrap();
        plan_delete(view, library, pla, cb).unwrap();
    });
    let undo = library.undo(&before, &after).unwrap();
    assert!(matches!(
        &undo[..],
        [
            LibraryChange::Add(_),
            LibraryChange::Edit {
                change: MaterialChange::SetName(_),
                ..
            }
        ]
    ));
    let restored = write(&mut project, |_, library, cb| {
        for change in undo {
            cb.push(Change::new_transaction::<MaterialsModule>(library, change));
        }
    });
    let [old, new] = [&before, &restored].map(|view| library.read(view).unwrap());
    assert_eq!(new.get(pla), old.get(pla));
    assert!(new.get(built_in("Steel")).is_some_and(|m| !m.deleted));
}

/// Commands refuse what the library can't hold, before they plan anything.
#[test]
fn commands_and_the_library_have_the_same_most_density() {
    let most = design_commands::part_edit::MAX_DENSITY_KG_M3;
    assert_eq!(most.to_bits(), materials::MAX_DENSITY.to_bits());
}
