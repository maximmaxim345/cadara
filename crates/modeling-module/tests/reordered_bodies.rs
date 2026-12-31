use modeling_module::body::{BodyId, PartId};
use modeling_module::flat_pattern::{BendAllowance, FlatPattern, KFactor};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::pattern::{Pattern, PatternSource};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BodyMaterial, BuiltModel, ModelingTransaction, PersistentData, RenameBody, Reorder,
    SetBodyMaterial,
};
use modeling_module::session_data::SessionData;
use modeling_module::tool::{bodies, Writes};
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;

const CHAMFER: u128 = 2;
const MIRROR: u128 = 10;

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

/// Two unit cubes at x 0 and x 3, a mirror of the second about YZ as a new body
/// and a chamfer of the second cube after it, returning the mirror copy's id.
fn chamfer_after_mirror() -> (PersistentData, BodyId) {
    let mut pd = PersistentData::default();
    common::cube(&mut pd, 0.0, 5);
    common::cube(&mut pd, 3.0, 7);
    let source = body_at(&pd.build(), 3.0);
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
    let copy = body_at(&built, -4.0);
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
    (pd, copy)
}

fn move_chamfer_above_mirror(pd: &mut PersistentData) {
    pd.apply(ModelingTransaction::Reorder(Reorder {
        id: Uuid::from_u128(CHAMFER),
        before: Some(Uuid::from_u128(MIRROR)),
        folder: None,
    }));
}

#[test]
fn a_hidden_mirror_copy_stays_hidden_when_a_chamfer_of_its_source_moves_up() {
    let (mut pd, copy) = chamfer_after_mirror();
    move_chamfer_above_mirror(&mut pd);
    let mut session = SessionData::default();
    session.hidden_parts.insert(PartId::Body(copy));
    let built = pd.build_session(&session);
    assert_eq!(built.bodies.len(), 3);
    assert_eq!(built.shape.solids().len(), 2);
    assert!(built
        .shape
        .bounding_box()
        .is_some_and(|(min, _)| min[0] > -0.5));
    let now = body_at(&built, -4.0);
    assert_eq!(built.parts_of(&session.hidden_parts, &now).count(), 1);
}

#[test]
fn a_named_mirror_copy_keeps_its_name_when_a_chamfer_of_its_source_moves_up() {
    let (mut pd, copy) = chamfer_after_mirror();
    pd.apply(ModelingTransaction::RenameBody(RenameBody {
        id: copy,
        new_name: "Copy".into(),
    }));
    move_chamfer_above_mirror(&mut pd);
    let built = pd.build();
    assert_eq!(
        pd.body_name_in(&built, &body_at(&built, -4.0)),
        Some("Copy")
    );
}

#[test]
fn a_mirror_copy_keeps_its_flat_pattern_when_a_chamfer_of_its_source_moves_up() {
    let (mut pd, copy) = chamfer_after_mirror();
    let built = pd.build();
    let top = built.body_faces(&copy).swap_remove(0);
    let named = built.names.resolve_single(&top).expect("the face is there");
    let corner = |face: &Shape| face.bounding_box().expect("a face has bounds").0;
    let before = corner(named);
    let pattern = FlatPattern {
        base: Some(top.clone()),
        bend: BendAllowance::KFactor(KFactor::new(0.33).unwrap()),
    };
    pd.apply(ModelingTransaction::SetFlatPattern {
        body: copy.clone(),
        pattern: Some(Box::new(pattern.clone())),
    });
    move_chamfer_above_mirror(&mut pd);

    let built = pd.build();
    let now = body_at(&built, -4.0);
    assert_ne!(now, copy, "the reorder changes the id");
    let (stored, found) = pd.flat_pattern_in(&built, &now).expect("it is found");
    assert_eq!((stored, found), (&copy, &pattern));
    let base = built.names.resolve_single(&top).expect("the base is there");
    assert_eq!(corner(base), before);

    // Another one under the id it was found by takes its place.
    let other = FlatPattern {
        base: None,
        bend: BendAllowance::KFactor(KFactor::new(0.5).unwrap()),
    };
    pd.apply(ModelingTransaction::SetFlatPattern {
        body: copy.clone(),
        pattern: Some(Box::new(other.clone())),
    });
    assert_eq!(pd.flat_pattern_in(&built, &now), Some((&copy, &other)));

    // None under that id takes it away, so no older one is left behind it.
    pd.apply(ModelingTransaction::SetFlatPattern {
        body: copy.clone(),
        pattern: None,
    });
    assert_eq!(pd.flat_pattern_in(&built, &now), None);
}

