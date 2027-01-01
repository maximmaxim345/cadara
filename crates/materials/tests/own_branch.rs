//! What a project that may write one branch only does to the material library of that branch, with
//! and without the allowance of `Project::allow_material_library`.

use materials::{
    built_in_named, library, library_id, plan_add, plan_delete, plan_edit, plan_use, LibraryChange,
    Material, MaterialChange, MaterialsModule,
};
use modeling_module::{persistent_data::ModelingTransaction, ModelingModule};
use project::{
    fixed, Access, ApplyError, BranchId, BranchListArgs, BranchesModule, Change, ChangeBuilder,
    DataId, DocumentId, ModuleId, ModuleRegistry, Project, ProjectSource, ProjectView, UserId,
    UserStateAt, WriteRefusal,
};
use uuid::{uuid, Uuid};

const RED: Uuid = uuid!("b1be0000-0000-4000-8000-000000000002");

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    materials::register(&mut reg);
    reg
}

fn built_in(name: &str) -> Uuid {
    built_in_named(name).expect("a built in material").id
}

fn write(
    project: &mut Project,
    reg: &ModuleRegistry,
    plan: impl FnOnce(&ProjectView, DataId, &mut ChangeBuilder),
) -> Result<(), ApplyError> {
    let view = project.create_view(reg).expect("the project replays");
    let mut cb = ChangeBuilder::from(&view);
    plan(&view, library_id(project), &mut cb);
    project.apply_changes(cb, reg)
}

fn add_red(project: &mut Project, reg: &ModuleRegistry) -> Result<(), ApplyError> {
    write(project, reg, |view, id, cb| {
        plan_add(view, id, Material::new(RED, "Red"), cb).expect("a free name");
    })
}

fn push(project: &mut Project, reg: &ModuleRegistry, changes: &[Change]) -> Result<(), ApplyError> {
    write(project, reg, |_, _, cb| {
        for change in changes {
            cb.push(change.clone());
        }
    })
}

#[track_caller]
fn refused(done: Result<(), ApplyError>, by: WriteRefusal) {
    assert!(
        matches!(done, Err(ApplyError::Refused(refusal)) if refusal == by),
        "{done:?}"
    );
}

/// The listed materials of `branch`.
fn listed(project: &Project, reg: &ModuleRegistry, branch: BranchId) -> Vec<String> {
    let mut project = project.fork_replica(UserId::new());
    project.switch_branch(branch);
    let view = project.create_view(reg).expect("the project replays");
    let held = library(&view, library_id(&project));
    let names = held.into_iter().flat_map(|held| held.listed());
    names.map(|material| material.name.clone()).collect()
}

/// A project with Glass on Main and the branches forked from it after, and the working copy of
/// somebody who may write the first of them, on it.
struct Shared {
    reg: ModuleRegistry,
    host: Project,
    main: BranchId,
    own: BranchId,
    other: BranchId,
}

impl Shared {
    fn new() -> Self {
        let reg = registry();
        let mut host = Project::new();
        let main = host.current_branch();
        write(&mut host, &reg, |view, id, cb| {
            plan_use(view, id, built_in("Glass"), cb).expect("a known material");
        })
        .unwrap();
        let [own, other] = [BranchId::new(), BranchId::new()];
        for (branch, name) in [(own, "Own"), (other, "Other")] {
            host.create_branch(branch, name, &reg).unwrap();
            host.switch_branch(main);
        }
        Self {
            reg,
            host,
            main,
            own,
            other,
        }
    }

    fn copy(&self, allowed: bool) -> Project {
        let mut copy = self.host.fork_replica(UserId::new());
        copy.switch_branch(self.own);
        copy.set_access(Access::OwnBranch(self.own));
        if allowed {
            copy.allow_material_library();
        }
        copy
    }

    /// The materials on Main, the own branch and the other one, as the host has them once it took
    /// what `copy` wrote.
    fn lists(&mut self, copy: &Project) -> [Vec<String>; 3] {
        self.host.receive(&copy.missing_in(&self.host), &self.reg);
        [self.main, self.own, self.other].map(|branch| listed(&self.host, &self.reg, branch))
    }
}

fn names<const N: usize>(names: [&[&str]; N]) -> [Vec<String>; N] {
    names.map(|names| names.iter().map(ToString::to_string).collect())
}

