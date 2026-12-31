//! Random logs, to compare what a project that keeps its replays shows with what a replay from the
//! start does, and what two builds of the project crate show of the same logs.
//!
//! It checks the same few logs each time. `DIFF_SECONDS=<n>` goes on for that long and
//! `DIFF_SEED=<n>` starts elsewhere. For two builds, run one with `DIFF_WRITE=<folder>`, which
//! writes each log with what it shows, and the other with `DIFF_READ=<folder>`, which compares.
//! The logs that went wrong are written to the folder for temporary files in `target`.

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
use project::{
    Access, BranchId, Change, ChangeBuilder, DataId, Denial, DocumentId, FolderPath, Follower,
    LogEntry, LogKey, LogPayload, ModuleRegistry, Path, Project, ProjectSource, ProjectView,
    SessionId, UserId,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};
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

fn hash(text: &str) -> String {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Everything a view shows, with what it says of entries that could not apply.
fn shown(view: &ProjectView) -> String {
    let json = serde_json::to_value(view).expect("a view serializes");
    let purposes: BTreeMap<DataId, String> = view
        .data_ids()
        .filter_map(|id| Some((id, view.purpose_of(id)?.to_owned())))
        .collect();
    format!("{json} {:?} {purposes:?}", view.reports())
}

fn times(project: &Project, view: &ProjectView, reg: &ModuleRegistry) -> String {
    let times: BTreeMap<_, _> = project.document_edit_times(view, reg).into_iter().collect();
    format!("{times:?}")
}

/// What the kept replays serve, of the branch `project` is put on.
fn at_tip(
    project: &mut Project,
    branch: BranchId,
    order: u64,
    reg: &ModuleRegistry,
) -> Vec<(String, String)> {
    let open = project.current_branch();
    let mut lines = Vec::new();
    let of_view = project
        .create_view_at(reg, branch, u64::MAX)
        .expect("registered");
    for n in 0..3 {
        match (n + order) % 3 {
            0 => {
                let view = project
                    .create_view_at(reg, branch, u64::MAX)
                    .expect("registered");
                lines.push(("tip".to_string(), shown(&view)));
            }
            1 => lines.push((
                "review".to_string(),
                format!("{:?}", project.review_items(reg, branch)),
            )),
            _ => {
                // Parks the session and takes it back, writes nothing.
                project.switch_branch(branch);
                lines.push(("times".to_string(), times(project, &of_view, reg)));
                project.switch_branch(open);
            }
        }
    }
    lines.sort();
    lines
}

/// What this build shows of `project` on `branches`, a line per question.
fn describe(
    project: &mut Project,
    branches: &[BranchId],
    seed: u64,
    reg: &ModuleRegistry,
) -> Vec<(String, String)> {
    let mut rng = Rng(seed);
    let keys: Vec<LogKey> = project.log().iter().map(LogEntry::key).collect();
    let mut lines: Vec<(String, String)> = Vec::new();
    lines.push(("root".into(), format!("{:?}", project.recorded_root())));
    for (n, branch) in branches.iter().enumerate() {
        let of = |what: &str| format!("branch {n} {what}");
        for (what, text) in at_tip(project, *branch, 0, reg) {
            lines.push((of(&what), text));
        }
        for _ in 0..2 {
            let key = *rng.pick(&keys);
            let view = project
                .create_view_at(reg, *branch, key.lamport)
                .expect("registered");
            lines.push((of(&format!("at clock {}", key.lamport)), shown(&view)));
            let mut heads = project.heads_at(key);
            if rng.below(3) == 0 {
                heads = vec![key];
            }
            let view = project
                .view_at_history(reg, *branch, &heads, user(1))
                .expect("registered");
            lines.push((
                of(&format!("at history {key:?} {}", heads.len())),
                shown(&view),
            ));
            let view = project
                .view_right_after(reg, *branch, key)
                .expect("registered");
            lines.push((of(&format!("right after {key:?}")), shown(&view)));
        }
        lines.push((
            of("lost"),
            format!("{:?}", project.lost_edits(reg, *branch)),
        ));
        lines.push((
            of("applied"),
            format!("{:?}", project.applied_changes(reg, *branch)),
        ));
        project.switch_branch(*branch);
        let from = *rng.pick(branches);
        lines.push((of("branches"), format!("{:?}", project.branches(reg))));
        lines.push((
            of("unmerged"),
            format!("{:?}", project.unmerged_changes(reg, from)),
        ));
        if n == 0 {
            let proposal = project.propose_merge(reg, from);
            let proposal = proposal.map(|p| {
                let result = p.result().create_view(reg).expect("registered");
                let source = p.source().create_view(reg).expect("registered");
                format!(
                    "{:?} {:?} {} {}",
                    p.items(),
                    p.brings(reg),
                    shown(&result),
                    shown(&source)
                )
            });
            lines.push((of("proposal"), format!("{proposal:?}")));
            let history = project.history(reg).expect("registered");
            lines.push((of("history"), format!("{:?}", history.entries())));
            let view = project.create_view(reg).expect("registered");
            let data: BTreeSet<DataId> = view.data_ids().collect();
            let marks: Vec<_> = data
                .iter()
                .take(4)
                .map(|data| history.marks_on(*data, *branch))
                .collect();
            lines.push((of("marks"), format!("{marks:?}")));
        }
    }
    lines
}

/// The project holding just `log`, in its order, without anything kept.
fn rebuilt(uuid: Uuid, root: Uuid, log: &[LogEntry]) -> Project {
    let mut project = Project::for_guest(uuid, root, user(1));
    project.set_access(Access::Edit);
    for entry in log {
        project.write_unchecked(entry.clone());
    }
    project
}

type Counts = BTreeMap<String, usize>;

struct Out {
    file: Option<std::io::BufWriter<std::fs::File>>,
    counts: Counts,
    logs: usize,
    stale: BTreeSet<&'static str>,
}

impl Out {
    fn count(&mut self, what: &str, n: usize) {
        *self.counts.entry(what.into()).or_default() += n;
    }

    /// Writes the log of `project` with what this build shows of it.
    fn case(&mut self, name: &str, project: &Project, branches: &[BranchId], reg: &ModuleRegistry) {
        self.logs += 1;
        for entry in project.log() {
            let what = match entry.payload() {
                LogPayload::Changes(changes) => {
                    if changes.iter().any(|c| matches!(c, Change::Resolve { .. })) {
                        "resolves"
                    } else if changes
                        .iter()
                        .any(|c| matches!(c, Change::DuplicateDocument { .. }))
                    {
                        "duplicates"
                    } else {
                        "changes"
                    }
                }
                LogPayload::UserState(_) => "user states",
                LogPayload::Undo => "undos",
                LogPayload::Redo => "redos",
                LogPayload::NewSession { .. } => "starts",
                LogPayload::Checkpoint(_) => "checkpoints",
                LogPayload::MergeBranch { taken: None, .. } => "imports of version 1",
                LogPayload::MergeBranch { .. } => "imports",
            };
            self.count(what, 1);
        }
        let by_key: BTreeSet<LogKey> = project.log().iter().map(LogEntry::key).collect();
        let in_order = by_key
            .iter()
            .copied()
            .eq(project.log().iter().map(LogEntry::key));
        self.count("logs out of order", usize::from(!in_order));
        let Some(file) = &mut self.file else {
            return;
        };
        let seed = self.logs as u64;
        let mut again = rebuilt(project.uuid(), project.root(), project.log());
        let lines = describe(&mut again, branches, seed, reg);
        let lines: Vec<_> = lines
            .iter()
            .map(|(what, text)| (what, hash(text)))
            .collect();
        let case = serde_json::json!({
            "name": name, "uuid": project.uuid(), "root": project.root(), "seed": seed,
            "branches": branches.iter().map(|b| b.uuid()).collect::<Vec<_>>(),
            "log": serde_json::to_string(project.log()).expect("a log serializes"),
            "lines": lines,
        });
        use std::io::Write;
        writeln!(file, "{case}").expect("the folder is writable");
    }
}

/// The changes the next Undo of `session` in `scope` would reach, or the next Redo.
fn next_step(
    log: &[LogEntry],
    session: SessionId,
    scope: Option<DataId>,
    redo: bool,
) -> Option<&LogPayload> {
    let mut own: Vec<&LogEntry> = log
        .iter()
        .filter(|entry| entry.key().session == session && entry.scope() == scope)
        .collect();
    own.sort_by_key(|entry| entry.key());
    let (mut done, mut undone) = (Vec::new(), Vec::new());
    for entry in own {
        match entry.payload() {
            LogPayload::Changes(_) | LogPayload::MergeBranch { .. } => {
                done.push(entry.payload());
                undone.clear();
            }
            LogPayload::Undo => undone.extend(done.pop()),
            LogPayload::Redo => done.extend(undone.pop()),
            _ => {}
        }
    }
    if redo { undone } else { done }.pop()
}

/// Checks `live`, which keeps its replays, against a copy that keeps nothing.
fn check_live(
    name: &str,
    live: &mut Project,
    branches: &[BranchId],
    rng: &mut Rng,
    reg: &ModuleRegistry,
    out: &mut Out,
) {
    let mut shuffled = branches.to_vec();
    for i in (1..shuffled.len()).rev() {
        shuffled.swap(i, rng.below(i + 1));
    }
    let some = 1 + rng.below(shuffled.len());
    for branch in &shuffled[..some] {
        let order = rng.next();
        let before = live.whole_replays();
        let kept = at_tip(live, *branch, order, reg);
        out.count("live checks", 1);
        out.count(
            "live checks without a whole replay",
            usize::from(live.whole_replays() == before),
        );
        let mut fresh = live.fork_replica(live.user());
        let plain = at_tip(&mut fresh, *branch, order, reg);
        for (kept, plain) in kept.iter().zip(&plain) {
            if kept != plain {
                let of_1 = |e: &LogEntry| {
                    matches!(e.payload(), LogPayload::MergeBranch { taken: None, .. })
                };
                let which = if live.log().iter().any(of_1) {
                    "with"
                } else {
                    "without"
                };
                out.count(
                    &format!("STALE {} {which} an import of version 1", kept.0),
                    1,
                );
                if out.stale.insert(which) {
                    let log = serde_json::to_string(live.log()).unwrap();
                    let file = keep(&format!("stale-{which}.json"), &log);
                    eprintln!("{name}: {} of {branch:?} is stale, the log is in {file}\n kept {}\nplain {}", kept.0, cut(&kept.1, &plain.1), cut(&plain.1, &kept.1));
                }
            }
        }
        assert_eq!(
            live.recorded_root(),
            fresh.recorded_root(),
            "{name}: the root"
        );
    }
    if let Some(session) = live.current_session() {
        let scopes: BTreeSet<Option<DataId>> = live.log().iter().map(LogEntry::scope).collect();
        for scope in scopes.into_iter().take(4) {
            for redo in [false, true] {
                let next = next_step(live.log(), session, scope, redo).cloned();
                let changes = match &next {
                    Some(LogPayload::Changes(changes)) => format!("{changes:?}"),
                    _ => "[]".to_string(),
                };
                let found = match scope {
                    Some(scope) => format!("{:?}", live.history_changes_in(scope, redo)),
                    None => format!("{:?}", live.history_changes(redo)),
                };
                assert_eq!(
                    found, changes,
                    "{name}: the next step in {scope:?}, redo {redo}"
                );
            }
        }
    }
}

/// `a` around the first place it differs from `b`.
fn cut(a: &str, b: &str) -> String {
    let at = a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count();
    let a: Vec<u8> = a.bytes().skip(at.saturating_sub(300)).take(700).collect();
    String::from_utf8_lossy(&a).into_owned()
}

/// Two projects the app writes, with everything that changes a log.
fn run_app(seed: u64, reg: &ModuleRegistry, out: &mut Out) {
    let name = format!("app {seed}");
    let mut world = World {
        reg: modules::registry(),
        rng: Rng(seed),
        made: 0,
    };
    let mut project = bracket(reg).project;
    let mut branches = vec![BranchId::main()];
    if seed % 3 == 1 {
        world.old_part(&mut project, seed.is_multiple_of(2));
        branches.push(BranchId::from_uuid(Uuid::from_u128(77)));
    }
    let mut peer = project.fork_replica(user(2));
    let mut follower: Option<Follower> = None;
    let mut dropped = false;
    for step in 0..40 {
        let name = format!("{name} step {step}");
        let on_peer = world.rng.below(3) == 0;
        let at = if on_peer { &mut peer } else { &mut project };
        match world.rng.below(24) {
            0 | 1 => {
                let items = at
                    .review_items(reg, at.current_branch())
                    .expect("registered");
                if !items.is_empty() {
                    let item = world.rng.pick(&items).clone();
                    let (_, value) = world.rng.pick(&item.alternatives).clone();
                    if at.choose(reg, &item, &value).is_ok() {
                        out.count("choices", 1);
                    }
                }
            }
            2 => {
                // Another person at the same device, and back.
                let back = at.user();
                at.set_user(user(3), None);
                world.act(at, &mut branches);
                check_live(&name, at, &branches, &mut world.rng, reg, out);
                at.set_user(back, None);
            }
            3 => {
                // The host refuses some of the newest entries.
                let len = at.log().len();
                let some = len - 1 - world.rng.below(len.min(6));
                let refused = BTreeMap::from([(at.log()[some].key(), Denial::ViewOnly)]);
                if let Some(work) = at.refused_work(&refused) {
                    if at.log().len() > work.refused().len() + 6 && at.drop_refused(&work).is_ok() {
                        out.count("drops", 1);
                        dropped = true;
                    }
                }
            }
            4 => at.reset_session(),
            5 => {
                // What the peer wrote joins by way of a follower.
                project.defer_arrivals(true);
                project.receive(peer.log(), reg);
                let reused = follower.as_ref().is_some_and(|f| f.follows(&project));
                let mut follows = follower
                    .take()
                    .filter(|f| f.follows(&project))
                    .unwrap_or_else(|| Follower::new(&project));
                let news = follows.news(&project);
                if let Ok(caught_up) = follows.catch_up(&news, reg) {
                    if world.rng.below(3) == 0 {
                        world.act(&mut project, &mut branches);
                    }
                    match project.take_caught_up(caught_up, reg) {
                        Ok((view, _)) => {
                            out.count("caught up", 1);
                            let plain = project.fork_replica(project.user());
                            if shown(&view) != shown(&plain.create_view(reg).unwrap()) {
                                let of_1 = |e: &LogEntry| {
                                    matches!(
                                        e.payload(),
                                        LogPayload::MergeBranch { taken: None, .. }
                                    )
                                };
                                let imports = project.log().iter().any(of_1);
                                let later = shown(&project.create_view(reg).unwrap())
                                    == shown(&plain.create_view(reg).unwrap());
                                out.count(&format!("CAUGHT UP differs, import of version 1 {imports}, reused follower {reused}, a drop before {dropped}, next view right {later}"), 1);
                                // What it kept is wrong too, which the checks of this branch would count.
                                project.set_user(user(9), None);
                                project.set_user(user(1), None);
                            }
                        }
                        Err(_) => out.count("changed since", 1),
                    }
                    follower = Some(follows);
                }
                project.defer_arrivals(false);
                project.receive(&[], reg);
            }
            _ => world.act(at, &mut branches),
        }
        if world.rng.below(7) == 0 {
            // Part of it, more than once and in any order.
            let mut packet = peer.log().to_vec();
            for i in (1..packet.len()).rev() {
                packet.swap(i, world.rng.below(i + 1));
            }
            packet.truncate(packet.len() * (1 + world.rng.below(3)) / 3);
            packet.extend(packet.first().cloned());
            project.receive(&packet, reg);
        }
        if world.rng.below(9) == 0 {
            peer.receive(project.log(), reg);
        }
        for made in [&project, &peer] {
            if !branches.contains(&made.current_branch()) {
                branches.push(made.current_branch());
            }
        }
        check_live(&name, &mut project, &branches, &mut world.rng, reg, out);
        if world.rng.below(4) == 0 {
            check_live(&name, &mut peer, &branches, &mut world.rng, reg, out);
        }
    }
    project.receive(peer.log(), reg);
    out.case(&name, &project, &branches, reg);
    out.case(&name, &peer, &branches, reg);
}

/// Payloads real edits of one project write, with their scope.
struct Pool {
    base: Vec<LogEntry>,
    uuid: Uuid,
    root: Uuid,
    changes: Vec<(Option<DataId>, LogPayload)>,
    user: Vec<(Option<DataId>, LogPayload)>,
}

const LISTED: [u128; 5] = [0, 501, 502, 503, 504];

fn listed(n: usize) -> BranchId {
    if n == 0 {
        BranchId::main()
    } else {
        BranchId::from_uuid(Uuid::from_u128(LISTED[n]))
    }
}

fn pool(seed: u64, reg: &ModuleRegistry) -> Pool {
    let mut world = World {
        reg: modules::registry(),
        rng: Rng(seed),
        made: 0,
    };
    let mut base = bracket(reg).project;
    for path in ["/Plate", "/Parts/Pin"] {
        let view = base.create_view(reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let _ = view.create_document::<ModelingModule>(&mut cb, path.try_into().unwrap());
        base.apply_changes(cb, reg).unwrap();
    }
    let view = base.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let _ = view.create_document::<AssemblyModule>(&mut cb, "/Top".try_into().unwrap());
    base.apply_changes(cb, reg).unwrap();
    let (mut changes, mut states) = (Vec::new(), Vec::new());
    for n in 0..70 {
        let mut made = base.fork_replica(user(2));
        let before = made.log_len();
        match n % 10 {
            0..=5 => world.edit(&mut made),
            6 => world.arrange(&mut made),
            7 => world.user_state(&mut made),
            8 => {
                let to = listed(1 + n / 10 % 4);
                let _ = made.create_branch_at(
                    to,
                    &format!("B{}", n % 3),
                    BranchId::main(),
                    made.heads(),
                    reg,
                );
                let _ = made.rename_branch(to, &format!("R{n}"), reg);
                if n % 20 == 8 {
                    made.open_branch(BranchId::main());
                    let _ = made.delete_branch(to, reg);
                }
            }
            _ => {
                let id = project_info::info_id(&made);
                let mut cb = ChangeBuilder::from(&made);
                let view = made.create_view(reg).unwrap();
                cb.push(Change::EnsureData {
                    id,
                    module: project::ModuleId::from_module::<project_info::ProjectInfoModule>(),
                    owner: None,
                    purpose: project::fixed::PROJECT_INFO.into(),
                });
                let _ = view;
                cb.push(Change::new_transaction::<project_info::ProjectInfoModule>(
                    id,
                    project_info::InfoChange::AddTag(format!("t{}", n % 4)),
                ));
                made.apply_changes_in(cb, id, reg).unwrap();
            }
        }
        for entry in &made.log()[before..] {
            match entry.payload() {
                LogPayload::Changes(_) => changes.push((entry.scope(), entry.payload().clone())),
                LogPayload::UserState(_) => states.push((entry.scope(), entry.payload().clone())),
                _ => {}
            }
        }
    }
    Pool {
        base: base.log().to_vec(),
        uuid: base.uuid(),
        root: base.root(),
        changes,
        user: states,
    }
}

/// A writer of a raw log: what it holds and the sessions it writes in.
#[derive(Clone)]
struct Writer {
    known: BTreeMap<LogKey, usize>,
    sessions: Vec<(SessionId, BranchId, UserId, bool)>,
    open: usize,
}

struct Raw<'p> {
    pool: &'p Pool,
    all: Vec<LogEntry>,
    at: HashMap<LogKey, usize>,
    writers: Vec<Writer>,
    faults: usize,
    clock: u64,
}

fn names(all: &[LogEntry], known: &BTreeMap<LogKey, usize>, entry: &LogEntry) -> Vec<LogKey> {
    entry
        .seen()
        .map_or_else(
            || {
                let before = known.range(..entry.key()).rev().map(|(key, _)| *key);
                before
                    .filter(|key| key.session == entry.key().session)
                    .take(1)
                    .collect()
            },
            <[LogKey]>::to_vec,
        )
        .into_iter()
        .filter(|_| !all.is_empty())
        .collect()
}

impl Raw<'_> {
    fn heads(&self, known: &BTreeMap<LogKey, usize>) -> Vec<LogKey> {
        let mut heads: BTreeSet<LogKey> = known.keys().copied().collect();
        for at in known.values() {
            for name in names(&self.all, known, &self.all[*at]) {
                heads.remove(&name);
            }
        }
        heads.into_iter().collect()
    }

    /// What `keys` reach among `known`.
    fn closed(&self, known: &BTreeMap<LogKey, usize>, keys: &[LogKey]) -> BTreeMap<LogKey, usize> {
        let mut out = BTreeMap::new();
        let mut open = keys.to_vec();
        while let Some(key) = open.pop() {
            if let Some(at) = known.get(&key) {
                if out.insert(key, *at).is_none() {
                    open.extend(names(&self.all, known, &self.all[*at]));
                }
            }
        }
        out
    }

    fn write(
        &mut self,
        writer: usize,
        old: bool,
        scope: Option<DataId>,
        payload: LogPayload,
        rng: &mut Rng,
    ) {
        let w = &self.writers[writer];
        let session = w.sessions[w.open].0;
        let mut lamport = w.known.keys().next_back().map_or(0, |key| key.lamport + 1);
        if rng.below(12) == 0 {
            lamport += rng.below(3) as u64;
        }
        let mut seen = self.heads(&w.known);
        let own = w
            .known
            .keys()
            .rev()
            .find(|key| key.session == session)
            .copied();
        if let Some(own) = own.filter(|own| !seen.contains(own)) {
            seen.push(own);
            seen.sort();
        }
        if self.faults > 0 && rng.below(40) == 0 {
            match rng.below(3) {
                // It did not see all it had, perhaps not even its own.
                0 => seen.retain(|_| rng.below(2) == 0),
                1 => seen.push(LogKey {
                    lamport: 1,
                    session: SessionId::from_uuid(Uuid::from_u128(999)),
                }),
                _ => seen.extend(
                    w.known
                        .keys()
                        .copied()
                        .filter(|_| rng.below(4) == 0)
                        .collect::<Vec<_>>(),
                ),
            }
        }
        let key = LogKey { lamport, session };
        self.clock += 1;
        let entry = LogEntry::new(
            key,
            1000 + self.clock,
            scope,
            (!old).then_some(seen),
            payload,
        );
        let at = self.all.len();
        self.at.insert(key, at);
        self.all.push(entry);
        self.writers[writer].known.insert(key, at);
    }

    fn start(&mut self, writer: usize, old: bool, rng: &mut Rng) {
        let w = &self.writers[writer];
        let (_, branch, user, _) = w.sessions[w.open];
        let payload = LogPayload::NewSession {
            user,
            branch,
            root: (!old && rng.below(4) == 0).then_some(self.pool.root),
            name: None,
        };
        self.write(writer, old, None, payload, rng);
        let open = self.writers[writer].open;
        self.writers[writer].sessions[open].3 = true;
    }

    fn step(&mut self, old: bool, merges: bool, rng: &mut Rng) {
        let writer = rng.below(self.writers.len());
        // The same session goes on, also after its writer joined again with less than it wrote.
        if rng.below(6) == 0 {
            self.writers[writer].open = rng.below(self.writers[writer].sessions.len());
        }
        let w = &self.writers[writer];
        let (_, branch, _, started) = w.sessions[w.open];
        if !started || rng.below(30) == 0 {
            // Without a start in a faulty log only.
            if !(self.faults > 0 && rng.below(10) == 0) {
                self.start(writer, old, rng);
            }
        }
        let last_scope = {
            let w = &self.writers[writer];
            let session = w.sessions[w.open].0;
            let mut own = w
                .known
                .iter()
                .rev()
                .filter(|(key, _)| key.session == session);
            let n = rng.below(3);
            own.nth(n).and_then(|(_, at)| self.all[*at].scope())
        };
        match rng.below(20) {
            0..=7 => {
                let (scope, payload) = rng.pick(&self.pool.changes).clone();
                let scope = if rng.below(4) == 0 { None } else { scope };
                let payload = match payload {
                    LogPayload::Changes(mut changes) => {
                        let w = &self.writers[writer];
                        let some = *rng.pick(&w.known.keys().copied().collect::<Vec<_>>());
                        let heads = self.heads(&self.closed(&w.known, &[some]));
                        for change in &mut changes {
                            if let Change::DuplicateDocument { taken, .. } = change {
                                taken.clone_from(&heads);
                            }
                        }
                        if old
                            && changes.iter().any(|c| {
                                matches!(
                                    c,
                                    Change::DuplicateDocument { .. } | Change::EnsureData { .. }
                                )
                            })
                        {
                            return;
                        }
                        LogPayload::Changes(changes)
                    }
                    other => other,
                };
                self.write(writer, old, scope, payload, rng);
            }
            8 => {
                let (scope, payload) = rng.pick(&self.pool.user).clone();
                self.write(writer, old, scope, payload, rng);
            }
            9..=11 => self.write(writer, old, last_scope, LogPayload::Undo, rng),
            12 | 13 => self.write(writer, old, last_scope, LogPayload::Redo, rng),
            14 => {
                let payload = LogPayload::Checkpoint(
                    serde_json::from_value(serde_json::json!(Uuid::new_v4())).unwrap(),
                );
                self.write(writer, old, None, payload, rng);
            }
            15..=17 if merges => {
                let from = listed(rng.below(LISTED.len()));
                let into = if rng.below(5) == 0 {
                    listed(rng.below(LISTED.len()))
                } else {
                    branch
                };
                let w = &self.writers[writer];
                let taken = if rng.below(2) == 0 {
                    self.heads(&w.known)
                } else {
                    let keys: Vec<LogKey> = w.known.keys().copied().collect();
                    let some = keys[keys.len() - 1 - rng.below(keys.len().min(25))];
                    if rng.below(2) == 0 {
                        vec![some]
                    } else {
                        self.heads(&w.known.range(..=some).map(|(k, a)| (*k, *a)).collect())
                    }
                };
                let taken = (!old).then_some(taken);
                self.write(
                    writer,
                    old,
                    last_scope.filter(|_| rng.below(2) == 0),
                    LogPayload::MergeBranch { from, into, taken },
                    rng,
                );
            }
            _ => {
                // Takes in what another holds, or a part of it that names nothing else.
                let from = rng.below(self.writers.len());
                let theirs = self.writers[from].known.clone();
                let keys: Vec<LogKey> = theirs.keys().copied().collect();
                let part = if rng.below(2) == 0 {
                    theirs
                } else {
                    self.closed(&theirs, &[*rng.pick(&keys)])
                };
                self.writers[writer].known.extend(part);
            }
        }
    }
}

