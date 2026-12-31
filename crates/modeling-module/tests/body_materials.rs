//! What a body's material is after the model changes (`docs/specs/materials.md` section 3): it
//! follows its body through a split, a join, a suppressed step and a delete, and a piece without
//! its own takes the material of the body it was cut from.

use modeling_module::body::BodyId;
use modeling_module::expression::{LengthUnit, Parameter, Units};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BodyEntry, BodyMaterial, BuiltModel, ClearBody, Delete, ModelingTransaction, PersistentData,
    RenameBody, SetBodyMaterial,
};
use module::DataSection;
use uuid::Uuid;

mod common;
use common::{add, cube, rect_sketch};

const PLA: Uuid = Uuid::from_u128(0x91a);
const STEEL: Uuid = Uuid::from_u128(0x57ee1);

/// A bar from x 0 to 5, built by steps 1 and 2.
fn bar() -> (PersistentData, BodyId) {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (0.0, 0.0),
            (5.0, 1.0),
        )),
    );
    add(&mut pd, 2, extrude(1, ExtrudeMode::Add));
    let bar = pd.build().bodies[0].id.clone();
    (pd, bar)
}

fn extrude(sketch: u128, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: if mode == ExtrudeMode::Subtract {
            ExtrudeExtent::ThroughAll
        } else {
            ExtrudeExtent::Blind { depth: 1.0 }
        },
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    })
}

/// Cuts through every body from x `x` to `x + 0.2` with steps `step` and `step + 1`.
fn cut(pd: &mut PersistentData, x: f64, step: u128) {
    add(
        pd,
        step,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            step * 100,
            (x, -1.0),
            (x + 0.2, 2.0),
        )),
    );
    add(pd, step + 1, extrude(step, ExtrudeMode::Subtract));
}

fn set(pd: &mut PersistentData, id: &BodyId, material: Option<Uuid>) {
    pd.apply(ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
        id: id.clone(),
        material,
    }));
}

/// The ids of the bodies of `built` other than `known`.
fn others(built: &BuiltModel, known: &[&BodyId]) -> Vec<BodyId> {
    built
        .bodies
        .iter()
        .map(|b| b.id.clone())
        .filter(|id| !known.contains(&id))
        .collect()
}

fn materials(pd: &PersistentData, built: &BuiltModel) -> Vec<Option<Uuid>> {
    built
        .bodies
        .iter()
        .map(|b| pd.body_material(built, &b.id).material())
        .collect()
}

fn clear(pd: &mut PersistentData, id: &BodyId, entry: BodyEntry) {
    pd.apply(ModelingTransaction::ClearBody(ClearBody {
        id: id.clone(),
        entry,
    }));
}

#[test]
fn a_piece_without_its_entry_follows_the_body_it_came_from_again() {
    let (mut pd, bar) = bar();
    set(&mut pd, &bar, Some(PLA));
    cut(&mut pd, 1.0, 10);
    let built = pd.build();
    let piece = others(&built, &[&bar]).remove(0);
    let before = pd.clone();
    for own in [Some(STEEL), None] {
        set(&mut pd, &piece, own);
        assert_eq!(pd.body_material(&built, &piece), BodyMaterial::Own(own));
        clear(&mut pd, &piece, BodyEntry::Name);
        assert_eq!(pd.body_material(&built, &piece), BodyMaterial::Own(own));
        clear(&mut pd, &piece, BodyEntry::Material);
        assert_eq!(pd, before, "nothing is left of the entry");
    }
    let inherited = pd.body_material(&built, &piece);
    assert_eq!(inherited.material(), Some(PLA));
    clear(&mut pd, &bar, BodyEntry::Material);
    assert_eq!(pd.body_material(&built, &piece), BodyMaterial::None);
}

#[test]
fn a_body_without_its_name_shows_its_default_one() {
    let (mut pd, bar) = bar();
    set(&mut pd, &bar, Some(PLA));
    let before = pd.clone();
    pd.apply(ModelingTransaction::RenameBody(RenameBody {
        id: bar.clone(),
        new_name: "Rail".into(),
    }));
    clear(&mut pd, &bar, BodyEntry::Material);
    assert_eq!(pd.body_name(&bar), Some("Rail"));
    set(&mut pd, &bar, Some(PLA));
    clear(&mut pd, &bar, BodyEntry::Name);
    assert_eq!(pd, before);
    // Without an entry there is nothing to drop.
    clear(&mut pd, &bar, BodyEntry::Name);
    assert_eq!(pd, before);
}

