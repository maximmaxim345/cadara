//! The kernel's own hidden line routine, only here for the tests of `view-lines` to compare with.
//! It can't be stopped, takes long on coils and draws wrong lines where parts touch.

use crate::error::KernelError;
use crate::ffi;
use crate::shape::Shape;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelLineKind {
    Sharp,
    /// Between faces the kernel holds tangent.
    Smooth,
    /// A seam or an edge between faces that also share their curvature.
    Sewn,
    Outline,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KernelLine {
    pub kind: KernelLineKind,
    pub hidden: bool,
    pub points: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The kernel can't work out the hidden lines: {0}")]
pub struct HiddenLinesError(#[from] KernelError);

/// The lines of `shape` seen with the unit vectors `right` and `up` on the sheet, as points no
/// farther than `deflection` from the kernel's curves. One view of a small coil takes many seconds.
///
/// # Errors
/// Returns [`HiddenLinesError`] when the kernel throws.
pub fn hidden_lines(
    shape: &Shape,
    right: [f64; 3],
    up: [f64; 3],
    deflection: f64,
) -> Result<Vec<KernelLine>, HiddenLinesError> {
    let lines =
        ffi::HiddenLines_of(&shape.0, &right, &up, deflection).map_err(KernelError::from)?;
    let points: &[[f64; 2]] = ffi::HiddenLines_points(&lines).as_slice().as_chunks().0;
    let starts = ffi::HiddenLines_starts(&lines).as_slice();
    let counts = ffi::HiddenLines_counts(&lines).as_slice();
    let kinds = ffi::HiddenLines_kinds(&lines).as_slice();
    let hidden = ffi::HiddenLines_hidden(&lines).as_slice();
    Ok((0..starts.len())
        .map(|i| KernelLine {
            kind: match kinds[i] {
                0 => KernelLineKind::Sharp,
                1 => KernelLineKind::Smooth,
                2 => KernelLineKind::Sewn,
                _ => KernelLineKind::Outline,
            },
            hidden: hidden[i] != 0,
            points: points[starts[i]..starts[i] + counts[i]].to_vec(),
        })
        .collect())
}
