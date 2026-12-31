//! What a named view of a Part keeps and what recalling it does to the user's own state
//! (`docs/specs/named-views.md` sections 1 and 2, acceptance 6).

use modeling_module::body::{BodyId, PartId};
use modeling_module::operation::sketch::Plane;
use modeling_module::persistent_data::PersistentData;
use modeling_module::persistent_user_data::{PersistentUserData, UserChange};
use modeling_module::section_view::{SectionChange, SectionPlane, SectionView};
use modeling_module::session_data::SessionData;
use modeling_module::view_state::{PartViewState, CUTTING_SECTIONS};
use modeling_module::ModelingModule;
use module::DataSection;
use project::Project;
use render_setup::{kind_view, recall_changes, section_copy_id, NamedView, SavedView, ViewContent};
use uuid::Uuid;

fn part(n: u128) -> PartId {
    PartId::Body(BodyId {
        step: Uuid::from_u128(n),
        seed: None,
        index: 0,
    })
}

fn section(n: u128, offset: f64, shown: bool) -> SectionView {
    SectionView {
        id: Uuid::from_u128(100 + n),
        name: format!("Section {n}"),
        plane: SectionPlane::World(Plane::XY),
        offset,
        eye: [0.0, 0.0, 50.0],
        flip: false,
        shown,
    }
}

#[test]
fn sections_skip_taken_numbers_when_the_largest_number_is_taken() {
    let sections = [
        section(1, 0.0, true),
        section(u128::from(u32::MAX), 1.0, false),
    ];
    assert_eq!(
        modeling_module::section_view::next_section_name(&sections),
        "Section 2"
    );
}

fn saved(user: &PersistentUserData) -> NamedView {
    NamedView {
        id: Uuid::from_u128(7),
        name: "View 1".into(),
        content: ViewContent {
            camera: SavedView {
                target: [0.0; 3],
                yaw: 0.5,
                pitch: 0.4,
                roll: 0.0,
                distance: 100.0,
                orthographic: false,
                window: Some([1440.0, 900.0]),
                face_view: false,
            },
            lens: ViewContent::default_lens(),
            frame: None,
            aim: None,
            shown: kind_view::<ModelingModule>(
                &Project::new(),
                &PersistentData::default(),
                user,
                &SessionData::default(),
            )
            .unwrap(),
        },
    }
}

fn find(user: &PersistentUserData, id: Uuid) -> SectionView {
    user.sections.iter().find(|s| s.id == id).unwrap().clone()
}

fn recall(user: &mut PersistentUserData, view: &NamedView) {
    for change in recall_changes::<ModelingModule>(user, view).unwrap().user {
        user.apply(change);
    }
}

#[test]
fn a_view_keeps_the_shown_steps_the_hidden_parts_and_the_sections_that_cut() {
    let mut user = PersistentUserData::default();
    user.apply(UserChange::SetStepVisibility(
        Uuid::from_u128(1),
        Some(false),
    ));
    user.apply(UserChange::SetPartHidden(part(2), true));
    for n in 0..8 {
        user.apply(UserChange::Section(SectionChange::Set(section(
            n,
            1.0,
            n != 1,
        ))));
    }
    let state: PartViewState = serde_json::from_value(
        kind_view::<ModelingModule>(
            &Project::new(),
            &PersistentData::default(),
            &user,
            &SessionData::default(),
        )
        .unwrap()
        .state
        .0,
    )
    .unwrap();
    assert_eq!(state.step_visibility, user.step_visibility);
    assert_eq!(state.hidden_parts, user.hidden_parts);
    let ids: Vec<Uuid> = state.sections.iter().map(|s| s.id).collect();
    let expected: Vec<Uuid> = [0, 2, 3, 4, 5, 6].map(|n| section(n, 0.0, true).id).into();
    assert_eq!(
        ids, expected,
        "only the {CUTTING_SECTIONS} sections that cut"
    );
}

#[test]
fn a_recall_shows_copies_of_the_view_sections_and_hides_the_users_own() {
    let mut user = PersistentUserData::default();
    user.apply(UserChange::SetPartHidden(part(2), true));
    user.apply(UserChange::Section(SectionChange::Set(section(
        1, 5.0, true,
    ))));
    user.apply(UserChange::Section(SectionChange::Set(section(
        2, 9.0, false,
    ))));
    let view = saved(&user);

    user.apply(UserChange::SetPartHidden(part(2), false));
    user.apply(UserChange::SetStepVisibility(
        Uuid::from_u128(3),
        Some(false),
    ));
    user.apply(UserChange::Section(SectionChange::Set(SectionView {
        offset: 12.0,
        ..section(1, 0.0, false)
    })));
    user.apply(UserChange::Section(SectionChange::Set(section(
        3, 2.0, true,
    ))));
    recall(&mut user, &view);

    assert_eq!(user.hidden_parts, [part(2)].into());
    assert!(user.step_visibility.is_empty());
    let copy = section_copy_id(view.id, section(1, 0.0, true).id);
    assert_eq!(
        (find(&user, copy).offset, find(&user, copy).shown),
        (5.0, true)
    );
    assert_eq!(
        find(&user, copy).name,
        "View 1",
        "a copy is named after its view"
    );
    let own = find(&user, section(1, 0.0, true).id);
    assert_eq!(
        (own.offset, own.shown),
        (12.0, false),
        "the user's own section keeps its offset"
    );
    assert!(!find(&user, section(3, 0.0, true).id).shown);
    assert!(!find(&user, section(2, 0.0, true).id).shown);
    assert_eq!(user.sections.len(), 4, "nothing is deleted");

    let again = user.clone();
    recall(&mut user, &view);
    assert_eq!(user, again, "a second recall adds no section");
    let moved = SectionView {
        offset: 40.0,
        ..find(&user, copy)
    };
    user.apply(UserChange::Section(SectionChange::Set(moved)));
    recall(&mut user, &view);
    assert_eq!(user, again, "a recall resets its copies to the view's");
}

#[test]
fn copies_of_several_sections_name_the_view_and_the_section() {
    let mut user = PersistentUserData::default();
    for n in 1..=2 {
        user.apply(UserChange::Section(SectionChange::Set(section(
            n, 1.0, true,
        ))));
    }
    let view = saved(&user);
    recall(&mut user, &view);
    let names: Vec<String> = [1, 2]
        .map(|n| find(&user, section_copy_id(view.id, section(n, 0.0, true).id)).name)
        .into();
    assert_eq!(names, ["View 1 (Section 1)", "View 1 (Section 2)"]);
}

#[test]
fn a_section_with_a_number_that_is_not_finite_is_not_saved_in_a_view() {
    let mut user = PersistentUserData::default();
    user.apply(UserChange::Section(SectionChange::Set(section(
        1,
        f64::NAN,
        true,
    ))));
    assert_eq!(
        kind_view::<ModelingModule>(
            &Project::new(),
            &PersistentData::default(),
            &user,
            &SessionData::default()
        ),
        Err(render_setup::NotFinite)
    );
}