#[test]
fn a_piece_cut_off_a_body_takes_its_material_until_it_gets_its_own() {
    let (mut pd, bar) = bar();
    set(&mut pd, &bar, Some(PLA));
    cut(&mut pd, 1.0, 10);
    let built = pd.build();
    let Ok([piece]) = <[BodyId; 1]>::try_from(others(&built, &[&bar])) else {
        panic!("the cut makes one new piece");
    };
    assert_eq!(pd.body_material(&built, &bar), BodyMaterial::Own(Some(PLA)));
    assert_eq!(
        pd.body_material(&built, &piece),
        BodyMaterial::Inherited {
            from: bar.clone(),
            material: Some(PLA)
        }
    );

    set(&mut pd, &bar, Some(STEEL));
    assert_eq!(materials(&pd, &built), [Some(STEEL), Some(STEEL)]);

    set(&mut pd, &piece, None);
    assert_eq!(pd.body_material(&built, &piece), BodyMaterial::Own(None));
    assert_eq!(
        pd.body_material(&built, &bar),
        BodyMaterial::Own(Some(STEEL))
    );
}

#[test]
fn a_piece_of_a_piece_follows_the_piece_it_was_cut_from() {
    let (mut pd, bar) = bar();
    set(&mut pd, &bar, Some(PLA));
    cut(&mut pd, 1.0, 10);
    let built = pd.build();
    let piece = others(&built, &[&bar]).remove(0);
    let piece_at_left = built
        .body(&piece)
        .and_then(|b| b.shape.bounding_box())
        .is_some_and(|(min, _)| min[0] < 0.5);
    cut(&mut pd, if piece_at_left { 0.4 } else { 3.0 }, 20);
    let built = pd.build();
    let Ok([smaller]) = <[BodyId; 1]>::try_from(others(&built, &[&bar, &piece])) else {
        panic!("the second cut makes one new piece");
    };
    assert_eq!(
        pd.body_material(&built, &smaller),
        BodyMaterial::Inherited {
            from: bar.clone(),
            material: Some(PLA)
        },
        "through the piece between, which has no entry"
    );
    set(&mut pd, &piece, Some(STEEL));
    assert_eq!(
        pd.body_material(&built, &smaller),
        BodyMaterial::Inherited {
            from: piece,
            material: Some(STEEL)
        }
    );
}

/// Cuts two slots at x 1 and x 3 from y -1 to 2 with steps `step` and `step + 1`.
fn cut_twice_at_once(pd: &mut PersistentData, step: u128) {
    let slot = |x: f64, ids: u128| {
        let plane = SketchPlane::World(Plane::XY);
        rect_sketch(plane, step * 100 + ids, (x, -1.0), (x + 0.2, 2.0))
    };
    let (mut slots, second) = (slot(1.0, 0), slot(3.0, 50));
    slots.points.extend(second.points);
    slots.entities.extend(second.entities);
    add(pd, step, ModelingOperation::Sketch(slots));
    add(pd, step + 1, extrude(step, ExtrudeMode::Subtract));
}

#[test]
fn every_piece_of_a_bar_cut_twice_at_once_has_its_material() {
    let (mut pd, bar) = bar();
    set(&mut pd, &bar, Some(PLA));
    cut_twice_at_once(&mut pd, 10);
    assert_eq!(materials(&pd, &pd.build()), [Some(PLA); 3]);
}

#[test]
fn a_slot_patterned_onto_another_bar_leaves_each_bar_its_material() {
    use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
    let (mut pd, near) = bar();
    let plane = SketchPlane::World(Plane::XY);
    let far = rect_sketch(plane, 300, (0.0, 5.0), (5.0, 6.0));
    add(&mut pd, 3, ModelingOperation::Sketch(far));
    add(&mut pd, 4, extrude(3, ExtrudeMode::Add));
    let far = others(&pd.build(), &[&near]).remove(0);
    set(&mut pd, &near, Some(PLA));
    set(&mut pd, &far, Some(STEEL));
    cut_twice_at_once(&mut pd, 10);
    // An entry on the piece between the slots, whose sides the copied slots take their names from.
    let built = pd.build();
    let between = |b: &&modeling_module::body::Body| {
        let (min, max) = b.shape.bounding_box().unwrap();
        min[0] > 1.1 && max[0] < 3.1
    };
    let middle = built.bodies.iter().find(between).unwrap().id.clone();
    set(&mut pd, &middle, Some(PLA));
    add(
        &mut pd,
        20,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(11)]),
            direction: Axis::world(WorldAxis::Y),
            count: 2,
            spacing: 5.0,
            second: None,
        }),
    );
    let built = pd.build();
    assert_eq!(built.bodies.len(), 6);
    for body in &built.bodies {
        let (min, _) = body.shape.bounding_box().unwrap();
        let expected = if min[1] < 2.5 { PLA } else { STEEL };
        let material = pd.body_material(&built, &body.id).material();
        assert_eq!(material, Some(expected), "{min:?}");
    }
}

