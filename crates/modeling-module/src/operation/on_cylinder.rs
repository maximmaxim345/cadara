//! The place of a hole on a cylindrical face.

use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// An end of a cylinder along [`OnCylinder::axis`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AxisEnd {
    /// Where the axis comes from.
    Start,
    /// Where the axis points to.
    End,
}

/// A place on a cylindrical face, whose hole points straight at the cylinder's axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OnCylinder {
    pub face: TopoRef,
    /// The face beside it at the picked end, which says which end that is however the shaft is
    /// turned. Without it, or once it is gone, the side of `axis` decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rim: Option<TopoRef>,
    /// The end of the face `distance` counts from.
    pub end: AxisEnd,
    /// Along the axis, in mm.
    pub distance: f64,
    /// Counterclockwise about `axis` from `zero`, in radians.
    pub angle: f64,
    /// The direction of the axis when the face was picked, which gives `angle` its sense.
    pub axis: [f64; 3],
    /// The direction of angle 0 when the face was picked, laid across the axis at every build.
    pub zero: [f64; 3],
}

impl Eq for OnCylinder {}

impl Hash for OnCylinder {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.face.hash(state);
        self.rim.hash(state);
        self.end.hash(state);
        for v in [self.distance, self.angle]
            .iter()
            .chain(&self.axis)
            .chain(&self.zero)
        {
            v.to_bits().hash(state);
        }
    }
}
