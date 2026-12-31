//! Random projects with branches of branches, merges, deleted branches, Undo and Redo, copies,
//! peers and entries of format version 1: every way the project gets at what a branch shows at a
//! point equals a plain replay of the entries up to that point from the start.
//!
//! A failure prints its seed. `REPLAY_SEED=<n>` runs one seed, `REPLAY_SEEDS=<n>` the first n.

#[path = "common/peers.rs"]
mod peers;

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::user_data::UserChange;
use assembly_module::AssemblyModule;
use modeling_module::expression::{self, Parameter};
use modeling_module::operation::sketch::SketchChange;
use modeling_module::persistent_data::{Delete, ModelingTransaction, Reorder};
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use peers::{bracket, create, depth, line, plain_rectangle, point, sketch_edit, user, SKETCH};
use peers::{EXTRUDE, FILLET};
use project::format::{decode, encode};
use project::{
    BranchId, Change, ChangeBuilder, DataId, DocumentId, EntryKind, FolderPath, History, LogEntry,
    LogPayload, Mark, ModuleRegistry, Path, Project, ProjectSource, ProjectView, Relation,
    UserStateAt,
};
use std::collections::BTreeSet;
use uuid::Uuid;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// One random edit of the part `data`, also one that has no effect there.
fn part_edit(rng: &mut Rng, made: u128, part: &ModelingData) -> ModelingTransaction {
    let names = ["w", "h", "width"];
    let steps = [SKETCH, EXTRUDE, FILLET];
    match rng.below(10) {
        0 | 1 => ModelingTransaction::SetParameter(Parameter::new(
            *rng.pick(&names),
            *rng.pick(&["4", "5"]),
        )),
        2 => ModelingTransaction::RenameParameter {
            from: (*rng.pick(&names)).into(),
            to: (*rng.pick(&names)).into(),
        },
        3 => {
            let name = *rng.pick(&names);
            ModelingTransaction::DeleteParameter {
                name: name.into(),
                value: expression::parameter_literal(name, part.parameters()),
                settled: None,
            }
        }
        4 | 5 => depth(*rng.pick(&[6.0, 8.0, 12.0])),
        6 => sketch_edit(SketchChange::DeleteEntity {
            id: line(rng.below(4) as u128),
        }),
        7 => sketch_edit(SketchChange::MovePoint {
            id: point(2),
            pos: modeling_module::operation::sketch::Point2D::new(50.0, *rng.pick(&[20.0, 30.0])),
        }),
        8 => ModelingTransaction::Reorder(Reorder {
            id: *rng.pick(&steps),
            before: *rng.pick(&[None, Some(SKETCH), Some(FILLET)]),
            folder: None,
        }),
        _ if rng.below(3) == 0 => ModelingTransaction::Delete(Delete {
            id: *rng.pick(&steps),
            name: String::new(),
        }),
        _ => create(Uuid::from_u128(2000 + made), "Sketch", plain_rectangle()),
    }
}

type ModelingData = modeling_module::persistent_data::PersistentData;

/// The project a random run writes on, with its peer.
struct World {
    reg: ModuleRegistry,
    rng: Rng,
    made: u128,
}

impl World {
    fn edit(&mut self, project: &mut Project) {
        self.made += 1;
        let view = project.create_view(&self.reg).unwrap();
        let mut ids: Vec<DataId> = view.data_ids().collect();
        ids.sort();
        if ids.is_empty() {
            return;
        }
        let id = *self.rng.pick(&ids);
        let mut cb = ChangeBuilder::from(&view);
        if let Some(part) = view.open_data_by_id::<ModelingModule>(id) {
            for _ in 0..=self.rng.below(2) {
                let args = part_edit(&mut self.rng, self.made, part.persistent);
                for args in part.persistent.settled(vec![args]) {
                    part.apply_persistent(args, &mut cb);
                }
            }
        } else if let Some(assembly) = view.open_data_by_id::<AssemblyModule>(id) {
            let instances = assembly.persistent.instances();
            let args = if instances.is_empty() || self.rng.below(3) > 0 {
                AssemblyTransaction::AddInstance(Instance {
                    id: Uuid::from_u128(self.made),
                    source: *self.rng.pick(&ids),
                    target: InstanceTarget::Whole,
                    name: String::new(),
                    number: 1,
                    placement: Placement::default(),
                    grounded: false,
                    expressions: Default::default(),
                    overrides: Default::default(),
                    flexible: None,
                    origin: None,
                })
            } else {
                AssemblyTransaction::RemoveInstance(self.rng.pick(instances).id)
            };
            assembly.apply_persistent(args, &mut cb);
        }
        let _ = if self.rng.below(3) == 0 {
            project.apply_changes(cb, &self.reg)
        } else {
            project.apply_changes_in(cb, id, &self.reg)
        };
    }

