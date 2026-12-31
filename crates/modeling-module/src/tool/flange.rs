//! The inputs of the Flange dialog: how a new one starts from the part and what it takes from its first edge.

use super::contour_flange::Sheet;
use super::inputs::words;
use super::kind::{FirstPick, Kind, NewStep, Only, Takes};
use super::sizes::Rounding;
use crate::built_model::BuiltModel;
use crate::operation::flange::Flange;
use crate::operation::flange::FlangePosition;
use crate::operation::flange::Relief;
use crate::topo::name::TopoRef;
use std::borrow::Cow;

/// Starts a new flange with the bends of the `last` sheet, as a part is mostly bent with one tool.
pub const fn start(flange: &mut Flange, last: Option<Sheet>) {
    if let Some(last) = last {
        flange.bend_radius = last.bend_radius;
    }
}

/// The thickness of the sheet at the first edge of `flange` where `model` has one.
#[must_use]
pub fn sheet_thickness(flange: &Flange, model: &BuiltModel) -> Option<f64> {
    let mut edges = flange.edges.iter();
    edges.find_map(|edge| model.sheet_thickness(edge))
}

/// Fits a new flange to the `thickness` of the sheet at its first edge.
pub fn size_to_sheet(flange: &mut Flange, thickness: f64, last: Option<Sheet>, rounding: Rounding) {
    flange.length = rounding.nice(thickness * 10.0);
    flange.bend_radius = last.map_or(thickness, |last| last.bend_radius);
    flange.relief_width = thickness;
    flange.relief_depth = thickness;
    flange.gap = rounding.nice(thickness / 4.0);
}

/// A switch of a Flange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlangeSwitch {
    /// Where the wall stands at its edge.
    Position(FlangePosition),
    /// The cut beside the bend.
    Relief(Relief),
}

impl Kind for Flange {
    type Input = Only;
    type Switch = FlangeSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<Only> {
        vec![Only]
    }

    fn missing(&self, _end_face_pending: bool) -> Option<Only> {
        self.edges.is_empty().then_some(Only)
    }

    fn hint(&self, Only: Only) -> Cow<'static, str> {
        words::inputs_flange_edges().into()
    }

    fn takes(Only: Only) -> Takes {
        Takes::Edges
    }

    fn clear(&mut self, Only: Only) {
        self.edges.clear();
    }

    fn switch(&mut self, switch: FlangeSwitch) {
        match switch {
            FlangeSwitch::Position(position) => self.position = position,
            FlangeSwitch::Relief(relief) => self.relief = relief,
        }
    }

    fn held(&self, Only: Only) -> &[TopoRef] {
        &self.edges
    }

    fn take(&mut self, Only: Only, refs: Vec<TopoRef>) {
        self.edges = refs;
    }

    fn start(&mut self, from: &NewStep) {
        start(self, from.sheet);
    }

    fn size_to_first_pick(&mut self, pick: &FirstPick) {
        if let Some(thickness) = sheet_thickness(self, pick.shown) {
            size_to_sheet(self, thickness, pick.sheet, pick.rounding);
        }
    }
}
