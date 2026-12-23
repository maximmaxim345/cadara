//! Lid steps: a plate over the flat rim of a hollow body, with a lip that reaches into its openings, as a part of its own.

use crate::number::SLIDING_GAP;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lid {
    /// The flat face around the openings, or one of its edges.
    pub rim: Option<TopoRef>,
    /// How thick the plate is.
    pub thickness: f64,
    /// How far the lip reaches down from the rim.
    pub lip_height: f64,
    /// How thick the wall of the lip is.
    pub lip_thickness: f64,
    /// How far the lip stays from the edge of its opening.
    pub gap: f64,
}

impl Eq for Lid {}

impl Hash for Lid {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.rim.hash(state);
        for number in [
            self.thickness,
            self.lip_height,
            self.lip_thickness,
            self.gap,
        ] {
            number.to_bits().hash(state);
        }
    }
}

impl Default for Lid {
    fn default() -> Self {
        Self {
            rim: None,
            thickness: 2.0,
            lip_height: 4.0,
            lip_thickness: 1.6,
            gap: SLIDING_GAP,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LidChange {
    SetRim(Option<Box<TopoRef>>),
    SetThickness(f64),
    SetLipHeight(f64),
    SetLipThickness(f64),
    SetGap(f64),
}

impl Eq for LidChange {}

impl Hash for LidChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (kind, number) = match self {
            Self::SetRim(rim) => {
                0u8.hash(state);
                rim.hash(state);
                return;
            }
            Self::SetThickness(number) => (1u8, number),
            Self::SetLipHeight(number) => (2, number),
            Self::SetLipThickness(number) => (3, number),
            Self::SetGap(number) => (4, number),
        };
        kind.hash(state);
        number.to_bits().hash(state);
    }
}

impl crate::operation::Operation for Lid {
    type Change = LidChange;

    fn apply_change(&mut self, change: LidChange) {
        match change {
            LidChange::SetRim(rim) => self.rim = rim.map(|rim| *rim),
            LidChange::SetThickness(number) => self.thickness = number,
            LidChange::SetLipHeight(number) => self.lip_height = number,
            LidChange::SetLipThickness(number) => self.lip_thickness = number,
            LidChange::SetGap(number) => self.gap = number,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<LidChange> {
        let mut changes = vec![];
        if self.rim != target.rim {
            changes.push(LidChange::SetRim(target.rim.clone().map(Box::new)));
        }
        let mut number = |own: f64, wanted: f64, change: fn(f64) -> LidChange| {
            if own.to_bits() != wanted.to_bits() {
                changes.push(change(wanted));
            }
        };
        number(self.thickness, target.thickness, LidChange::SetThickness);
        number(self.lip_height, target.lip_height, LidChange::SetLipHeight);
        number(
            self.lip_thickness,
            target.lip_thickness,
            LidChange::SetLipThickness,
        );
        number(self.gap, target.gap, LidChange::SetGap);
        changes
    }
}

impl LidChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetRim(_) => "Set rim",
            Self::SetThickness(_) => "Set thickness",
            Self::SetLipHeight(_) => "Set lip height",
            Self::SetLipThickness(_) => "Set lip thickness",
            Self::SetGap(_) => "Set gap",
        }
    }
}
