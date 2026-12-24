//! An export as bytes, for another instance of this same build to run: the web's export worker.
//!
//! A request holds the parts as JSON naming each solid by its index among the children of one
//! kernel compound, whose bytes follow.

use super::{Choices, ExportError, Progress};
use occara::shape::{Compound, Shape};
use occara::step::{Content, Location, Material, Product};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Request {
    choices: Choices,
    /// What the names of the files in a zip end in.
    stamp: Option<String>,
    /// Whether each part gets a file of its own in a zip, else there is one part.
    each: bool,
    parts: Vec<Named>,
}

#[derive(Serialize, Deserialize)]
struct Named {
    name: String,
    content: Held,
}

#[derive(Serialize, Deserialize)]
enum Held {
    Solid(usize, Option<Look>),
    Bodies(Option<Location>, Vec<Named>),
    Assembly(Vec<(Location, Named)>),
}

#[derive(Serialize, Deserialize)]
struct Look {
    name: String,
    color: [f64; 3],
}

/// `parts` in the files `choices` name, as [`serve`] of this build takes it: a zip of a file for
/// `each`, their names ending in `stamp`, else the file of the only one.
///
/// # Errors
/// Returns [`ExportError`] when the kernel can't write the solids.
///
/// # Panics
/// Never, since names, indices and numbers all have a JSON form.
pub fn request(
    parts: &[Product],
    each: bool,
    stamp: Option<&str>,
    choices: Choices,
) -> Result<Vec<u8>, ExportError> {
    let mut solids = Vec::new();
    let parts = parts.iter().map(|p| named(p, &mut solids)).collect();
    let json = serde_json::to_vec(&Request {
        choices,
        stamp: stamp.map(str::to_owned),
        each,
        parts,
    })
    .expect("names, indices and numbers serialize to JSON");
    let mut all = Compound::builder();
    for solid in &solids {
        all.add(solid);
    }
    let solids = all.build().write_binary_untriangulated()?;
    let mut bytes = Vec::with_capacity(8 + json.len() + solids.len());
    bytes.extend_from_slice(&(json.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&json);
    bytes.extend_from_slice(&solids);
    Ok(bytes)
}

fn named(product: &Product, solids: &mut Vec<Shape>) -> Named {
    let content = match &product.content {
        Content::Part(solid, material) => {
            solids.push(solid.clone());
            let look = material.as_ref().map(|material| Look {
                name: material.name.clone(),
                color: material.color,
            });
            Held::Solid(solids.len() - 1, look)
        }
        Content::Bodies { placed, bodies } => Held::Bodies(
            *placed,
            bodies.iter().map(|body| named(body, solids)).collect(),
        ),
        Content::Assembly(placed) => Held::Assembly(
            placed
                .iter()
                .map(|(location, product)| (*location, named(product, solids)))
                .collect(),
        ),
    };
    Named {
        name: product.name.clone(),
        content,
    }
}

/// The file or zip the export of `request` makes.
///
/// # Errors
/// Returns [`ExportError`] when [`self::request`] of this build did not write `request` or a part
/// can't be written in its format.
pub fn serve(request: &[u8]) -> Result<Vec<u8>, ExportError> {
    let foreign = || ExportError::Remote("The export was handed over damaged.".into());
    let (length, rest) = request.split_first_chunk::<8>().ok_or_else(foreign)?;
    let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| foreign())?;
    let (json, solids) = rest.split_at_checked(length).ok_or_else(foreign)?;
    let request: Request = serde_json::from_slice(json).map_err(|_| foreign())?;
    let solids = Shape::read_binary(solids)?.children();
    let mut parts = request
        .parts
        .into_iter()
        .map(|part| product(part, &solids))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(foreign)?;
    let (choices, progress) = (request.choices, Progress::default());
    if request.each {
        return super::files::archive(parts, request.stamp.as_deref(), choices, &progress);
    }
    super::bytes(&parts.pop().ok_or_else(foreign)?, choices, &progress)
}

fn product(part: Named, solids: &[Shape]) -> Option<Product> {
    let content = match part.content {
        Held::Solid(index, look) => {
            let material = look.map(|Look { name, color }| Material { name, color });
            Content::Part(solids.get(index)?.clone(), material)
        }
        Held::Bodies(placed, bodies) => Content::Bodies {
            placed,
            bodies: bodies
                .into_iter()
                .map(|body| product(body, solids))
                .collect::<Option<_>>()?,
        },
        Held::Assembly(placed) => Content::Assembly(
            placed
                .into_iter()
                .map(|(location, part)| Some((location, product(part, solids)?)))
                .collect::<Option<_>>()?,
        ),
    };
    Some(Product {
        name: part.name,
        content,
    })
}
