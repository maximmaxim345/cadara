//! Undo and Redo between the edits of two people who change the same steps and parameters apart:
//! a view that goes on from the view before equals a replay of the whole log, also where the
//! rules for edits made apart repair one (`docs/specs/history-semantics.md` section 16).

#[path = "../../project/tests/common/random.rs"]
mod random;

use modeling_module::expression::Parameter;
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::{hole::Hole, sketch::Sketch, ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{Create, Delete, ModelingTransaction as T, Rename, Reorder};
use modeling_module::ModelingModule;
use project::{
    Change, ChangeBuilder, DataId, LogEntry, LogKey, LogPayload, ModuleRegistry, Project,
    ProjectView, UserId,
};
use random::Random;
use uuid::Uuid;

const NAMES: [&str; 4] = ["width", "height", "depth", "size"];

/// The registry with the repairs of edits made apart, as in the app.
fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register_edits_objects::<ModelingModule>();
    reg.register_field_writes::<ModelingModule>();
    reg
}

fn new_part(project: &mut Project, reg: &ModuleRegistry, name: &str) -> DataId {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let planned = view.create_document::<ModelingModule>(&mut cb, name.try_into().unwrap());
    let part = planned.primary;
    project.apply_changes(cb, reg).unwrap();
    part
}

/// A change to a step or a parameter `project` shows in `part`, or a new one.
fn change(random: &mut Random, project: &Project, reg: &ModuleRegistry, part: DataId) -> T {
    let view = project.create_view(reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let steps: Vec<(Uuid, String)> = data
        .persistent
        .steps()
        .iter()
        .map(|step| (step.id, step.name.clone()))
        .collect();
    let number = random.below(1_000);
    let name = NAMES[random.below(NAMES.len())];
    let picked = (!steps.is_empty()).then(|| steps[random.below(steps.len())].clone());
    match (random.below(16), picked) {
        (0 | 1 | 9..=11, _) => T::SetParameter(Parameter::new(name, number.to_string())),
        (2 | 12..=14, _) => T::RenameParameter {
            from: name.into(),
            to: NAMES[random.below(NAMES.len())].into(),
        },
        (3, _) => T::DeleteParameter {
            name: name.into(),
            value: None,
            settled: None,
        },
        (4, Some((id, name))) => T::Delete(Delete { id, name }),
        (5, Some((id, _))) => T::Rename(Rename {
            id,
            new_name: format!("Step {number}"),
        }),
        (6, Some((id, _))) => T::Reorder(Reorder {
            id,
            before: Some(steps[random.below(steps.len())].0).filter(|before| *before != id),
            folder: None,
        }),
        (7, Some((step_id, _))) => T::Suppress {
            step_id,
            suppressed: number.is_multiple_of(2),
        },
        (8, Some((step_id, _))) => T::Edit {
            step_id,
            change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                depth: f64::from(u32::try_from(number).unwrap()),
            })),
        },
        _ => T::Create(Create {
            id: Uuid::from_u128(u128::from(random.next())),
            before: None,
            name: format!("Step {number}"),
            operation: if number.is_multiple_of(2) {
                ModelingOperation::Hole(Hole::default())
            } else {
                ModelingOperation::Sketch(Sketch::default())
            },
            part_number: None,
            joins_touching: true,
            folder: None,
        }),
    }
}

fn shown(view: &ProjectView) -> (serde_json::Value, String) {
    let reports = format!("{:?}", view.reports());
    (serde_json::to_value(view).unwrap(), reports)
}

fn run(seed: u64, reg: &ModuleRegistry, turned: &mut usize, went_on: &mut usize) {
    let mut random = Random(seed);
    let mut project = Project::new();
    let parts = [
        new_part(&mut project, reg, "/a"),
        new_part(&mut project, reg, "/b"),
    ];
    let users = [UserId::local(), UserId::new()];
    // Copies have sessions of their own, whose Undo leaves the documents there.
    let mut people = users.map(|user| project.fork_replica(user));
    for step in 0..150 {
        let (who, part) = (random.below(2), parts[random.below(2)]);
        // The history of the part or that of the project, which both hold changes to the part.
        let scoped = random.below(3) > 0;
        let mut turns = false;
        match random.below(20) {
            0..8 => {
                let args = change(&mut random, &people[who], reg, part);
                let view = people[who].create_view(reg).unwrap();
                let mut cb = ChangeBuilder::from(&view);
                let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
                data.apply_persistent(args, &mut cb);
                if scoped {
                    people[who].apply_changes_in(cb, part, reg).unwrap();
                } else {
                    people[who].apply_changes(cb, reg).unwrap();
                }
            }
            8..17 => {
                let entries = people[who].log_len();
                match (random.below(5) < 3, scoped) {
                    (true, true) => people[who].undo_in(part),
                    (true, false) => people[who].undo(),
                    (false, true) => people[who].redo_in(part),
                    (false, false) => people[who].redo(),
                }
                turns = people[who].log_len() > entries;
            }
            _ => {
                let other = people[1 - who].fork_replica(UserId::local());
                people[who].merge_remote(&other, reg).unwrap();
            }
        }
        let project = &people[who];
        let whole = project.whole_replays();
        let view = project.create_view(reg).unwrap();
        *turned += usize::from(turns);
        *went_on += usize::from(turns && project.whole_replays() == whole);
        let from_start = project.fork_replica(users[who]);
        assert_eq!(
            shown(&view),
            shown(&from_start.create_view(reg).unwrap()),
            "seed {seed}, step {step}"
        );
    }
}

