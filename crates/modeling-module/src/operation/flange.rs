//! Flange steps: walls bent up from the straight edges of a sheet.

use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Where a flange's bend starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlangePosition {
    /// At the edge, so the part grows by the bend.
    #[default]
    Beyond,
    /// So far behind the edge that the sharp corner of the outsides lies at it. From 90 degrees up nothing passes it.
    Flush,
}

/// The cut beside a bend that ends within the sheet, so the sheet doesn't tear there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Relief {
    None,
    #[default]
    Square,
    /// With a half circle at its end.
    Round,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flange {
    /// Straight edges of a sheet. Each flange bends to the side its edge lies on. Empty until picked.
    pub edges: Vec<TopoRef>,
    /// From the sharp corner of the outside to the tip, along the outside, in mm. Past 90 degrees it
    /// counts from where the outside of the bend reaches furthest.
    pub length: f64,
    /// How far the flange turns out of the sheet's plane, in radians.
    pub angle: f64,
    /// Inside radius of the bends, in mm.
    pub bend_radius: f64,
    pub position: FlangePosition,
    /// What stays free of every picked edge at its start and end, in mm, seen from the side it bends
    /// to with the sheet to the left of the edge.
    pub inset: [f64; 2],
    pub relief: Relief,
    /// In mm.
    pub relief_width: f64,
    /// How far the relief goes into the sheet from where the bend starts, in mm.
    pub relief_depth: f64,
    /// What two flanges leave open where they meet at a corner, in mm.
    pub gap: f64,
    /// Edges with the number that keeps the names of their flanges apart from those of other edges of
    /// their name, as the pieces of a split edge have one. A picked edge that isn't listed has number 0.
    /// A dropped edge stays listed, so that its number never goes to another one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub twins: Vec<(TopoRef, u32)>,
}

impl Flange {
    /// The least and the most degrees a flange turns. Flat pattern can't lay less or more flat.
    pub const ANGLES: [f64; 2] = [2.0, 170.0];

    /// Whether it leaves some of its edges free.
    #[must_use]
    pub const fn is_set_in(&self) -> bool {
        self.inset[0] > 0.0 || self.inset[1] > 0.0
    }

    /// Every edge that ever got a number with it, the picked ones too.
    fn given(&self) -> Vec<(TopoRef, u32)> {
        let mut given = self.twins.clone();
        number(&mut given, &self.edges);
        given
    }

    /// The number of each edge among those of its name.
    #[must_use]
    pub fn numbers(&self) -> Vec<u32> {
        let given = self.given();
        let number = |edge| given.iter().find(|(other, _)| other == edge);
        let numbers = self.edges.iter().filter_map(number);
        numbers.map(|(_, number)| *number).collect()
    }

    /// Picks `edges` with the numbers of `given`, and numbers those that have none.
    fn pick(&mut self, mut given: Vec<(TopoRef, u32)>, edges: Vec<TopoRef>) {
        number(&mut given, &edges);
        given.retain(|(edge, number)| *number > 0 || !edges.contains(edge));
        (self.edges, self.twins) = (edges, given);
    }

    /// Numbers the edges that share a name after they were set as a whole.
    pub(crate) fn number_edges(&mut self) {
        self.pick(self.twins.clone(), self.edges.clone());
    }

    /// Puts `to` in place of the picked edge `from`. The same edge found again keeps its number, one of
    /// another name or that has a number already counts as another pick.
    pub(crate) fn replace_edge(&mut self, from: &TopoRef, to: &TopoRef) {
        if !self.edges.contains(from) {
            return;
        }
        let mut given = self.given();
        if from.name == to.name && given.iter().all(|(edge, _)| edge != to) {
            for (edge, _) in given.iter_mut().filter(|(edge, _)| edge == from) {
                edge.clone_from(to);
            }
        }
        let mut edges = self.edges.clone();
        for edge in edges.iter_mut().filter(|edge| *edge == from) {
            edge.clone_from(to);
        }
        self.pick(given, edges);
    }

    /// How far the outside of a bend in a sheet of `thickness` reaches along each side from where the
    /// bend starts and ends: to its sharp corner, or past 90 degrees to where it reaches furthest.
    #[must_use]
    #[allow(clippy::disallowed_methods)]
    pub fn bend_reach(&self, thickness: f64) -> f64 {
        (self.bend_radius + thickness) * (self.angle / 2.0).tan().min(1.0)
    }
}

/// Gives each of `edges` that has no number in `given` the lowest one no edge of its name was given.
fn number(given: &mut Vec<(TopoRef, u32)>, edges: &[TopoRef]) {
    for edge in edges {
        if given.iter().any(|(other, _)| other == edge) {
            continue;
        }
        let of_name = given.iter().filter(|(other, _)| other.name == edge.name);
        let taken: Vec<u32> = of_name.map(|(_, number)| *number).collect();
        let free = (0..=u32::MAX).find(|number| !taken.contains(number));
        given.push((edge.clone(), free.unwrap_or(u32::MAX)));
    }
}

