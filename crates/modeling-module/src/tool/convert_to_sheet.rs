//! The inputs of the Convert to sheet dialog: how a new one starts from the part and what it takes from the
//! walls behind its face.

use super::contour_flange::Sheet;
use super::sizes::Rounding;
use crate::operation::convert_to_sheet::ConvertToSheet;

/// Starts a new conversion with the bends of the `last` sheet, as a part is mostly bent with one tool.
pub const fn start(convert: &mut ConvertToSheet, last: Option<Sheet>) {
    if let Some(last) = last {
        convert.bend_radius = last.bend_radius;
    }
}

/// Fits a new conversion to the `thickness` of its walls.
pub fn size_to_walls(
    convert: &mut ConvertToSheet,
    thickness: f64,
    last: Option<Sheet>,
    rounding: Rounding,
) {
    convert.bend_radius = last.map_or(thickness, |last| last.bend_radius);
    convert.relief = thickness;
    convert.gap = rounding.nice(thickness / 4.0);
}