    fn arrange(&mut self, project: &mut Project) {
        let view = project.create_view(&self.reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let path = |text: &str| Path::new(text.into()).unwrap();
        let mut documents: Vec<DocumentId> = view.documents().map(|d| d.id).collect();
        documents.sort();
        match self.rng.below(9) {
            0 | 1 => {
                let at = *self.rng.pick(&["/Top", "/Parts/Top", "/Side"]);
                let _ = view.create_document::<AssemblyModule>(&mut cb, at.try_into().unwrap());
            }
            2 => {
                let at = *self.rng.pick(&["/Plate", "/Parts/Pin"]);
                let _ = view.create_document::<ModelingModule>(&mut cb, at.try_into().unwrap());
            }
            3 if !documents.is_empty() => {
                let copied = *self.rng.pick(&documents);
                let to = path(self.rng.pick(&["/Copy", "/Parts/Copy"]));
                let _ = project.duplicate_document(copied, to, &self.reg);
                return;
            }
            4 if documents.len() > 2 => {
                let document = view.open_document(*self.rng.pick(&documents)).unwrap();
                document.delete(&mut cb);
            }
            5 if !documents.is_empty() => {
                let document = view.open_document(*self.rng.pick(&documents)).unwrap();
                document.rename(&mut cb, self.rng.pick(&["Plate", "Pin"]));
            }
            6 if !documents.is_empty() => {
                let document = view.open_document(*self.rng.pick(&documents)).unwrap();
                let _ = document.move_to_folder(&mut cb, FolderPath::Path(path("/Parts")));
            }
            7 => {
                let _ = view.move_folder(&mut cb, &path("/Parts"), path("/Old"));
            }
            8 => view.delete_folder(&mut cb, &path("/Old")),
            _ => return,
        }
        let _ = project.apply_changes(cb, &self.reg);
    }

    fn user_state(&mut self, project: &mut Project) {
        let view = project.create_view(&self.reg).unwrap();
        let Some(id) = view
            .data_ids()
            .find(|id| view.open_data_by_id::<AssemblyModule>(*id).is_some())
        else {
            return;
        };
        let mut cb = ChangeBuilder::from(&view);
        let hidden = UserChange::SetHidden(Uuid::from_u128(self.made), self.rng.below(2) == 0);
        view.open_data_by_id::<AssemblyModule>(id)
            .unwrap()
            .apply_persistent_user(hidden, &mut cb);
        project.apply_user_state(cb, &self.reg).unwrap();
    }

    fn step(&mut self, project: &mut Project) {
        let scope = self.rng.below(3) > 0;
        let view = project.create_view(&self.reg).unwrap();
        let mut ids: Vec<DataId> = view.data_ids().collect();
        ids.sort();
        let Some(id) = (!ids.is_empty()).then(|| *self.rng.pick(&ids)) else {
            return project.undo();
        };
        match (self.rng.below(3) > 0, scope) {
            (true, false) => project.undo(),
            (false, false) => project.redo(),
            (true, true) => project.undo_in(id),
            (false, true) => project.redo_in(id),
        }
    }

    fn branch(&mut self, project: &mut Project) {
        let all: Vec<BranchId> = project
            .branches(&self.reg)
            .unwrap()
            .iter()
            .map(|branch| branch.id)
            .collect();
        if all.is_empty() {
            return project.open_branch(BranchId::main());
        }
        let picked = *self.rng.pick(&all);
        let past = {
            let log = project.log();
            log[log.len() - 1 - self.rng.below(log.len().min(12))].key()
        };
        let taken = if self.rng.below(2) == 0 {
            project.heads()
        } else {
            project.heads_at(past)
        };
        let open = project.current_branch();
        match self.rng.below(12) {
            0..=3 if all.len() < 6 => {
                self.made += 1;
                let name = format!("Branch {}", self.made);
                let _ = project.create_branch_at(BranchId::new(), &name, picked, taken, &self.reg);
            }
            4 | 5 => {
                let _ = project.merge_branch_at(picked, open, taken);
            }
            6 => {
                let _ = project.delete_branch(picked, &self.reg);
            }
            7 => {
                let _ = project.keep_branch(picked, &self.reg);
            }
            // A merge into a branch other than the open one, as an entry can hold it.
            8 if picked != open => project.merge_branch(open, picked),
            9 => project.switch_branch(picked),
            _ => project.open_branch(picked),
        }
    }

    fn act(&mut self, project: &mut Project, branches: &mut Vec<BranchId>) {
        match self.rng.below(16) {
            0..=5 => self.edit(project),
            6..=8 => self.arrange(project),
            9 => self.user_state(project),
            10..=12 => self.step(project),
            _ => self.branch(project),
        }
        if !branches.contains(&project.current_branch()) {
            branches.push(project.current_branch());
        }
    }

    /// Entries as a build of format version 1 wrote them, on branches of its own.
    fn old_part(&mut self, project: &mut Project, merges: bool) {
        project.write_as_version_1(true);
        for _ in 0..12 {
            match self.rng.below(8) {
                0..=2 => self.edit(project),
                3 | 4 => {
                    let view = project.create_view(&self.reg).unwrap();
                    let mut cb = ChangeBuilder::from(&view);
                    let _ = view
                        .create_document::<AssemblyModule>(&mut cb, "/Old top".try_into().unwrap());
                    let _ = project.apply_changes(cb, &self.reg);
                }
                5 | 6 => self.step(project),
                _ if merges => {
                    let open = project.current_branch();
                    let other = BranchId::from_uuid(Uuid::from_u128(77));
                    if open == other {
                        project.merge_branch(other, BranchId::main());
                        project.switch_branch(BranchId::main());
                    } else {
                        project.merge_branch(open, other);
                        project.switch_branch(other);
                    }
                }
                _ => project.reset_session(),
            }
        }
        project.write_as_version_1(false);
        project.reset_session();
    }
}

/// A project of 45 random actions and those of a peer, with every branch it had.
fn random_project(seed: u64) -> (ModuleRegistry, Project, Vec<BranchId>) {
    let mut world = World {
        reg: modules::registry(),
        rng: Rng(seed),
        made: 0,
    };
    let mut project = bracket(&world.reg).project;
    let mut branches = vec![BranchId::main()];
    if seed % 3 == 1 {
        world.old_part(&mut project, seed.is_multiple_of(2));
        branches.push(BranchId::from_uuid(Uuid::from_u128(77)));
    }
    let mut peer = project.fork_replica(user(2));
    for _ in 0..45 {
        let on_peer = world.rng.below(3) == 0;
        let at = if on_peer { &mut peer } else { &mut project };
        world.act(at, &mut branches);
        if world.rng.below(8) == 0 {
            project.receive(peer.log(), &world.reg);
            peer.receive(project.log(), &world.reg);
        }
    }
    project.receive(peer.log(), &world.reg);
    (world.reg, project, branches)
}

/// Everything a view shows, with what it says of entries that could not apply.
fn shown(view: &ProjectView) -> (serde_json::Value, String) {
    let json = serde_json::to_value(view).expect("a view serializes");
    (json, format!("{:?}", view.reports()))
}

/// What a replay of the whole log of `project` from the start shows on the branch it is on.
fn plain(project: &Project, reg: &ModuleRegistry) -> ProjectView {
    let fresh = project.fork_replica(project.user());
    fresh.create_view(reg).expect("registered")
}

/// The data a view shows `root` to read, itself included.
fn reach(view: &ProjectView, root: DataId) -> BTreeSet<DataId> {
    let mut reached = BTreeSet::new();
    let mut pending = vec![root];
    while let Some(data) = pending.pop() {
        if reached.insert(data) {
            pending.extend(view.references(data));
        }
    }
    reached
}

/// What a branch shows after each entry by plain replays, with a name for failures.
struct Shown {
    branch: BranchId,
    views: Vec<ProjectView>,
    context: String,
}

/// Checks what `history` says of the branch `shown` and the data `all` branches ever showed
/// against the plain views of the branches after each entry.
fn check_history(history: &History, shown: &Shown, shows: &[Shown], all: &BTreeSet<DataId>) {
    let Shown {
        branch,
        views,
        context,
    } = shown;
    for (position, view) in views.iter().enumerate() {
        for data in all {
            assert_eq!(
                history.holds_on(position, *data, *branch),
                view.owner_of(*data).is_some(),
                "{context}: whether a document holds {data:?} after entry {position}"
            );
        }
        let entry = history.entry(position).expect("an entry per view");
        if entry.branch == Some(*branch) {
            let before = position.checked_sub(1).map(|p| &views[p]);
            check_names(history, position, before, view, context);
        }
    }
    let merges = merges_in_effect(history);
    for root in all {
        assert_eq!(
            history.marks_on(*root, *branch),
            expected_marks(history, shows, &merges, *root, *branch),
            "{context}: the marks of {root:?}"
        );
    }
}

/// Checks the names the row of the entry at `position` calls documents by.
fn check_names(
    history: &History,
    position: usize,
    before: Option<&ProjectView>,
    after: &ProjectView,
    context: &str,
) {
    let EntryKind::Edit { changes, .. } = &history.entry(position).unwrap().kind else {
        return;
    };
    let name_in = |view: &ProjectView, id: DocumentId| {
        let document = view.open_document(id)?;
        document.path().map(|path| path.get_name().into_owned())
    };
    for (change, described) in history.changes(position).iter().zip(changes) {
        let (verb, id) = match change {
            Change::DeleteDocument(id) => ("Delete", *id),
            Change::MoveDocument { id, .. } => ("Move", *id),
            Change::DuplicateDocument { source, .. } => ("Duplicate", *source),
            _ => continue,
        };
        let name = name_in(after, id).or_else(|| name_in(before?, id));
        let name = name.unwrap_or_else(|| "Untitled".into());
        assert_eq!(
            described.label,
            format!("{verb} {name}"),
            "{context}: the row of entry {position}"
        );
    }
}

/// A merge from the first branch into the second, by the clock of its entry.
type Merge = (BranchId, BranchId, u64);

/// The merges in effect after each entry, each time read from all entries up to it.
fn merges_in_effect(history: &History) -> Vec<Vec<Merge>> {
    let entries = history.entries();
    let in_effect = |merge: usize, end: usize| {
        let last = entries[..=end].iter().rev().find_map(|e| match e.kind {
            EntryKind::Undo { target } if target == Some(merge) => Some(false),
            EntryKind::Redo { target } if target == Some(merge) => Some(true),
            _ => None,
        });
        last.unwrap_or(true)
    };
    let up_to = |end: usize| {
        let merges = entries[..=end].iter().enumerate();
        let merges = merges.filter_map(|(at, entry)| match entry.kind {
            EntryKind::Merge { from, into, .. } if in_effect(at, end) => {
                Some((from, into, entry.key.lamport))
            }
            _ => None,
        });
        merges.collect()
    };
    (0..entries.len()).map(up_to).collect()
}

/// Whether `merges` before the clock `end` brought an edit at the clock `edit` of `from` to
/// `into`, also by way of other branches.
fn is_brought(merges: &[Merge], edit: u64, from: BranchId, into: BranchId, end: u64) -> bool {
    let mut merges_into = merges.iter().filter(|merge| merge.1 == into);
    merges_into.any(|&(source, _, at)| {
        edit < at && at < end && (source == from || is_brought(merges, edit, from, source, at))
    })
}

/// The marks of `root` on `branch` as [`History::marks_on`] describes them, each worked out alone
/// from the entries, the plain views `shows` and the `merges` in effect after each entry.
fn expected_marks(
    history: &History,
    shows: &[Shown],
    merges: &[Vec<Merge>],
    root: DataId,
    branch: BranchId,
) -> Vec<Mark> {
    let entries = history.entries();
    let merges_here =
        |at: usize| matches!(entries[at].kind, EntryKind::Merge { into, .. } if into == branch);
    let first_bringing = |edit: usize, wanted: bool| {
        (0..entries.len()).find(|&at| {
            matches!(entries[at].kind, EntryKind::Merge { undone, .. } if undone != wanted)
                && merges_here(at)
                && entries[at].branch == Some(branch)
                && history.brought(at).contains(&edit)
        })
    };
    let mark = |position: usize| {
        let entry = &entries[position];
        let via = first_bringing(position, true).or_else(|| first_bringing(position, false));
        let target = match entry.kind {
            EntryKind::Undo { target } | EntryKind::Redo { target } => Some(target?),
            _ => None,
        };
        let of = target.unwrap_or(position);
        let is_edit = matches!(entries[of].kind, EntryKind::Edit { .. });
        let writer = entry.branch.expect("every session starts");
        let counts = if writer == branch {
            is_edit || target.is_some() || merges_here(of)
        } else {
            let edited = entries[of].key.lamport;
            via.is_some()
                || target.is_some()
                    && is_edit
                    && is_brought(&merges[position], edited, writer, branch, u64::MAX)
        };
        if !counts {
            return None;
        }
        let changed: BTreeSet<DataId> = if is_edit {
            entry.data.clone()
        } else {
            let brought = history.brought(of).iter();
            brought
                .flat_map(|&edit| entries[edit].data.clone())
                .collect()
        };
        let views = &shows.iter().find(|shown| shown.branch == writer)?.views;
        let around = position.saturating_sub(1)..=position;
        let read: BTreeSet<DataId> = around.flat_map(|p| reach(&views[p], root)).collect();
        let relation = if changed.contains(&root) {
            Relation::Direct
        } else if !changed.is_disjoint(&read) {
            Relation::Component
        } else if writer == branch && merges_here(of) {
            Relation::Other
        } else {
            return None;
        };
        Some(Mark {
            position,
            relation,
            via,
        })
    };
    (0..entries.len()).filter_map(mark).collect()
}

fn check(seed: u64) {
    let (reg, project, branches) = random_project(seed);
    check_project(&format!("seed {seed}"), &reg, &project, &branches);
}

/// Checks what `project` shows on each of `branches` after each entry against plain replays.
fn check_project(name: &str, reg: &ModuleRegistry, project: &Project, branches: &[BranchId]) {
    let shows = check_going_on(name, reg, project, branches);
    for Shown {
        branch,
        views,
        context,
    } in &shows
    {
        for (position, (entry, view)) in sorted_log(project).iter().zip(views).enumerate() {
            let point = project
                .view_right_after(reg, *branch, entry.key())
                .expect("registered");
            assert_eq!(
                shown(&point),
                shown(view),
                "{context}: the view of {position}"
            );
            for state in [UserStateAt::Present, UserStateAt::Point] {
                let copy = project
                    .read_only_on(reg, *branch, Some(entry.key()), state)
                    .expect("registered");
                let went_on = copy.create_view(reg).expect("registered");
                assert_eq!(
                    shown(&went_on),
                    shown(&plain(&copy, reg)),
                    "{context}: the copy at {position} with the user state of {state:?}"
                );
            }
        }
        // Points looked at out of order, each going on from the one before or starting over.
        let log = sorted_log(project);
        for step in 1..=log.len() {
            let position = step * 7 % log.len();
            let point = project
                .view_right_after(reg, *branch, log[position].key())
                .expect("registered");
            let view = &views[position];
            assert_eq!(
                shown(&point),
                shown(view),
                "{context}: jumping to {position}"
            );
        }
    }
    check_timeline(reg, project, &shows);
}

fn sorted_log(project: &Project) -> Vec<LogEntry> {
    let mut log = project.log().to_vec();
    log.sort_by_key(LogEntry::key);
    log
}

/// Checks a project that takes the entries of `project` one by one and goes on from its replay
/// where it can against plain replays, and gives what those show.
fn check_going_on(
    name: &str,
    reg: &ModuleRegistry,
    project: &Project,
    branches: &[BranchId],
) -> Vec<Shown> {
    let log = sorted_log(project);
    let go_on = |(of, branch): (usize, &BranchId)| {
        let context = format!("{name}, branch {of}");
        let mut follower = Project::for_guest(project.uuid(), project.root(), project.user());
        follower.switch_branch(*branch);
        let mut views = Vec::new();
        for (position, entry) in log.iter().enumerate() {
            follower.write_unchecked(entry.clone());
            let view = plain(&follower, reg);
            let went_on = follower.create_view(reg).expect("registered");
            assert_eq!(
                shown(&went_on),
                shown(&view),
                "{context}: going on to entry {position}"
            );
            views.push(view);
        }
        Shown {
            branch: *branch,
            views,
            context,
        }
    };
    branches.iter().enumerate().map(go_on).collect()
}

/// Checks the timeline of `project` against what its branches show after each entry.
fn check_timeline(reg: &ModuleRegistry, project: &Project, shows: &[Shown]) {
    let history = project.history(reg).expect("registered");
    let views = shows.iter().flat_map(|shown| &shown.views);
    let all: BTreeSet<DataId> = views.flat_map(ProjectView::data_ids).collect();
    for shown in shows {
        check_history(&history, shown, shows, &all);
    }
}

fn add_part(project: &mut Project, reg: &ModuleRegistry, path: &str) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let _ = view.create_document::<ModelingModule>(&mut cb, path.try_into().unwrap());
    project.apply_changes(cb, reg).unwrap();
}

