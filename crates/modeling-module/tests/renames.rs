//! A rename walks no step again, but those whose messages name what was renamed.

use modeling_module::inputs::NoProject;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, Rename, WalkCache};
use module::DataSection;
use occara::shape::Shape;
use std::sync::atomic::{AtomicU64, Ordering};
use uuid::Uuid;

mod common;
use common::{add, cube, renames};

/// How many steps a walk of `pd` on `cache` walks itself.
fn walked(pd: &PersistentData, cache: &WalkCache) -> u64 {
    let steps = AtomicU64::new(0);
    let _ = pd.build_cached(&NoProject, &cache.walk().counting(&steps));
    steps.load(Ordering::Relaxed)
}

#[test]
fn a_rename_in_a_part_without_messages_walks_no_step() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    cube(&mut pd, 3.0, 3);
    let cache = WalkCache::default();
    assert_eq!(walked(&pd, &cache), 4);
    let renames = renames(&pd, &pd.build());
    assert_eq!(renames.len(), 6);
    for rename in renames {
        pd.apply(rename.clone());
        assert_eq!(walked(&pd, &cache), 0, "{rename:?}");
    }
}

/// Three boxes and a chamfer on an edge of the first box, whose extrude is suppressed.
fn chamfer_on_a_suppressed_step() -> PersistentData {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let built = pd.build();
    let mut edges = built.shape.edges().map(|edge| Shape::from_edge(&edge));
    let edge = edges.find_map(|edge| built.names.reference(&edge, &built.shape));
    cube(&mut pd, 3.0, 3);
    let chamfer = Chamfer {
        distance: 0.1,
        target: ChamferTarget::Edges(vec![edge.unwrap()]),
        uneven: None,
    };
    add(&mut pd, 5, ModelingOperation::Chamfer(chamfer));
    cube(&mut pd, 6.0, 6);
    pd.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(2),
        suppressed: true,
    });
    assert_eq!(pd.build().errors[0].to_string(), "Step 2 is suppressed.");
    pd
}

#[test]
fn a_rename_walks_from_the_step_whose_message_names_it() {
    let mut pd = chamfer_on_a_suppressed_step();
    let cache = WalkCache::default();
    assert_eq!(walked(&pd, &cache), 6);
    let renames = renames(&pd, &pd.build());
    for (rename, steps) in renames.into_iter().zip([0, 3, 0, 0, 0, 0, 0, 0, 0]) {
        pd.apply(rename.clone());
        assert_eq!(walked(&pd, &cache), steps, "{rename:?}");
    }
    let error = pd.build().errors[0].to_string();
    assert_eq!(error, "Step 2 renamed is suppressed.");
}

/// A message taking a name some other way than by asking for it still holds until that changes.
#[test]
fn a_rename_walks_from_a_message_with_the_name_in_its_words() {
    let mut pd = chamfer_on_a_suppressed_step();
    let rename = |new_name: &str| {
        ModelingTransaction::Rename(Rename {
            id: Uuid::from_u128(3),
            new_name: new_name.into(),
        })
    };
    let cache = WalkCache::default();
    pd.apply(rename("Suppressed"));
    assert_eq!(walked(&pd, &cache), 6);
    pd.apply(rename("Other"));
    assert_eq!(walked(&pd, &cache), 3, "Step 2 is suppressed.");
    pd.apply(rename("Another"));
    assert_eq!(walked(&pd, &cache), 0);
}
