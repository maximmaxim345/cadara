use modeling_module::body::BodyId;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::move_body::{MoveBody, MoveBodyChange};
use modeling_module::operation::pattern::{Pattern, PatternSource};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData, Reorder};
use modeling_module::placement::{MovedNumbers, Placement};
use modeling_module::session_data::{
    Draft, DraftOrigin, Rollback, SessionChange, SessionData, StepDraft,
};
use modeling_module::step_error::{MoveError, WalkError};
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;

const CHAMFER: u128 = 2;
const MIRROR: u128 = 10;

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
            align: None,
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

#[test]
fn a_move_of_a_mirrored_body_follows_it_when_a_chamfer_of_its_source_moves_up() {
    let mut pd = PersistentData::default();
    common::cube(&mut pd, 0.0, 5);
    common::cube(&mut pd, 3.0, 7);
    let source = pd
        .build()
        .bodies
        .iter()
        .find(|b| b.shape.bounding_box().is_some_and(|(min, _)| min[0] > 2.0))
        .expect("the second cube is its own body")
        .id
        .clone();
    common::add(
        &mut pd,
        MIRROR,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Bodies {
                bodies: vec![source],
                new_body: true,
            },
            plane: SketchPlane::World(Plane::YZ),
        }),
    );
    let built = pd.build();
    let copy = built
        .bodies
        .iter()
        .find(|b| b.shape.bounding_box().is_some_and(|(min, _)| min[0] < -2.0))
        .expect("the mirror makes a body of its own")
        .id
        .clone();
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let (min, max) = e.bounding_box().expect("an edge has bounds");
            min[0] > 2.5 && (max[2] - min[2] - 1.0).abs() < 1e-3
        })
        .expect("the source cube has a vertical edge");
    let reference = built
        .names
        .reference(&edge, &built.shape)
        .expect("the edge is named");
    // A step id ordering before the cubes', so the chamfer's face names order first.
    common::add(
        &mut pd,
        CHAMFER,
        ModelingOperation::Chamfer(Chamfer::new(0.1, ChamferTarget::Edges(vec![reference]))),
    );
    common::add(
        &mut pd,
        30,
        ModelingOperation::Move(MoveBody {
            body: Some(copy),
            pivot: [0.0; 3],
            placement: Placement {
                translation: [0.0, 5.0, 0.0],
                rotation_deg: [0.0; 3],
            },
            align: None,
        }),
    );
    pd.apply(ModelingTransaction::Reorder(Reorder {
        id: Uuid::from_u128(CHAMFER),
        before: Some(Uuid::from_u128(MIRROR)),
        folder: None,
    }));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.bodies.iter().any(|b| b
        .shape
        .bounding_box()
        .is_some_and(|(min, _)| min[0] < -2.0 && min[1] > 4.0)));
}

/// Two unit cubes at x 0 and x 3 and a mirror of the bodies `copied` (0 or 1) about YZ as new bodies.
fn mirrored_cubes(copied: &[usize]) -> PersistentData {
    let mut pd = PersistentData::default();
    common::cube(&mut pd, 0.0, 5);
    common::cube(&mut pd, 3.0, 7);
    let built = pd.build();
    let bodies = copied
        .iter()
        .map(|&i| {
            built
                .bodies
                .iter()
                .find(|b| {
                    b.shape
                        .bounding_box()
                        .is_some_and(|(min, _)| (min[0] - 3.0 * i as f64).abs() < 0.5)
                })
                .expect("each cube is its own body")
                .id
                .clone()
        })
        .collect();
    common::add(
        &mut pd,
        MIRROR,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Bodies {
                bodies,
                new_body: true,
            },
            plane: SketchPlane::World(Plane::YZ),
        }),
    );
    pd
}

/// The body of `built` starting at `min_x`.
fn body_at(built: &BuiltModel, min_x: f64) -> BodyId {
    built
        .bodies
        .iter()
        .find(|b| {
            b.shape
                .bounding_box()
                .is_some_and(|(min, _)| (min[0] - min_x).abs() < 0.5)
        })
        .expect("a body starts there")
        .id
        .clone()
}

/// Adds step 30, a move of `body` by 5 along Y.
fn move_up_y(pd: &mut PersistentData, body: BodyId) {
    common::add(
        pd,
        30,
        ModelingOperation::Move(MoveBody {
            body: Some(body),
            pivot: [0.0; 3],
            placement: Placement {
                translation: [0.0, 5.0, 0.0],
                rotation_deg: [0.0; 3],
            },
            align: None,
        }),
    );
}

