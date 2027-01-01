//! Data made on its first use stays while work written on a branch needs it, whatever an Undo
//! takes back (`docs/specs/history-semantics.md` section 14).

use annotations::{annotations, AnnotationsChange, Comment, Pin, Target};
use modeling_module::body::BodyId;
use modeling_module::persistent_data::{ModelingTransaction, SetBodyMaterial};
use modeling_module::ModelingModule;
use project::{
    fixed, Access, Admission, BranchId, Change, ChangeBuilder, DataId, DocumentId, Judged,
    LogEntry, LogKey, LogPayload, ModuleRegistry, ParticipantId, Project, ProjectSource, UserId,
    Verdict,
};
use render_setup::{kind_view, SavedView, ViewContent};
use std::collections::BTreeMap;
use std::fmt::Debug;
use uuid::Uuid;

/// Something people write into data made on first use.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Materials,
    Comments,
    Views,
    Tags,
}

/// The kinds each branch shows for itself. Tags are alike on every branch, so no merge brings them.
const OF_A_BRANCH: [Kind; 3] = [Kind::Materials, Kind::Comments, Kind::Views];

struct Fixture {
    reg: ModuleRegistry,
    document: DocumentId,
    part: DataId,
}

/// A project with an empty part on Main.
fn part() -> (Fixture, Project) {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let planned = view.create_document::<ModelingModule>(&mut cb, "/Box".try_into().unwrap());
    let (document, part) = (planned.id, planned.primary);
    project.apply_changes(cb, &reg).unwrap();
    let fixture = Fixture {
        reg,
        document,
        part,
    };
    (fixture, project)
}

/// A number from 0 to 1 that differs from name to name, for the values of what is written.
fn value(name: &str) -> f64 {
    let sum = name.bytes().fold(7_u32, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(byte.into())
    });
    f64::from(sum % 1000) / 1000.0
}

/// The body of the part that gets a material.
const BODY: BodyId = BodyId {
    step: Uuid::from_u128(1),
    seed: None,
    index: 0,
};

impl Fixture {
    /// Writes `name` as the app does, each kind in its own scope.
    fn write(&self, project: &mut Project, kind: Kind, name: &str) {
        let view = project.create_view(&self.reg).unwrap();
        match kind {
            Kind::Materials => {
                let id = materials::library_id(project);
                let mut cb = ChangeBuilder::from(&view);
                let mut material = materials::Material::new(Uuid::new_v4(), name);
                material.density = Some(1000.0 + value(name));
                material.look.base_color = [value(name), 0.5, 0.25];
                materials::plan_add(&view, id, material, &mut cb).unwrap();
                project.apply_changes_in(cb, id, &self.reg).unwrap();
            }
            Kind::Comments => {
                let change = AnnotationsChange::AddThread {
                    thread: Uuid::new_v4(),
                    pin: Pin {
                        data: self.part,
                        on: Target::Whole,
                    },
                    comment: Comment::new(project.user(), 1_766_500_000_000, name.into()),
                };
                annotations::write_change(project, &self.reg, self.document, change).unwrap();
            }
            Kind::Views => {
                let user = view.open_data_by_id::<ModelingModule>(self.part).unwrap();
                let content = ViewContent {
                    camera: SavedView {
                        target: [0.0; 3],
                        yaw: value(name) as f32,
                        pitch: 0.5,
                        roll: 0.0,
                        distance: 90.0,
                        orthographic: false,
                        window: None,
                        face_view: false,
                    },
                    lens: ViewContent::default_lens(),
                    frame: None,
                    aim: None,
                    shown: kind_view::<ModelingModule>(
                        project,
                        user.persistent,
                        user.persistent_user,
                        user.session_data,
                    )
                    .unwrap(),
                };
                let (id, _) =
                    render_setup::save_view(project, &self.reg, self.document, self.part, content)
                        .unwrap();
                render_setup::change_view(
                    project,
                    &self.reg,
                    self.document,
                    self.part,
                    render_setup::RenderSetupChange::Rename {
                        id,
                        name: name.into(),
                    },
                )
                .unwrap();
            }
            Kind::Tags => project_info::add_tags(project, &self.reg, [name.into()]).unwrap(),
        }
    }