impl Default for Flange {
    fn default() -> Self {
        Self {
            edges: Vec::new(),
            length: 20.0,
            angle: std::f64::consts::FRAC_PI_2,
            bend_radius: 2.0,
            position: FlangePosition::Beyond,
            inset: [0.0; 2],
            relief: Relief::Square,
            relief_width: 2.0,
            relief_depth: 2.0,
            gap: 0.5,
            twins: Vec::new(),
        }
    }
}

impl Eq for Flange {}

impl Hash for Flange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.edges.hash(state);
        self.position.hash(state);
        self.relief.hash(state);
        self.twins.hash(state);
        for value in [
            self.length,
            self.angle,
            self.bend_radius,
            self.inset[0],
            self.inset[1],
            self.relief_width,
            self.relief_depth,
            self.gap,
        ] {
            value.to_bits().hash(state);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FlangeChange {
    SetEdges(Vec<TopoRef>),
    SetLength(f64),
    SetAngle(f64),
    SetBendRadius(f64),
    SetPosition(FlangePosition),
    SetInset([f64; 2]),
    SetRelief(Relief),
    SetReliefWidth(f64),
    SetReliefDepth(f64),
    SetGap(f64),
}

impl Eq for FlangeChange {}

impl Hash for FlangeChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetEdges(edges) => edges.hash(state),
            Self::SetPosition(position) => position.hash(state),
            Self::SetInset(inset) => inset.map(f64::to_bits).hash(state),
            Self::SetRelief(relief) => relief.hash(state),
            Self::SetLength(v)
            | Self::SetAngle(v)
            | Self::SetBendRadius(v)
            | Self::SetReliefWidth(v)
            | Self::SetReliefDepth(v)
            | Self::SetGap(v) => v.to_bits().hash(state),
        }
    }
}

impl crate::operation::Operation for Flange {
    type Change = FlangeChange;

    fn apply_change(&mut self, change: FlangeChange) {
        match change {
            FlangeChange::SetEdges(edges) => self.pick(self.given(), edges),
            FlangeChange::SetLength(v) => self.length = v,
            FlangeChange::SetAngle(v) => self.angle = v,
            FlangeChange::SetBendRadius(v) => self.bend_radius = v,
            FlangeChange::SetPosition(position) => self.position = position,
            FlangeChange::SetInset(inset) => self.inset = inset,
            FlangeChange::SetRelief(relief) => self.relief = relief,
            FlangeChange::SetReliefWidth(v) => self.relief_width = v,
            FlangeChange::SetReliefDepth(v) => self.relief_depth = v,
            FlangeChange::SetGap(v) => self.gap = v,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<FlangeChange> {
        let mut changes = vec![];
        if self.edges != target.edges {
            changes.push(FlangeChange::SetEdges(target.edges.clone()));
        }
        if self.position != target.position {
            changes.push(FlangeChange::SetPosition(target.position));
        }
        if self.inset.map(f64::to_bits) != target.inset.map(f64::to_bits) {
            changes.push(FlangeChange::SetInset(target.inset));
        }
        if self.relief != target.relief {
            changes.push(FlangeChange::SetRelief(target.relief));
        }
        let mut number = |from: f64, to: f64, change: fn(f64) -> FlangeChange| {
            if from.to_bits() != to.to_bits() {
                changes.push(change(to));
            }
        };
        number(self.length, target.length, FlangeChange::SetLength);
        number(self.angle, target.angle, FlangeChange::SetAngle);
        number(
            self.bend_radius,
            target.bend_radius,
            FlangeChange::SetBendRadius,
        );
        number(
            self.relief_width,
            target.relief_width,
            FlangeChange::SetReliefWidth,
        );
        number(
            self.relief_depth,
            target.relief_depth,
            FlangeChange::SetReliefDepth,
        );
        number(self.gap, target.gap, FlangeChange::SetGap);
        changes
    }
}

impl FlangeChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetEdges(_) => "Set edges",
            Self::SetLength(_) => "Set length",
            Self::SetAngle(_) => "Set angle",
            Self::SetBendRadius(_) => "Set inside radius",
            Self::SetPosition(_) => "Set position",
            Self::SetInset(_) => "Set inset",
            Self::SetRelief(_) => "Set relief",
            Self::SetReliefWidth(_) => "Set relief width",
            Self::SetReliefDepth(_) => "Set relief depth",
            Self::SetGap(_) => "Set gap",
        }
    }
}