#[test]
fn only_an_allowed_copy_writes_the_library_and_only_of_its_branch() {
    let mut shared = Shared::new();
    refused(
        add_red(&mut shared.copy(false), &shared.reg),
        WriteRefusal::SharedByBranches,
    );

    let mut copy = shared.copy(true);
    add_red(&mut copy, &shared.reg).unwrap();
    write(&mut copy, &shared.reg, |view, id, cb| {
        let name = MaterialChange::SetName("Dark red".into());
        plan_edit(view, id, RED, name, cb).unwrap();
    })
    .unwrap();
    write(&mut copy, &shared.reg, |view, id, cb| {
        plan_delete(view, id, built_in("Glass"), cb).unwrap();
    })
    .unwrap();
    assert_eq!(
        shared.lists(&copy),
        names([&["Glass"], &["Dark red"], &["Glass"]])
    );

    copy.switch_branch(shared.main);
    refused(add_red(&mut copy, &shared.reg), WriteRefusal::OtherBranch);
}

#[test]
fn an_allowed_copy_creates_a_missing_library() {
    let reg = registry();
    let mut copy = Project::new();
    let main = copy.current_branch();
    copy.set_access(Access::OwnBranch(main));
    refused(add_red(&mut copy, &reg), WriteRefusal::SharedByBranches);
    copy.allow_material_library();
    add_red(&mut copy, &reg).unwrap();
    assert_eq!(listed(&copy, &reg, main), ["Red"]);
}

#[test]
fn the_allowance_is_for_the_library_and_nothing_else() {
    let shared = Shared::new();
    let library = library_id(&shared.host);
    let list = shared.host.fixed_id(None, fixed::BRANCH_LIST);
    let elsewhere = DataId::from_uuid(Uuid::new_v4());
    let materials = fixed::MATERIALS_MODULE;
    let modeling = ModuleId::from_module::<ModelingModule>();
    let ensure = |id, module, owner, purpose: &str| Change::EnsureData {
        id,
        module,
        owner,
        purpose: purpose.into(),
    };
    let create = |id, module| Change::CreateData {
        id,
        module,
        owner: None,
    };
    let add = |id| {
        let red = LibraryChange::Add(Material::new(RED, "Red"));
        Change::new_transaction::<MaterialsModule>(id, red)
    };
    let rename = Change::new_transaction::<BranchesModule>(
        list,
        BranchListArgs::RenameBranch {
            id: shared.main,
            name: "Short".into(),
        },
    );
    let ungroup = ModelingTransaction::Ungroup {
        id: RED,
        name: "Rim".into(),
    };
    // What the review of a merge writes for a chosen value.
    let Change::Transaction { args, .. } = add(library) else {
        unreachable!("it is a transaction");
    };
    let chosen = Change::Resolve {
        kind: "field".into(),
        id: Some(library),
        target: Some(materials::target(RED, "name")),
        settles: Vec::new(),
        args: Some(args),
    };
    let owner = Some(DocumentId::from_uuid(Uuid::new_v4()));
    let purpose = fixed::MATERIAL_LIBRARY;
    let cases = [
        ("another module", vec![create(library, modeling)]),
        (
            "a change of another module",
            vec![Change::new_transaction::<ModelingModule>(library, ungroup)],
        ),
        (
            "another module by its purpose",
            vec![ensure(library, modeling, None, purpose)],
        ),
        ("no purpose", vec![create(library, materials)]),
        (
            "another purpose",
            vec![ensure(library, materials, None, fixed::PROJECT_INFO)],
        ),
        ("an owner", vec![ensure(library, materials, owner, purpose)]),
        (
            "another id",
            vec![ensure(elsewhere, materials, None, purpose)],
        ),
        ("a change at another id", vec![add(elsewhere)]),
        ("a new one", vec![create(elsewhere, materials)]),
        ("a choice of a merge", vec![chosen]),
        ("the library gone", vec![Change::DeleteData(library)]),
        (
            "the library moved",
            vec![Change::MoveData {
                id: library,
                new_owner: owner,
            }],
        ),
        ("the branch list", vec![rename.clone()]),
        (
            "the branch list beside the library",
            vec![add(library), rename.clone()],
        ),
        ("the library after the list", vec![rename, add(library)]),
    ];
    for (why, changes) in cases {
        let mut copy = shared.copy(true);
        let log = copy.log().len();
        let done = push(&mut copy, &shared.reg, &changes);
        assert!(
            matches!(
                done,
                Err(ApplyError::Refused(WriteRefusal::SharedByBranches))
            ),
            "{why}: {done:?}"
        );
        assert_eq!(copy.log().len(), log, "{why}");
    }
}