    /// What the open branch shows of `kind`: all of each material, thread or view, by its name.
    /// The number of a thread is left out, as it counts those before it.
    fn shown(&self, project: &Project, kind: Kind) -> BTreeMap<String, String> {
        let view = project.create_view(&self.reg).unwrap();
        let entry = |name: &str, all: &dyn Debug| (name.to_string(), format!("{all:?}"));
        match kind {
            Kind::Materials => materials::library(&view, materials::library_id(project))
                .map_or_else(BTreeMap::new, |library| {
                    library.listed().map(|m| entry(&m.name, m)).collect()
                }),
            Kind::Comments => annotations(&view, self.document).map_or_else(BTreeMap::new, |all| {
                all.threads()
                    .map(|(_, thread)| entry(&thread.comments[0].text, thread))
                    .collect()
            }),
            Kind::Views => render_setup::setup(&view, self.document)
                .map_or_else(BTreeMap::new, |setup| {
                    setup.views().iter().map(|v| entry(&v.name, v)).collect()
                }),
            Kind::Tags => project_info::info(&view, project_info::info_id(project))
                .shown_tags()
                .iter()
                .map(|tag| entry(tag, tag))
                .collect(),
        }
    }

    /// The names of `kind` the open branch shows, sorted.
    fn names(&self, project: &Project, kind: Kind) -> Vec<String> {
        self.shown(project, kind).into_keys().collect()
    }

    /// Undoes the newest step of the project, after which all that still shows is as it was.
    fn undo(&self, project: &mut Project, kind: Kind) {
        let before = self.shown(project, kind);
        project.undo();
        for (name, now) in self.shown(project, kind) {
            assert_eq!(Some(&now), before.get(&name), "{kind:?} {name}");
        }
    }

