//! Two users on two replicas of one project exchanging entries: the merges of
//! `docs/specs/named-views.md` section 1 "Two users" and acceptance 2, 3, 7 and 9.

mod common;

use common::*;
use project::{BranchId, DocumentId, ModuleRegistry, Project};
use render_setup::{RenderSetup, RenderSetupChange};

/// Both replicas take each other's entries, in both orders of delivery for a third.
fn exchange(
    a: &mut Project,
    b: &mut Project,
    reg: &ModuleRegistry,
    document: DocumentId,
) -> RenderSetup {
    let (a0, b0) = (
        a.fork_replica(project::UserId::new()),
        b.fork_replica(project::UserId::new()),
    );
    let mut c = a0.fork_replica(project::UserId::new());
    let mut d = b0.fork_replica(project::UserId::new());
    deliver(&b0, &mut c, reg);
    deliver(&a0, &mut d, reg);
    deliver(&b0, a, reg);
    deliver(&a0, b, reg);
    let result = setup(a, reg, document);
    for other in [&*b, &c, &d] {
        assert_eq!(
            setup(other, reg, document),
            result,
            "every replica and delivery order agrees"
        );
    }
    result
}

fn lamport(project: &Project) -> u64 {
    serde_json::to_value(project.log().last().unwrap()).unwrap()["lamport"]
        .as_u64()
        .unwrap()
}

/// A note in the document, which raises the writer's clock.
fn note(project: &mut Project, reg: &ModuleRegistry, data: project::DataId) {
    let view = project.create_view(reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.open_data_by_id::<NoteKind>(data)
        .unwrap()
        .apply_persistent("note".into(), &mut cb);
    project.apply_changes_in(cb, data, reg).unwrap();
}

#[test]
fn two_first_saves_offline_make_one_render_setup_with_both_views() {
    let reg = registry();
    let (mut a, document, data) = project(&reg);
    let mut b = replica(&a);
    save(&mut a, &reg, document, data, 0.0);
    save(&mut b, &reg, document, data, 1.0);
    let merged = exchange(&mut a, &mut b, &reg, document);
    assert_eq!(merged.views().len(), 2);
    assert_eq!(names(&a, &reg, document), ["View 1", "View 1 (2)"]);
    let view = a.create_view(&reg).unwrap();
    let setups = view
        .open_document(document)
        .unwrap()
        .data()
        .iter()
        .filter(|d| view.module_of(**d) == Some(project::fixed::RENDER_SETUP_MODULE))
        .count();
    assert_eq!(setups, 1);
    assert!(view.reports().is_empty(), "{:?}", view.reports());
    save(&mut a, &reg, document, data, 2.0);
    assert_eq!(names(&a, &reg, document).last().unwrap(), "View 2");
}

#[test]
fn undo_of_the_first_save_keeps_a_view_another_user_saved_after_it() {
    let reg = registry();
    let (mut a, document, data) = project(&reg);
    save(&mut a, &reg, document, data, 0.0);
    let mut b = replica(&a);
    save(&mut b, &reg, document, data, 1.0);
    a.undo_in(data);
    exchange(&mut a, &mut b, &reg, document);
    assert_eq!(names(&a, &reg, document), ["View 2"]);
    assert_eq!(names(&b, &reg, document), ["View 2"]);
}

#[test]
fn two_saves_of_one_number_offline_show_apart_and_agree_on_the_counter() {
    let reg = registry();
    let (mut a, document, data) = project(&reg);
    for yaw in [0.0, 0.1, 0.2] {
        save(&mut a, &reg, document, data, yaw);
    }
    let third = setup(&a, &reg, document).views()[2].id;
    change(
        &mut a,
        &reg,
        document,
        data,
        RenderSetupChange::Delete(third),
    );
    let mut b = replica(&a);
    save(&mut a, &reg, document, data, 0.3);
    save(&mut b, &reg, document, data, 0.4);
    let merged = exchange(&mut a, &mut b, &reg, document);
    assert_eq!(merged.last_number(), 4);
    assert_eq!(
        names(&b, &reg, document),
        ["View 1", "View 2", "View 4", "View 4 (2)"]
    );
}

#[test]
fn two_updates_offline_end_with_one_content_whole_and_show_in_the_review() {
    let reg = registry();
    let (mut a, document, data) = project(&reg);
    let id = save(&mut a, &reg, document, data, 0.0);
    let mut b = replica(&a);
    hide(&mut a, &reg, data, 1, true);
    let from_a = content(&a, &reg, data, 1.0);
    change(
        &mut a,
        &reg,
        document,
        data,
        RenderSetupChange::SetContent {
            id,
            content: from_a.clone(),
        },
    );
    hide(&mut b, &reg, data, 2, true);
    let from_b = content(&b, &reg, data, 2.0);
    change(
        &mut b,
        &reg,
        document,
        data,
        RenderSetupChange::SetContent {
            id,
            content: from_b.clone(),
        },
    );
    let later = if lamport(&a) > lamport(&b) {
        &from_a
    } else {
        &from_b
    };
    let tie = lamport(&a) == lamport(&b);
    let merged = exchange(&mut a, &mut b, &reg, document);
    let kept = &merged.view(id).unwrap().content;
    assert!(kept == &from_a || kept == &from_b, "never a mix");
    if !tie {
        assert_eq!(kept, later, "the higher log key wins");
    }
    let items = a.review_items(&reg, BranchId::main()).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].target, serde_json::json!([id, "content"]));
}

