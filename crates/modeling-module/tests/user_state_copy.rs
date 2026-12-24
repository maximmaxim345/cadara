//! The user state a copy of a document starts with (`docs/specs/duplicate.md` section 4).

use modeling_module::body::{BodyId, PartId};
use modeling_module::operation::sketch::Plane;
use modeling_module::persistent_user_data::{PersistentUserData, SavedView};
use modeling_module::section_view::{SectionPlane, SectionView};
use module::DataSection;
use uuid::Uuid;

#[test]
fn the_changes_of_a_user_state_make_it_again_from_none() {
    let mut state = PersistentUserData {
        view: Some(SavedView {
            target: [1.0, 2.0, 3.0],
            yaw: 0.5,
            pitch: -0.25,
            roll: 0.0,
            distance: 120.0,
            orthographic: true,
            window: Some([1440.0, 900.0]),
            face_view: true,
        }),
        ..PersistentUserData::default()
    };
    for (n, plane) in [(1, Plane::XY), (2, Plane::XZ)] {
        state.sections.push(SectionView {
            id: Uuid::from_u128(n),
            name: format!("Section {n}"),
            plane: SectionPlane::World(plane),
            offset: 4.5,
            eye: [0.0, 0.0, 10.0],
            flip: n == 2,
            shown: n == 1,
        });
    }
    state.step_visibility.insert(Uuid::from_u128(7), true);
    state.step_visibility.insert(Uuid::from_u128(8), false);
    state.hidden_parts.insert(PartId::Body(BodyId {
        step: Uuid::from_u128(9),
        seed: None,
        index: 1,
    }));

    let mut copy = PersistentUserData::default();
    for change in state.changes() {
        copy.apply(change);
    }
    assert_eq!(copy, state);
    assert!(PersistentUserData::default().changes().is_empty());
}
