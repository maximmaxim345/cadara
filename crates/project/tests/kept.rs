//! Versions of data that other data keeps: what a view holds of them, for how long they stay the
//! same and what they were taken with.

use module::{DataSection, Module};
use project::{
    kept_id, BranchId, ChangeBuilder, DataId, DataReferences, DocumentId, LogKey, ModuleRegistry,
    Project, ProjectView, RemapReferences, TakenHistory, TakesHistories, UserId, UserStateAt,
    ViewChanges,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// A module holding a number and reading other data, some of it at a version it keeps.
#[derive(Clone, Default, Debug)]
struct Node {}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
struct NodeData {
    num: i64,
    reads: Vec<(DataId, Option<TakenHistory>)>,
}

#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
enum NodeArgs {
    Set(i64),
    Read(DataId, Option<TakenHistory>),
}

impl DataSection for NodeData {
    type Args = NodeArgs;

    fn apply(&mut self, args: NodeArgs) {
        match args {
            NodeArgs::Set(num) => self.num = num,
            NodeArgs::Read(id, kept) => {
                self.reads.retain(|(read, _)| *read != id);
                self.reads.push((id, kept));
            }
        }
    }

    fn undo_history_name(_args: &NodeArgs) -> String {
        "Change node".into()
    }
}

impl Module for Node {
    type PersistentData = NodeData;
    type PersistentUserData = NodeData;
    type SessionData = NodeData;
    type SharedData = NodeData;

    fn name() -> String {
        "Node".into()
    }

    fn uuid() -> Uuid {
        Uuid::from_u128(0x1f56_0d1c_78aa_4a34_8c2d_54f2_7f0f_9d11)
    }

    fn version() -> u32 {
        1
    }
}

impl DataReferences for Node {
    fn references(data: &NodeData) -> Vec<DataId> {
        data.reads.iter().map(placed).collect()
    }
}

impl RemapReferences for Node {
    fn remap(data: &mut NodeData, map: &HashMap<DataId, DataId>) {
        for (id, _) in data.reads.iter_mut().filter(|(_, kept)| kept.is_none()) {
            *id = map.get(id).copied().unwrap_or(*id);
        }
    }
}

impl TakesHistories for Node {
    fn histories(args: &NodeArgs) -> Vec<TakenHistory> {
        match args {
            NodeArgs::Read(_, Some(kept)) => vec![kept.clone()],
            _ => Vec::new(),
        }
    }

    fn rename_keys(args: &mut NodeArgs, rename: &mut dyn FnMut(&mut Vec<LogKey>)) {
        if let NodeArgs::Read(_, Some(kept)) = args {
            rename(&mut kept.taken);
        }
    }

    fn kept(data: &NodeData) -> Vec<(DataId, TakenHistory)> {
        let reads = data.reads.iter();
        reads
            .filter_map(|(id, kept)| Some((*id, kept.clone()?)))
            .collect()
    }
}

fn placed((id, kept): &(DataId, Option<TakenHistory>)) -> DataId {
    kept.as_ref().map_or(*id, |taken| kept_id(*id, taken))
}

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register_references::<Node>();
    reg.register_remap::<Node>();
    reg.register_taken::<Node>();
    reg
}

struct Fixture {
    reg: ModuleRegistry,
    project: Project,
}

impl Fixture {
    fn new() -> Self {
        Self {
            reg: registry(),
            project: Project::new(),
        }
    }

    fn view(&self) -> ProjectView {
        self.project.create_view(&self.reg).unwrap()
    }

    fn document(&mut self, path: &str, num: i64) -> (DocumentId, DataId) {
        let mut cb = ChangeBuilder::from(&self.project);
        let view = self.view();
        let document = view.create_document::<Node>(&mut cb, path.try_into().unwrap());
        let ids = (document.id, document.primary);
        self.project.apply_changes(cb, &self.reg).unwrap();
        self.change(ids.1, NodeArgs::Set(num));
        ids
    }

    fn change(&mut self, data: DataId, args: NodeArgs) {
        change(&mut self.project, &self.reg, data, args);
    }

    fn set(&mut self, data: DataId, num: i64) {
        self.change(data, NodeArgs::Set(num));
    }

    /// Lets `reader` keep `read` as it is now.
    fn keep(&mut self, reader: DataId, read: DataId) {
        let taken = now(&self.project);
        self.change(reader, NodeArgs::Read(read, Some(taken)));
    }

    /// The project saved, opened again and given to nothing that viewed it before.
    fn reopened(&self) -> Self {
        let bytes = self.project.to_bytes(&self.reg).unwrap();
        Self {
            reg: registry(),
            project: Project::from_bytes(&bytes, &self.reg).unwrap(),
        }
    }
}

