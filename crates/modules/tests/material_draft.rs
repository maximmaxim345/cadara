//! What Accept of a Material dialog writes: the materials it uses and adds in the scope of the
//! library, which no Undo takes back, and the rest as one change of the Part
//! (`docs/specs/materials.md` section 1).

use materials::{
    built_in_named, library, library_id, Choice, InvalidValue, Library, MaterialChange,
    MaterialDraft,
};
use modeling_module::body::BodyId;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::ModelingModule;
use project::{BranchId, ChangeBuilder, DataId, ModuleRegistry, Project, UserId};
use uuid::Uuid;

const BODY: BodyId = BodyId {
    step: Uuid::from_u128(1),
    seed: None,
    index: 0,
};

fn pla() -> Uuid {
    built_in_named("PLA").expect("a built in").id
}

/// A project with one Part and its model without bodies, which find their stored entries by id.
struct Dialog {
    reg: ModuleRegistry,
    project: Project,
    part: DataId,
    model: BuiltModel,
}

impl Dialog {
    fn new() -> Self {
        let reg = modules::registry();
        let mut project = Project::new();
        let view = project.create_view(&reg).expect("an empty project replays");
        let mut cb = ChangeBuilder::from(&view);
        let path = "/Part".try_into().expect("a valid path");
        let part = view
            .create_document::<ModelingModule>(&mut cb, path)
            .primary;
        project
            .apply_changes(cb, &reg)
            .expect("the document applies");
        Self {
            reg,
            project,
            part,
            model: PersistentData::default().build(),
        }
    }

    /// The same project of another user.
    fn peer(&self) -> Self {
        Self {
            reg: modules::registry(),
            project: self.project.fork_replica(UserId::new()),
            part: self.part,
            model: self.model.clone(),
        }
    }

    fn library(&self) -> Library {
        let view = self.project.create_view(&self.reg).expect("replays");
        library(&view, library_id(&self.project))
            .cloned()
            .unwrap_or_default()
    }

    fn assigned(&self) -> Option<Option<Uuid>> {
        let view = self.project.create_view(&self.reg).expect("replays");
        view.open_data_by_id::<ModelingModule>(self.part)
            .expect("the part")
            .persistent
            .stored_material(&BODY)
    }

    /// Whether Accept of `draft` would write anything.
    fn changes(&self, draft: &MaterialDraft) -> bool {
        let view = self.project.create_view(&self.reg).expect("replays");
        let part = view
            .open_data_by_id::<ModelingModule>(self.part)
            .expect("the part");
        let stored = library(&view, library_id(&self.project));
        draft.changes(stored, part.persistent, &self.model)
    }

    /// Writes `draft` as Accept does, returning how many of its two entries hold a change.
    fn accept(&mut self, draft: &MaterialDraft) -> usize {
        let (id, part) = (library_id(&self.project), self.part);
        let mut entries = 0;
        for scope in [id, part] {
            let view = self.project.create_view(&self.reg).expect("replays");
            let mut cb = ChangeBuilder::from(&view);
            if scope == id {
                draft.plan_library(&self.project, &view, id, part, &self.model, &mut cb)
            } else {
                draft.plan_part(&view, id, part, &self.model, &mut cb)
            }
            .expect("the library takes the draft");
            entries += usize::from(!cb.is_empty());
            self.project
                .apply_changes_in(cb, scope, &self.reg)
                .expect("planned changes apply");
        }
        entries
    }
}

fn density(value: f64) -> MaterialChange {
    MaterialChange::SetDensity(Some(value))
}

fn name(name: &str) -> MaterialChange {
    MaterialChange::SetName(name.into())
}

#[test]
fn an_edited_built_in_undoes_to_its_built_in_values_and_stays_in_the_library() {
    let mut dialog = Dialog::new();
    let mut draft = MaterialDraft::of(vec![BODY]);
    draft.choose(Choice::Material(pla()));
    draft.edit(None, pla(), density(1000.0)).expect("in range");
    assert!(dialog.changes(&draft));
    assert_eq!(dialog.accept(&draft), 2);
    assert_eq!(dialog.assigned(), Some(Some(pla())));
    let held = dialog.library();
    assert_eq!(held.get(pla()).and_then(|m| m.density), Some(1000.0));
    assert!(!dialog.changes(&draft), "a second Accept writes nothing");

    dialog.project.undo_in(dialog.part);
    assert_eq!(dialog.assigned(), None);
    let held = dialog.library();
    assert_eq!(held.get(pla()).and_then(|m| m.density), Some(1240.0));
}

#[test]
fn a_new_material_given_to_no_body_is_no_change_of_the_part() {
    let mut dialog = Dialog::new();
    let mut draft = MaterialDraft::default();
    let own = draft.add_new(None);
    draft.edit(None, own, density(1100.0)).expect("in range");
    assert_eq!(dialog.accept(&draft), 1);
    let held = dialog.library();
    let own = held.get(own).expect("the library holds it");
    assert_eq!(
        (own.name.as_str(), own.density),
        ("Material 1", Some(1100.0))
    );

    let mut next = MaterialDraft::default();
    let other = next.add_new(Some(&held));
    let named = next.library(Some(&held));
    assert_eq!(named.get(other).expect("added").name, "Material 2");
}

