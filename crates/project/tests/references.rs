use module::{DataSection, Module};
use project::{ChangeBuilder, DataId, DataReferences, ModuleRegistry, Project, TrackedProjectView};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::minimal_test_module::MinimalTestModule;

/// A module whose data reads other data, like an assembly reads its parts.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReferenceTestModule {}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct ReferenceTestDataSection {
    pub reads: Vec<DataId>,
}

impl DataSection for ReferenceTestDataSection {
    type Args = DataId;

    fn apply(&mut self, args: Self::Args) {
        self.reads.push(args);
    }

    fn undo_history_name(_args: &Self::Args) -> String {
        "Read data".to_string()
    }
}

impl Module for ReferenceTestModule {
    type PersistentData = ReferenceTestDataSection;
    type PersistentUserData = ReferenceTestDataSection;
    type SessionData = ReferenceTestDataSection;
    type SharedData = ReferenceTestDataSection;

    fn name() -> String {
        "A Reference Test Module".to_string()
    }
    fn uuid() -> Uuid {
        Uuid::parse_str("574ab59f-086a-4695-af54-c8dc03cba9ac").unwrap()
    }

    fn version() -> u32 {
        1
    }
}

impl DataReferences for ReferenceTestModule {
    fn references(data: &ReferenceTestDataSection) -> Vec<DataId> {
        data.reads.clone()
    }
}

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register_references::<ReferenceTestModule>();
    reg
}

/// A project with `count` referencing data, none reading anything yet.
fn data(reg: &ModuleRegistry, count: usize) -> (Project, Vec<DataId>) {
    let mut project = Project::new();
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let ids = (0..count)
        .map(|_| view.create_data::<ReferenceTestModule>(&mut cb))
        .collect();
    project.apply_changes(cb, reg).unwrap();
    (project, ids)
}

fn read(project: &mut Project, reg: &ModuleRegistry, reader: DataId, read: DataId) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<ReferenceTestModule>(reader)
        .unwrap()
        .apply_persistent(read, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

#[test]
fn reaches_follows_references_through_other_data() {
    let reg = registry();
    let (mut project, ids) = data(&reg, 3);
    read(&mut project, &reg, ids[0], ids[1]);
    read(&mut project, &reg, ids[1], ids[2]);

    let view = project.create_view(&reg).unwrap();
    assert!(view.reaches(ids[0], ids[2]));
    assert!(!view.reaches(ids[2], ids[0]));
}

#[test]
fn users_include_data_reading_through_others() {
    let reg = registry();
    let (mut project, ids) = data(&reg, 4);
    read(&mut project, &reg, ids[0], ids[1]);
    read(&mut project, &reg, ids[1], ids[2]);
    read(&mut project, &reg, ids[3], ids[1]);

    let view = project.create_view(&reg).unwrap();
    assert_eq!(view.users(ids[2]), BTreeSet::from([ids[0], ids[1], ids[3]]));
}

fn delete(project: &mut Project, reg: &ModuleRegistry, gone: DataId) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<ReferenceTestModule>(gone)
        .unwrap()
        .delete(&mut cb);
    project.apply_changes(cb, reg).unwrap();
}

#[test]
fn data_reading_through_deleted_data_is_outdated_until_the_undo_and_by_it() {
    let reg = registry();
    let (mut project, ids) = data(&reg, 4);
    read(&mut project, &reg, ids[0], ids[1]);
    read(&mut project, &reg, ids[1], ids[2]);
    let whole = project.create_view(&reg).unwrap();

    delete(&mut project, &reg, ids[2]);
    let without = project.create_view(&reg).unwrap();
    assert_eq!(
        without.outdated_since(&whole),
        BTreeSet::from([ids[0], ids[1]])
    );
    assert_eq!(without.outdated_since(&without), BTreeSet::new());

    project.undo();
    let restored = project.create_view(&reg).unwrap();
    assert_eq!(
        restored.outdated_since(&without),
        BTreeSet::from([ids[0], ids[1], ids[2]])
    );
}

#[test]
fn an_edit_outdates_the_data_and_its_users_alone() {
    let reg = registry();
    let (mut project, ids) = data(&reg, 4);
    read(&mut project, &reg, ids[0], ids[1]);
    let before = project.create_view(&reg).unwrap();

    read(&mut project, &reg, ids[1], ids[2]);

    let after = project.create_view(&reg).unwrap();
    assert_eq!(
        after.outdated_since(&before),
        BTreeSet::from([ids[0], ids[1]])
    );
}

#[test]
fn a_loop_ends_its_queries_and_never_lists_data_as_its_own_user() {
    let reg = registry();
    let (mut project, ids) = data(&reg, 3);
    read(&mut project, &reg, ids[0], ids[1]);
    read(&mut project, &reg, ids[1], ids[0]);

    let view = project.create_view(&reg).unwrap();
    assert!(view.reaches(ids[1], ids[0]));
    assert!(!view.reaches(ids[0], ids[2]));
    assert_eq!(view.users(ids[0]), BTreeSet::from([ids[1]]));
}

#[test]
fn a_cache_reading_reaches_is_invalid_once_a_visited_data_reads_more() {
    let reg = registry();
    let (mut project, ids) = data(&reg, 3);
    read(&mut project, &reg, ids[0], ids[1]);
    let view = Arc::new(project.create_view(&reg).unwrap());
    let (tracked, recorder) = TrackedProjectView::new(Arc::clone(&view));
    assert!(!tracked.reaches(ids[0], ids[2]));
    let validator = recorder.freeze();

    read(&mut project, &reg, ids[1], ids[2]);

    let changed = project.create_view(&reg).unwrap();
    assert!(changed.reaches(ids[0], ids[2]));
    assert!(!validator.is_cache_valid(&view, &changed));
}

#[test]
fn a_cache_reading_reaches_holds_while_the_visited_data_read_the_same() {
    let mut reg = registry();
    reg.register::<MinimalTestModule>();
    let (mut project, ids) = data(&reg, 2);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let leaf = view.create_data::<MinimalTestModule>(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    read(&mut project, &reg, ids[0], leaf);
    let view = Arc::new(project.create_view(&reg).unwrap());
    let (tracked, recorder) = TrackedProjectView::new(Arc::clone(&view));
    assert!(!tracked.reaches(ids[0], ids[1]));
    let validator = recorder.freeze();

    let mut cb = ChangeBuilder::from(&*view);
    view.open_data_by_id::<MinimalTestModule>(leaf)
        .unwrap()
        .apply_persistent(7, &mut cb);
    project.apply_changes(cb, &reg).unwrap();

    assert!(validator.is_cache_valid(&view, &project.create_view(&reg).unwrap()));
}
