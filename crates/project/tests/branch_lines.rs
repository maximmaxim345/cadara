//! The line of changes each branch shows for one data (`docs/specs/branches.md` section 2).

mod common;

use common::*;
use project::{BranchId, ChangeBuilder, DataId, History, ModuleRegistry, PointKind, Project};
use wasm_bindgen_test::wasm_bindgen_test;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<MinimalTestModule>();
    reg
}

fn document(project: &mut Project, reg: &ModuleRegistry, path: &str) -> DataId {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    let primary = view
        .create_document::<MinimalTestModule>(&mut cb, path.try_into().unwrap())
        .primary;
    project.apply_changes(cb, reg).unwrap();
    primary
}

fn edit(project: &mut Project, reg: &ModuleRegistry, data: DataId, num: i32) -> project::LogKey {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<MinimalTestModule>(data)
        .unwrap()
        .apply_persistent(num, &mut cb);
    project.apply_changes(cb, reg).unwrap();
    project.heads().into_iter().max().unwrap()
}

/// What each point of the line of `data` on `branch` shows: the name of its branch, what it is
/// and the value the data has there.
fn line(
    project: &Project,
    reg: &ModuleRegistry,
    data: DataId,
    branch: BranchId,
) -> Vec<(String, &'static str, i32)> {
    let history = project.history(reg).unwrap();
    let list = project.branch_list(reg).unwrap().unwrap_or_default();
    history
        .line(data, branch)
        .into_iter()
        .map(|point| {
            let key = history.entry(point.position).unwrap().key;
            let view = project.view_right_after(reg, point.branch, key).unwrap();
            let part = view.open_data_by_id::<MinimalTestModule>(data).unwrap();
            let kind = match point.kind {
                PointKind::Change(_) => "change",
                PointKind::Merge(_) => "merge",
                PointKind::Fork => "fork",
            };
            let name = list.name(point.branch).unwrap_or("Main").to_string();
            (name, kind, part.persistent.num)
        })
        .collect()
}

fn at(branch: &str, kind: &'static str, value: i32) -> (String, &'static str, i32) {
    (branch.to_string(), kind, value)
}

fn merges(history: &History) -> Vec<usize> {
    (0..history.entries().len())
        .filter(|p| matches!(history.entries()[*p].kind, project::EntryKind::Merge { .. }))
        .collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_branch_from_an_earlier_point_goes_on_from_there() {
    let reg = registry();
    let mut p = Project::new();
    let part = document(&mut p, &reg, "/Part");
    let early = edit(&mut p, &reg, part, 1);
    edit(&mut p, &reg, part, 2);
    let tall = BranchId::new();
    let taken = p.heads_at(early);
    p.create_branch_at(tall, "Tall", BranchId::main(), taken, &reg)
        .unwrap();
    edit(&mut p, &reg, part, 8);

    let made = p.create_view(&reg).unwrap();
    let start = made
        .open_data_by_id::<MinimalTestModule>(part)
        .unwrap()
        .persistent
        .num;
    assert_eq!(start, 8);
    let zero = line(&p, &reg, part, BranchId::main())[0].2;
    assert_eq!(
        line(&p, &reg, part, tall),
        [
            at("Main", "change", zero),
            at("Main", "change", 1),
            at("Tall", "fork", 1),
            at("Tall", "change", 8),
        ],
        "Main's later change stays out"
    );
    assert_eq!(
        line(&p, &reg, part, BranchId::main()),
        [
            at("Main", "change", zero),
            at("Main", "change", 1),
            at("Main", "change", 2),
        ]
    );
    let history = p.history(&reg).unwrap();
    let fork = merges(&history)[0];
    assert_eq!(history.fork_of(tall).unwrap().position, fork);
    assert_eq!(
        history.brought(fork).len(),
        2,
        "the fork brought what lies before its point"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_merge_shows_where_it_changed_the_data_and_its_edits_do_not() {
    let reg = registry();
    let mut p = Project::new();
    let part = document(&mut p, &reg, "/Part");
    let shaft = document(&mut p, &reg, "/Shaft");
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    edit(&mut p, &reg, part, 8);
    p.open_branch(BranchId::main());
    p.merge_branch(tall, BranchId::main());

    let kinds = |data| -> Vec<&'static str> {
        let line = line(&p, &reg, data, BranchId::main());
        line.into_iter().map(|(_, kind, _)| kind).collect()
    };
    assert_eq!(kinds(part), ["change", "merge"]);
    assert_eq!(kinds(shaft), ["change"], "the merge changed nothing of it");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_line_holds_only_points_at_which_the_document_exists() {
    let reg = registry();
    let mut p = Project::new();
    let part = document(&mut p, &reg, "/Part");
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    let shaft = document(&mut p, &reg, "/Shaft");

    let history = p.history(&reg).unwrap();
    assert!(history.line(shaft, BranchId::main()).is_empty());
    assert_eq!(history.line(shaft, tall).len(), 1, "the fork had no Shaft");
    assert_eq!(history.line(part, tall).len(), 2);
    let newest = |branch| {
        let position = history.newest_on(branch).unwrap();
        history.entry(position).unwrap().label.clone()
    };
    assert_eq!(newest(BranchId::main()), "Create Part");
    assert_eq!(newest(tall), "Create Shaft");
}

#[wasm_bindgen_test(unsupported = test)]
fn the_merge_line_stops_at_the_reviewed_change_even_when_the_source_moves() {
    let reg = registry();
    let mut p = Project::new();
    let part = document(&mut p, &reg, "/Part");
    let tall = BranchId::new();
    p.create_branch(tall, "Tall", &reg).unwrap();
    let shown = edit(&mut p, &reg, part, 8);
    let review = p.heads();
    let later = edit(&mut p, &reg, part, 16);
    p.open_branch(BranchId::main());
    p.merge_branch_at(tall, BranchId::main(), review).unwrap();

    let history = p.history(&reg).unwrap();
    let merge = history.newest_on(BranchId::main()).unwrap();
    let taken = history.merge_history(merge).unwrap();
    assert!(taken.contains(&shown));
    assert!(!taken.contains(&later));
    assert!(history
        .merge_history(history.position_of(shown).unwrap())
        .is_none());
}
