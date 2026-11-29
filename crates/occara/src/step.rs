//! Reading STEP files into solids, and writing named products as STEP.

use crate::ffi;
use crate::shape::Shape;
use std::pin::Pin;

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

/// Rows of a 3x4 rigid placement, its last column the translation.
pub type Location = [[f64; 4]; 3];

pub const IDENTITY: Location = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// A named product of a STEP file: the part of one shape, or an assembly of placed products.
#[derive(Debug, Clone)]
pub struct Product {
    pub name: String,
    pub content: Content,
}

#[derive(Debug, Clone)]
pub enum Content {
    Part(Shape),
    Assembly(Vec<(Location, Product)>),
}

impl Product {
    /// The parts inside this product, each with the location placing it in this product.
    #[must_use]
    pub fn parts(&self) -> Vec<(Location, &str, &Shape)> {
        match &self.content {
            Content::Part(shape) => vec![(IDENTITY, self.name.as_str(), shape)],
            Content::Assembly(components) => components
                .iter()
                .flat_map(|(location, product)| {
                    product
                        .parts()
                        .into_iter()
                        .map(|(inner, name, shape)| (compose(location, &inner), name, shape))
                })
                .collect(),
        }
    }
}

/// The placement `inner` followed by `outer`.
fn compose(outer: &Location, inner: &Location) -> Location {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            let rotated: f64 = (0..3).map(|k| outer[row][k] * inner[k][column]).sum();
            if column == 3 {
                rotated + outer[row][3]
            } else {
                rotated
            }
        })
    })
}

/// Error returned when products cannot be written as STEP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("The model could not be written as a STEP file.")]
pub struct StepWriteError;

/// The STEP file of `product`, each product named and each assembly placing its products.
///
/// # Errors
/// Returns [`StepWriteError`] when a location is not rigid or OCCT cannot write the products.
pub fn write(product: &Product) -> Result<Vec<u8>, StepWriteError> {
    let mut writer = ffi::StepWriter_new();
    add(writer.pin_mut(), product)?;
    let bytes = ffi::StepWriter_write(&writer);
    if bytes.is_empty() {
        Err(StepWriteError)
    } else {
        Ok(bytes)
    }
}

/// `text` with each character outside ASCII as an ISO 10303-21 `\X2\` or `\X4\` directive.
fn part21(text: &str) -> String {
    text.chars()
        .map(|c| match u32::from(c) {
            0..=0x7F => c.to_string(),
            code @ ..=0xFFFF => format!("\\X2\\{code:04X}\\X0\\"),
            code => format!("\\X4\\{code:08X}\\X0\\"),
        })
        .collect()
}

fn add(mut writer: Pin<&mut ffi::StepWriter>, product: &Product) -> Result<usize, StepWriteError> {
    match &product.content {
        Content::Part(shape) => Ok(ffi::StepWriter_part(
            writer,
            &part21(&product.name),
            &shape.0,
        )),
        Content::Assembly(components) => {
            let assembly = ffi::StepWriter_assembly(writer.as_mut(), &part21(&product.name));
            for (location, placed) in components {
                let placed = add(writer.as_mut(), placed)?;
                if !ffi::StepWriter_place(
                    writer.as_mut(),
                    assembly,
                    placed,
                    location.as_flattened(),
                ) {
                    return Err(StepWriteError);
                }
            }
            Ok(assembly)
        }
    }
}
