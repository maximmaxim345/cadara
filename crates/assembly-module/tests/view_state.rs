//! What a named view of an Assembly keeps and what recalling it does to the user's own state
//! (`docs/specs/named-views.md` section 2).

use assembly_module::user_data::{AssemblyUserData, UserChange};
use assembly_module::view_state::AssemblyViewState;
use assembly_module::AssemblyModule;
use modeling_module::operation::sketch::Plane;
use modeling_module::section_view::{SectionChange, SectionPlane, SectionView};
use module::DataSection;
use render_setup::{kind_view, recall_changes, section_copy_id, NamedView, SavedView, ViewContent};
use uuid::Uuid;

#[test]
fn a_recall_hides_the_instances_the_view_hid_and_shows_its_sections() {
    let (bracket, hinge) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let section = SectionView {
        id: Uuid::from_u128(10),
        name: "Section 1".into(),
        plane: SectionPlane::World(Plane::XZ),
        offset: 3.0,
        eye: [0.0, -50.0, 0.0],
        flip: false,
        shown: true,
    };
    let mut user = AssemblyUserData::default();
    user.apply(UserChange::SetHidden(bracket, true));
    user.apply(UserChange::Section(SectionChange::Set(section.clone())));
    let view = NamedView {
        id: Uuid::from_u128(5),
        name: "View 1".into(),
        content: ViewContent {
            camera: SavedView {
                target: [0.0; 3],
                yaw: 0.0,
                pitch: 0.0,
                roll: 0.0,
                distance: 80.0,
                orthographic: true,
                window: Some([820.0, 1180.0]),
                face_view: false,
            },
            lens: ViewContent::default_lens(),
            frame: Some([0.0, 60.0, 820.0, 700.0]),
            aim: None,
            shown: kind_view::<AssemblyModule>(&project::Project::new(), &user).unwrap(),
        },
    };
    user.apply(UserChange::SetHidden(bracket, false));
    user.apply(UserChange::SetHidden(hinge, true));
    for change in recall_changes::<AssemblyModule>(&user, &view).unwrap() {
        user.apply(change);
    }
    assert_eq!(user.hidden, [bracket].into());
    let copy = section_copy_id(view.id, section.id);
    assert!(user
        .sections
        .iter()
        .any(|s| s.id == copy && s.shown && s.name == "View 1"));
    assert!(user.sections.iter().any(|s| s.id == section.id && !s.shown));

    let saved = [(view.id, view.content.shown.state.0.clone())];
    assert_eq!(
        AssemblyViewState::of(&user, &saved).sections,
        [section],
        "saving what the recall shows stores the section, not its copy"
    );
}