#[test]
fn two_renames_offline_agree_and_a_rename_and_an_update_both_land() {
    let reg = registry();
    let (mut a, document, data) = project(&reg);
    let id = save(&mut a, &reg, document, data, 0.0);
    let mut b = replica(&a);
    change(
        &mut a,
        &reg,
        document,
        data,
        RenderSetupChange::Rename {
            id,
            name: "Front".into(),
        },
    );
    change(
        &mut b,
        &reg,
        document,
        data,
        RenderSetupChange::Rename {
            id,
            name: "Side".into(),
        },
    );
    let merged = exchange(&mut a, &mut b, &reg, document);
    assert!(["Front", "Side"].contains(&merged.view(id).unwrap().name.as_str()));

    let mut b = replica(&a);
    change(
        &mut a,
        &reg,
        document,
        data,
        RenderSetupChange::Rename {
            id,
            name: "Hinge".into(),
        },
    );
    let updated = content(&b, &reg, data, 3.0);
    change(
        &mut b,
        &reg,
        document,
        data,
        RenderSetupChange::SetContent {
            id,
            content: updated.clone(),
        },
    );
    let before = a.review_items(&reg, BranchId::main()).unwrap().len();
    let merged = exchange(&mut a, &mut b, &reg, document);
    let view = merged.view(id).unwrap();
    assert_eq!((view.name.as_str(), &view.content), ("Hinge", &updated));
    assert_eq!(
        a.review_items(&reg, BranchId::main()).unwrap().len(),
        before,
        "no item for a rename beside an update"
    );
}

#[test]
fn a_delete_wins_over_an_update_or_a_rename_in_either_key_order() {
    let reg = registry();
    for delete_later in [false, true] {
        for rename in [false, true] {
            let (mut a, document, data) = project(&reg);
            let id = save(&mut a, &reg, document, data, 0.0);
            let mut b = replica(&a);
            if delete_later {
                note(&mut a, &reg, data);
                note(&mut a, &reg, data);
            } else {
                note(&mut b, &reg, data);
                note(&mut b, &reg, data);
            }
            change(&mut a, &reg, document, data, RenderSetupChange::Delete(id));
            let edit = if rename {
                RenderSetupChange::Rename {
                    id,
                    name: "Kept".into(),
                }
            } else {
                RenderSetupChange::SetContent {
                    id,
                    content: content(&b, &reg, data, 1.0),
                }
            };
            change(&mut b, &reg, document, data, edit);
            assert_eq!(lamport(&a) > lamport(&b), delete_later);
            let merged = exchange(&mut a, &mut b, &reg, document);
            assert!(
                merged.views().is_empty(),
                "delete later {delete_later}, rename {rename}"
            );
            assert_eq!(a.review_items(&reg, BranchId::main()).unwrap().len(), 1);
        }
    }
}