#[test]
fn a_draft_changing_nothing_writes_nothing() {
    let mut dialog = Dialog::new();
    let mut draft = MaterialDraft::of(vec![BODY]);
    draft.choose(Choice::Material(pla()));
    dialog.accept(&draft);
    let held = dialog.library();

    let mut again = MaterialDraft::of(vec![BODY]);
    again.choose(Choice::Material(pla()));
    again
        .edit(Some(&held), pla(), density(1240.0))
        .expect("in range");
    assert!(!dialog.changes(&again));
    assert_eq!(dialog.accept(&again), 0);

    let mut unpicked = MaterialDraft::default();
    unpicked.choose(Choice::Material(
        built_in_named("Steel").expect("a built in").id,
    ));
    assert!(!dialog.changes(&unpicked), "no body takes the choice");
    assert_eq!(dialog.accept(&unpicked), 0);
}

#[test]
fn a_name_is_free_only_when_no_order_of_the_two_entries_doubles_it() {
    let mut dialog = Dialog::new();
    let mut draft = MaterialDraft::of(vec![BODY]);
    draft.choose(Choice::Material(pla()));
    dialog.accept(&draft);
    let held = dialog.library();

    let mut draft = MaterialDraft::default();
    draft
        .edit(Some(&held), pla(), name("PLA white"))
        .expect("a free name");
    let copy = draft
        .duplicate(Some(&held), pla())
        .expect("the library holds it");
    let named = draft.library(Some(&held));
    assert_eq!(named.get(copy).expect("added").name, "PLA white copy");
    // PETG is a built in material the project lacks, listed beside its own.
    for taken in ["PLA", " PLA white ", "PETG"] {
        let refused = draft.edit(Some(&held), copy, name(taken));
        let expected = InvalidValue::NameTaken(taken.trim().into());
        assert_eq!(refused, Err(expected));
    }
    draft
        .edit(Some(&held), copy, name(" PLA red "))
        .expect("a free name");
    dialog.accept(&draft);
    let held = dialog.library();
    assert_eq!(held.get(pla()).expect("held").name, "PLA white");
    assert_eq!(held.get(copy).expect("held").name, "PLA red");
}

#[test]
fn a_deleted_material_leaves_its_bodies_and_the_drafts_own_leaves_no_trace() {
    let mut dialog = Dialog::new();
    let mut draft = MaterialDraft::of(vec![BODY]);
    draft.choose(Choice::Material(pla()));
    dialog.accept(&draft);
    let held = dialog.library();

    let mut draft = MaterialDraft::of(vec![BODY]);
    let own = draft.add_new(Some(&held));
    draft.delete(Some(&held), own);
    assert_eq!(draft.chosen(), Choice::Kept);
    assert!(!dialog.changes(&draft));

    draft.delete(Some(&held), pla());
    dialog.accept(&draft);
    assert_eq!(dialog.assigned(), Some(None));
    let deleted = dialog.library();
    assert!(deleted.get(pla()).expect("its values stay").deleted);

    let mut draft = MaterialDraft::of(vec![BODY]);
    draft.choose(Choice::Material(pla()));
    dialog.accept(&draft);
    assert_eq!(dialog.assigned(), Some(Some(pla())));
    assert_eq!(dialog.library().materials().len(), 1);
    assert!(!dialog.library().get(pla()).expect("held").deleted);
}

#[test]
fn choosing_a_material_deleted_in_the_same_draft_keeps_it() {
    let mut dialog = Dialog::new();
    let mut draft = MaterialDraft::of(vec![BODY]);
    draft.choose(Choice::Material(pla()));
    dialog.accept(&draft);
    let held = dialog.library();

    let mut draft = MaterialDraft::of(vec![BODY]);
    draft.delete(Some(&held), pla());
    draft.choose(Choice::Material(pla()));
    assert!(!dialog.changes(&draft));
}

#[test]
fn two_users_first_using_pla_offline_keep_the_density_one_of_them_typed() {
    let base = Dialog::new();
    let (mut a, mut b) = (base.peer(), base.peer());
    let mut draft = MaterialDraft::of(vec![BODY]);
    draft.choose(Choice::Material(pla()));
    b.accept(&draft);
    draft.edit(None, pla(), density(1000.0)).expect("in range");
    a.accept(&draft);

    let (mut first, mut second) = (a.peer(), b.peer());
    let merged = first.project.merge_remote(&b.project, &b.reg);
    merged.expect("merges");
    let merged = second.project.merge_remote(&a.project, &a.reg);
    merged.expect("merges");
    for side in [first, second] {
        let held = side.library();
        assert_eq!(held.materials().len(), 1);
        assert_eq!(held.get(pla()).and_then(|m| m.density), Some(1000.0));
    }
}

#[test]
fn a_material_a_merge_brought_stays_with_the_body_that_took_it() {
    let mut dialog = Dialog::new();
    let idea = BranchId::new();
    dialog
        .project
        .create_branch(idea, "Idea", &dialog.reg)
        .expect("a free name");
    let mut added = MaterialDraft::of(vec![BODY]);
    added.choose(Choice::Material(pla()));
    dialog.accept(&added);
    let taken = dialog.project.heads();
    dialog.project.switch_branch(BranchId::main());
    dialog
        .project
        .merge_branch_at(idea, BranchId::main(), taken)
        .expect("the branch is there");
    let mut none = MaterialDraft::of(vec![BODY]);
    none.choose(Choice::NoMaterial);
    assert_eq!(dialog.accept(&none), 1, "taking a material off adds none");
    let mut chosen = MaterialDraft::of(vec![BODY]);
    chosen.choose(Choice::Material(pla()));
    assert_eq!(dialog.accept(&chosen), 2, "the material comes with its use");
    assert_eq!(dialog.accept(&chosen), 0, "nothing is left to write");
    dialog.project.undo();
    assert_eq!(dialog.assigned(), Some(Some(pla())));
    assert!(dialog.library().get(pla()).is_some());
}
