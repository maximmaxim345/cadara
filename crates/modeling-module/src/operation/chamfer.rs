//! Chamfer steps: cut picked edges by one distance, two distances or a distance and an angle.

use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chamfer {
    pub distance: f64,
    pub target: ChamferTarget,
    /// What a chamfer that cuts its two faces differently adds. Without it the distance holds on both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uneven: Option<Box<Uneven>>,
}

impl Eq for Chamfer {}

impl Hash for Chamfer {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.distance.to_bits().hash(state);
        self.target.hash(state);
        self.uneven.hash(state);
    }
}

/// The second size of a chamfer and the faces its distance lies on.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Uneven {
    pub size: SecondSize,
    /// The face the distance lies on for each picked edge. A step with an edge without an entry is unfinished:
    /// it builds with a face the app chooses and warns.
    pub sides: Vec<ChamferSide>,
    /// Puts the distance on the other face of every edge.
    pub flip: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SecondSize {
    /// The distance along the other face.
    Distance(f64),
    /// The angle in radians between the face the distance lies on and the cut.
    Angle(f64),
}

impl Eq for SecondSize {}

impl Hash for SecondSize {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        let (Self::Distance(value) | Self::Angle(value)) = self;
        value.to_bits().hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChamferSide {
    pub edge: TopoRef,
    pub face: TopoRef,
}

impl Chamfer {
    /// A chamfer cutting both faces beside its edges by `distance`.
    #[must_use]
    pub const fn new(distance: f64, target: ChamferTarget) -> Self {
        Self {
            distance,
            target,
            uneven: None,
        }
    }

    /// A fillet of the same edges with the distance as its radius. A second size has no place in it.
    #[must_use]
    pub fn to_fillet(&self) -> crate::operation::fillet::Fillet {
        let ChamferTarget::Edges(edges) = &self.target;
        crate::operation::fillet::Fillet::new(
            self.distance,
            crate::operation::fillet::FilletTarget::Edges(edges.clone()),
        )
    }

    /// The faces the distance lies on, before the flip.
    #[must_use]
    pub fn sides(&self) -> &[ChamferSide] {
        self.uneven.as_ref().map_or(&[], |u| &u.sides)
    }

    /// The distance along the other face, for a chamfer of two distances.
    #[must_use]
    pub fn second_distance(&self) -> Option<f64> {
        match self.uneven.as_ref()?.size {
            SecondSize::Distance(distance) => Some(distance),
            SecondSize::Angle(_) => None,
        }
    }

    /// The angle in radians, for a chamfer of a distance and an angle.
    #[must_use]
    pub fn angle(&self) -> Option<f64> {
        match self.uneven.as_ref()?.size {
            SecondSize::Angle(angle) => Some(angle),
            SecondSize::Distance(_) => None,
        }
    }
}

impl Default for Chamfer {
    fn default() -> Self {
        Self::new(0.1, ChamferTarget::Edges(Vec::new()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChamferTarget {
    Edges(Vec<TopoRef>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ChamferChange {
    SetDistance(f64),
    SetTarget(ChamferTarget),
    /// Gives the chamfer a second size, or one distance again.
    SetUneven(Option<Box<Uneven>>),
    /// Sets the second size, keeping its kind. Ignored for a chamfer of another kind.
    SetSecondSize(SecondSize),
    /// Ignored for a chamfer of one distance.
    SetSides(Vec<ChamferSide>),
    /// Ignored for a chamfer of one distance.
    SetFlip(bool),
}

impl Eq for ChamferChange {}

impl Hash for ChamferChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetDistance(d) => {
                0u8.hash(state);
                d.to_bits().hash(state);
            }
            Self::SetTarget(t) => {
                1u8.hash(state);
                t.hash(state);
            }
            Self::SetUneven(uneven) => {
                2u8.hash(state);
                uneven.hash(state);
            }
            Self::SetSecondSize(size) => {
                3u8.hash(state);
                size.hash(state);
            }
            Self::SetSides(sides) => {
                4u8.hash(state);
                sides.hash(state);
            }
            Self::SetFlip(flip) => {
                5u8.hash(state);
                flip.hash(state);
            }
        }
    }
}

impl ChamferChange {
    /// Whether this edit replaces the value `earlier` set.
    /// Going back to one distance or to the other kind of second size drops what the second size was typed as,
    /// so giving it one of another kind after that does not replace it.
    #[must_use]
    pub fn sets_same_field(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetUneven(Some(a)), Self::SetUneven(Some(b))) => same_kind(&a.size, &b.size),
            (Self::SetUneven(Some(_)), Self::SetUneven(None)) => false,
            _ => std::mem::discriminant(self) == std::mem::discriminant(earlier),
        }
    }
}

/// Whether two second sizes are both distances or both angles.
fn same_kind(a: &SecondSize, b: &SecondSize) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

impl crate::operation::Operation for Chamfer {
    type Change = ChamferChange;

    fn apply_change(&mut self, change: ChamferChange) {
        match (change, &mut self.uneven) {
            (ChamferChange::SetDistance(d), _) => self.distance = d,
            (ChamferChange::SetTarget(t), _) => self.target = t,
            (ChamferChange::SetUneven(uneven), slot) => *slot = uneven,
            (ChamferChange::SetSecondSize(size), Some(uneven)) => {
                if same_kind(&uneven.size, &size) {
                    uneven.size = size;
                }
            }
            (ChamferChange::SetSides(sides), Some(uneven)) => uneven.sides = sides,
            (ChamferChange::SetFlip(flip), Some(uneven)) => uneven.flip = flip,
            (_, None) => {}
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ChamferChange> {
        let mut changes = vec![];
        if self.distance.to_bits() != target.distance.to_bits() {
            changes.push(ChamferChange::SetDistance(target.distance));
        }
        if self.target != target.target {
            changes.push(ChamferChange::SetTarget(target.target.clone()));
        }
        match (&self.uneven, &target.uneven) {
            (Some(was), Some(uneven)) if same_kind(&was.size, &uneven.size) => {
                if was.size != uneven.size {
                    changes.push(ChamferChange::SetSecondSize(uneven.size));
                }
                if was.sides != uneven.sides {
                    changes.push(ChamferChange::SetSides(uneven.sides.clone()));
                }
                if was.flip != uneven.flip {
                    changes.push(ChamferChange::SetFlip(uneven.flip));
                }
            }
            (None, None) => {}
            (_, uneven) => changes.push(ChamferChange::SetUneven(uneven.clone())),
        }
        changes
    }
}

impl ChamferChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetDistance(_) | Self::SetSecondSize(SecondSize::Distance(_)) => "Set distance",
            Self::SetSecondSize(SecondSize::Angle(_)) => "Set angle",
            Self::SetTarget(_) => "Set target",
            Self::SetUneven(_) => "Set chamfer type",
            Self::SetSides(_) => "Set chamfer sides",
            Self::SetFlip(_) => "Flip chamfer",
        }
    }
}
