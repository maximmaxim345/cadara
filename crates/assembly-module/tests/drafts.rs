use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::number::Number;
use assembly_module::session::{
    AssemblyDraft, AssemblySession, DraftItem, DraftOrigin, ItemDraft, Items, SessionChange,
};
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::placement::MovedNumbers;
use module::DataSection;
use uuid::Uuid;

mod common;
use common::{assembly_of, at, data_id, instance};

const LEG: u128 = 1;

fn moved(x: f64) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(LEG),
        change: InstanceChange::SetPlacement(at(x)),
    }
}

/// An assembly with one instance, and a session editing that instance in a Move draft.
fn move_draft() -> (Assembly, AssemblySession) {
    let assembly = assembly_of(data_id(), &[(LEG, 0.0, true)]);
    let mut session = AssemblySession::default();
    session.apply(SessionChange::OpenDraft(AssemblyDraft {
        draft: ItemDraft {
            item: DraftItem::Instance(assembly.instances()[0].clone()),
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        },
        parameters_only: false,
    }));
    (assembly, session)
}

fn draft(session: &AssemblySession) -> &AssemblyDraft {
    session.draft.as_ref().expect("the draft is open")
}

#[test]
fn a_new_draft_accepts_as_one_added_instance() {
    let source = data_id();
    let assembly = assembly_of(source, &[(2, 0.0, true)]);
    let new = instance(LEG, source, 4.0, false);
    let draft = AssemblyDraft {
        draft: ItemDraft {
            item: DraftItem::Instance(new.clone()),
            origin: DraftOrigin::New(()),
            preview: true,
            history: vec![],
            redo: vec![],
        },
        parameters_only: false,
    };
    assert_eq!(
        draft.accept(&assembly, None),
        [AssemblyTransaction::AddInstance(new)]
    );
}

#[test]
fn a_drag_stores_only_its_last_placement() {
    let (assembly, mut session) = move_draft();
    for x in [1.0, 2.0, 3.0] {
        session.apply(SessionChange::EditDraft(moved(x)));
    }
    assert_eq!(draft(&session).accept(&assembly, None), [moved(3.0)]);
}

#[test]
fn moving_back_to_where_it_was_stores_nothing() {
    let (assembly, mut session) = move_draft();
    session.apply(SessionChange::EditDraft(moved(5.0)));
    session.apply(SessionChange::EditDraft(moved(0.0)));
    assert!(draft(&session).accept(&assembly, None).is_empty());
}

/// A move of the leg to the given numbers, the others left alone.
fn shifted(translation: [Option<f64>; 3]) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(LEG),
        change: InstanceChange::MoveNumbers(MovedNumbers {
            translation,
            rotation_deg: None,
        }),
    }
}

/// What a Move draft with `edits` writes.
fn written(edits: &[AssemblyTransaction]) -> Vec<AssemblyTransaction> {
    let (assembly, mut session) = move_draft();
    for edit in edits {
        session.apply(SessionChange::EditDraft(edit.clone()));
    }
    draft(&session).accept(&assembly, None)
}

#[test]
fn moves_along_two_axes_store_the_last_number_of_each_once() {
    let x = |x| shifted([Some(x), None, None]);
    let y = |y| shifted([None, Some(y), None]);
    assert_eq!(written(&[x(1.0), x(2.0), y(3.0)]), [x(2.0), y(3.0)]);
    let both = shifted([Some(4.0), Some(5.0), None]);
    let twice = written(&[x(1.0), y(3.0), both.clone()]);
    assert_eq!(twice, std::slice::from_ref(&both));
    assert_eq!(written(&[both, x(6.0)]), [y(5.0), x(6.0)]);
}

#[test]
fn a_number_moved_away_and_back_is_not_stored() {
    let x = |x| shifted([Some(x), None, None]);
    let y = shifted([None, Some(3.0), None]);
    assert_eq!(written(&[x(1.0), y.clone(), x(0.0)]), [y]);
}

#[test]
fn a_number_moved_back_over_a_whole_placement_is_stored() {
    // A draft an older build left in the recovery file stores placements whole.
    let back = shifted([Some(0.0), None, None]);
    let y = shifted([None, Some(3.0), None]);
    let edits = [moved(5.0), back, y];
    assert_eq!(written(&edits), edits);
}

