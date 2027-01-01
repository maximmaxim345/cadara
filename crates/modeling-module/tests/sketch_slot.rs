//! The outline of a slot takes its ids in the order it adds what they name, which the drawing tool
//! relies on for the ids it hands out.

use modeling_module::operation::sketch::{Point2D, SketchChange};
use modeling_module::operation::sketch_slot::Slot;
use uuid::Uuid;

#[test]
fn a_slot_takes_ids_in_the_order_of_its_changes() {
    let centers = [(1, (0.0, 0.0)), (2, (30.0, 0.0))]
        .map(|(id, (x, y))| (Uuid::from_u128(id), Point2D::new(x, y)));
    let mut changes = vec![];
    let mut fresh = (3..).map(Uuid::from_u128);
    let next = || fresh.next().expect("numbers never end");
    let slot = Slot::around(centers, (1.0, 0.0), 8.0, &mut changes, next);
    let ids: Vec<u128> = changes
        .iter()
        .map(|change| match change {
            SketchChange::AddPoint { id, .. }
            | SketchChange::AddEntity { id, .. }
            | SketchChange::AddConstraint { id, .. } => id.as_u128(),
            other => panic!("a slot only adds: {other:?}"),
        })
        .collect();
    assert_eq!(ids, (3..16).collect::<Vec<_>>());
    assert_eq!(slot.corners.map(|id| id.as_u128()), [3, 4, 5, 6]);
    assert_eq!(slot.walls.map(|id| id.as_u128()), [7, 8]);
    assert_eq!(slot.caps.map(|id| id.as_u128()), [9, 10]);
}