    /// Gives the body the material `name`, as Accept of the Material dialog does.
    fn give(&self, project: &mut Project, name: &str) {
        let view = project.create_view(&self.reg).unwrap();
        let id = materials::library_id(project);
        let library = materials::library(&view, id).unwrap();
        let material = library.listed().find(|m| m.name == name).unwrap().id;
        let mut cb = ChangeBuilder::from(&view);
        assert!(!materials::plan_use(&view, id, material, &mut cb).unwrap());
        materials::plan_keep(project, &view, id, material, &mut cb);
        project.apply_changes_in(cb, id, &self.reg).unwrap();
        let view = project.create_view(&self.reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let part = view.open_data_by_id::<ModelingModule>(self.part).unwrap();
        let material = Some(material);
        let set = SetBodyMaterial { id: BODY, material };
        part.apply_persistent(ModelingTransaction::SetBodyMaterial(set), &mut cb);
        project.apply_changes_in(cb, self.part, &self.reg).unwrap();
    }

    /// The name of the material the body has, `None` when the library lacks it.
    fn given(&self, project: &Project) -> Option<String> {
        let view = project.create_view(&self.reg).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(self.part).unwrap();
        let material = part.persistent.stored_material(&BODY).unwrap().unwrap();
        let library = materials::library(&view, materials::library_id(project))?;
        library.get(material).map(|m| m.name.clone())
    }

    /// A project whose Main has just merged a branch that made the data of `kind` with "Red".
    fn merged(&self, project: &mut Project, kind: Kind) {
        let idea = BranchId::new();
        project.create_branch(idea, "Idea", &self.reg).unwrap();
        self.write(project, kind, "Red");
        let taken = project.heads();
        project.switch_branch(BranchId::main());
        project
            .merge_branch_at(idea, BranchId::main(), taken)
            .unwrap();
        assert_eq!(self.names(project, kind), ["Red"], "{kind:?}");
    }
}

/// How often the log of `project` creates data on its first use, the branch list aside.
fn creations(project: &Project) -> usize {
    let changes = project
        .log()
        .iter()
        .filter_map(|entry| match entry.payload() {
            LogPayload::Changes(changes) => Some(changes),
            _ => None,
        });
    let made = |change: &&Change| matches!(change, Change::EnsureData { purpose, .. } if purpose != fixed::BRANCH_LIST);
    changes.flatten().filter(made).count()
}

/// Gives each project what the other one wrote.
fn meet(a: &mut Project, b: &mut Project, reg: &ModuleRegistry) {
    let (of_a, of_b): (Vec<LogEntry>, Vec<LogEntry>) = (a.log().to_vec(), b.log().to_vec());
    a.receive(&of_b, reg);
    b.receive(&of_a, reg);
    assert_eq!(a.log().len(), b.log().len());
}

/// What `check` says of each kind, to see all of them fail at once.
fn each(kinds: &[Kind], check: impl Fn(Kind) -> (Vec<String>, Vec<&'static str>)) {
    let wrong: Vec<String> = kinds
        .iter()
        .filter_map(|kind| {
            let (shown, expected) = check(*kind);
            (shown != expected).then(|| format!("{kind:?}: {shown:?} instead of {expected:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn undoing_a_merge_keeps_what_was_written_after_it() {
    each(&OF_A_BRANCH, |kind| {
        let (f, mut project) = part();
        f.merged(&mut project, kind);
        f.write(&mut project, kind, "Glass");
        f.undo(&mut project, kind);
        f.write(&mut project, kind, "Oak");
        (f.names(&project, kind), vec!["Glass", "Oak"])
    });
}

#[test]
fn undoing_a_merge_keeps_what_another_device_wrote_after_it() {
    each(&OF_A_BRANCH, |kind| {
        let (f, mut project) = part();
        f.merged(&mut project, kind);
        let mut other = project.fork_replica(UserId::new());
        f.write(&mut other, kind, "Glass");
        meet(&mut project, &mut other, &f.reg);
        f.undo(&mut project, kind);
        meet(&mut project, &mut other, &f.reg);
        assert_eq!(f.shown(&project, kind), f.shown(&other, kind), "{kind:?}");
        (f.names(&project, kind), vec!["Glass"])
    });
}

#[test]
fn undoing_a_merge_keeps_what_another_device_wrote_at_the_same_time() {
    each(&OF_A_BRANCH, |kind| {
        let (f, mut project) = part();
        f.merged(&mut project, kind);
        let mut other = project.fork_replica(UserId::new());
        project.undo();
        f.write(&mut other, kind, "Glass");
        let written = f.shown(&other, kind)["Glass"].clone();
        meet(&mut project, &mut other, &f.reg);
        assert_eq!(f.shown(&project, kind), f.shown(&other, kind), "{kind:?}");
        assert_eq!(f.shown(&project, kind)["Glass"], written);
        (f.names(&project, kind), vec!["Glass"])
    });
}

#[test]
fn undoing_the_first_use_keeps_what_others_wrote() {
    each(
        &[Kind::Materials, Kind::Comments, Kind::Views, Kind::Tags],
        |kind| {
            let (f, mut project) = part();
            f.write(&mut project, kind, "Red");
            let mut other = project.fork_replica(UserId::new());
            f.write(&mut other, kind, "Glass");
            meet(&mut project, &mut other, &f.reg);
            // Each kind has at most one Undo that reaches it, that of the tab or of the project.
            for _ in 0..3 {
                project.undo_in(f.part);
            }
            if matches!(kind, Kind::Tags) {
                project.undo();
            }
            let kept = match kind {
                Kind::Materials | Kind::Comments => vec!["Glass", "Red"],
                Kind::Views | Kind::Tags => vec!["Glass"],
            };
            (f.names(&project, kind), kept)
        },
    );
}

#[test]
fn undoing_a_merge_keeps_what_a_branch_made_from_it_brings_later() {
    each(&OF_A_BRANCH, |kind| {
        let (f, mut project) = part();
        f.merged(&mut project, kind);
        let later = BranchId::new();
        project.create_branch(later, "Later", &f.reg).unwrap();
        f.write(&mut project, kind, "Glass");
        let taken = project.heads();
        let written = f.shown(&project, kind)["Glass"].clone();
        project.switch_branch(BranchId::main());
        project.undo();
        project
            .merge_branch_at(later, BranchId::main(), taken)
            .unwrap();
        assert_eq!(f.shown(&project, kind)["Glass"], written);
        // The other branch brings the first merge along, whose Undo counts on Main.
        (f.names(&project, kind), vec!["Glass"])
    });
}

#[test]
fn undoing_a_merge_keeps_the_data_all_branches_share() {
    let (f, mut project) = part();
    f.merged(&mut project, Kind::Tags);
    let mut other = project.fork_replica(UserId::new());
    f.write(&mut other, Kind::Tags, "Glass");
    other
        .create_branch(BranchId::new(), "Later", &f.reg)
        .unwrap();
    meet(&mut project, &mut other, &f.reg);
    project.undo();
    assert_eq!(f.names(&project, Kind::Tags), ["Glass", "Red"]);
    let branches = project.branches(&f.reg).unwrap();
    let names: Vec<_> = branches.into_iter().map(|branch| branch.name).collect();
    assert_eq!(names, ["Main", "Idea", "Later"]);
}

#[test]
fn undoing_a_merge_keeps_a_material_used_after_it() {
    let (f, mut project) = part();
    let pla = materials::built_in_named("PLA").unwrap().id;
    let use_it = |project: &mut Project| {
        let view = project.create_view(&f.reg).unwrap();
        let id = materials::library_id(project);
        let mut cb = ChangeBuilder::from(&view);
        materials::plan_use(&view, id, pla, &mut cb).unwrap();
        materials::plan_keep(project, &view, id, pla, &mut cb);
        project.apply_changes_in(cb, id, &f.reg).unwrap();
    };
    let idea = BranchId::new();
    project.create_branch(idea, "Idea", &f.reg).unwrap();
    use_it(&mut project);
    let taken = project.heads();
    project.switch_branch(BranchId::main());
    project
        .merge_branch_at(idea, BranchId::main(), taken)
        .unwrap();
    // A body of Main gets PLA, which the library lists already.
    use_it(&mut project);
    project.undo();
    assert_eq!(f.names(&project, Kind::Materials), ["PLA"]);
}

#[test]
fn comments_and_views_create_their_data_again_once_after_a_merge() {
    for kind in [Kind::Comments, Kind::Views] {
        let (f, mut project) = part();
        for name in ["Red", "Glass"] {
            f.write(&mut project, kind, name);
        }
        assert_eq!(creations(&project), 1, "{kind:?} without a merge");
        let idea = BranchId::new();
        project.create_branch(idea, "Idea", &f.reg).unwrap();
        f.write(&mut project, kind, "Oak");
        assert_eq!(creations(&project), 1, "{kind:?} on a branch");

        let (f, mut project) = part();
        f.merged(&mut project, kind);
        for name in ["Glass", "Oak"] {
            f.write(&mut project, kind, name);
        }
        assert_eq!(creations(&project), 2, "{kind:?} after a merge");
    }
}

#[test]
fn work_written_after_an_undone_merge_opens_again() {
    each(&OF_A_BRANCH, |kind| {
        let (f, mut project) = part();
        f.merged(&mut project, kind);
        f.write(&mut project, kind, "Glass");
        project.undo();
        let saved = project.to_bytes(&f.reg).unwrap();
        let before = f.shown(&project, kind);
        let mut project = Project::from_bytes(&saved, &f.reg).unwrap();
        assert_eq!(f.shown(&project, kind), before);
        f.write(&mut project, kind, "Oak");
        (f.names(&project, kind), vec!["Glass", "Oak"])
    });
}

#[test]
fn redoing_an_undone_merge_shows_everything_as_before() {
    each(&OF_A_BRANCH, |kind| {
        let (f, mut project) = part();
        f.merged(&mut project, kind);
        f.write(&mut project, kind, "Glass");
        let with = f.shown(&project, kind);
        f.undo(&mut project, kind);
        let without = f.shown(&project, kind);
        assert_eq!(f.names(&project, kind), ["Glass"], "{kind:?}");
        project.redo();
        assert_eq!(f.shown(&project, kind), with, "{kind:?}");
        project.undo();
        assert_eq!(f.shown(&project, kind), without, "{kind:?}");
        project.redo();
        (f.names(&project, kind), vec!["Glass", "Red"])
    });
}

/// Admits a guest with `access` to the project `host` and gives their copy of it.
fn guest(f: &Fixture, host: &Project, access: Access) -> (Admission, ParticipantId, Project) {
    let mut admission = Admission::new(host);
    let user = UserId::new();
    let id = admission.admit(host, user, "Alex".into(), access).unwrap();
    let mut guest = Project::for_guest(ProjectSource::uuid(host), host.root(), user);
    guest.receive(host.log(), &f.reg);
    guest.set_grant(admission.grant(id).unwrap());
    (admission, id, guest)
}

/// Hands `host` what `guest` wrote, which its check has to take.
fn hand_over(
    f: &Fixture,
    admission: &mut Admission,
    id: ParticipantId,
    guest: &Project,
    host: &mut Project,
) {
    let mut judged = Judged::default();
    for entry in guest.missing_in(host) {
        let verdict = admission.judge(id, &entry, host, &f.reg, &mut judged);
        assert_eq!(verdict, Verdict::Take, "{entry:?}");
        host.receive(std::slice::from_ref(&entry), &f.reg);
        judged.received();
    }
}

#[test]
fn undoing_a_merge_keeps_what_a_guest_wrote_after_it() {
    each(&OF_A_BRANCH, |kind| {
        let (f, mut host) = part();
        f.merged(&mut host, kind);
        let (mut admission, id, mut guest) = guest(&f, &host, Access::Edit);
        f.write(&mut guest, kind, "Glass");
        f.write(&mut guest, kind, "Oak");
        hand_over(&f, &mut admission, id, &guest, &mut host);
        f.undo(&mut host, kind);
        (f.names(&host, kind), vec!["Glass", "Oak"])
    });
}

#[test]
fn a_guest_with_a_branch_of_their_own_keeps_all_of_it_when_main_undoes_the_merge() {
    each(&OF_A_BRANCH, |kind| {
        let (f, mut host) = part();
        f.merged(&mut host, kind);
        let mine = BranchId::new();
        host.create_branch(mine, "Mine", &f.reg).unwrap();
        host.switch_branch(BranchId::main());
        let (mut admission, id, mut guest) = guest(&f, &host, Access::OwnBranch(mine));
        guest.switch_branch(mine);
        let expected = if matches!(kind, Kind::Materials) {
            // They can't write the library all branches share, and need not.
            f.give(&mut guest, "Red");
            vec!["Red"]
        } else {
            f.write(&mut guest, kind, "Glass");
            f.write(&mut guest, kind, "Oak");
            vec!["Glass", "Oak", "Red"]
        };
        hand_over(&f, &mut admission, id, &guest, &mut host);
        let written = f.shown(&guest, kind);
        host.undo();
        assert_eq!(f.names(&host, kind), [""; 0], "{kind:?} on Main");
        host.switch_branch(mine);
        assert_eq!(f.shown(&host, kind), written, "{kind:?}");
        if matches!(kind, Kind::Materials) {
            assert_eq!(f.given(&host).as_deref(), Some("Red"));
        }
        (f.names(&host, kind), expected)
    });
}

#[test]
fn a_copy_of_a_document_keeps_what_a_merge_brought_the_original() {
    let (f, mut project) = part();
    let idea = BranchId::new();
    project.create_branch(idea, "Idea", &f.reg).unwrap();
    for kind in OF_A_BRANCH {
        f.write(&mut project, kind, "Red");
    }
    f.give(&mut project, "Red");
    let taken = project.heads();
    project.switch_branch(BranchId::main());
    project
        .merge_branch_at(idea, BranchId::main(), taken)
        .unwrap();

    let mut other = project.fork_replica(UserId::new());
    let view = other.create_view(&f.reg).unwrap();
    let id = materials::library_id(&other);
    let mut cb = ChangeBuilder::from(&view);
    let copied = view.open_document(f.document).unwrap();
    materials::plan_keep_named(&other, &view, id, copied.data(), &mut cb);
    other.apply_changes_in(cb, id, &f.reg).unwrap();
    let at = "/Box (2)".try_into().unwrap();
    let document = other.duplicate_document(f.document, at, &f.reg).unwrap();
    let view = other.create_view(&f.reg).unwrap();
    let copy = Fixture {
        part: view.open_document(document).unwrap().primary(),
        document,
        reg: modules::registry(),
    };
    let copied = OF_A_BRANCH.map(|kind| copy.shown(&other, kind));

    meet(&mut project, &mut other, &f.reg);
    project.undo();
    assert_eq!(f.names(&project, Kind::Comments), [""; 0]);
    assert_eq!(f.names(&project, Kind::Views), [""; 0]);
    assert_eq!(copied, OF_A_BRANCH.map(|kind| copy.shown(&project, kind)));
    assert_eq!(copy.given(&project).as_deref(), Some("Red"));
}

#[test]
fn a_copy_of_a_body_keeps_a_deleted_material_only_a_merge_brought() {
    for into_another in [false, true] {
        let (f, mut project) = part();
        let idea = BranchId::new();
        project.create_branch(idea, "Idea", &f.reg).unwrap();
        f.write(&mut project, Kind::Materials, "Red");
        f.give(&mut project, "Red");
        // Deleted by somebody who had not seen the body take it.
        let view = project.create_view(&f.reg).unwrap();
        let id = materials::library_id(&project);
        let red = materials::library(&view, id).unwrap().materials()[0].clone();
        let mut cb = ChangeBuilder::from(&view);
        materials::plan_delete(&view, id, red.id, &mut cb).unwrap();
        project.apply_changes_in(cb, f.part, &f.reg).unwrap();
        let taken = project.heads();
        project.switch_branch(BranchId::main());
        project
            .merge_branch_at(idea, BranchId::main(), taken)
            .unwrap();

        let mut other = project.fork_replica(UserId::new());
        let view = other.create_view(&f.reg).unwrap();
        let document = if into_another {
            // As from another project whose body has the same deleted material.
            modules::copy_document(&view, f.document, |_| true, &mut other, &f.reg)
                .unwrap()
                .document
        } else {
            let mut cb = ChangeBuilder::from(&view);
            let original = view.open_document(f.document).unwrap();
            materials::plan_keep_named(&other, &view, id, original.data(), &mut cb);
            other.apply_changes_in(cb, id, &f.reg).unwrap();
            let at = "/Box (2)".try_into().unwrap();
            other.duplicate_document(f.document, at, &f.reg).unwrap()
        };
        meet(&mut project, &mut other, &f.reg);
        project.undo();
        let view = project.create_view(&f.reg).unwrap();
        let copy = Fixture {
            part: view.open_document(document).unwrap().primary(),
            document,
            reg: modules::registry(),
        };
        assert_eq!(copy.given(&project).as_deref(), Some("Red"));
        let held = materials::library(&view, id).unwrap().get(red.id).unwrap();
        assert_eq!((held.density, held.deleted), (red.density, true));
    }
}

/// Two devices write, give materials, make branches, merge them, also from an older point, undo,
/// redo and exchange what they did, all by chance. What was added on a branch always shows there,
/// and after every merge into Main is undone Main shows that and nothing else.
#[test]
fn what_was_added_on_a_branch_stays_there_in_random_histories() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for round in 0..150 {
        History::new(OF_A_BRANCH[round % 3], round % 2 == 0).play(&mut random, round);
    }
}

struct Random(u64);

impl Random {
    /// A number below `n`.
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 40).unwrap() % n
    }

    fn one_of<T: Clone>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())].clone()
    }
}