/// Asserts that the move lost its body and nothing moved.
fn assert_missing_body(built: &BuiltModel) {
    assert!(
        built.errors.iter().any(|e| e.step == Uuid::from_u128(30)
            && matches!(e.error, WalkError::Move(MoveError::MissingBody))),
        "{:?}",
        built.errors
    );
    assert!(built
        .bodies
        .iter()
        .all(|b| b.shape.bounding_box().is_some_and(|(min, _)| min[1] < 1.0)));
}

#[test]
fn a_move_of_a_mirror_copy_fails_once_the_mirror_no_longer_copies_its_source() {
    let first_copy = body_at(&mirrored_cubes(&[0, 1]).build(), -1.0);
    let mut pd = mirrored_cubes(&[1]);
    move_up_y(&mut pd, first_copy);
    assert_missing_body(&pd.build());
}

#[test]
fn a_move_of_a_mirror_copy_fails_once_a_step_joins_it_to_another_copy() {
    let mut pd = mirrored_cubes(&[0, 1]);
    let second_copy = body_at(&pd.build(), -4.0);
    common::add(
        &mut pd,
        40,
        ModelingOperation::Sketch(common::rect_sketch(
            SketchPlane::World(Plane::XY).with_offset(0.25),
            4000,
            (-3.5, 0.2),
            (-0.5, 0.8),
        )),
    );
    common::add(
        &mut pd,
        41,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(40),
            extent: ExtrudeExtent::Blind { depth: 0.5 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    move_up_y(&mut pd, second_copy);
    assert_missing_body(&pd.build());
}

#[test]
fn a_saved_move_without_a_body_builds_and_moves_nothing() {
    let mut pd = PersistentData::default();
    common::cube(&mut pd, 0.0, 1);
    common::cube(&mut pd, 3.0, 3);
    let before = pd.build();
    let saved: MoveBody = serde_json::from_str(
        r#"{"body":null,"pivot":[0.0,0.0,0.0],"placement":{"translation":[15.0,0.0,0.0],"rotation_deg":[0.0,0.0,0.0]}}"#,
    )
    .expect("a Move saved without a body loads");
    common::add(&mut pd, 10, ModelingOperation::Move(saved));
    let after = pd.build();
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert_eq!(after.bodies.len(), 2);
    for index in 0..2 {
        assert_eq!(bounds_of(&after, index), bounds_of(&before, index));
    }
}

/// What an edit draft of a Move step at `from` with `edits` writes.
fn written(from: Placement, edits: &[MovedNumbers]) -> Vec<MovedNumbers> {
    let id = Uuid::from_u128(MIRROR);
    let mut pd = PersistentData::default();
    let step = MoveBody {
        placement: from,
        ..MoveBody::default()
    };
    common::add(&mut pd, MIRROR, ModelingOperation::Move(step));
    let committed = pd.steps()[0].clone();
    let mut session = SessionData::default();
    session.apply(SessionChange::OpenDraft(Draft {
        item: committed.clone(),
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    for moved in edits {
        session.apply(SessionChange::EditDraft(ModelingTransaction::Edit {
            step_id: id,
            change: ModelingChange::Move(MoveBodyChange::MoveNumbers(*moved)),
        }));
    }
    let draft = session.draft.expect("the draft is open");
    let (transactions, _) = draft.accept(Some(&committed), None, Rollback::End);
    let moves = transactions.into_iter().map(|edit| match edit {
        ModelingTransaction::Edit {
            change: ModelingChange::Move(MoveBodyChange::MoveNumbers(moved)),
            ..
        } => moved,
        other => panic!("only moves are written, not {other:?}"),
    });
    moves.collect()
}

#[test]
fn a_move_step_writes_only_the_numbers_that_moved() {
    let from = Placement {
        translation: [1.0, 2.0, 3.0],
        rotation_deg: [0.0, 0.0, 45.0],
    };
    let moves = |x, y, turned| MovedNumbers {
        translation: [x, y, None],
        rotation_deg: turned,
    };
    let x = |x| moves(Some(x), None, None);
    let y = moves(None, Some(9.0), None);
    let turn = |z| moves(None, None, Some([0.0, 0.0, z]));
    assert_eq!(written(from, &[x(4.0), x(5.0), y]), [x(5.0), y]);
    assert_eq!(written(from, &[x(4.0), y, x(1.0)]), [y]);
    assert_eq!(written(from, &[turn(10.0), y, turn(45.0)]), [y]);
    assert_eq!(written(from, &[turn(10.0), y]), [turn(10.0), y]);

    let mut to = from;
    to.translation[1] = 9.0;
    to.translation[0] += 1e-12;
    let step = |placement| MoveBody {
        placement,
        ..MoveBody::default()
    };
    let changes = step(from).changes_to(&step(to));
    assert_eq!(changes, [MoveBodyChange::MoveNumbers(y)]);
}