fn change(project: &mut Project, reg: &ModuleRegistry, data: DataId, args: NodeArgs) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<Node>(data)
        .unwrap()
        .apply_persistent(args, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

fn now(project: &Project) -> TakenHistory {
    TakenHistory {
        branch: project.current_branch(),
        taken: project.heads(),
    }
}

fn node(view: &ProjectView, data: DataId) -> Option<NodeData> {
    Some(view.open_data_by_id::<Node>(data)?.persistent.clone())
}

/// The number of `data` and of everything it reads as `view` shows it, depth first.
fn numbers(view: &ProjectView, data: DataId) -> Vec<i64> {
    let Some(shown) = node(view, data) else {
        return vec![-1];
    };
    std::iter::once(shown.num)
        .chain(shown.reads.iter().flat_map(|r| numbers(view, placed(r))))
        .collect()
}

/// Whether the live data of what `reader` reads first changed since it was kept.
fn changed(view: &ProjectView, reader: DataId) -> bool {
    view.changed_since_kept(placed(&node(view, reader).unwrap().reads[0]))
}

#[test]
fn a_kept_version_stays_until_a_newer_one_is_kept_or_the_changes_are_followed() {
    let mut f = Fixture::new();
    let (_, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    f.keep(assembly, part);
    assert_eq!(numbers(&f.view(), assembly), [0, 1]);
    assert!(!changed(&f.view(), assembly));

    f.set(part, 2);
    assert_eq!(numbers(&f.view(), assembly), [0, 1]);
    assert_eq!(numbers(&f.view(), part), [2], "both versions are there");
    assert!(changed(&f.view(), assembly));
    assert_eq!(numbers(&f.reopened().view(), assembly), [0, 1]);
    assert!(changed(&f.reopened().view(), assembly));

    f.keep(assembly, part);
    assert_eq!(numbers(&f.view(), assembly), [0, 2]);
    assert!(!changed(&f.view(), assembly));
    f.set(part, 3);
    f.project.undo();
    assert!(!changed(&f.view(), assembly), "the change is undone");
    f.change(assembly, NodeArgs::Read(part, None));
    f.set(part, 4);
    assert_eq!(numbers(&f.view(), assembly), [0, 4]);
}

#[test]
fn undoing_a_change_the_version_was_taken_with_does_not_reach_it() {
    let mut f = Fixture::new();
    let (_, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    let taken = {
        f.set(part, 2);
        now(&f.project)
    };
    f.project.undo();
    f.change(assembly, NodeArgs::Read(part, Some(taken)));
    assert_eq!(numbers(&f.view(), part), [1]);
    assert_eq!(numbers(&f.view(), assembly), [0, 2]);
    assert_eq!(numbers(&f.reopened().view(), assembly), [0, 2]);
}

#[test]
fn a_change_arriving_late_with_an_older_clock_does_not_reach_it() {
    let mut f = Fixture::new();
    let (_, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    let mut peer = f.project.fork_replica(UserId::new());
    change(&mut peer, &f.reg, part, NodeArgs::Set(7));

    for num in 2..6 {
        f.set(assembly, num);
    }
    f.keep(assembly, part);
    let late = peer.missing_in(&f.project);
    let kept_at = *f.project.heads().last().unwrap();
    assert!(late.iter().all(|e| e.key() < kept_at), "it sorts below");
    assert_eq!(f.project.receive(&late, &f.reg).exposed, late.len());

    assert_eq!(numbers(&f.view(), part), [7]);
    assert_eq!(numbers(&f.view(), assembly), [5, 1]);
    assert!(changed(&f.view(), assembly));
    assert_eq!(numbers(&f.reopened().view(), assembly), [5, 1]);

    let own = f.project.missing_in(&peer);
    peer.receive(&own, &f.reg);
    let theirs = peer.create_view(&f.reg).unwrap();
    assert_eq!(numbers(&theirs, assembly), [5, 1], "every peer sees it");
}

#[test]
fn of_two_choices_made_offline_the_later_one_shows_for_everyone() {
    for peer_is_later in [false, true] {
        let mut f = Fixture::new();
        let (_, part) = f.document("/part", 1);
        let (_, assembly) = f.document("/assembly", 0);
        f.keep(assembly, part);
        f.set(part, 2);
        let mut peer = f.project.fork_replica(UserId::new());

        let later = if peer_is_later {
            &mut peer
        } else {
            &mut f.project
        };
        for num in 3..6 {
            change(later, &f.reg, assembly, NodeArgs::Set(num));
        }
        let updated = Some(now(&f.project));
        f.change(assembly, NodeArgs::Read(part, updated.clone()));
        change(&mut peer, &f.reg, assembly, NodeArgs::Read(part, None));
        let (own, theirs) = (f.project.missing_in(&peer), peer.missing_in(&f.project));
        assert_eq!(peer.receive(&own, &f.reg).exposed, own.len());
        assert_eq!(f.project.receive(&theirs, &f.reg).exposed, theirs.len());

        change(&mut peer, &f.reg, part, NodeArgs::Set(7));
        let more = peer.missing_in(&f.project);
        f.project.receive(&more, &f.reg);
        let (kept, num) = if peer_is_later {
            (None, 7)
        } else {
            (updated, 2)
        };
        for view in [f.view(), peer.create_view(&f.reg).unwrap()] {
            assert_eq!(node(&view, assembly).unwrap().reads, [(part, kept.clone())]);
            assert_eq!(numbers(&view, assembly), [5, num]);
        }
    }
}

#[test]
fn a_view_without_kept_versions_shows_the_same_live_data() {
    let mut f = Fixture::new();
    let (_, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    f.keep(assembly, part);
    let view = f.project.create_view_without_kept(&f.reg).unwrap();
    assert_eq!(numbers(&view, assembly), [0, -1]);
    assert_eq!(numbers(&view, part), [1]);
    assert_eq!(view.documents().count(), 2);
    assert_eq!(
        numbers(&f.view(), assembly),
        [0, 1],
        "the next view adds them"
    );
}

#[test]
fn a_kept_version_holds_what_it_read_then_and_the_versions_it_kept() {
    let mut f = Fixture::new();
    let (_, screw) = f.document("/screw", 1);
    let (_, plate) = f.document("/plate", 10);
    let (_, inner) = f.document("/inner", 100);
    let (_, outer) = f.document("/outer", 1000);
    f.keep(inner, screw);
    f.set(screw, 2);
    f.change(inner, NodeArgs::Read(plate, None));
    f.keep(outer, inner);
    assert!(!changed(&f.view(), outer));

    f.set(plate, 20);
    assert!(changed(&f.view(), outer), "a part read by it changed");
    f.keep(inner, screw);
    f.set(inner, 200);
    for view in [f.view(), f.reopened().view()] {
        assert_eq!(numbers(&view, outer), [1000, 100, 1, 10]);
        assert_eq!(numbers(&view, inner), [200, 20, 2]);
    }
}

#[test]
fn a_kept_version_outlives_its_document_and_is_no_user_of_it() {
    let mut f = Fixture::new();
    let (document, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    f.keep(assembly, part);
    let view = f.view();
    assert!(view.users(part).is_empty());
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(document).unwrap().delete(&mut cb);
    f.project.apply_changes(cb, &f.reg).unwrap();

    for view in [f.view(), f.reopened().view()] {
        assert_eq!(view.module_of(part), None);
        assert_eq!(numbers(&view, assembly), [0, 1]);
        assert!(changed(&view, assembly));
        let kept = placed(&node(&view, assembly).unwrap().reads[0]);
        let kept = view.open_document(view.owner_of(kept).unwrap()).unwrap();
        assert_eq!(kept.name(), "part");
        assert_eq!(view.documents().count(), 1, "it is not listed");
        assert_eq!(view.open_data_by_type::<Node>().count(), 1);
    }
}

#[test]
fn a_new_name_of_the_document_is_no_change() {
    let mut f = Fixture::new();
    let (document, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    f.keep(assembly, part);
    let view = f.view();
    let mut cb = ChangeBuilder::from(&view);
    let document = view.open_document(document).unwrap();
    document.rename(&mut cb, "bracket");
    f.project.apply_changes(cb, &f.reg).unwrap();
    assert!(!changed(&f.view(), assembly));
}

#[test]
fn a_version_kept_on_a_branch_is_the_one_of_that_branch_after_the_merge() {
    let mut f = Fixture::new();
    let (_, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    let branch = BranchId::new();
    f.project.create_branch(branch, "Try", &f.reg).unwrap();
    f.project.switch_branch(branch);
    f.set(part, 2);
    f.keep(assembly, part);
    f.set(part, 3);
    f.project.switch_branch(BranchId::main());
    f.set(part, 4);
    assert_eq!(numbers(&f.view(), assembly), [0]);

    f.project.merge_branch(branch, BranchId::main());
    for view in [f.view(), f.reopened().view()] {
        assert_eq!(numbers(&view, assembly), [0, 2]);
    }
}

#[test]
fn a_view_at_an_earlier_point_shows_the_version_kept_then() {
    let mut f = Fixture::new();
    let (_, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    f.keep(assembly, part);
    let point = f.project.heads()[0];
    f.set(part, 2);
    f.keep(assembly, part);
    let _ = f.view();
    let earlier = f
        .project
        .read_only_at(&f.reg, Some(point), UserStateAt::Point)
        .unwrap();
    let earlier = earlier.create_view(&f.reg).unwrap();
    assert_eq!(numbers(&earlier, assembly), [0, 1]);
    assert_eq!(numbers(&f.view(), assembly), [0, 2]);
}

#[test]
fn many_versions_open_the_same_as_they_were_kept() {
    let mut f = Fixture::new();
    let (_, part) = f.document("/part", 0);
    let readers: Vec<DataId> = (0..80)
        .map(|n| {
            f.set(part, n);
            let (_, reader) = f.document(&format!("/reader {n}"), 1000);
            f.keep(reader, part);
            reader
        })
        .collect();
    f.set(part, -5);
    for view in [f.view(), f.reopened().view()] {
        for (n, reader) in (0..).zip(&readers) {
            assert_eq!(numbers(&view, *reader), [1000, n]);
        }
    }
}

#[test]
fn a_replica_of_the_view_gains_and_loses_the_same_versions() {
    let mut f = Fixture::new();
    let (_, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    let send = |new: &ProjectView, old: Option<&ProjectView>, base: Option<ProjectView>| {
        let bytes = new.changes_since(old).to_bytes();
        let changes = ViewChanges::from_bytes(&bytes, &registry()).unwrap();
        changes.apply(base, &registry())
    };
    f.keep(assembly, part);
    let first = f.view();
    let replica = send(&first, None, None);
    assert_eq!(numbers(&replica, assembly), [0, 1]);
    let kept = placed(&node(&first, assembly).unwrap().reads[0]);
    assert_eq!(replica.owner_of(kept), first.owner_of(kept));

    f.set(part, 2);
    f.keep(assembly, part);
    let second = f.view();
    let replica = send(&second, Some(&first), Some(replica));
    assert_eq!(numbers(&replica, assembly), [0, 2]);
    assert_eq!(replica.module_of(kept), None);
}

#[test]
fn a_history_the_project_does_not_hold_keeps_nothing() {
    let mut f = Fixture::new();
    let (_, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    let mut elsewhere = Fixture::new();
    elsewhere.document("/other", 1);
    let foreign = now(&elsewhere.project);
    f.change(assembly, NodeArgs::Read(part, Some(foreign)));
    assert_eq!(numbers(&f.view(), assembly), [0, -1]);
}

/// The project of `f` with the clocks from `from` on, also where entries name them, moved up to
/// the highest one, so no next clock is left.
fn without_clocks_left(f: &Fixture, from: usize) -> Project {
    let bytes = f.project.to_bytes(&f.reg).unwrap();
    let mut json = String::from_utf8(project::format::decode(&bytes).unwrap()).unwrap();
    let last = f.project.log().iter().map(|e| e.key().lamport).max();
    let max = 1_u64 << 53;
    for clock in (from as u64..=last.unwrap()).rev() {
        let moved = max - (last.unwrap() - clock);
        for before in ["\"lamport\":", "["] {
            let after = if before == "[" { ",\"" } else { "," };
            json = json.replace(
                &format!("{before}{clock}{after}"),
                &format!("{before}{moved}{after}"),
            );
        }
    }
    let bytes = project::format::encode(json.as_bytes());
    Project::from_bytes(&bytes, &f.reg).unwrap()
}

#[test]
fn a_copy_with_new_clocks_keeps_the_same_versions() {
    let mut f = Fixture::new();
    let (_, part) = f.document("/part", 1);
    let (_, assembly) = f.document("/assembly", 0);
    f.keep(assembly, part);
    f.set(part, 2);
    let used_up = without_clocks_left(&f, 4);
    assert!(used_up.write_refusal().is_some());
    let shown = |project: &Project| numbers(&project.create_view(&f.reg).unwrap(), assembly);
    assert_eq!(shown(&used_up), [0, 1]);

    let mut copy = used_up.editable_copy(&f.reg);
    assert_eq!(copy.write_refusal(), None);
    assert_eq!(shown(&copy), [0, 1]);
    change(&mut copy, &f.reg, part, NodeArgs::Set(3));
    assert_eq!(shown(&copy), [0, 1]);
}
