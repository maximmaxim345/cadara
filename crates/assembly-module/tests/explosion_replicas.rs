//! Exploded views changed by two people at once, on two replicas of one project.

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::explosion::{Along, ExplodeStep, Explosion, ExplosionChange, StepProblem};
use assembly_module::AssemblyModule;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, UserId};
use std::collections::BTreeSet;
use uuid::Uuid;

mod common;
use common::instance;

const VIEW: Uuid = Uuid::from_u128(100);

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register::<AssemblyModule>();
    reg
}

fn write(
    project: &mut Project,
    reg: &ModuleRegistry,
    data: DataId,
    changes: impl IntoIterator<Item = AssemblyTransaction>,
) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    for change in changes {
        assembly.apply_persistent(change, &mut cb);
    }
    project.apply_changes_in(cb, data, reg).unwrap();
}

fn step(number: u128, parts: &[u128], distance: f64) -> ExplodeStep {
    ExplodeStep {
        id: Uuid::from_u128(200 + number),
        instances: parts.iter().copied().map(Uuid::from_u128).collect(),
        along: Along::of_assembly([0.0, 0.0, 1.0]),
        distance,
        evenly: false,
    }
}

fn set_steps(steps: Vec<ExplodeStep>) -> AssemblyTransaction {
    AssemblyTransaction::EditExplosion {
        id: VIEW,
        change: ExplosionChange::SetSteps(steps),
    }
}

/// Two replicas of an assembly of the parts 1 to 3 with an exploded view lifting part 2.
fn two_people(reg: &ModuleRegistry) -> (Project, Project, DataId) {
    let mut project = Project::new();
    project.set_user(UserId::new(), None);
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view
        .create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap())
        .primary;
    let assembly = view
        .create_document::<AssemblyModule>(&mut cb, "/Assembly".try_into().unwrap())
        .primary;
    project.apply_changes(cb, reg).unwrap();
    let parts = [(1, 0.0, true), (2, 2.0, false), (3, 4.0, false)];
    let mut changes: Vec<_> = parts
        .into_iter()
        .map(|(id, x, grounded)| AssemblyTransaction::AddInstance(instance(id, part, x, grounded)))
        .collect();
    changes.push(AssemblyTransaction::AddExplosion(Explosion {
        id: VIEW,
        name: "Exploded 1".into(),
        steps: vec![step(1, &[2], 10.0)],
        trails: true,
    }));
    write(&mut project, reg, assembly, changes);
    let other = project.fork_replica(UserId::new());
    (project, other, assembly)
}

/// Both take each other's entries and end with the same exploded views, which are returned.
fn exchange(
    a: &mut Project,
    b: &mut Project,
    reg: &ModuleRegistry,
    data: DataId,
) -> Vec<Explosion> {
    let (sent_a, sent_b) = (a.log().to_vec(), b.log().to_vec());
    a.receive(&sent_b, reg);
    b.receive(&sent_a, reg);
    let explosions = |project: &Project| {
        let view = project.create_view(reg).unwrap();
        assert!(view.reports().is_empty(), "{:?}", view.reports());
        let data = view.open_data_by_id::<AssemblyModule>(data).unwrap();
        data.persistent.explosions().to_vec()
    };
    let result = explosions(a);
    assert_eq!(explosions(b), result);
    result
}

#[test]
fn two_step_lists_set_at_once_end_as_one_of_them_for_both() {
    let reg = registry();
    let (mut a, mut b, data) = two_people(&reg);
    let lists = [
        vec![step(1, &[2], 10.0), step(2, &[3], 5.0)],
        vec![step(1, &[2], 25.0)],
    ];
    write(&mut a, &reg, data, [set_steps(lists[0].clone())]);
    write(&mut b, &reg, data, [set_steps(lists[1].clone())]);

    let merged = exchange(&mut a, &mut b, &reg, data);

    assert_eq!(merged.len(), 1);
    assert!(lists.contains(&merged[0].steps), "{:?}", merged[0].steps);
}

#[test]
fn a_part_deleted_while_another_person_adds_it_to_a_step_is_skipped_until_undo() {
    let reg = registry();
    let (mut a, mut b, data) = two_people(&reg);
    let steps = vec![step(1, &[2], 10.0), step(2, &[3], 5.0)];
    write(
        &mut a,
        &reg,
        data,
        [AssemblyTransaction::RemoveInstance(Uuid::from_u128(3))],
    );
    write(&mut b, &reg, data, [set_steps(steps.clone())]);

    let merged = exchange(&mut a, &mut b, &reg, data);

    let problems = |project: &Project| {
        let view = project.create_view(&reg).unwrap();
        let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
        let assembly = assembly.persistent.clone();
        assembly.explosions()[0]
            .steps
            .iter()
            .map(|step| step.problem(|part| assembly.instance(part).is_some()))
            .collect::<Vec<_>>()
    };
    assert_eq!(merged[0].steps, steps);
    assert_eq!(problems(&a), [None, Some(StepProblem::PartsGone)]);
    a.undo_in(data);
    exchange(&mut a, &mut b, &reg, data);
    assert_eq!(problems(&a), [None, None]);
    assert_eq!(problems(&b), [None, None]);
}

#[test]
fn a_view_deleted_while_another_person_edits_it_stays_deleted() {
    let reg = registry();
    let (mut a, mut b, data) = two_people(&reg);
    write(
        &mut a,
        &reg,
        data,
        [AssemblyTransaction::RemoveExplosion(VIEW)],
    );
    write(
        &mut b,
        &reg,
        data,
        [set_steps(vec![step(1, &[2, 3], 40.0)])],
    );
    assert_eq!(exchange(&mut a, &mut b, &reg, data), []);
}

#[test]
fn two_views_added_at_once_both_stay() {
    let reg = registry();
    let (mut a, mut b, data) = two_people(&reg);
    for (project, id) in [(&mut a, 101), (&mut b, 102)] {
        let view = Explosion {
            id: Uuid::from_u128(id),
            name: "Exploded 2".into(),
            steps: vec![step(id, &[3], 5.0)],
            trails: true,
        };
        write(
            project,
            &reg,
            data,
            [AssemblyTransaction::AddExplosion(view)],
        );
    }
    let merged = exchange(&mut a, &mut b, &reg, data);
    let ids: BTreeSet<_> = merged.iter().map(|e| e.id.as_u128()).collect();
    assert_eq!(ids, BTreeSet::from([100, 101, 102]));
}
