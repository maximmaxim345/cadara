//! Contour flange steps: a bent sheet along an open sketch curve.

use super::extrude::ExtrudeMode;
use super::sweep::CurveChain;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// Where a contour flange's width goes from its sketch's plane.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WidthSide {
    /// Along the plane's normal.
    #[default]
    One,
    /// Half to each side.
    Symmetric,
    /// Against the plane's normal.
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContourFlange {
    /// One face of the sheet, its corners still sharp. Empty until picked.
    pub curve: CurveChain,
    /// The curves of `curve` with the sheet to their right, sorted, a line walked from its start and
    /// an arc counterclockwise, seen against the plane's normal. The others have it to their left.
    /// Building reads the first curve, the rest keep the side when that one is gone.
    pub right_of: Vec<Uuid>,
    /// In mm.
    pub width: f64,
    pub side: WidthSide,
    /// In mm.
    pub thickness: f64,
    /// Inside radius of the bends at the curve's corners, in mm.
    pub bend_radius: f64,
    pub mode: ExtrudeMode,
}

impl ContourFlange {
    /// Whether the sheet lies to the right of the first curve.
    #[must_use]
    pub fn lies_right(&self) -> bool {
        let first = self.curve.curves.first();
        first.is_some_and(|first| self.right_of.contains(first))
    }

    /// Puts the sheet to the right of the curves `right` holds for and to the left of the others.
    pub fn put_right_of(&mut self, right: impl Fn(Uuid) -> bool) {
        let curves = self.curve.curves.iter().copied();
        self.right_of = curves.filter(|curve| right(*curve)).collect();
        self.right_of.sort_unstable();
    }

    /// Moves the sheet to the other side of its curve.
    pub fn flip(&mut self) {
        let before = std::mem::take(&mut self.right_of);
        self.put_right_of(|curve| !before.contains(&curve));
    }

    /// The lower and upper end of the width along the sketch plane's normal.
    #[must_use]
    pub fn range(&self) -> (f64, f64) {
        match self.side {
            WidthSide::One => (0.0, self.width),
            WidthSide::Symmetric => (-self.width / 2.0, self.width / 2.0),
            WidthSide::Other => (-self.width, 0.0),
        }
    }
}

impl Default for ContourFlange {
    fn default() -> Self {
        Self {
            curve: CurveChain::default(),
            right_of: Vec::new(),
            width: 20.0,
            side: WidthSide::One,
            thickness: 2.0,
            bend_radius: 2.0,
            mode: ExtrudeMode::Add,
        }
    }
}

impl Eq for ContourFlange {}

impl Hash for ContourFlange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.curve.hash(state);
        self.right_of.hash(state);
        self.width.to_bits().hash(state);
        self.side.hash(state);
        self.thickness.to_bits().hash(state);
        self.bend_radius.to_bits().hash(state);
        self.mode.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ContourFlangeChange {
    SetCurve(CurveChain),
    SetRightOf(Vec<Uuid>),
    SetWidth(f64),
    SetSide(WidthSide),
    SetThickness(f64),
    SetBendRadius(f64),
    SetMode(ExtrudeMode),
}

impl Eq for ContourFlangeChange {}

impl Hash for ContourFlangeChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetCurve(curve) => curve.hash(state),
            Self::SetRightOf(curves) => curves.hash(state),
            Self::SetSide(side) => side.hash(state),
            Self::SetWidth(v) | Self::SetThickness(v) | Self::SetBendRadius(v) => {
                v.to_bits().hash(state);
            }
            Self::SetMode(mode) => mode.hash(state),
        }
    }
}

impl crate::operation::Operation for ContourFlange {
    type Change = ContourFlangeChange;

    fn apply_change(&mut self, change: ContourFlangeChange) {
        match change {
            ContourFlangeChange::SetCurve(curve) => self.curve = curve,
            ContourFlangeChange::SetRightOf(curves) => self.right_of = curves,
            ContourFlangeChange::SetWidth(v) => self.width = v,
            ContourFlangeChange::SetSide(side) => self.side = side,
            ContourFlangeChange::SetThickness(v) => self.thickness = v,
            ContourFlangeChange::SetBendRadius(v) => self.bend_radius = v,
            ContourFlangeChange::SetMode(mode) => self.mode = mode,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ContourFlangeChange> {
        let mut changes = vec![];
        if self.curve != target.curve {
            changes.push(ContourFlangeChange::SetCurve(target.curve.clone()));
        }
        if self.right_of != target.right_of {
            changes.push(ContourFlangeChange::SetRightOf(target.right_of.clone()));
        }
        if self.width.to_bits() != target.width.to_bits() {
            changes.push(ContourFlangeChange::SetWidth(target.width));
        }
        if self.side != target.side {
            changes.push(ContourFlangeChange::SetSide(target.side));
        }
        if self.thickness.to_bits() != target.thickness.to_bits() {
            changes.push(ContourFlangeChange::SetThickness(target.thickness));
        }
        if self.bend_radius.to_bits() != target.bend_radius.to_bits() {
            changes.push(ContourFlangeChange::SetBendRadius(target.bend_radius));
        }
        if self.mode != target.mode {
            changes.push(ContourFlangeChange::SetMode(target.mode));
        }
        changes
    }
}

impl ContourFlangeChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetCurve(_) => "Set curve",
            Self::SetRightOf(_) => "Flip sheet",
            Self::SetWidth(_) => "Set width",
            Self::SetSide(_) => "Set width side",
            Self::SetThickness(_) => "Set thickness",
            Self::SetBendRadius(_) => "Set inside radius",
            Self::SetMode(_) => "Set operation",
        }
    }
}
