//! Saving, numbering, naming and changing views on one replica (`docs/specs/named-views.md`
//! sections 1, 2 and 7).

mod common;

use common::*;
use module::DataSection;
use project::fixed::{RENDER_SETUP, RENDER_SETUP_MODULE};
use render_setup::{RenderSetup, RenderSetupChange, ViewContent};

#[test]
fn opening_a_document_writes_no_render_setup() {
    let reg = registry();
    let (project, document, _) = project(&reg);
    let log = project.log().len();
    let view = project.create_view(&reg).unwrap();
    assert_eq!(render_setup::setup_id(&view, document), None);
    assert_eq!(project.log().len(), log);
}

#[test]
fn the_first_save_creates_the_render_setup_at_its_fixed_id_and_undo_keeps_it() {
    let reg = registry();
    let (mut project, document, data) = project(&reg);
    save(&mut project, &reg, document, data, 0.0);

    let view = project.create_view(&reg).unwrap();
    let id = render_setup::setup_id(&view, document).unwrap();
    assert_eq!(id, project.fixed_id(Some(document), RENDER_SETUP));
    assert_eq!(view.module_of(id), Some(RENDER_SETUP_MODULE));
    assert_eq!(view.purpose_of(id), Some(RENDER_SETUP));
    assert_eq!(
        view.open_document(document).unwrap().data()[0],
        data,
        "the primary data stays first"
    );
    assert_eq!(names(&project, &reg, document), ["View 1"]);
    let scopes: Vec<serde_json::Value> = project.log()[project.log().len() - 2..]
        .iter()
        .map(|entry| serde_json::to_value(entry).unwrap()["scope"].clone())
        .collect();
    assert_eq!(
        scopes,
        [serde_json::json!(id), serde_json::json!(data)],
        "the creation is in the render setup's own scope"
    );

    project.undo_in(data);
    let view = project.create_view(&reg).unwrap();
    assert_eq!(render_setup::setup_id(&view, document), Some(id));
    assert!(names(&project, &reg, document).is_empty());
    project.redo_in(data);
    assert_eq!(names(&project, &reg, document), ["View 1"]);
}

#[test]
fn a_number_is_never_taken_again_after_a_delete_or_a_rename() {
    let reg = registry();
    let (mut project, document, data) = project(&reg);
    for yaw in [0.0, 0.1, 0.2] {
        save(&mut project, &reg, document, data, yaw);
    }
    let views = setup(&project, &reg, document);
    let third = views.views()[2].id;
    change(
        &mut project,
        &reg,
        document,
        data,
        RenderSetupChange::Delete(third),
    );
    let first = views.views()[0].id;
    change(
        &mut project,
        &reg,
        document,
        data,
        RenderSetupChange::Rename {
            id: first,
            name: "Front".into(),
        },
    );
    save(&mut project, &reg, document, data, 0.3);
    assert_eq!(
        names(&project, &reg, document),
        ["Front", "View 2", "View 4"]
    );
    assert_eq!(setup(&project, &reg, document).last_number(), 4);

    project.undo_in(data);
    assert_eq!(
        setup(&project, &reg, document).last_number(),
        3,
        "undo of a save frees its number"
    );
}

#[test]
fn an_update_replaces_the_whole_content_and_a_missing_view_changes_nothing() {
    let reg = registry();
    let (mut project, document, data) = project(&reg);
    let id = save(&mut project, &reg, document, data, 0.0);
    hide(&mut project, &reg, data, 7, true);
    let updated = content(&project, &reg, data, 1.0);
    change(
        &mut project,
        &reg,
        document,
        data,
        RenderSetupChange::SetContent {
            id,
            content: updated.clone(),
        },
    );
    assert_eq!(
        setup(&project, &reg, document).view(id).unwrap().content,
        updated
    );

    let mut data_alone = setup(&project, &reg, document);
    let before = data_alone.clone();
    data_alone.apply(RenderSetupChange::SetContent {
        id: uuid::Uuid::new_v4(),
        content: updated,
    });
    data_alone.apply(RenderSetupChange::Rename {
        id: uuid::Uuid::new_v4(),
        name: "X".into(),
    });
    data_alone.apply(RenderSetupChange::Rename {
        id,
        name: "  ".into(),
    });
    assert_eq!(data_alone, before);
    assert!(matches!(
        render_setup::change_view(
            &mut project,
            &reg,
            document,
            data,
            RenderSetupChange::Delete(uuid::Uuid::new_v4())
        ),
        Err(render_setup::ChangeViewError::UnknownView)
    ));
}