/// What somebody added on a branch, with the devices that know of it.
struct Added {
    on: BranchId,
    name: String,
    shown: String,
    known_to: [bool; 2],
}

struct History {
    f: Fixture,
    kind: Kind,
    devices: [Project; 2],
    branches: [Vec<BranchId>; 2],
    /// Points of its log each device can merge from.
    points: [Vec<Vec<LogKey>>; 2],
    added: Vec<Added>,
    /// What happened, for a failure.
    steps: Vec<String>,
}

impl History {
    /// Two devices with one project, whose Main merged the first use of `kind` when `merged`.
    fn new(kind: Kind, merged: bool) -> Self {
        let (f, made) = part();
        let mut history = Self {
            f,
            kind,
            devices: [
                made.fork_replica(UserId::new()),
                made.fork_replica(UserId::new()),
            ],
            branches: [vec![BranchId::main()], vec![BranchId::main()]],
            points: [Vec::new(), Vec::new()],
            added: Vec::new(),
            steps: Vec::new(),
        };
        if merged {
            history.fork(0, "First");
            history.add(0, "first");
            let first = history.devices[0].current_branch();
            history.devices[0].switch_branch(BranchId::main());
            let taken = history.devices[0].heads();
            history.merge(0, first, taken);
        }
        history
    }