fn overridden(change: InstanceChange) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(LEG),
        change,
    }
}

/// Sets the parameters `all` of the placed part, each by its number.
fn values(all: &[(u128, Option<&str>)]) -> AssemblyTransaction {
    let all = all.iter().map(|(id, text)| {
        let value = text.map(|text| Expression::new(text, Units::default()));
        (Uuid::from_u128(*id), value)
    });
    overridden(InstanceChange::ChangeOverrides(all.collect()))
}

#[test]
fn a_draft_stores_the_last_value_of_each_parameter_it_changed() {
    let (a, b) = (values(&[(8, Some("1"))]), values(&[(9, Some("2"))]));
    let last = values(&[(8, Some("3"))]);
    assert_eq!(
        written(&[a.clone(), b.clone(), last.clone()]),
        [b.clone(), last]
    );
    // Typed and reset again.
    assert_eq!(written(&[a, b.clone(), values(&[(8, None)])]), [b]);
}

#[test]
fn a_value_reset_over_a_whole_table_is_stored() {
    let table = [(8, "1"), (9, "2")]
        .map(|(id, text)| (Uuid::from_u128(id), Expression::new(text, Units::default())));
    let edits = [
        overridden(InstanceChange::SetOverrides(table.into())),
        values(&[(8, None)]),
    ];
    assert_eq!(written(&edits), edits);
}

#[test]
fn rebasing_a_value_keeps_a_concurrent_one_of_another_parameter() {
    let (mut assembly, mut session) = move_draft();
    session.apply(SessionChange::EditDraft(values(&[(8, Some("1"))])));
    assembly.apply(values(&[(9, Some("2"))]));
    let (rebased, _) = draft(&session).clone().rebased(&assembly, None);
    for edit in rebased.accept(&assembly, None) {
        assembly.apply(edit);
    }
    let set = assembly.instances()[0].overrides.values();
    assert_eq!(set.map(|e| e.text.as_str()).collect::<Vec<_>>(), ["1", "2"]);
}

#[test]
fn renaming_a_parameter_rewrites_the_values_a_draft_changed() {
    let (assembly, mut session) = move_draft();
    session.apply(SessionChange::EditDraft(values(&[
        (8, Some("gap * 2")),
        (9, Some("7")),
    ])));
    session.apply(SessionChange::ReplaceInOverrides {
        from: "gap".into(),
        to: "g".into(),
    });
    let expected = values(&[(8, Some("g * 2")), (9, Some("7"))]);
    assert_eq!(draft(&session).accept(&assembly, None), [expected]);
}

#[test]
fn rebasing_a_move_keeps_a_concurrent_one_along_another_axis() {
    let (mut assembly, mut session) = move_draft();
    session.apply(SessionChange::EditDraft(shifted([Some(5.0), None, None])));
    assembly.apply(shifted([None, Some(7.0), None]));
    let (rebased, _) = draft(&session).clone().rebased(&assembly, None);
    for edit in rebased.accept(&assembly, None) {
        assembly.apply(edit);
    }
    assert_eq!(
        assembly.instances()[0].placement.translation,
        [5.0, 7.0, 0.0]
    );
}

#[test]
fn rebasing_keeps_a_concurrent_change_of_another_field() {
    let (mut assembly, mut session) = move_draft();
    session.apply(SessionChange::EditDraft(moved(5.0)));
    assembly.apply(AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(LEG),
        change: InstanceChange::SetGrounded(false),
    });
    let (rebased, kept) = draft(&session).clone().rebased(&assembly, None);
    assert!(kept);
    let DraftItem::Instance(instance) = rebased.draft.item else {
        panic!("the draft holds an instance");
    };
    assert_eq!(instance.placement, at(5.0));
    assert!(!instance.grounded);
}

#[test]
fn an_edit_draft_of_a_removed_instance_becomes_a_new_one() {
    let (mut assembly, session) = move_draft();
    assembly.apply(AssemblyTransaction::RemoveInstance(Uuid::from_u128(LEG)));
    let (rebased, kept) = draft(&session).clone().rebased(&assembly, None);
    assert!(!kept);
    assert!(matches!(
        rebased.accept(&assembly, None).as_slice(),
        [AssemblyTransaction::AddInstance(_)]
    ));
}