#[test]
fn equal_names_show_apart_in_save_order() {
    let mut setup = RenderSetup::default();
    for name in ["Front", "Side", "Front", "Front"] {
        setup.apply(RenderSetupChange::AddView {
            view: render_setup::NamedView {
                id: uuid::Uuid::new_v4(),
                name: name.into(),
                content: content_alone(),
            },
            number: 0,
        });
    }
    let shown: Vec<String> = setup.shown_names().into_iter().map(|(_, n)| n).collect();
    assert_eq!(shown, ["Front", "Side", "Front (2)", "Front (3)"]);
    assert_eq!(
        setup.shown_as("Front (2)").map(|v| v.id),
        Some(setup.views()[2].id)
    );
    let side = setup.views()[1].id;
    setup.apply(RenderSetupChange::Rename {
        id: side,
        name: "Front (2)".into(),
    });
    let shown: Vec<String> = setup.shown_names().into_iter().map(|(_, n)| n).collect();
    assert_eq!(
        shown,
        ["Front", "Front (2)", "Front (3)", "Front (4)"],
        "a view named like another's suffix shows apart too"
    );
}

#[test]
fn the_number_after_the_highest_one_does_not_overflow() {
    let mut setup = RenderSetup::default();
    setup.apply(RenderSetupChange::AddView {
        view: render_setup::NamedView {
            id: uuid::Uuid::new_v4(),
            name: "Front".into(),
            content: content_alone(),
        },
        number: u32::MAX,
    });
    assert_eq!(setup.next_name().0, u32::MAX);
}

/// `content_alone` with one number that is not finite, in turn each it holds.
fn broken_contents() -> Vec<ViewContent> {
    let content = content_alone();
    let mut broken = vec![
        ViewContent {
            lens: f32::NAN,
            ..content.clone()
        },
        ViewContent {
            frame: Some([0.0, 0.0, f32::INFINITY, 1.0]),
            ..content.clone()
        },
        ViewContent {
            aim: Some([f32::NAN, 450.0]),
            ..content.clone()
        },
    ];
    let breaks: [fn(&mut render_setup::SavedView); 6] = [
        |c| c.target[1] = f32::NAN,
        |c| c.yaw = f32::NAN,
        |c| c.pitch = f32::NEG_INFINITY,
        |c| c.roll = f32::NAN,
        |c| c.distance = f32::NAN,
        |c| c.window = Some([f32::NAN, 900.0]),
    ];
    for change in breaks {
        let mut content = content.clone();
        change(&mut content.camera);
        broken.push(content);
    }
    broken
}

#[test]
fn a_view_with_a_number_that_is_not_finite_is_refused_when_written() {
    let reg = registry();
    let (mut project, document, data) = project(&reg);
    let id = save(&mut project, &reg, document, data, 0.0);
    let log = project.log().len();
    for content in broken_contents() {
        assert!(matches!(
            render_setup::save_view(&mut project, &reg, document, data, content.clone()),
            Err(render_setup::SaveError::NotFinite(_))
        ));
        assert!(matches!(
            render_setup::change_view(
                &mut project,
                &reg,
                document,
                data,
                RenderSetupChange::SetContent { id, content }
            ),
            Err(render_setup::ChangeViewError::NotFinite(_))
        ));
    }
    assert_eq!(project.log().len(), log);
}

