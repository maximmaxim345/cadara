//! What the tools for the edits of a part outside its step dialogs write and refuse.

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::sketch::{Plane, Sketch, SketchChange, SketchPlane};
use modeling_module::operation::{hole::Hole, ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    Create, Delete, ModelingTransaction as T, PersistentData, Reorder,
};
use modeling_module::session_data::{Rollback, SessionChange, SessionData};
use modeling_module::tool::folders::{self, MoveRefusal, RowMove};
use modeling_module::tool::parameters::{NameRefusal, ParameterTool, Stays};
use modeling_module::tool::{self, expressions, steps, StepTool, Writes};
use module::tool::Write;
use module::DataSection;
use uuid::Uuid;

/// The id of the step or folder written as `name`.
fn id(name: char) -> Uuid {
    Uuid::from_u128(name as u128)
}

fn ids(names: &str) -> Vec<Uuid> {
    names.chars().map(id).collect()
}

/// The steps `a` to `f`, each folder as its name and its steps.
fn part(folders: &[(char, &str)]) -> PersistentData {
    let mut data = PersistentData::default();
    for name in 'a'..='f' {
        data.apply(T::Create(Create {
            id: id(name),
            before: None,
            name: name.to_string(),
            operation: ModelingOperation::Hole(Hole::default()),
            part_number: None,
            folder: None,
            joins_touching: true,
        }));
    }
    for (folder, steps) in folders {
        data.apply(T::Group {
            id: id(*folder),
            name: folder.to_string(),
            steps: ids(steps),
        });
    }
    data
}

fn session(change: SessionChange) -> SessionData {
    let mut session = SessionData::default();
    session.apply(change);
    session
}

/// The changes to the part and to the session among `writes`, each in order.
fn split(writes: Writes) -> (Vec<T>, Vec<SessionChange>) {
    let (mut saved, mut temporary) = (Vec::new(), Vec::new());
    for write in writes {
        match write {
            Write::Persistent(change) => saved.push(change),
            Write::Session(change) => temporary.push(change),
        }
    }
    (saved, temporary)
}

fn saved(writes: Writes) -> Vec<T> {
    let (saved, temporary) = split(writes);
    assert_eq!(temporary, []);
    saved
}

fn suppress(name: char, suppressed: bool) -> T {
    T::Suppress {
        step_id: id(name),
        suppressed,
    }
}

fn joins(name: char, before: Option<char>, folder: char) -> T {
    T::Reorder(Reorder {
        id: id(name),
        before: before.map(id),
        folder: Some(id(folder)),
    })
}

#[test]
fn a_drafted_sketch_moves_to_another_plane_as_an_undo_step_of_its_own() {
    let data = part(&[]);
    let sketch = ModelingOperation::Sketch(Sketch::default());
    let draft = StepTool::new_draft(id('s'), "Sketch 1".into(), sketch, None, None);
    let mut session = SessionData::default();
    for change in split(StepTool::open(draft)).1 {
        session.apply(change);
    }
    let tool = StepTool::new(&data, &session);
    let plane = SketchPlane::World(Plane::YZ);
    let placed = SessionChange::EditDraft(T::Edit {
        step_id: id('s'),
        change: ModelingChange::Sketch(SketchChange::SetBase(plane.clone())),
    });
    assert_eq!(
        split(tool.place_sketch(plane.clone(), true)),
        (vec![], vec![SessionChange::CheckpointDraft, placed.clone()])
    );
    assert_eq!(
        split(tool.place_sketch(plane, false)),
        (vec![], vec![placed])
    );
}

#[test]
fn a_typed_name_is_trimmed_and_a_blank_one_is_none() {
    assert_eq!(tool::typed_name("  Base plate "), Some("Base plate"));
    assert_eq!(tool::typed_name("   "), None);
}

#[test]
fn a_name_an_item_has_already_writes_nothing() {
    let data = part(&[('F', "bc")]);
    assert_eq!(saved(steps::rename(&data, id('a'), "a").unwrap()), []);
    assert_eq!(saved(folders::rename(&data, id('F'), "F").unwrap()), []);
    steps::rename(&data, id('z'), "a").expect_err("no such step");
    folders::rename(&data, id('a'), "a").expect_err("no such folder");
}