#[test]
fn undo_in_a_draft_restores_the_item_and_its_edits() {
    let (assembly, mut session) = move_draft();
    session.apply(SessionChange::EditDraft(moved(1.0)));
    session.apply(SessionChange::CheckpointDraft);
    session.apply(SessionChange::EditDraft(moved(2.0)));
    session.apply(SessionChange::UndoDraft);
    assert_eq!(draft(&session).accept(&assembly, None), [moved(1.0)]);
    session.apply(SessionChange::RedoDraft);
    assert_eq!(draft(&session).accept(&assembly, None), [moved(2.0)]);
}

#[test]
fn an_edit_draft_replaces_its_instance_in_place() {
    let source = data_id();
    let assembly = assembly_of(source, &[(LEG, 0.0, true), (2, 3.0, false)]);
    let mut edited = assembly.instances()[0].clone();
    edited.placement = at(7.0);
    let draft = AssemblyDraft {
        draft: ItemDraft {
            item: DraftItem::Instance(edited.clone()),
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        },
        parameters_only: false,
    };
    let mut items = Items::of(&assembly);
    draft.splice_into(&mut items);
    assert_eq!(items.instances, [edited, assembly.instances()[1].clone()]);
}

#[test]
fn a_draft_without_preview_leaves_the_assembly_as_committed() {
    let draft = AssemblyDraft {
        draft: ItemDraft {
            item: DraftItem::Instance(instance(LEG, data_id(), 0.0, false)),
            origin: DraftOrigin::New(()),
            preview: false,
            history: vec![],
            redo: vec![],
        },
        parameters_only: false,
    };
    let mut items = Items::default();
    draft.splice_into(&mut items);
    assert!(items.instances.is_empty());
}

#[test]
fn renaming_a_parameter_rewrites_the_open_draft_its_checkpoints_and_its_overrides() {
    let (assembly, mut session) = move_draft();
    let edit = |change| {
        SessionChange::EditDraft(AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(LEG),
            change,
        })
    };
    let typed = |text: &str| Expression::new(text, Units::default());
    session.apply(edit(InstanceChange::SetExpression(
        Number::Position(0),
        Some(typed("gap * 2")),
    )));
    session.apply(SessionChange::CheckpointDraft);
    session.apply(edit(InstanceChange::SetOverrides(
        ParameterOverrides::from([(Uuid::from_u128(9), typed("gap"))]),
    )));
    session.apply(SessionChange::ReplaceParameter {
        from: "gap".into(),
        to: "g".into(),
        overrides: true,
    });
    let DraftItem::Instance(item) = &draft(&session).draft.item else {
        panic!("the draft moves an instance");
    };
    let overridden = item.overrides[&Uuid::from_u128(9)].text.clone();
    session.apply(SessionChange::UndoDraft);
    assert_eq!(
        (overridden.as_str(), draft(&session).accept(&assembly, None)),
        (
            "g",
            vec![AssemblyTransaction::EditInstance {
                id: Uuid::from_u128(LEG),
                change: InstanceChange::SetExpression(Number::Position(0), Some(typed("g * 2"))),
            }]
        )
    );
}

#[test]
fn cancel_keeps_a_draft_only_with_an_undo_step_changed_since_it_was_reopened() {
    let (_, mut session) = move_draft();
    assert!(!draft(&session).kept_on_cancel(None));

    session.apply(SessionChange::CheckpointDraft);
    session.apply(SessionChange::EditDraft(moved(5.0)));
    assert!(draft(&session).kept_on_cancel(None));

    let reopened = draft(&session).clone();
    session.apply(SessionChange::SetDraftPreview(false));
    assert!(!draft(&session).kept_on_cancel(Some(&reopened)));

    session.apply(SessionChange::CheckpointDraft);
    session.apply(SessionChange::EditDraft(moved(8.0)));
    assert!(draft(&session).kept_on_cancel(Some(&reopened)));

    session.apply(SessionChange::UndoDraft);
    session.apply(SessionChange::UndoDraft);
    assert!(!draft(&session).kept_on_cancel(None));
}

