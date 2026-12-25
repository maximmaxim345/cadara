//! Reading STEP files into solids, and writing named products as STEP.

use crate::error::logged;
use crate::shape::Shape;
use crate::{ffi, KernelError};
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
    /// Linear Rec.709 color of that part as a whole, each channel 0 to 1. [`read`] leaves it out.
    pub color: Option<[f64; 3]>,
}

/// Error returned when bytes cannot be read as STEP.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The file is not a readable STEP file: {0}")]
pub struct StepReadError(#[from] KernelError);

/// Reads the solids of a STEP file and the names of their parts.
///
/// # Errors
/// Returns [`StepReadError`] when OCCT cannot read or transfer the file.
pub fn read(bytes: &[u8]) -> Result<StepModel, StepReadError> {
    solids(bytes, false)
}

/// Like [`read`], also reading the color of each solid.
///
/// # Errors
/// Returns [`StepReadError`] when OCCT cannot read or transfer the file.
pub fn read_colored(bytes: &[u8]) -> Result<StepModel, StepReadError> {
    solids(bytes, true)
}

fn solids(bytes: &[u8], colors: bool) -> Result<StepModel, StepReadError> {
    let model = ffi::StepModel_read(bytes, colors).map_err(KernelError::from)?;
    let solids = ffi::StepModel_solids(&model)
        .iter()
        .enumerate()
        .map(|(index, shape)| StepSolid {
            shape: Shape(ffi::Shape_clone(shape)),
            name: logged(ffi::StepModel_name(&model, index)).filter(|name| {
                // OCCT's writer names unnamed parts after itself.
                !name.is_empty() && !name.starts_with("Open CASCADE STEP translator")
            }),
            color: logged(ffi::StepModel_color(&model, index))
                .and_then(|color| color.as_slice().try_into().ok()),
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

/// What a part is made of.
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    /// Not written to STEP files.
    pub name: String,
    /// Linear Rec.709, each channel 0 to 1.
    pub color: [f64; 3],
}

#[derive(Debug, Clone)]
pub enum Content {
    Part(Shape, Option<Material>),
    /// The bodies of one part in the part's own frame, which `placed` puts into an assembly.
    /// `None` for a part no assembly places.
    Bodies {
        placed: Option<Location>,
        bodies: Vec<Product>,
    },
    Assembly(Vec<(Location, Product)>),
}

impl Product {
    /// The parts inside this product, each with the location placing it in this product.
    #[must_use]
    pub fn parts(&self) -> Vec<(Location, &str, &Shape, Option<&Material>)> {
        match &self.content {
            Content::Part(shape, material) => {
                vec![(IDENTITY, self.name.as_str(), shape, material.as_ref())]
            }
            Content::Bodies { placed, bodies } => {
                let placed = placed.unwrap_or(IDENTITY);
                bodies
                    .iter()
                    .flat_map(Self::parts)
                    .map(|(inner, name, shape, material)| {
                        (compose(&placed, &inner), name, shape, material)
                    })
                    .collect()
            }
            Content::Assembly(components) => components
                .iter()
                .flat_map(|(location, product)| {
                    product
                        .parts()
                        .into_iter()
                        .map(|(inner, name, shape, material)| {
                            (compose(location, &inner), name, shape, material)
                        })
                })
                .collect(),
        }
    }

    /// This product moved by `location`: an assembly with its products moved, bodies placed there,
    /// or an assembly of the same name placing the part.
    #[must_use]
    pub fn placed(self, location: &Location) -> Self {
        let name = self.name.clone();
        let components = match self.content {
            Content::Bodies { placed, bodies } => {
                let placed = placed.map_or(*location, |inner| compose(location, &inner));
                return Self {
                    name,
                    content: Content::Bodies {
                        placed: Some(placed),
                        bodies,
                    },
                };
            }
            _ if *location == IDENTITY => return self,
            Content::Part(..) => vec![(*location, self)],
            Content::Assembly(components) => components
                .into_iter()
                .map(|(inner, product)| (compose(location, &inner), product))
                .collect(),
        };
        Self {
            name,
            content: Content::Assembly(components),
        }
    }
}

/// The placement `inner` followed by `outer`.
#[must_use]
pub fn compose(outer: &Location, inner: &Location) -> Location {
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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The model could not be written as a STEP file: {0}")]
pub struct StepWriteError(#[from] KernelError);

/// The STEP file of `product`, each product named, each part in the color of its
/// material and each assembly placing its products.
///
/// # Errors
/// Returns [`StepWriteError`] when a location is not rigid, a color is out of range or OCCT
/// cannot write the products.
pub fn write(product: &Product) -> Result<Vec<u8>, StepWriteError> {
    let mut writer = ffi::StepWriter_new();
    add(writer.pin_mut(), product)?;
    Ok(ffi::StepWriter_write(&writer).map_err(KernelError::from)?)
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

fn add(writer: Pin<&mut ffi::StepWriter>, product: &Product) -> Result<usize, StepWriteError> {
    match &product.content {
        Content::Part(shape, material) => Ok(ffi::StepWriter_part(
            writer,
            &part21(&product.name),
            &shape.0,
            material
                .as_ref()
                .map_or(&[][..], |material| &material.color),
        )),
        Content::Bodies { placed, bodies } => {
            let placed = placed.unwrap_or(IDENTITY);
            let components = bodies.iter().map(|body| (&placed, body));
            assembly(writer, &product.name, components)
        }
        Content::Assembly(components) => {
            let components = components
                .iter()
                .map(|(location, placed)| (location, placed));
            assembly(writer, &product.name, components)
        }
    }
}

fn assembly<'a>(
    mut writer: Pin<&mut ffi::StepWriter>,
    name: &str,
    components: impl Iterator<Item = (&'a Location, &'a Product)>,
) -> Result<usize, StepWriteError> {
    let assembly = ffi::StepWriter_assembly(writer.as_mut(), &part21(name));
    for (location, placed) in components {
        let placed = add(writer.as_mut(), placed)?;
        ffi::StepWriter_place(writer.as_mut(), assembly, placed, location.as_flattened())
            .map_err(KernelError::from)?;
    }
    Ok(assembly)
}