#[test]
fn only_the_steps_that_change_are_suppressed_unless_they_are_a_folder() {
    let mut data = part(&[('F', "bc")]);
    data.apply(suppress('b', true));
    assert_eq!(
        saved(steps::suppress(&data, &ids("abf"), true)),
        [suppress('a', true), suppress('f', true)]
    );
    assert_eq!(
        saved(steps::suppress(&data, &ids("bc"), true)),
        [suppress('b', true), suppress('c', true)],
        "the undo entry names the folder"
    );
    assert_eq!(saved(steps::suppress(&data, &ids("a"), false)), []);
}

#[test]
fn deleting_the_sketch_being_edited_leaves_it_first() {
    let data = part(&[]);
    let editing = session(SessionChange::EnterSketch(id('b')));
    let delete = |name: char| {
        T::Delete(Delete {
            id: id(name),
            name: name.to_string(),
        })
    };
    let writes = steps::delete(&data, &editing, &ids("cb"));
    assert_eq!(
        writes.into_iter().collect::<Vec<_>>(),
        [
            Write::Session(SessionChange::LeaveSketch),
            Write::Persistent(delete('b')),
            Write::Persistent(delete('c')),
        ]
    );
    assert_eq!(
        saved(steps::delete(&data, &editing, &ids("a"))),
        [delete('a')]
    );
}

#[test]
fn steps_apart_are_grouped_with_those_between_them() {
    let data = part(&[]);
    let grouped = folders::group(&data, &ids("db"), id('G'), None).unwrap();
    assert!(grouped.new);
    assert_eq!(grouped.folder, id('G'));
    assert_eq!(
        saved(grouped.writes),
        [T::Group {
            id: id('G'),
            name: "Folder 1".into(),
            steps: ids("bcd"),
        }]
    );
}

#[test]
fn a_whole_folder_and_steps_around_it_become_that_folder() {
    let data = part(&[('F', "cd")]);
    let grouped = folders::group(&data, &ids("acdf"), id('G'), None).unwrap();
    assert!(!grouped.new);
    assert_eq!(grouped.folder, id('F'));
    assert_eq!(
        saved(grouped.writes),
        [
            joins('b', Some('c'), 'F'),
            joins('a', Some('b'), 'F'),
            joins('e', Some('f'), 'F'),
            joins('f', None, 'F'),
        ],
        "the nearest first"
    );
}

#[test]
fn a_folder_and_steps_inside_one_are_not_grouped() {
    let data = part(&[('F', "bcd")]);
    for steps in ["c", "bcd", "z", ""] {
        assert!(!folders::can_group(&data, &ids(steps)), "{steps}");
        assert_eq!(folders::group(&data, &ids(steps), id('G'), None), None);
    }
    let grouped = folders::group(&data, &ids("b"), id('G'), None).expect("it is at the edge");
    assert!(grouped.new, "it leaves its folder");
}

#[test]
fn a_new_folder_takes_the_lowest_free_number() {
    let mut data = part(&[('F', "a"), ('G', "b")]);
    assert_eq!(folders::next_name(&data), "Folder 1");
    data.apply(T::RenameFolder {
        id: id('G'),
        new_name: "Folder 1".into(),
    });
    assert_eq!(folders::next_name(&data), "Folder 2");
}

#[test]
fn a_folder_goes_into_no_other_folder() {
    let data = part(&[('F', "ab"), ('G', "de")]);
    let moved = RowMove {
        row: id('F'),
        to: 4,
        folder: Some(id('G')),
    };
    let refusal = folders::move_row(&data, &SessionData::default(), moved);
    assert_eq!(refusal, Err(MoveRefusal::FolderInFolder));
}

#[test]
fn the_rollback_bar_stays_in_its_gap_when_the_step_above_it_moves() {
    let data = part(&[]);
    let rolled_back = session(SessionChange::SetRollback(Rollback::After(id('b'))));
    let to_the_end = |name| RowMove {
        row: id(name),
        to: 6,
        folder: None,
    };
    let (moved, bar) = split(folders::move_row(&data, &rolled_back, to_the_end('b')).unwrap());
    assert_eq!(moved.len(), 1);
    assert_eq!(bar, [SessionChange::SetRollback(Rollback::After(id('a')))]);
    let (_, bar) = split(folders::move_row(&data, &rolled_back, to_the_end('c')).unwrap());
    assert_eq!(bar, []);
}

