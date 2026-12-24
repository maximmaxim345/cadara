//! What a named view of an Assembly keeps and what recalling it does to the user's own state
//! (`docs/specs/named-views.md` section 2).

use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::explosion::{Exploded, Explosion, Extent};
use assembly_module::session::{AssemblySession, SessionChange};
use assembly_module::user_data::{AssemblyUserData, UserChange};
use assembly_module::view_state::{AssemblyViewState, ViewExploded};
use assembly_module::AssemblyModule;
use modeling_module::operation::sketch::Plane;
use modeling_module::section_view::{SectionChange, SectionPlane, SectionView};
use module::DataSection;
use render_setup::{kind_view, recall_changes, section_copy_id, NamedView, SavedView, ViewContent};
use uuid::Uuid;

/// The exploded view of [`assembly`].
const EXPLOSION: Uuid = Uuid::from_u128(20);

/// An assembly with an exploded view.
fn assembly() -> Assembly {
    let mut assembly = Assembly::default();
    assembly.apply(AssemblyTransaction::AddExplosion(Explosion {
        id: EXPLOSION,
        name: "Exploded 1".into(),
        steps: Vec::new(),
        trails: true,
    }));
    assembly
}

/// The view `View 1` saved of what `user` and `session` show of [`assembly`].
fn view(user: &AssemblyUserData, session: &AssemblySession) -> NamedView {
    NamedView {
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
            shown: kind_view::<AssemblyModule>(
                &project::Project::new(),
                &assembly(),
                user,
                session,
            )
            .unwrap(),
        },
    }
}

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
    let view = view(&user, &AssemblySession::default());
    user.apply(UserChange::SetHidden(bracket, false));
    user.apply(UserChange::SetHidden(hinge, true));
    for change in recall_changes::<AssemblyModule>(&user, &view).unwrap().user {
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
        AssemblyViewState::of(&assembly(), &user, &AssemblySession::default(), &saved).sections,
        [section],
        "saving what the recall shows stores the section, not its copy"
    );
}

#[test]
fn a_view_keeps_the_exploded_view_and_how_far_it_shows() {
    let user = AssemblyUserData::default();
    let shown = |explosion, extent| {
        let mut session = AssemblySession::default();
        session.apply(SessionChange::Explode(Some(Exploded { explosion, extent })));
        view(&user, &session).content.shown.state.0
    };
    let kept = |amount| serde_json::json!({ "explosion": EXPLOSION, "amount": amount });
    assert_eq!(shown(EXPLOSION, Extent::Amount(420))["exploded"], kept(420));
    assert_eq!(
        shown(EXPLOSION, Extent::UpTo(Uuid::from_u128(21)))["exploded"],
        kept(1000),
        "the open Explode dialog's steps count as all of them"
    );
    assert_eq!(
        shown(EXPLOSION, Extent::Amount(0)),
        serde_json::json!({ "hidden": [], "sections": [] }),
        "parts together leave the field out, as views saved before it do"
    );
    assert_eq!(
        shown(Uuid::from_u128(30), Extent::UpTo(Uuid::from_u128(31))),
        serde_json::json!({ "hidden": [], "sections": [] }),
        "so does an exploded view the assembly does not hold"
    );
    let far = ViewExploded {
        explosion: EXPLOSION,
        amount: 5000,
    };
    assert_eq!(far.shown().extent, Extent::APART);
}

#[test]
fn a_view_saved_before_exploded_views_recalls_the_parts_together() {
    let user = AssemblyUserData::default();
    let mut old = view(&user, &AssemblySession::default());
    old.content.shown.version = 3;
    let recalled = recall_changes::<AssemblyModule>(&user, &old).unwrap();
    assert_eq!(recalled.session, [SessionChange::Explode(None)]);

    let mut session = AssemblySession::default();
    let apart = Exploded {
        explosion: EXPLOSION,
        extent: Extent::Amount(420),
    };
    session.apply(SessionChange::Explode(Some(apart)));
    let recalled = recall_changes::<AssemblyModule>(&user, &view(&user, &session)).unwrap();
    assert_eq!(recalled.session, [SessionChange::Explode(Some(apart))]);
    assert!(recalled.user.is_empty(), "nothing else changes");
}