#[test]
fn a_body_changed_again_under_its_new_id_keeps_one_entry() {
    let (mut pd, first) = chamfer_after_mirror();
    let pattern = |k: f64| FlatPattern {
        base: None,
        bend: BendAllowance::KFactor(KFactor::new(k).unwrap()),
    };
    let one = |writes: Writes| match &writes.into_persistent()[..] {
        [change] => change.clone(),
        other => panic!("one change: {other:?}"),
    };
    let built = pd.build();
    let named = one(bodies::rename(&pd, Some(&built), &first, "Copy"));
    let flat = one(bodies::lay_flat(&pd, &built, &first, &pattern(0.33)));
    pd.apply(named);
    pd.apply(flat);
    move_chamfer_above_mirror(&mut pd);

    let built = pd.build();
    let now = body_at(&built, -4.0);
    assert_ne!(now, first, "the reorder changes the id");
    assert_eq!(
        one(bodies::rename(&pd, Some(&built), &now, "Left")),
        ModelingTransaction::RenameBody(RenameBody {
            id: first.clone(),
            new_name: "Left".into(),
        })
    );
    assert_eq!(
        one(bodies::lay_flat(&pd, &built, &now, &pattern(0.5))),
        ModelingTransaction::SetFlatPattern {
            body: first,
            pattern: Some(Box::new(pattern(0.5))),
        }
    );
}

#[test]
fn a_mirror_copy_keeps_its_material_when_a_chamfer_of_its_source_moves_up() {
    let (mut pd, copy) = chamfer_after_mirror();
    let steel = Uuid::from_u128(0x57ee1);
    pd.apply(ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
        id: copy.clone(),
        material: Some(steel),
    }));
    move_chamfer_above_mirror(&mut pd);
    let built = pd.build();
    let now = body_at(&built, -4.0);
    assert_ne!(now, copy, "the reorder changed the copy's id");
    assert_eq!(
        pd.body_material(&built, &now),
        BodyMaterial::Own(Some(steel))
    );
    assert_eq!(
        pd.material_entry(&built, &now).map(|(set, _)| set),
        Some(&copy),
        "a dialog writes under the stored id"
    );
}

#[test]
fn a_mirror_copy_without_its_own_follows_its_source_through_the_reorder() {
    let (mut pd, _) = chamfer_after_mirror();
    let pla = Uuid::from_u128(0x91a);
    let source = body_at(&pd.build(), 3.0);
    pd.apply(ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
        id: source.clone(),
        material: Some(pla),
    }));
    move_chamfer_above_mirror(&mut pd);
    let built = pd.build();
    let now = body_at(&built, -4.0);
    assert_eq!(
        pd.body_material(&built, &now),
        BodyMaterial::Inherited {
            from: source,
            material: Some(pla)
        }
    );
    assert_eq!(
        pd.body_material(&built, &body_at(&built, 0.0)),
        BodyMaterial::None
    );
}

#[test]
fn a_name_stored_for_a_gone_sibling_of_another_index_names_no_body() {
    let (mut pd, copy) = chamfer_after_mirror();
    pd.apply(ModelingTransaction::RenameBody(RenameBody {
        id: BodyId {
            index: copy.index + 1,
            ..copy
        },
        new_name: "Gone".into(),
    }));
    move_chamfer_above_mirror(&mut pd);
    let built = pd.build();
    assert_eq!(pd.body_name_in(&built, &body_at(&built, -4.0)), None);
}
