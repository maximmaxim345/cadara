//! What a copy of a document in another project may name, whatever its module says of it.

use module::{DataSection, Module};
use project::{
    files_fit_an_entry, AttachmentId, ChangeBuilder, DataId, DocumentId, ModuleRegistry,
    PlanDocumentsError, Project, WritesState,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A module that tells nobody which data its own names.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
struct NamingModule;

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
struct Named(Vec<Name>);

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Name {
    Data(DataId),
    File(AttachmentId),
}

impl DataSection for Named {
    type Args = Name;

    fn apply(&mut self, name: Name) {
        self.0.push(name);
    }

    fn undo_history_name(_: &Name) -> String {
        "Name".into()
    }
}

impl Module for NamingModule {
    type PersistentData = Named;
    type PersistentUserData = Named;
    type SessionData = Named;
    type SharedData = Named;

    fn name() -> String {
        "Naming".into()
    }

    fn uuid() -> Uuid {
        uuid::uuid!("2c1d6f0e-6b7c-4f0a-9d35-0d6f3f1c8a52")
    }

    fn version() -> u32 {
        1
    }
}

impl WritesState for NamingModule {
    fn files(data: &Named) -> Vec<AttachmentId> {
        let file = |name: &Name| match name {
            Name::File(file) => Some(*file),
            Name::Data(_) => None,
        };
        data.0.iter().filter_map(file).collect()
    }

    fn writes(data: &Named) -> Vec<Name> {
        data.0.clone()
    }
}

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<NamingModule>();
    reg.register_writes_state::<NamingModule>();
    reg
}

/// A project with one document naming `data` and holding `files`.
fn project(
    reg: &ModuleRegistry,
    data: &[DataId],
    files: impl IntoIterator<Item = Vec<u8>>,
) -> (Project, DocumentId, DataId) {
    let mut project = Project::new();
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let made = view.create_document::<NamingModule>(&mut cb, "/Names".try_into().unwrap());
    let (document, primary) = (made.id, made.primary);
    project.apply_changes(cb, reg).unwrap();
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let held = view.open_data_by_id::<NamingModule>(primary).unwrap();
    for id in data {
        held.apply_persistent(Name::Data(*id), &mut cb);
    }
    for file in files {
        let file = cb.add_attachment(file);
        held.apply_persistent(Name::File(file), &mut cb);
    }
    project.apply_changes(cb, reg).unwrap();
    (project, document, primary)
}

/// Whether a copy of `document` of `source` can go into `target`.
fn copied(
    reg: &ModuleRegistry,
    (source, document): (&Project, DocumentId),
    target: &Project,
) -> Result<(), PlanDocumentsError> {
    let taken = source.create_view(reg).unwrap();
    let taken = taken.take_documents(document, reg).unwrap();
    let shown = target.create_view(reg).unwrap();
    target
        .plan_documents(&shown, &taken, |_| true, reg)
        .map(|_| ())
}

#[test]
fn a_copy_that_would_name_data_of_either_project_is_refused() {
    let reg = registry();
    let (mut target, _, held) = project(&reg, &[], []);
    let (other, ..) = project(&reg, &[], []);

    let (source, document, _) = project(&reg, &[held], []);
    assert_eq!(copied(&reg, (&source, document), &other), Ok(()));
    let refused = Err(PlanDocumentsError::Damaged);
    assert_eq!(copied(&reg, (&source, document), &target), refused);
    // Gone from what the target shows, which Undo or another branch can bring back.
    let view = target.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let gone = view.open_data_by_id::<NamingModule>(held).unwrap();
    gone.delete(&mut cb);
    target.apply_changes(cb, &reg).unwrap();
    assert_eq!(copied(&reg, (&source, document), &target), refused);

    let (mut source, document, own) = project(&reg, &[], []);
    let view = source.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view.open_data_by_id::<NamingModule>(own).unwrap();
    data.apply_persistent(Name::Data(own), &mut cb);
    source.apply_changes(cb, &reg).unwrap();
    assert_eq!(copied(&reg, (&source, document), &other), refused);
}

/// Judged by sizes alone, since files of 1 GiB take that much memory.
#[test]
fn files_of_more_than_a_gibibyte_together_do_not_fit_an_entry() {
    assert!(files_fit_an_entry([]));
    assert!(files_fit_an_entry([1 << 29, 1 << 29]));
    assert!(!files_fit_an_entry([1 << 29, 1 << 29, 1]));
    assert!(!files_fit_an_entry([u64::MAX, 1]));
}

/// A live session ends at an entry with more files.
#[test]
fn a_copy_with_more_files_than_a_peer_takes_is_refused() {
    let reg = registry();
    let files = |count: u32| (0..count).map(|n| n.to_le_bytes().to_vec());
    let target = Project::new();
    let (most, document, _) = project(&reg, &[], files(4096));
    assert_eq!(copied(&reg, (&most, document), &target), Ok(()));
    let (more, document, _) = project(&reg, &[], files(4097));
    assert_eq!(
        copied(&reg, (&more, document), &target),
        Err(PlanDocumentsError::TooLarge)
    );
}
