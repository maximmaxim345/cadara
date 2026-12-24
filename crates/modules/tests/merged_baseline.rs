//! The baseline `merged-peers` of `crates/cadara/tests/data/baselines`: a log of format version
//! 2 that two peers wrote apart and delivered to each other in parts, with a branch merged
//! into Main. It shows what the repairs of `docs/specs/history-semantics.md` section 16 made of
//! it, and the baseline tests record how it builds, so a later build that replays it
//! differently fails there.
//!
//! `CADARA_RECORD=1 cargo nextest run -p modules --test merged_baseline` writes it again from
//! this build and then fails, so a recording run never passes. A new file needs new records of
//! every baseline test.

#[path = "common/outside_tool.rs"]
mod outside_tool;
#[path = "common/peers.rs"]
mod peers;

use modeling_module::operation::fillet::FilletChange;
use modeling_module::operation::ModelingChange;
use modeling_module::persistent_data::{Delete, ModelingTransaction};
use peers::{bracket_of, depth, depth_of, new_part, plain_rectangle, Peer, FILLET};
use project::{BranchId, ChangeBuilder, ModuleRegistry, Path, Project, ViewReport};

const BASELINE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../cadara/tests/data/baselines/merged-peers.cadara"
);

/// Alex and Robin edit one bracket apart, Robin also on the branch Tall, and each receives
/// part of the other's entries along the way. Alex merges Tall at the end.
fn merged(reg: &ModuleRegistry) -> Peer {
    let mut alex = bracket_of(reg, plain_rectangle());
    let view = alex.project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.create_folder(&mut cb, Path::new("/Parts".into()).unwrap())
        .unwrap();
    alex.project.apply_changes(cb, reg).unwrap();
    let mut robin = alex.fork(2);

    alex.commit(reg, depth(8.0));
    robin.commit(reg, depth(12.0));
    let tall = BranchId::from_uuid(uuid::uuid!("b7a40000-0000-4000-8000-0000000000a2"));
    robin.project.create_branch(tall, "Tall", reg).unwrap();
    robin.commit(reg, depth(20.0));
    robin.project.resume_branch(BranchId::main());
    alex.receive(&robin, reg);

    alex.commit(
        reg,
        ModelingTransaction::Edit {
            step_id: FILLET,
            change: ModelingChange::Fillet(FilletChange::SetRadius(2.0)),
        },
    );
    robin.commit(
        reg,
        ModelingTransaction::Delete(Delete {
            id: FILLET,
            name: "Fillet 2".into(),
        }),
    );
    new_part(&mut alex, reg, "/Plate");
    new_part(&mut robin, reg, "/Plate");
    let view = robin.project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.delete_folder(&mut cb, &Path::new("/Parts".into()).unwrap());
    robin.project.apply_changes(cb, reg).unwrap();
    new_part(&mut alex, reg, "/Parts/Pin");
    alex.project.undo_in(alex.part);
    alex.project.redo_in(alex.part);

    robin.receive(&alex.snapshot(), reg);
    alex.receive(&robin, reg);
    alex.project.merge_branch(tall, BranchId::main());
    robin.receive(&alex, reg);
    assert_eq!(alex.data(reg), robin.data(reg));
    alex
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_merged_baseline_records_this_build() {
    if std::env::var("CADARA_RECORD").is_ok() {
        let reg = modules::registry();
        std::fs::write(BASELINE, outside_tool::archive(&merged(&reg).project)).unwrap();
        panic!("Wrote merged-peers.cadara, run again without CADARA_RECORD.");
    }
}

/// The baseline shows what the merge table makes of it: the higher of the depths set apart
/// with an item for them, the deleted fillet with Alex's edit of it lost, the second `/Plate`
/// numbered and the Pin of the deleted folder in its parent.
#[test]
fn the_merged_baseline_shows_the_repairs_of_its_log() {
    let reg = modules::registry();
    let project: Project = outside_tool::open(&std::fs::read(BASELINE).unwrap());
    let view = project.create_view(&reg).unwrap();
    let mut paths: Vec<String> = view
        .documents()
        .filter_map(|d| Some(d.path()?.to_string()))
        .collect();
    paths.sort();
    assert_eq!(paths, ["/Bracket", "/Pin", "/Plate", "/Plate (2)"]);
    assert!(view.folders().is_empty());
    let reports = view.reports();
    assert!(reports
        .iter()
        .any(|r| matches!(r, ViewReport::NameTaken { .. })));
    assert!(reports
        .iter()
        .any(|r| matches!(r, ViewReport::FolderDeleted { .. })));

    let part = view
        .documents()
        .find(|d| d.path().is_some_and(|p| p.to_string() == "/Bracket"))
        .unwrap()
        .primary();
    let peer = Peer::open(project.fork_replica(peers::user(9)), part);
    assert!(peer.data(&reg).steps().iter().all(|s| s.id != FILLET));
    assert_eq!(depth_of(&peer, &reg), 20.0, "the merge took Tall's depth");
    let lost = peer.lost(&reg);
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert_eq!(lost[0].object, serde_json::json!({ "step": FILLET }));
    assert!(!peer.items(&reg).is_empty());
    assert_eq!(project.branches(&reg).unwrap().len(), 2);
}
