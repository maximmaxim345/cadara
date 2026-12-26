//! Convert to sheet steps: a hollow body of flat walls made into a sheet with bends and rips.

use super::numbered;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConvertToSheet {
    /// The flat face of the wall that stays where it is.
    pub face: Option<TopoRef>,
    /// The edges that get a bend, each where any two walls meet. All others are ripped.
    pub bends: Vec<TopoRef>,
    /// Inside radius of the bends, in mm.
    pub bend_radius: f64,
    /// What the insides of two walls leave open where their edge is ripped, in mm.
    pub gap: f64,
    /// How wide and deep the cut beside the end of a bend is, in mm.
    pub relief: f64,
    /// Numbers of edges, as [`Flange::twins`](super::flange::Flange::twins) has them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub twins: Vec<(TopoRef, u32)>,
}

impl ConvertToSheet {
    /// The number of each bent edge among those of its name.
    #[must_use]
    pub fn numbers(&self) -> Vec<u32> {
        numbered::numbers(&self.bends, &self.twins)
    }

    fn pick(&mut self, bends: Vec<TopoRef>) {
        self.twins = numbered::twins(&bends, numbered::given(&self.bends, &self.twins));
        self.bends = bends;
    }

    /// Numbers the edges that share a name after they were set as a whole.
    pub(crate) fn number_edges(&mut self) {
        self.twins = numbered::twins(&self.bends, self.twins.clone());
    }

    /// Puts `to` in place of the picked face or edge `from`.
    pub(crate) fn replace_reference(&mut self, from: &TopoRef, to: &TopoRef) {
        if self.face.as_ref() == Some(from) {
            self.face = Some(to.clone());
        }
        if self.bends.contains(from) {
            self.twins = numbered::replace(&mut self.bends, &self.twins, from, to);
        }
    }
}

impl Default for ConvertToSheet {
    fn default() -> Self {
        Self {
            face: None,
            bends: Vec::new(),
            bend_radius: 2.0,
            gap: 0.5,
            relief: 2.0,
            twins: Vec::new(),
        }
    }
}

impl Eq for ConvertToSheet {}

impl Hash for ConvertToSheet {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.face.hash(state);
        self.bends.hash(state);
        self.twins.hash(state);
        for value in [self.bend_radius, self.gap, self.relief] {
            value.to_bits().hash(state);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ConvertToSheetChange {
    /// The face with the edges proposed for it.
    SetFace {
        face: Option<Box<TopoRef>>,
        bends: Vec<TopoRef>,
    },
    SetBends(Vec<TopoRef>),
    SetBendRadius(f64),
    SetGap(f64),
    SetRelief(f64),
}

impl Eq for ConvertToSheetChange {}

impl Hash for ConvertToSheetChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetFace { face, bends } => (face, bends).hash(state),
            Self::SetBends(bends) => bends.hash(state),
            Self::SetBendRadius(v) | Self::SetGap(v) | Self::SetRelief(v) => {
                v.to_bits().hash(state);
            }
        }
    }
}

impl crate::operation::Operation for ConvertToSheet {
    type Change = ConvertToSheetChange;

    fn apply_change(&mut self, change: ConvertToSheetChange) {
        match change {
            ConvertToSheetChange::SetFace { face, bends } => {
                self.face = face.map(|face| *face);
                self.pick(bends);
            }
            ConvertToSheetChange::SetBends(bends) => self.pick(bends),
            ConvertToSheetChange::SetBendRadius(v) => self.bend_radius = v,
            ConvertToSheetChange::SetGap(v) => self.gap = v,
            ConvertToSheetChange::SetRelief(v) => self.relief = v,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ConvertToSheetChange> {
        let mut changes = vec![];
        if self.face != target.face {
            changes.push(ConvertToSheetChange::SetFace {
                face: target.face.clone().map(Box::new),
                bends: target.bends.clone(),
            });
        } else if self.bends != target.bends {
            changes.push(ConvertToSheetChange::SetBends(target.bends.clone()));
        }
        let mut number = |from: f64, to: f64, change: fn(f64) -> ConvertToSheetChange| {
            if from.to_bits() != to.to_bits() {
                changes.push(change(to));
            }
        };
        number(
            self.bend_radius,
            target.bend_radius,
            ConvertToSheetChange::SetBendRadius,
        );
        number(self.gap, target.gap, ConvertToSheetChange::SetGap);
        number(self.relief, target.relief, ConvertToSheetChange::SetRelief);
        changes
    }
}

impl ConvertToSheetChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetFace { .. } => "Set face",
            Self::SetBends(_) => "Set edges",
            Self::SetBendRadius(_) => "Set inside radius",
            Self::SetGap(_) => "Set gap",
            Self::SetRelief(_) => "Set relief",
        }
    }
}
