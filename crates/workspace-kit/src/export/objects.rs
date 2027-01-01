//! The objects of a 3MF file, each of which a slicer moves on its own.

use super::{charge_name, ExportError, Progress};
use model_io::mesh_export::{Base, Body, Object, Refinement, Triangles};
use model_io::together::{bounds, overlapping, Bounds};
use occara::step::{compose, Content, Location, Product};

/// Most bodies an object is named after before the rest is counted.
const NAMED_BODIES: usize = 3;

// Grouping can reorder bodies. Keep the original volume of each mesh with it until
// the last placement, when the check can see the exact file coordinates.
struct Pending {
    name: String,
    bodies: Vec<(f64, Body)>,
    /// A body in its part's frame, before rounding to the file's coordinates.
    local_bounds: Option<Bounds>,
}

impl Pending {
    fn bounds(&self) -> Option<Bounds> {
        self.local_bounds.or_else(|| {
            // A nested product may already have placed its bodies.
            let corners = self
                .bodies
                .iter()
                .flat_map(|(_, body)| &body.triangles.vertices);
            bounds(corners.map(|corner| corner.map(f64::from)))
        })
    }
}

/// The objects of `product`, one per body. Only the bodies of one part whose boxes overlap, like
/// the leaves of a hinge around its pin, are one object together.
pub(super) fn of(
    product: &Product,
    refinement: Refinement,
    progress: &Progress,
    mut extra_name_bytes: usize,
    mut check: impl FnMut(&str, f64, &Triangles) -> Result<(), ExportError>,
) -> Result<Vec<Object>, ExportError> {
    let mut objects = Vec::new();
    add(
        product,
        None,
        refinement,
        progress,
        &mut objects,
        &mut extra_name_bytes,
    )?;
    objects
        .into_iter()
        .map(|object| {
            let mut bodies = Vec::with_capacity(object.bodies.len());
            for (volume, body) in object.bodies {
                check(&body.name, volume, &body.triangles)?;
                bodies.push(body);
            }
            Ok(Object {
                name: object.name,
                bodies,
            })
        })
        .collect()
}

/// Adds the objects of `product`, which lies at `at` in an assembly.
fn add(
    product: &Product,
    at: Option<&Location>,
    refinement: Refinement,
    progress: &Progress,
    objects: &mut Vec<Pending>,
    extra_name_bytes: &mut usize,
) -> Result<(), ExportError> {
    let within = |inner: &Location| at.map_or(*inner, |outer| compose(outer, inner));
    match &product.content {
        Content::Part(shape, material) => {
            progress.go_on()?;
            let (mesh, volume, local_bounds) = match at {
                Some(at) => {
                    let (mesh, volume) = Triangles::of_with_volume(shape, refinement)?;
                    (mesh.placed(at), volume, None)
                }
                None => Triangles::of_with_bounds(shape, refinement)?,
            };
            progress.made_one();
            let body = Body {
                name: product.name.clone(),
                base: material.as_ref().map(|material| Base {
                    name: material.name.clone(),
                    color: materials::srgb8(material.color),
                }),
                triangles: mesh,
            };
            objects.push(Pending {
                name: body.name.clone(),
                bodies: vec![(volume, body)],
                local_bounds,
            });
        }
        Content::Bodies { placed, bodies } => {
            let mut alone = Vec::new();
            for body in bodies {
                add(
                    body,
                    None,
                    refinement,
                    progress,
                    &mut alone,
                    extra_name_bytes,
                )?;
            }
            let boxes: Vec<_> = alone.iter().map(Pending::bounds).collect();
            let place = placed.as_ref().map(within).or_else(|| at.copied());
            let mut alone: Vec<_> = alone.into_iter().map(Some).collect();
            for (index, group) in overlapping(&boxes).into_iter().enumerate() {
                let whole = group.len() == alone.len();
                let mut bodies: Vec<_> = group
                    .into_iter()
                    .filter_map(|body| alone[body].take())
                    .flat_map(|object| object.bodies)
                    .collect();
                let names: Vec<_> = bodies.iter().map(|(_, body)| body.name.as_str()).collect();
                let name = if whole {
                    product.name.clone()
                } else {
                    // The product already paid for each body name and one
                    // placement name. A group of several keeps its body
                    // names as well as a new label. Each further group
                    // repeats the placement name, possibly thousands of bytes.
                    let label = named_after(&names);
                    if names.len() > 1 {
                        charge_name(extra_name_bytes, label.len())?;
                    }
                    if place.is_some() {
                        if index != 0 {
                            charge_name(extra_name_bytes, product.name.len())?;
                        }
                        charge_name(extra_name_bytes, ", ".len())?;
                        format!("{}, {label}", product.name)
                    } else {
                        label
                    }
                };
                if let Some(place) = &place {
                    for (_, body) in &mut bodies {
                        body.triangles = std::mem::take(&mut body.triangles).placed(place);
                    }
                }
                objects.push(Pending {
                    name,
                    bodies,
                    local_bounds: None,
                });
            }
        }
        Content::Assembly(components) => {
            for (inner, component) in components {
                add(
                    component,
                    Some(&within(inner)),
                    refinement,
                    progress,
                    objects,
                    extra_name_bytes,
                )?;
            }
        }
    }
    Ok(())
}

/// What an object of some `bodies` of a part is called.
pub(super) fn named_after(bodies: &[&str]) -> String {
    let more = bodies.len().saturating_sub(NAMED_BODIES);
    if more > 1 {
        let shown = bodies[..NAMED_BODIES].join(", ");
        format!("{shown} and {more} more")
    } else {
        bodies.join(", ")
    }
}
