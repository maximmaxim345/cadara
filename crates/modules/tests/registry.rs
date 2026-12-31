//! The registry every project opens with knows each module the app writes.

use project::{fixed, BranchId, ChangeBuilder, Project, UserId};

#[test]
fn the_registry_knows_the_materials_module_and_its_field_writes() {
    let reg = modules::registry();
    assert_eq!(reg.version(fixed::MATERIALS_MODULE), Some(1));

    let mut base = Project::new();
    let pla = materials::built_in_named("PLA").expect("built in").id;
    let id = materials::library_id(&base);
    let view = base.create_view(&reg).expect("replays");
    let mut cb = ChangeBuilder::from(&view);
    materials::plan_use(&view, id, pla, &mut cb).expect("a built in");
    base.apply_changes_in(cb, id, &reg).expect("applies");
    let mut peers = [UserId::new(), UserId::new()].map(|user| base.fork_replica(user));
    for (peer, density) in peers.iter_mut().zip([1250.0, 1230.0]) {
        let view = peer.create_view(&reg).expect("replays");
        let mut cb = ChangeBuilder::from(&view);
        let change = materials::MaterialChange::SetDensity(Some(density));
        materials::plan_edit(&view, id, pla, change, &mut cb).expect("held");
        peer.apply_changes_in(cb, id, &reg).expect("applies");
    }
    let [mut a, b] = peers;
    a.merge_remote(&b, &reg).expect("merges");
    let items = a.review_items(&reg, BranchId::main()).expect("reviews");
    assert_eq!(
        items.len(),
        1,
        "the app's registry reads the library's field writes"
    );
}

/// A copy in another project skips the data of a module that can't write it, so a new module has
/// to say here why that is right.
#[test]
fn a_copy_takes_the_data_of_every_module_but_those_left_behind_on_purpose() {
    let left_behind = [
        // Comments were written for the people of the first project.
        fixed::ANNOTATIONS_MODULE,
        // Data of the project and of no document. The materials used go into the other library.
        fixed::MATERIALS_MODULE,
        fixed::BRANCHES_MODULE,
        fixed::PROJECT_INFO_MODULE,
    ];
    let reg = modules::registry();
    for module in reg.versions().into_keys() {
        assert_ne!(
            reg.writes_state(module),
            left_behind.contains(&module),
            "{module:?} needs WritesState, or a reason in this list"
        );
    }
}
