//! What a Gear takes for its center.

use super::inputs::words;
use super::kind::{Kind, Only, Takes};
use crate::operation::extrude::ExtrudeMode;
use crate::operation::gear::GearType;
use crate::operation::gear::{Gear, GearCenter};
use std::borrow::Cow;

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

/// A switch of a Gear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GearSwitch {
    /// Teeth outside, inside or on a rack.
    Type(GearType),
}

impl Kind for Gear {
    type Input = Only;
    type Switch = GearSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        None
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_gear_center().into()
    }

    fn takes(Only: Only) -> Takes {
        Takes::Other
    }

    fn clear(&mut self, Only: Only) {
        self.center = GearCenter::Origin;
    }

    fn switch(&mut self, switch: GearSwitch) {
        match switch {
            GearSwitch::Type(kind) => self.kind = kind,
        }
    }

    fn set_mode(&mut self, mode: ExtrudeMode, _owns_faces: bool) {
        // A hole in the shape of a gear is no ring gear, so a gear never subtracts.
        if mode != ExtrudeMode::Subtract {
            self.new_body = mode == ExtrudeMode::NewBody;
        }
    }
}