#[test]
fn a_kept_draft_written_without_parameters_only_loads_with_the_placement_shown() {
    let (_, mut session) = move_draft();
    session.apply(SessionChange::EditDraft(moved(5.0)));
    let mut saved = serde_json::to_value(draft(&session)).unwrap();
    saved.as_object_mut().unwrap().remove("parameters_only");

    let loaded: AssemblyDraft = serde_json::from_value(saved).unwrap();

    assert_eq!(&loaded, draft(&session));
}

#[test]
fn an_open_draft_takes_the_values_its_expressions_have_now() {
    let (_, mut session) = move_draft();
    let gap = |value: &str| {
        vec![Parameter {
            id: Uuid::from_u128(9),
            name: "gap".into(),
            expression: Expression::new(value, Units::default()),
        }]
    };
    session.apply(SessionChange::EditDraft(
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(LEG),
            change: InstanceChange::SetExpression(
                Number::Position(0),
                Some(Expression::new("gap * 2", Units::default())),
            ),
        },
    ));
    let edited = draft(&session).draft.origin.clone();
    let x = |session: &AssemblySession| match &draft(session).draft.item {
        DraftItem::Instance(instance) => instance.placement.translation[0],
        DraftItem::Joint(_)
        | DraftItem::MotionLink(_)
        | DraftItem::Pattern(_)
        | DraftItem::Explosion(_) => {
            panic!("the draft moves an instance")
        }
    };

    session.apply(SessionChange::SyncDraft(gap("10")));
    assert!((x(&session) - 20.0).abs() < 1e-9);
    session.apply(SessionChange::SyncDraft(gap("15")));
    assert!((x(&session) - 30.0).abs() < 1e-9);

    session.apply(SessionChange::SyncDraft(vec![]));
    assert!(
        (x(&session) - 30.0).abs() < 1e-9,
        "without its parameter it keeps the value"
    );
    assert_eq!(draft(&session).draft.origin, edited, "no edit was recorded");
}

/// The Move draft of an instance moved to `x`, whose instance was removed under the dialog.
fn moved_and_removed(x: f64) -> (Assembly, AssemblySession) {
    let (mut assembly, mut session) = move_draft();
    session.apply(SessionChange::EditDraft(moved(x)));
    let last = DraftItem::Instance(assembly.instances()[0].clone());
    assembly.apply(AssemblyTransaction::RemoveInstance(Uuid::from_u128(LEG)));
    session.apply(SessionChange::SetDraftDeleted(Some(last)));
    (assembly, session)
}

fn accepted(assembly: &Assembly, session: &AssemblySession) -> Vec<AssemblyTransaction> {
    draft(session).accept(assembly, session.draft_deleted.as_ref())
}

#[test]
fn accepting_an_edit_of_a_removed_instance_adds_it_as_it_was_and_edits_it() {
    let (mut assembly, session) = moved_and_removed(5.0);

    let accepted = accepted(&assembly, &session);

    assert!(matches!(
        &accepted[..],
        [AssemblyTransaction::AddInstance(_), edit] if *edit == moved(5.0)
    ));
    for tx in accepted {
        assembly.apply(tx);
    }
    assert_eq!(assembly.instances().len(), 1);
    assert_eq!(assembly.instances()[0].placement, at(5.0));
}

#[test]
fn an_accepted_edit_stays_where_the_removal_is_undone() {
    let (removed, session) = moved_and_removed(5.0);
    let (mut assembly, _) = move_draft();

    for tx in accepted(&removed, &session) {
        assembly.apply(tx);
    }

    assert_eq!(assembly.instances().len(), 1);
    assert_eq!(assembly.instances()[0].placement, at(5.0));
}

#[test]
fn a_draft_opened_again_stays_an_edit_of_its_removed_instance() {
    let (assembly, session) = moved_and_removed(5.0);

    let (rebased, kept) = draft(&session)
        .clone()
        .rebased(&assembly, session.draft_deleted.as_ref());

    assert!(kept);
    assert!(matches!(rebased.draft.origin, DraftOrigin::Edit { .. }));
}
