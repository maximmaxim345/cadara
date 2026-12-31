//! The IDs a new item may not take, for what lies inside another item.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;

use assembly_module::{
    assembly::{Assembly, AssemblyTransaction},
    pattern::{InstancePattern, InstancePatternKind, PatternAxis},
};
use design_tools::effects::{Action, Item, State, Write};
use modeling_module::{
    operation::{
        pattern::WorldAxis,
        sketch::Sketch,
        sketch_fillet::{CornerShape, SketchFillet},
        ModelingOperation,
    },
    persistent_data::{Create, ModelingTransaction, PersistentData},
};
use module::DataSection;
use project::DataId;
use uuid::Uuid;

const fn new(item: Item, id: Uuid, within: Option<Uuid>) -> Write {
    Write {
        action: Action::Create,
        item,
        id,
        within,
        value: None,
    }
}

#[test]
fn a_new_curve_cannot_take_the_id_of_a_fillet() {
    let [step, fillet] = [1, 2].map(Uuid::from_u128);
    let mut part = PersistentData::default();
    part.apply(ModelingTransaction::Create(Create {
        id: step,
        before: None,
        name: "Sketch".into(),
        operation: ModelingOperation::Sketch(Sketch {
            fillets: vec![(
                fillet,
                SketchFillet {
                    shape: CornerShape::Fillet,
                    corners: Vec::new(),
                },
            )],
            ..Sketch::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let state = State::Part {
        data: part,
        lifted: Default::default(),
    };
    let curve = |id| new(Item::Curve, id, Some(step));
    assert!(state.taken(&curve(fillet)));
    assert!(!state.taken(&curve(Uuid::from_u128(3))));
}

#[test]
fn a_new_part_cannot_take_the_id_of_a_copy_or_an_exploded_step() {
    let [pattern, view] = [30, 31].map(Uuid::from_u128);
    let mut assembly = Assembly::default();
    let placed = common::instance(10, DataId::from_uuid(Uuid::from_u128(5)), 0.);
    assembly.apply(AssemblyTransaction::AddInstance(placed));
    assembly.apply(AssemblyTransaction::AddPattern(InstancePattern {
        id: pattern,
        name: String::new(),
        parts: vec![Uuid::from_u128(10)],
        kind: InstancePatternKind::Linear {
            direction: PatternAxis::world(WorldAxis::X),
            count: 3,
            spacing: 10.,
        },
        skipped: Vec::new(),
        expressions: Default::default(),
    }));
    assembly.apply(common::pulled_apart(view, 10, [0., 0., 9.]));
    let copies = assembly.copies_of(pattern).unwrap();
    assert_eq!(copies.len(), 2);
    let step = assembly.explosions()[0].steps[0].id;
    let state = State::Assembly(assembly);
    let part = |id| new(Item::Instance, id, None);
    for id in copies {
        assert!(state.copied(id), "{id}");
    }
    for id in [step, pattern, view] {
        assert!(state.taken(&part(id)), "{id}");
    }
    let free = Uuid::from_u128(99);
    assert!(!state.taken(&part(free)) && !state.copied(free));
}