    fn play(mut self, random: &mut Random, round: usize) {
        for step in 0..28 {
            let device = random.below(2);
            let project = &mut self.devices[device];
            self.points[device].push(project.heads());
            match random.below(13) {
                0..=3 => self.add(device, &format!("n{step:02}")),
                4 if self.branches[device].len() < 5 => self.fork(device, &format!("B{step}")),
                5 | 6 => {
                    project.switch_branch(random.one_of(&self.branches[device]));
                    self.steps.push(format!("{device} opens a branch"));
                }
                7 | 8 => {
                    let from = random.one_of(&self.branches[device]);
                    let older = random.below(3) == 0;
                    let taken = if older {
                        random.one_of(&self.points[device])
                    } else {
                        project.heads()
                    };
                    self.merge(device, from, taken);
                }
                9 => {
                    project.undo();
                    self.steps.push(format!("{device} undoes"));
                }
                10 => {
                    project.redo();
                    self.steps.push(format!("{device} redoes"));
                }
                11 => self.meet(),
                _ => {
                    let names = self.f.names(project, self.kind);
                    if matches!(self.kind, Kind::Materials) && !names.is_empty() {
                        let name = random.one_of(&names);
                        self.f.give(project, &name);
                        self.note(device, &name);
                    }
                }
            }
            self.check(round);
        }
        self.end(round);
    }