#[test]
fn a_file_holding_null_for_a_number_opens_without_that_view_and_saves_as_it_was() {
    let reg = registry();
    for content in broken_contents() {
        let (mut project, document, data) = project(&reg);
        let kept = save(&mut project, &reg, document, data, 0.0);
        let before = setup(&project, &reg, document).view(kept).unwrap().clone();
        let render_setup =
            render_setup::setup_id(&project.create_view(&reg).unwrap(), document).unwrap();
        // Written past the checks, as a build without them would.
        for change in [
            RenderSetupChange::AddView {
                view: render_setup::NamedView {
                    id: uuid::Uuid::new_v4(),
                    name: "Broken".into(),
                    content: content.clone(),
                },
                number: 7,
            },
            RenderSetupChange::SetContent { id: kept, content },
        ] {
            let mut cb = project::ChangeBuilder::from(&project.create_view(&reg).unwrap());
            cb.push(project::Change::new_transaction::<
                render_setup::RenderSetupModule,
            >(render_setup, change));
            project.apply_changes_in(cb, data, &reg).unwrap();
        }
        let opened = project::Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
        let views = setup(&opened, &reg, document);
        assert_eq!(views.views(), [&before]);
        assert_eq!(views.last_number(), 7);
        let entries = |project: &project::Project| serde_json::to_value(project.log()).unwrap();
        assert_eq!(entries(&opened), entries(&project), "nothing is rewritten");
        assert!(opened
            .review_items(&reg, project::BranchId::main())
            .unwrap()
            .is_empty());
    }
}

fn content_alone() -> render_setup::ViewContent {
    render_setup::ViewContent {
        camera: camera(0.0),
        lens: render_setup::ViewContent::default_lens(),
        frame: None,
        aim: None,
        shown: render_setup::KindView {
            module: uuid::Uuid::nil(),
            version: 1,
            state: render_setup::KindState(serde_json::json!({})),
        },
    }
}

#[test]
fn a_recall_changes_only_the_user_state_and_takes_no_undo() {
    let reg = registry();
    let (mut project, document, data) = project(&reg);
    hide(&mut project, &reg, data, 2, true);
    let id = save(&mut project, &reg, document, data, 0.0);
    hide(&mut project, &reg, data, 2, false);
    hide(&mut project, &reg, data, 5, true);
    let mark = project.history_mark();
    recall(&mut project, &reg, document, data, id);
    assert_eq!(hidden(&project, &reg, data), [2].into());
    assert_eq!(project.history_mark(), mark);
    project.undo_in(data);
    assert_eq!(
        hidden(&project, &reg, data),
        [2].into(),
        "undo takes the save, not the recall"
    );
    assert!(names(&project, &reg, document).is_empty());
}

#[test]
fn a_view_of_an_older_kind_version_migrates_before_it_recalls_and_a_newer_one_refuses() {
    let reg = registry();
    let (mut project, document, data) = project(&reg);
    let id = save(&mut project, &reg, document, data, 0.0);
    let mut view = setup(&project, &reg, document).view(id).unwrap().clone();
    view.content.shown.version = 1;
    view.content.shown.state = render_setup::KindState(serde_json::json!({ "off": [3] }));
    let changes = render_setup::recall_changes::<NoteKind>(&Hidden::default(), &view).unwrap();
    assert_eq!(changes.user, [SetHidden(3, true)]);

    view.content.shown.version = 3;
    assert!(matches!(
        render_setup::recall_changes::<NoteKind>(&Hidden::default(), &view),
        Err(render_setup::RecallError::Newer)
    ));
    view.content.shown.module = uuid::Uuid::nil();
    assert!(matches!(
        render_setup::recall_changes::<NoteKind>(&Hidden::default(), &view),
        Err(render_setup::RecallError::OtherKind)
    ));
}
