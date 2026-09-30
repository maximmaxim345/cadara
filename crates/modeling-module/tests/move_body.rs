use modeling_module::operation::insert::Placement;
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};

mod common;

/// Two unit cubes, at x 0 and x 3, then a move of the second one.
fn moved(placement: Placement) -> (BuiltModel, BuiltModel) {
    let mut pd = PersistentData::default();
    common::cube(&mut pd, 0.0, 1);
    common::cube(&mut pd, 3.0, 3);
    let before = pd.build();
    let second = before
        .bodies
        .iter()
        .find(|b| b.shape.bounding_box().is_some_and(|(min, _)| min[0] > 2.0))
        .expect("the second cube is its own body");
    common::add(
        &mut pd,
        10,
        ModelingOperation::Move(MoveBody {
            body: Some(second.id.clone()),
            pivot: [3.5, 0.5, 0.5],
            placement,
        }),
    );
    (before, pd.build())
}

fn bounds_of(built: &BuiltModel, index: usize) -> ([f64; 3], [f64; 3]) {
    built.bodies[index]
        .shape
        .bounding_box()
        .expect("a body has bounds")
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6)
}

#[test]
fn a_move_shifts_and_turns_only_its_body_about_the_pivot() {
    let (before, after) = moved(Placement {
        translation: [0.0, 5.0, 0.0],
        rotation_deg: [0.0, 0.0, 45.0],
    });
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert_eq!(after.bodies.len(), 2);
    assert!(close(bounds_of(&after, 0).0, bounds_of(&before, 0).0));
    let half_diagonal = 0.5 * 2.0f64.sqrt();
    let (min, max) = bounds_of(&after, 1);
    assert!(
        close(min, [3.5 - half_diagonal, 5.5 - half_diagonal, 0.0]),
        "{min:?}"
    );
    assert!(
        close(max, [3.5 + half_diagonal, 5.5 + half_diagonal, 1.0]),
        "{max:?}"
    );
}

#[test]
fn a_moved_body_keeps_its_identity_and_face_names() {
    let (before, after) = moved(Placement {
        translation: [0.0, 0.0, 2.0],
        rotation_deg: [0.0; 3],
    });
    let ids = |built: &BuiltModel| {
        built
            .bodies
            .iter()
            .map(|b| b.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&before), ids(&after));
    let named = |built: &BuiltModel| {
        built.bodies[1]
            .shape
            .faces()
            .filter(|f| {
                built
                    .names
                    .name_of(&occara::shape::Shape::from_face(f))
                    .is_some()
            })
            .count()
    };
    assert_eq!(named(&after), 6);
}