    fn fork(&mut self, device: usize, name: &str) {
        let id = BranchId::new();
        self.devices[device]
            .create_branch(id, name, &self.f.reg)
            .unwrap();
        self.branches[device].push(id);
        self.steps.push(format!("{device} makes {name}, {id:?}"));
    }

    fn add(&mut self, device: usize, name: &str) {
        self.f.write(&mut self.devices[device], self.kind, name);
        self.note(device, name);
    }

    /// Notes that `name` was added or given on the open branch of `device`.
    fn note(&mut self, device: usize, name: &str) {
        let project = &self.devices[device];
        let on = project.current_branch();
        self.steps.push(format!("{device} adds {name} on {on:?}"));
        self.added.push(Added {
            on,
            name: name.into(),
            shown: self.f.shown(project, self.kind)[name].clone(),
            known_to: [device == 0, device == 1],
        });
    }

    fn merge(&mut self, device: usize, from: BranchId, taken: Vec<LogKey>) {
        let project = &mut self.devices[device];
        let into = project.current_branch();
        if from != into {
            // One from before the branch is refused.
            let done = project.merge_branch_at(from, into, taken).is_ok();
            let step = format!("{device} merges {from:?} into {into:?}: {done}");
            self.steps.push(step);
        }
    }

    /// Both devices get what the other one did.
    fn meet(&mut self) {
        let [a, b] = &mut self.devices;
        meet(a, b, &self.f.reg);
        for added in &mut self.added {
            added.known_to = [true; 2];
        }
        let mut all = self.branches.concat();
        all.sort_unstable();
        all.dedup();
        self.branches = [all.clone(), all];
        self.steps.push("both meet".into());
    }

