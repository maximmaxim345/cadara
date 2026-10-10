//! Reading STEP files into solids.

use crate::ffi;
use crate::shape::Shape;

/// The solids of a STEP file, flattened out of its assemblies in file order.
#[derive(Debug, Clone)]
pub struct StepModel {
    pub solids: Vec<StepSolid>,
    /// Shells and faces outside any solid, which are left out.
    pub skipped: usize,
}

/// One solid of a STEP file, placed where its assembly puts it.
#[derive(Debug, Clone)]
pub struct StepSolid {
    pub shape: Shape,
    /// Name of the part the solid belongs to, `None` for unnamed parts.
    pub name: Option<String>,
}

/// Error returned when bytes cannot be read as STEP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("The file is not a readable STEP file.")]
pub struct StepReadError;

/// Reads the solids of a STEP file and the names of their parts.
///
/// # Errors
/// Returns [`StepReadError`] when OCCT cannot read or transfer the file.
pub fn read(bytes: &[u8]) -> Result<StepModel, StepReadError> {
    let model = ffi::StepModel_read(bytes);
    if model.is_null() {
        return Err(StepReadError);
    }
    let solids = ffi::StepModel_solids(&model)
        .iter()
        .enumerate()
        .map(|(index, shape)| StepSolid {
            shape: Shape(ffi::Shape_clone(shape)),
            name: Some(ffi::StepModel_name(&model, index)).filter(|name| {
                // OCCT's writer names unnamed parts after itself.
                !name.is_empty() && !name.starts_with("Open CASCADE STEP translator")
            }),
        })
        .collect();
    Ok(StepModel {
        solids,
        skipped: ffi::StepModel_skipped(&model),
    })
}