#[test]
fn a_row_dropped_where_it_is_writes_nothing_but_may_leave_its_folder() {
    let data = part(&[('F', "ab")]);
    let session = SessionData::default();
    let drop = |folder| {
        let moved = RowMove {
            row: id('b'),
            to: 2,
            folder,
        };
        saved(folders::move_row(&data, &session, moved).unwrap())
    };
    assert_eq!(drop(Some(id('F'))), []);
    assert_eq!(
        drop(None),
        [T::Reorder(Reorder {
            id: id('b'),
            before: Some(id('c')),
            folder: None,
        })]
    );
}

fn parameter(n: u128, name: &str, text: &str) -> Parameter {
    Parameter {
        id: Uuid::from_u128(n),
        name: name.into(),
        expression: Expression::new(text, Units::default()),
    }
}

/// `wall` of 3 mm, `gap` that reads it and the diameter of the hole `a` that reads `gap`.
fn parametric() -> PersistentData {
    let mut data = part(&[]);
    data.apply(T::SetParameter(parameter(1, "wall", "3 mm")));
    data.apply(T::SetParameter(parameter(2, "gap", "wall * 2")));
    data.apply(expressions::set(
        id('a'),
        Input::Number(Number::Diameter),
        Some(Expression::new("gap", Units::default())),
    ));
    data
}

#[test]
fn a_parameter_takes_only_a_free_and_valid_name() {
    let data = parametric();
    let tool = ParameterTool::new(&data, &[], None);
    for (name, refusal) in [
        ("", NameRefusal::Missing),
        ("mm", NameRefusal::IsUnit("mm".into())),
        ("2nd", NameRefusal::Malformed),
        ("gap", NameRefusal::Taken("gap".into())),
    ] {
        let added = tool.save(Some(parameter(3, name, "1 mm")), None);
        assert_eq!(added, Err(refusal.clone()));
        let renamed = tool.save(None, Some(("wall".into(), name.into())));
        assert_eq!(renamed, Err(refusal));
    }
}

#[test]
fn changing_and_renaming_a_parameter_at_once_changes_it_first() {
    let data = parametric();
    let changed = parameter(1, "wall", "4 mm");
    let renamed = ("wall".to_owned(), "side".to_owned());
    let writes = ParameterTool::new(&data, &[], None).save(Some(changed.clone()), Some(renamed));
    assert_eq!(
        saved(writes.unwrap()),
        [
            T::SetParameter(changed),
            T::RenameParameter {
                from: "wall".into(),
                to: "side".into(),
            },
        ]
    );
}

#[test]
fn a_name_that_makes_a_formula_too_long_is_refused() {
    let mut data = parametric();
    let sum = vec!["wall"; 4000].join(" + ");
    data.apply(T::SetParameter(parameter(3, "sum", &sum)));
    let tool = ParameterTool::new(&data, &[], None);
    let long = "w".repeat(30);
    assert_eq!(
        tool.save(None, Some(("wall".into(), long))),
        Err(NameRefusal::TooLong("wall".into()))
    );
    data.apply(T::SetParameter(parameter(
        1,
        "wall",
        "1234567.123456789 mm",
    )));
    let tool = ParameterTool::new(&data, &[], None);
    assert_eq!(tool.delete("wall"), Err(Stays("wall".into())));
}

#[test]
fn deleting_a_parameter_leaves_its_value_also_one_of_the_assembly_around() {
    let mut data = parametric();
    data.apply(T::SetParameter(parameter(1, "wall", "outside / 2")));
    let outer = [parameter(9, "outside", "8 mm")];
    let value = |outer| {
        let writes = ParameterTool::new(&data, outer, None).delete("wall");
        match &saved(writes.unwrap())[..] {
            [T::DeleteParameter { value, .. }] => value.clone(),
            other => panic!("one deletion: {other:?}"),
        }
    };
    assert_eq!(value(&outer).as_deref(), Some("(4 mm)"));
    assert_eq!(value(&[]), None, "its uses stay unresolved");
}
