//! What a Gear takes for its center.

use crate::operation::gear::{Gear, GearCenter};

/// Puts the gear on `center`, keeping the one it has when that is the same place.
pub fn take_center(gear: &mut Gear, center: GearCenter) {
    if !same_center(&center, &gear.center) {
        gear.center = center;
    }
}

/// Whether two centers are the same place. The pieces of a split face share its name.
#[must_use]
pub fn same_center(a: &GearCenter, b: &GearCenter) -> bool {
    match (a, b) {
        (GearCenter::Face(a), GearCenter::Face(b)) | (GearCenter::Edge(a), GearCenter::Edge(b)) => {
            a.name == b.name && a.fingerprint.matches(&b.fingerprint)
        }
        _ => a == b,
    }
}
