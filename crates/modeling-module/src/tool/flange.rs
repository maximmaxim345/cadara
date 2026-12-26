//! The inputs of the Flange dialog: how a new one starts from the part and what it takes from its first edge.

use super::contour_flange::Sheet;
use super::sizes::Rounding;
use crate::operation::flange::Flange;

/// Starts a new flange with the bends of the `last` sheet, as a part is mostly bent with one tool.
pub const fn start(flange: &mut Flange, last: Option<Sheet>) {
    if let Some(last) = last {
        flange.bend_radius = last.bend_radius;
    }
}

/// Fits a new flange to the `thickness` of the sheet at its first edge.
pub fn size_to_sheet(flange: &mut Flange, thickness: f64, last: Option<Sheet>, rounding: Rounding) {
    flange.length = rounding.nice(thickness * 10.0);
    flange.bend_radius = last.map_or(thickness, |last| last.bend_radius);
    flange.relief_width = thickness;
    flange.relief_depth = thickness;
    flange.gap = rounding.nice(thickness / 4.0);
}