/// A log of any entries sessions of several writers can hold, delivered in any order.
fn run_raw(seed: u64, pool: &Pool, reg: &ModuleRegistry, out: &mut Out) {
    let name = format!("raw {seed}");
    let mut rng = Rng(seed ^ 0xabcd_0000);
    let known: BTreeMap<LogKey, usize> = pool
        .base
        .iter()
        .enumerate()
        .map(|(i, e)| (e.key(), i))
        .collect();
    let writers = (0..2 + rng.below(3)).map(|w| {
        let sessions = (0..1 + rng.below(3)).map(|s| {
            let branch = if rng.below(3) == 0 {
                0
            } else {
                rng.below(LISTED.len())
            };
            let id = Uuid::from_u128(u128::from(rng.next()) << 64 | (w * 10 + s) as u128);
            (
                SessionId::from_uuid(id),
                listed(branch),
                user(1 + (w % 3) as u128),
                false,
            )
        });
        Writer {
            known: known.clone(),
            sessions: sessions.collect(),
            open: 0,
        }
    });
    let writers: Vec<Writer> = writers.collect();
    let mut raw = Raw {
        pool,
        all: pool.base.clone(),
        at: known.iter().map(|(k, a)| (*k, *a)).collect(),
        writers,
        faults: usize::from(seed.is_multiple_of(5)),
        clock: 0,
    };
    let (old, old_merges) = (seed % 4 == 1, seed % 8 == 1);
    let steps = 20 + rng.below(60);
    for step in 0..steps {
        raw.step(
            old && step < steps / 3,
            !old || step >= steps / 3 || old_merges,
            &mut rng,
        );
    }
    if raw.faults > 0 {
        out.count("faulty raw logs", 1);
    }
    let branches: Vec<BranchId> = (0..LISTED.len()).map(listed).collect();
    // Delivered in an order each entry could arrive in, looking at some branches on the way.
    let mut live = rebuilt(pool.uuid, pool.root, &pool.base);
    let shuffled = rng.below(2) == 0;
    let mut waiting: Vec<LogEntry> = raw.all[pool.base.len()..].to_vec();
    waiting.sort_by_key(LogEntry::key);
    let mut held: BTreeSet<LogKey> = pool.base.iter().map(LogEntry::key).collect();
    while !waiting.is_empty() {
        let mut next = 0;
        if shuffled && rng.below(3) == 0 {
            let ready = |entry: &LogEntry| {
                let taken = match entry.payload() {
                    LogPayload::MergeBranch {
                        taken: Some(taken), ..
                    } => taken.clone(),
                    _ => Vec::new(),
                };
                let own = waiting
                    .iter()
                    .all(|e| e.key().session != entry.key().session || e.key() >= entry.key());
                own && entry
                    .seen()
                    .unwrap_or_default()
                    .iter()
                    .chain(&taken)
                    .all(|key| held.contains(key) || !raw.at.contains_key(key))
            };
            let ready: Vec<usize> = (0..waiting.len()).filter(|i| ready(&waiting[*i])).collect();
            if !ready.is_empty() {
                next = *rng.pick(&ready);
            }
        }
        let entry = waiting.remove(next);
        held.insert(entry.key());
        live.write_unchecked(entry);
        if rng.below(4) == 0 {
            check_live(&name, &mut live, &branches, &mut rng, reg, out);
        }
    }
    check_live(&name, &mut live, &branches, &mut rng, reg, out);
    out.case(&name, &live, &branches, reg);
}