/// A project where A deleted a view while B, not having seen it, wrote `edit`, both merged,
/// and the view as it was before.
fn deleted_beside(
    reg: &ModuleRegistry,
    delete_later: bool,
    edit: impl Fn(&Project, project::DataId, uuid::Uuid) -> RenderSetupChange,
) -> (
    Project,
    Project,
    DocumentId,
    project::DataId,
    render_setup::NamedView,
) {
    let (mut a, document, data) = project(reg);
    save(&mut a, reg, document, data, 0.0);
    let id = save(&mut a, reg, document, data, 0.1);
    save(&mut a, reg, document, data, 0.2);
    let before = setup(&a, reg, document).view(id).unwrap().clone();
    let mut b = replica(&a);
    note(if delete_later { &mut a } else { &mut b }, reg, data);
    change(&mut a, reg, document, data, RenderSetupChange::Delete(id));
    let edit = edit(&b, data, id);
    change(&mut b, reg, document, data, edit);
    exchange(&mut a, &mut b, reg, document);
    (a, b, document, data, before)
}

#[test]
fn a_delete_beside_an_update_settles_both_ways() {
    let reg = registry();
    for delete_later in [false, true] {
        let update = |b: &Project, data, id| RenderSetupChange::SetContent {
            id,
            content: content(b, &reg, data, 5.0),
        };
        let (mut a, mut b, document, data, before) = deleted_beside(&reg, delete_later, update);
        let updated = content(&b, &reg, data, 5.0);
        let item = a.review_items(&reg, BranchId::main()).unwrap().remove(0);
        assert_eq!(item.current, Some(serde_json::Value::Null));

        let mut kept_deleted = replica(&a);
        kept_deleted
            .choose(&reg, &item, &serde_json::Value::Null)
            .unwrap();
        assert!(setup(&kept_deleted, &reg, document)
            .view(before.id)
            .is_none());
        assert!(kept_deleted
            .review_items(&reg, BranchId::main())
            .unwrap()
            .is_empty());

        let taken = item
            .alternatives
            .iter()
            .find(|(_, value)| !value.is_null())
            .unwrap();
        a.choose(&reg, &item, &taken.1).unwrap();
        let merged = exchange(&mut a, &mut b, &reg, document);
        let view = merged.view(before.id).unwrap();
        assert_eq!((&view.name, &view.content), (&before.name, &updated));
        assert_eq!(
            names(&b, &reg, document),
            ["View 1", "View 2", "View 3"],
            "the view is back in its place"
        );
        assert!(b.review_items(&reg, BranchId::main()).unwrap().is_empty());

        a.undo_in(item.data);
        assert!(setup(&a, &reg, document).view(before.id).is_none());
        assert_eq!(
            a.review_items(&reg, BranchId::main()).unwrap(),
            [item],
            "undoing the choice brings the item back"
        );
    }
}

#[test]
fn a_delete_beside_a_rename_settles_both_ways() {
    let reg = registry();
    for delete_later in [false, true] {
        let rename = |_: &Project, _, id| RenderSetupChange::Rename {
            id,
            name: "Kept".into(),
        };
        let (mut a, _, document, _, before) = deleted_beside(&reg, delete_later, rename);
        let item = a.review_items(&reg, BranchId::main()).unwrap().remove(0);
        let mut kept_deleted = replica(&a);
        kept_deleted
            .choose(&reg, &item, &serde_json::Value::Null)
            .unwrap();
        assert!(setup(&kept_deleted, &reg, document)
            .view(before.id)
            .is_none());
        a.choose(&reg, &item, &serde_json::json!("Kept")).unwrap();
        let view = setup(&a, &reg, document).view(before.id).unwrap().clone();
        assert_eq!((view.name, view.content), ("Kept".into(), before.content));
        for project in [&a, &kept_deleted] {
            assert!(project
                .review_items(&reg, BranchId::main())
                .unwrap()
                .is_empty());
        }
    }
}