#[test]
fn a_join_keeps_the_material_of_the_oldest_body_and_undoing_it_brings_both_back() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    cube(&mut pd, 3.0, 3);
    let built = pd.build();
    let (first, second) = (built.bodies[0].id.clone(), built.bodies[1].id.clone());
    set(&mut pd, &first, Some(STEEL));
    set(&mut pd, &second, Some(PLA));
    add(
        &mut pd,
        5,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            500,
            (0.5, 0.2),
            (3.5, 0.8),
        )),
    );
    add(&mut pd, 6, extrude(5, ExtrudeMode::Add));
    let joined = pd.build();
    assert_eq!(joined.bodies.len(), 1);
    assert_eq!(materials(&pd, &joined), [Some(STEEL)]);

    for step in [6, 5] {
        pd.apply(ModelingTransaction::Delete(Delete {
            id: Uuid::from_u128(step),
            name: String::new(),
        }));
    }
    assert_eq!(materials(&pd, &pd.build()), [Some(STEEL), Some(PLA)]);
}

#[test]
fn a_body_whose_step_is_suppressed_or_deleted_gets_its_material_back() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    cube(&mut pd, 3.0, 3);
    let second = pd.build().bodies[1].id.clone();
    set(&mut pd, &second, Some(PLA));
    let suppress = |suppressed| ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(4),
        suppressed,
    };
    pd.apply(suppress(true));
    assert_eq!(pd.build().bodies.len(), 1);
    assert!(pd.uses_material(PLA), "a body gone keeps its entry");
    pd.apply(suppress(false));
    assert_eq!(materials(&pd, &pd.build()), [None, Some(PLA)]);

    let kept = pd.clone();
    pd.apply(ModelingTransaction::Delete(Delete {
        id: Uuid::from_u128(4),
        name: String::new(),
    }));
    assert_eq!(materials(&pd, &pd.build()), [None]);
    assert_eq!(materials(&kept, &kept.build()), [None, Some(PLA)]);
}

#[test]
fn deleting_a_material_clears_every_entry_naming_it_also_of_a_body_gone() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    cube(&mut pd, 3.0, 3);
    let built = pd.build();
    let (first, second) = (built.bodies[0].id.clone(), built.bodies[1].id.clone());
    set(&mut pd, &first, Some(PLA));
    set(&mut pd, &second, Some(PLA));
    pd.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(4),
        suppressed: true,
    });
    let clear = pd.clear_material(PLA);
    assert_eq!(clear.len(), 2);
    assert!(pd.clear_material(STEEL).is_empty());
    for tx in clear {
        pd.apply(tx);
    }
    assert!(!pd.uses_material(PLA));
    assert_eq!(pd.stored_material(&second), Some(None));
}

#[test]
fn a_material_change_leaves_the_walked_part_alone_and_a_part_without_materials_saves_as_before() {
    let (mut pd, bar) = bar();
    let before = pd.clone();
    let json = serde_json::to_value(&before).unwrap();
    assert!(json.get("body_materials").is_none());
    set(&mut pd, &bar, Some(PLA));
    assert!(pd.part_eq(&before, modeling_module::persistent_data::WALKED));
    assert!(!pd.part_eq(&before, "whole"));
    let changes = [
        ModelingTransaction::SetParameter(Parameter::new("depth", "1 mm")),
        ModelingTransaction::SetUnits(Units {
            length: LengthUnit::Inch,
            ..Units::default()
        }),
        ModelingTransaction::Suppress {
            step_id: Uuid::from_u128(2),
            suppressed: true,
        },
    ];
    for change in changes {
        let mut changed = before.clone();
        changed.apply(change);
        assert!(!changed.part_eq(&before, modeling_module::persistent_data::WALKED));
    }
    let read: PersistentData = serde_json::from_value(serde_json::to_value(&pd).unwrap()).unwrap();
    assert_eq!(read, pd);
}

#[test]
fn a_model_sent_to_the_worker_keeps_where_its_pieces_came_from() {
    use modeling_module::transfer::{ModelIndex, Reader, Writer};
    let (mut pd, bar) = bar();
    set(&mut pd, &bar, Some(PLA));
    cut(&mut pd, 1.0, 10);
    cut(&mut pd, 3.0, 20);
    let built = std::sync::Arc::new(pd.build());
    let mut writer = Writer::new();
    let index = writer.model(&built);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.message(&index).expect("the model writes")).expect("it reads back");
    let read = reader.model(index).expect("the message holds the model");
    let came_from = |model: &BuiltModel| -> Vec<_> {
        model
            .bodies
            .iter()
            .map(|b| model.came_from(&b.id).cloned())
            .collect()
    };
    assert_eq!(came_from(&built).iter().flatten().count(), 2);
    assert_eq!(came_from(read), came_from(&built));
    assert_eq!(materials(&pd, read), [Some(PLA); 3]);
}