/// Writes the `log` that went wrong for a look at it, giving where.
fn keep(name: &str, log: &str) -> String {
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&file, log).expect("the folder is writable");
    file.display().to_string()
}

fn var(name: &str) -> Option<u64> {
    let set = std::env::var(name).ok()?;
    Some(set.parse().expect("a number"))
}

/// The seeds each thread takes without `DIFF_SECONDS`.
const ROUNDS: u64 = 6;

#[test]
fn kept_replays_show_what_a_replay_from_the_start_does() {
    if std::env::var("DIFF_READ").is_ok() {
        return;
    }
    let folder = std::env::var("DIFF_WRITE").ok();
    let first = var("DIFF_SEED").unwrap_or(0);
    let threads = var("DIFF_THREADS").unwrap_or(4);
    let only = std::env::var("DIFF_ONLY").ok();
    let end = var("DIFF_SECONDS").map(|seconds| Instant::now() + Duration::from_secs(seconds));
    let mut all = Counts::new();
    std::thread::scope(|scope| {
        let runs: Vec<_> = (0..threads)
            .map(|thread| {
                let (folder, only) = (folder.clone(), only.clone());
                scope.spawn(move || {
                    let reg = modules::registry();
                    let file = folder.map(|folder| {
                        let file = std::fs::File::create(format!("{folder}/{thread}.jsonl"));
                        std::io::BufWriter::new(file.expect("the folder is there"))
                    });
                    let mut out = Out {
                        file,
                        counts: Counts::new(),
                        logs: 0,
                        stale: BTreeSet::new(),
                    };
                    let mut seed = first + thread;
                    let mut payloads = pool(seed, &reg);
                    let mut n = 0;
                    while end.map_or(n < ROUNDS, |end| Instant::now() < end) {
                        n += 1;
                        if n % 100 == 0 {
                            payloads = pool(seed, &reg);
                        }
                        if only.as_deref() != Some("app") {
                            run_raw(seed, &payloads, &reg, &mut out);
                            run_raw(seed + 500_000_000, &payloads, &reg, &mut out);
                        }
                        if only.as_deref() != Some("raw") {
                            run_app(seed, &reg, &mut out);
                        }
                        seed += threads;
                    }
                    let logs = out.logs;
                    out.count("logs", logs);
                    out.counts
                })
            })
            .collect();
        for run in runs {
            match run.join() {
                Ok(counts) => {
                    for (what, n) in counts {
                        *all.entry(what).or_default() += n;
                    }
                }
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
    });
    eprintln!("{all:#?}");
    assert!(
        !all.keys().any(|what| what.starts_with("STALE")),
        "a kept replay is stale"
    );
}

#[test]
fn another_build_shows_the_same() {
    let Ok(folder) = std::env::var("DIFF_READ") else {
        return;
    };
    let files: Vec<_> = std::fs::read_dir(folder)
        .expect("the folder is there")
        .map(|f| f.unwrap().path())
        .collect();
    let totals: Vec<(usize, usize, Vec<String>)> = std::thread::scope(|scope| {
        let runs: Vec<_> = files
            .iter()
            .map(|file| {
                scope.spawn(move || {
                    use std::io::BufRead;
                    let reg = modules::registry();
                    let (mut logs, mut same, mut wrong) = (0, 0, Vec::new());
                    for case in std::io::BufReader::new(std::fs::File::open(file).unwrap()).lines()
                    {
                        let Ok(case) = serde_json::from_str::<serde_json::Value>(&case.unwrap())
                        else {
                            continue;
                        };
                        let text = case["log"].as_str().unwrap();
                        let log = LogEntry::read_all(text.as_bytes(), &reg).unwrap();
                        let id =
                            |v: &serde_json::Value| v.as_str().unwrap().parse::<Uuid>().unwrap();
                        let branches: Vec<BranchId> = case["branches"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|b| BranchId::from_uuid(id(b)))
                            .collect();
                        let mut project = rebuilt(id(&case["uuid"]), id(&case["root"]), &log);
                        let lines = describe(
                            &mut project,
                            &branches,
                            case["seed"].as_u64().unwrap(),
                            &reg,
                        );
                        let theirs = case["lines"].as_array().unwrap();
                        assert_eq!(lines.len(), theirs.len());
                        logs += 1;
                        for ((what, text), theirs) in lines.iter().zip(theirs) {
                            if theirs[0].as_str() == Some(what)
                                && theirs[1].as_str() == Some(&hash(text))
                            {
                                same += 1;
                            } else {
                                wrong.push(format!("{}: {what}", case["name"]));
                                if wrong.len() < 3 {
                                    keep(&format!("wrong-{}.json", wrong.len()), &case.to_string());
                                }
                            }
                        }
                    }
                    (logs, same, wrong)
                })
            })
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    let logs: usize = totals.iter().map(|t| t.0).sum();
    let same: usize = totals.iter().map(|t| t.1).sum();
    let wrong: Vec<String> = totals.into_iter().flat_map(|t| t.2).collect();
    eprintln!("{logs} logs, {same} answers the same, {} not", wrong.len());
    assert!(wrong.is_empty(), "{:#?}", &wrong[..wrong.len().min(40)]);
}