#[test]
fn a_branch_lacks_what_its_writer_had_not_seen() {
    let reg = modules::registry();
    let mut project = bracket(&reg).project;
    let mut peer = project.fork_replica(user(2));
    add_part(&mut project, &reg, "/Unseen");
    for name in ["/One", "/Two", "/Three"] {
        add_part(&mut peer, &reg, name);
    }
    let tall = BranchId::new();
    peer.create_branch(tall, "Tall", &reg).unwrap();
    project.receive(peer.log(), &reg);
    check_project("unseen", &reg, &project, &[BranchId::main(), tall]);
}

#[test]
fn undoing_and_restoring_a_merge_changes_its_branch() {
    let reg = modules::registry();
    let mut project = bracket(&reg).project;
    let (main, tall) = (BranchId::main(), BranchId::new());
    project.create_branch(tall, "Tall", &reg).unwrap();
    add_part(&mut project, &reg, "/Tall");
    project.open_branch(main);
    let taken = project.heads();
    project.merge_branch_at(tall, main, taken).unwrap();
    project.undo();
    project.redo();
    add_part(&mut project, &reg, "/Low");
    project.undo();
    project.undo();
    check_project("restored", &reg, &project, &[main, tall]);
}

#[test]
fn the_rows_after_a_rename_use_the_new_name() {
    let reg = modules::registry();
    let mut project = bracket(&reg).project;
    let (main, tall) = (BranchId::main(), BranchId::new());
    project.create_branch(tall, "Tall", &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let document = view.documents().next().unwrap();
    let mut cb = ChangeBuilder::from(&view);
    document.rename(&mut cb, "Clamp");
    project.apply_changes(cb, &reg).unwrap();
    let mut cb = ChangeBuilder::from(&project);
    document.delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let history = project.history(&reg).unwrap();
    assert_eq!(history.entries().last().unwrap().label, "Delete Clamp");
    check_project("renamed", &reg, &project, &[main, tall]);
}

#[test]
fn undoing_a_merge_into_another_branch_changes_the_branches_that_took_it() {
    let reg = modules::registry();
    let mut project = bracket(&reg).project;
    let (main, tall, wide) = (BranchId::main(), BranchId::new(), BranchId::new());
    project.create_branch(wide, "Wide", &reg).unwrap();
    project.open_branch(main);
    project.create_branch(tall, "Tall", &reg).unwrap();
    add_part(&mut project, &reg, "/Tall");
    project.open_branch(main);

    let mut peer = project.fork_replica(user(2));
    peer.merge_branch(tall, wide);
    project.receive(peer.log(), &reg);
    let taken = project.heads();
    project.merge_branch_at(wide, main, taken).unwrap();
    let shown = |project: &Project| project.create_view(&reg).unwrap().documents().count();
    assert_eq!(shown(&project), 2);
    peer.receive(project.log(), &reg);
    peer.undo();
    project.receive(peer.log(), &reg);
    assert_eq!(shown(&project), 1);
    check_project("undone", &reg, &project, &[main, tall, wide]);
}

/// `project` loaded from its file after `write` edited the JSON of each entry, as by hand.
fn rewritten(
    project: &Project,
    reg: &ModuleRegistry,
    write: impl Fn(&mut serde_json::Value),
) -> Project {
    let body = decode(&project.to_bytes(reg).unwrap()).unwrap();
    let mut body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    body["log"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .for_each(write);
    let bytes = encode(&serde_json::to_vec(&body).unwrap());
    Project::from_bytes(&bytes, reg).unwrap()
}

#[test]
fn a_copy_that_took_a_later_entry_changes_with_it() {
    let reg = modules::registry();
    let mut project = bracket(&reg).project;
    let (main, tall) = (BranchId::main(), BranchId::new());
    let view = project.create_view(&reg).unwrap();
    let bracket = view.documents().next().unwrap().id;
    project.create_branch(tall, "Tall", &reg).unwrap();
    let mut peer = project.fork_replica(user(2));
    project.open_branch(main);
    let copy = Path::new("/Copy".into()).unwrap();
    project.duplicate_document(bracket, copy, &reg).unwrap();

    peer.open_branch(tall);
    add_part(&mut peer, &reg, "/One");
    let view = peer.create_view(&reg).unwrap();
    let part = view.open_document(bracket).unwrap().primary();
    let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    part.apply_persistent(depth(8.0), &mut cb);
    peer.apply_changes(cb, &reg).unwrap();
    let later = peer.log().last().unwrap().key();
    project.receive(peer.log(), &reg);
    // No file with such an entry loads.
    let mut edited = Project::for_guest(project.uuid(), project.root(), project.user());
    for entry in project.log() {
        let mut payload = entry.payload().clone();
        if let LogPayload::Changes(changes) = &mut payload {
            if let [Change::DuplicateDocument { branch, taken, .. }] = &mut changes[..] {
                (*branch, *taken) = (tall, vec![later]);
            }
        }
        let seen = entry.seen().map(<[_]>::to_vec);
        edited.write_unchecked(LogEntry::new(entry.key(), 0, entry.scope(), seen, payload));
    }
    let copied = edited.log().iter().find(|entry| {
        matches!(entry.payload(), LogPayload::Changes(changes)
            if matches!(changes[..], [Change::DuplicateDocument { .. }]))
    });
    assert!(copied.unwrap().key() < later);
    // The project holds the later entry at every point, so its points show more than a replay of
    // the entries up to them.
    let shows = check_going_on("a later entry", &reg, &edited, &[main, tall]);
    check_timeline(&reg, &edited, &shows);
}

#[test]
fn a_merge_with_what_it_took_in_an_old_log_replays_the_old_way() {
    let reg = modules::registry();
    let mut project = bracket(&reg).project;
    let (main, tall) = (BranchId::main(), BranchId::new());
    project.create_branch(tall, "Tall", &reg).unwrap();
    project.open_branch(main);
    let view = project.create_view(&reg).unwrap();
    let scope = view.data_ids().next().unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let _ = view.create_document::<ModelingModule>(&mut cb, "/Low".try_into().unwrap());
    project.apply_changes_in(cb, scope, &reg).unwrap();
    project.merge_branch(main, tall);
    project.undo_in(scope);
    let old = rewritten(&project, &reg, |entry| {
        entry.as_object_mut().unwrap().remove("seen");
    });
    assert!(old.log().iter().any(|entry| {
        matches!(entry.payload(), LogPayload::MergeBranch { taken, .. } if taken.is_some())
    }));
    check_project("an old log", &reg, &old, &[main, tall]);
}

/// Runs the seeds from `first` on that no other part runs, `count` of them.
fn check_part(part: u64, parts: u64) {
    let read = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    if let Some(seed) = read("REPLAY_SEED") {
        if seed % parts == part {
            check(seed);
        }
        return;
    }
    for seed in (part..read("REPLAY_SEEDS").unwrap_or(24)).step_by(parts as usize) {
        check(seed);
    }
}

macro_rules! parts {
    ($($name:ident $part:literal),*) => {
        $(
            #[test]
            fn $name() {
                check_part($part, 12);
            }
        )*
    };
}

parts!(
    branches_replay_exactly_00 0,
    branches_replay_exactly_01 1,
    branches_replay_exactly_02 2,
    branches_replay_exactly_03 3,
    branches_replay_exactly_04 4,
    branches_replay_exactly_05 5,
    branches_replay_exactly_06 6,
    branches_replay_exactly_07 7,
    branches_replay_exactly_08 8,
    branches_replay_exactly_09 9,
    branches_replay_exactly_10 10,
    branches_replay_exactly_11 11
);
