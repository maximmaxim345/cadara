//! What Accept of the Hole dialog waits for, read through its tool.

use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::sketch::Point2D;
use modeling_module::tool::hole::{missing, HoleInput};

fn placed() -> Hole {
    Hole {
        centers: vec![Point2D::new(10.0, 5.0)],
        ..Hole::default()
    }
}

#[test]
fn a_hole_placed_nowhere_waits_for_its_centers() {
    assert_eq!(missing(&Hole::default(), false), Some(HoleInput::Centers));
    assert_eq!(missing(&Hole::default(), true), Some(HoleInput::Centers));
}

#[test]
fn a_placed_hole_waits_for_its_end_face_only_while_to_face_is_pending() {
    assert_eq!(missing(&placed(), false), None);
    assert_eq!(missing(&placed(), true), Some(HoleInput::EndFace));
}

#[test]
fn a_hole_ending_on_a_datum_waits_for_nothing() {
    let hole = Hole {
        extent: ExtrudeExtent::UpToDatum(uuid::Uuid::new_v4()),
        ..placed()
    };
    assert_eq!(missing(&hole, true), None);
}
