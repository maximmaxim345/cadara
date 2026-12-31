//! The registry every project opens with knows each module the app writes.

use drawing_module::DrawingModule;
use project::{fixed, BranchId, ChangeBuilder, ModuleId, Project, UserId};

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

/// The review of a merge reads the fields a module's changes set, and says nothing of a module
/// without them. A new module has to say here why that is right.
#[test]
fn a_review_reads_the_fields_of_every_module_but_those_without_any() {
    let without = [
        // No geometry depends on a comment, so none shows in a review (`docs/specs/comments.md`).
        fixed::ANNOTATIONS_MODULE,
        // Data of the project outside its branches, so no merge brings two of them together.
        fixed::BRANCHES_MODULE,
        fixed::PROJECT_INFO_MODULE,
    ];
    let reg = modules::registry();
    for module in reg.versions().into_keys() {
        assert_ne!(
            reg.writes_fields(module),
            without.contains(&module),
            "{module:?} needs FieldWrites, or a reason in this list"
        );
    }
}

/// Replay reads what a module's changes edit, so a module that gets this hook can show a saved
/// project another way than before. A new module has it from the start or says here why not.
#[test]
fn replay_knows_the_objects_of_every_module_but_those_whose_edits_need_no_repair() {
    let without = [
        // An edit of what is gone does nothing, and the review finds it by comparing the drawings.
        ModuleId::from_module::<DrawingModule>(),
        // Each edit names its material, view or thread and does nothing once that is gone.
        fixed::MATERIALS_MODULE,
        fixed::RENDER_SETUP_MODULE,
        fixed::ANNOTATIONS_MODULE,
        // They hold no objects that another edit builds on.
        fixed::BRANCHES_MODULE,
        fixed::PROJECT_INFO_MODULE,
    ];
    let reg = modules::registry();
    for module in reg.versions().into_keys() {
        assert_ne!(
            reg.edits_objects(module),
            without.contains(&module),
            "{module:?} needs EditsObjects, or a reason in this list"
        );
    }
}