    /// Each device shows on its open branch what was added there, as it was added.
    fn check(&self, round: usize) {
        for (device, project) in self.devices.iter().enumerate() {
            let shown = self.f.shown(project, self.kind);
            let on = project.current_branch();
            for added in &self.added {
                if added.on == on && added.known_to[device] {
                    assert_eq!(
                        shown.get(&added.name),
                        Some(&added.shown),
                        "round {round}, {:?}, device {device}: {} after {:#?}",
                        self.kind,
                        added.name,
                        self.steps
                    );
                }
            }
        }
    }

    /// Both undo every merge into Main.
    fn end(mut self, round: usize) {
        self.meet();
        for project in &mut self.devices {
            project.switch_branch(BranchId::main());
            for _ in 0..40 {
                project.undo();
            }
        }
        self.meet();
        self.check(round);
        let what = format!("round {round}, {:?} after {:#?}", self.kind, self.steps);
        let on_main = |added: &&Added| added.on == BranchId::main();
        let mut added: Vec<_> = (self.added.iter().filter(on_main))
            .map(|added| added.name.clone())
            .collect();
        added.sort();
        added.dedup();
        let [a, b] = &self.devices;
        assert_eq!(self.f.names(a, self.kind), added, "{what}");
        assert_eq!(
            self.f.shown(a, self.kind),
            self.f.shown(b, self.kind),
            "{what}"
        );
        let saved = a.to_bytes(&self.f.reg).unwrap();
        let again = Project::from_bytes(&saved, &self.f.reg).unwrap();
        assert_eq!(
            self.f.shown(&again, self.kind),
            self.f.shown(a, self.kind),
            "{what}"
        );
    }
}