#[test]
fn a_choice_between_two_updates_never_brings_back_a_view_deleted_unseen() {
    let reg = registry();
    let (mut a, document, data) = project(&reg);
    let id = save(&mut a, &reg, document, data, 0.0);
    let mut b = replica(&a);
    let mut c = replica(&a);
    change(&mut c, &reg, document, data, RenderSetupChange::Delete(id));
    for (project, yaw) in [(&mut a, 1.0), (&mut b, 2.0)] {
        let content = content(project, &reg, data, yaw);
        change(
            project,
            &reg,
            document,
            data,
            RenderSetupChange::SetContent { id, content },
        );
    }
    exchange(&mut a, &mut b, &reg, document);
    let item = a.review_items(&reg, BranchId::main()).unwrap().remove(0);
    a.choose(&reg, &item, &item.alternatives[0].1).unwrap();
    let merged = exchange(&mut a, &mut c, &reg, document);
    assert!(merged.view(id).is_none());
    assert_eq!(a.review_items(&reg, BranchId::main()).unwrap().len(), 1);
}

#[test]
fn a_blank_rename_opens_no_review() {
    let reg = registry();
    let (mut a, document, data) = project(&reg);
    let id = save(&mut a, &reg, document, data, 0.0);
    let mut b = replica(&a);
    for (project, name) in [(&mut a, "Front"), (&mut b, "  ")] {
        let name = name.into();
        change(
            project,
            &reg,
            document,
            data,
            RenderSetupChange::Rename { id, name },
        );
    }
    exchange(&mut a, &mut b, &reg, document);
    assert_eq!(names(&b, &reg, document), ["Front"]);
    assert!(a.review_items(&reg, BranchId::main()).unwrap().is_empty());
}

#[test]
fn each_user_keeps_their_own_visibility_until_one_updates_the_view() {
    let reg = registry();
    let (mut a, document, data) = project(&reg);
    let mut b = replica(&a);
    hide(&mut a, &reg, data, 4, true);
    let id = save(&mut a, &reg, document, data, 0.0);
    hide(&mut b, &reg, data, 9, true);
    deliver(&a, &mut b, &reg);
    assert_eq!(hidden(&b, &reg, data), [9].into(), "A's eyes are not B's");

    recall(&mut b, &reg, document, data, id);
    deliver(&b, &mut a, &reg);
    assert_eq!(hidden(&b, &reg, data), [4].into());
    assert_eq!(
        hidden(&a, &reg, data),
        [4].into(),
        "B's recall changes nothing of A's"
    );

    hide(&mut a, &reg, data, 4, false);
    deliver(&a, &mut b, &reg);
    assert_eq!(hidden(&b, &reg, data), [4].into(), "A's own eyes stay A's");
    let view = setup(&b, &reg, document);
    assert_eq!(
        view.view(id).unwrap().content.shown.state.0["hidden"],
        serde_json::json!([4])
    );

    let updated = content(&a, &reg, data, 0.5);
    change(
        &mut a,
        &reg,
        document,
        data,
        RenderSetupChange::SetContent {
            id,
            content: updated,
        },
    );
    deliver(&a, &mut b, &reg);
    assert_eq!(
        hidden(&b, &reg, data),
        [4].into(),
        "an update changes nobody's own state"
    );
    recall(&mut b, &reg, document, data, id);
    assert!(
        hidden(&b, &reg, data).is_empty(),
        "the next recall shows the update"
    );
}

#[test]
fn the_larger_number_wins_whichever_save_applies_last() {
    let reg = registry();
    let (mut a, document, data) = project(&reg);
    let mut b = replica(&a);
    for _ in 0..4 {
        note(&mut a, &reg, data);
    }
    save(&mut b, &reg, document, data, 0.0);
    save(&mut b, &reg, document, data, 0.1);
    save(&mut a, &reg, document, data, 0.2);
    assert!(
        lamport(&a) > lamport(&b),
        "A's View 1 applies after B's View 2"
    );
    let merged = exchange(&mut a, &mut b, &reg, document);
    assert_eq!(merged.last_number(), 2);
    save(&mut a, &reg, document, data, 0.3);
    assert_eq!(names(&a, &reg, document).last().unwrap(), "View 3");
}