#[test]
fn the_allowance_ends_with_the_access_and_no_copy_or_file_has_it() {
    let shared = Shared::new();
    let own = Access::OwnBranch(shared.own);
    let reg = &shared.reg;
    let refuses = |mut project: Project, why: &str| {
        project.switch_branch(shared.own);
        project.set_access(own);
        let done = add_red(&mut project, reg);
        let shared = WriteRefusal::SharedByBranches;
        assert!(
            matches!(done, Err(ApplyError::Refused(refusal)) if refusal == shared),
            "{why}: {done:?}"
        );
    };
    let copy = shared.copy(true);
    refuses(copy.fork_replica(UserId::new()), "a replica");
    refuses(copy.as_project(copy.uuid()), "a copy");
    refuses(copy.as_new_project(), "a new project");
    let bytes = copy.to_bytes(reg).unwrap();
    refuses(Project::from_bytes(&bytes, reg).unwrap(), "its file");
    let beside = copy.viewer_to_bytes(reg).unwrap().unwrap();
    let mut opened = Project::from_bytes(&bytes, reg).unwrap();
    opened.read_viewer(&beside, reg).unwrap();
    assert_eq!(opened.access(), own);
    refuses(opened, "its file with the one beside it");
    for state in [UserStateAt::Present, UserStateAt::Point] {
        let read_only = copy.read_only_on(reg, shared.own, None, state).unwrap();
        refuses(read_only, "a read only copy");
    }

    // An access that takes everything or nothing isn't changed by it, nor what comes after.
    for access in [Access::Edit, Access::View] {
        let mut copy = shared.copy(false);
        copy.set_access(access);
        copy.allow_material_library();
        assert_eq!(copy.access(), access);
        refuses(copy, "it was not on its own branch");
    }
    let mut copy = shared.copy(true);
    copy.set_access(Access::View);
    refused(add_red(&mut copy, reg), WriteRefusal::ViewOnly);
    refuses(copy, "the access changed in between");
}

/// Undo and Redo of somebody on their own branch stay there, also once it was merged.
#[test]
fn undo_and_redo_of_a_library_change_reach_no_other_branch() {
    let glass: &[&str] = &["Glass"];
    let both: &[&str] = &["Glass", "Red"];
    for scoped in [false, true] {
        let mut shared = Shared::new();
        let mut copy = shared.copy(true);
        let scope = library_id(&copy);
        let undo = |copy: &mut Project, redo: bool| match (scoped, redo) {
            (false, false) => copy.undo(),
            (false, true) => copy.redo(),
            (true, false) => copy.undo_in(scope),
            (true, true) => copy.redo_in(scope),
        };
        let view = copy.create_view(&shared.reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        plan_add(&view, scope, Material::new(RED, "Red"), &mut cb).unwrap();
        if scoped {
            copy.apply_changes_in(cb, scope, &shared.reg).unwrap();
        } else {
            copy.apply_changes(cb, &shared.reg).unwrap();
        }
        assert_eq!(shared.lists(&copy), names([glass, both, glass]), "{scoped}");
        undo(&mut copy, false);
        assert_eq!(
            shared.lists(&copy),
            names([glass, glass, glass]),
            "{scoped}"
        );
        undo(&mut copy, true);
        assert_eq!(shared.lists(&copy), names([glass, both, glass]), "{scoped}");

        let heads = shared.host.heads();
        shared.host.switch_branch(shared.main);
        shared
            .host
            .merge_branch_at(shared.own, shared.main, heads)
            .unwrap();
        assert_eq!(shared.lists(&copy), names([both, both, glass]), "{scoped}");
        copy.receive(&shared.host.missing_in(&copy), &shared.reg);
        undo(&mut copy, false);
        assert_eq!(shared.lists(&copy), names([both, glass, glass]), "{scoped}");
        undo(&mut copy, true);
        assert_eq!(shared.lists(&copy), names([both, both, glass]), "{scoped}");
    }
}