#[test]
fn views_after_undo_and_redo_between_edits_made_apart_equal_whole_replays() {
    let reg = registry();
    let (mut turned, mut went_on) = (0, 0);
    for seed in 0..12 {
        run(seed, &reg, &mut turned, &mut went_on);
    }
    assert!(
        went_on > turned * 3 / 4,
        "{went_on} of {turned} went on from the view before"
    );
}

/// Sets the parameter `name` of `part`, in the history of the part when `scoped` and in that of
/// the project otherwise.
fn set(
    project: &mut Project,
    reg: &ModuleRegistry,
    part: DataId,
    name: &str,
    value: usize,
    scoped: bool,
) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let args = T::SetParameter(Parameter::new(name, value.to_string()));
    data.apply_persistent(args, &mut cb);
    if scoped {
        project.apply_changes_in(cb, part, reg).unwrap();
    } else {
        project.apply_changes(cb, reg).unwrap();
    }
}

/// The names of the parameters `project` shows in `part`, after comparing its view with one of a
/// copy, which replays the whole log.
#[track_caller]
fn names(project: &Project, reg: &ModuleRegistry, part: DataId) -> Vec<String> {
    let view = project.create_view(reg).unwrap();
    let from_start = project.fork_replica(UserId::local());
    assert_eq!(shown(&view), shown(&from_start.create_view(reg).unwrap()));
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let names = data.persistent.parameters().iter().map(|p| p.name.clone());
    names.collect()
}

/// A project whose log is long enough that a view after an Undo of what follows starts from a
/// snapshot, with the parameter `other` in its part.
fn long_project(reg: &ModuleRegistry) -> (Project, DataId) {
    let mut project = Project::new();
    let part = new_part(&mut project, reg, "/a");
    let mut project = project.fork_replica(UserId::local());
    for value in 0..40 {
        set(&mut project, reg, part, "other", value, true);
    }
    (project, part)
}

/// A value set on a parameter whose creation is undone adds none, in whichever order the Undos
/// and Redos of the two histories come (`docs/specs/history-semantics.md` section 16).
#[test]
fn a_value_goes_with_the_parameter_an_undo_in_another_history_takes() {
    let reg = registry();
    let (both, none) = (&["other", "width"][..], &["other"][..]);
    for steps in [
        [
            ("undo value", both),
            ("undo creation", none),
            ("redo value", none),
            ("redo creation", both),
        ],
        [
            ("undo value", both),
            ("undo creation", none),
            ("redo creation", both),
            ("redo value", both),
        ],
        [
            ("undo creation", none),
            ("undo value", none),
            ("redo value", none),
            ("redo creation", both),
        ],
        [
            ("undo creation", none),
            ("undo value", none),
            ("redo creation", both),
            ("redo value", both),
        ],
        [
            ("undo creation", none),
            ("redo creation", both),
            ("undo value", both),
            ("redo value", both),
        ],
    ] {
        let (mut project, part) = long_project(&reg);
        set(&mut project, &reg, part, "width", 1, false);
        set(&mut project, &reg, part, "width", 7, true);
        assert_eq!(names(&project, &reg, part), both);
        for (step, shows) in steps {
            match step {
                "undo value" => project.undo_in(part),
                "undo creation" => project.undo(),
                "redo value" => project.redo_in(part),
                _ => project.redo(),
            }
            assert_eq!(names(&project, &reg, part), shows, "{step} of {steps:?}");
        }
    }
}

/// A faulty writer can put a change of the part into an entry of user state, which the rules
/// repair like any other.
#[test]
fn a_change_among_user_state_goes_with_the_parameter_an_undo_takes() {
    let reg = registry();
    let (mut project, part) = long_project(&reg);
    let mut peer = project.fork_replica(UserId::new());
    set(&mut peer, &reg, part, "other", 40, true);
    let session = peer.log().last().unwrap().key().session;
    project.merge_remote(&peer, &reg).unwrap();
    set(&mut project, &reg, part, "width", 1, false);

    let creation = project.log().last().unwrap().key();
    let args = T::SetParameter(Parameter::new("width", "7".to_string()));
    let faulty = LogEntry::new(
        LogKey {
            lamport: creation.lamport + 1,
            session,
        },
        0,
        None,
        Some(vec![creation]),
        LogPayload::UserState(vec![Change::new_transaction::<ModelingModule>(part, args)]),
    );
    let delivery = project.receive(std::slice::from_ref(&faulty), &reg);
    assert_eq!((delivery.exposed, delivery.refused), (1, 0));
    assert_eq!(names(&project, &reg, part), ["other", "width"]);
    project.undo();
    assert_eq!(names(&project, &reg, part), ["other"]);
}
