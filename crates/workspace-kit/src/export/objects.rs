//! The objects of a 3MF file, each of which a slicer moves on its own.

use super::{ExportError, Progress};
use model_io::mesh_export::{Object, Refinement, Triangles};
use model_io::together::{bounds, overlapping};
use occara::step::{compose, Content, Location, Product};

/// Most bodies an object is named after before the rest is counted.
const NAMED_BODIES: usize = 3;

/// The objects of `product`, one per body. Only the bodies of one part whose boxes overlap, like
/// the leaves of a hinge around its pin, are one object together.
pub(super) fn of(
    product: &Product,
    refinement: Refinement,
    progress: &Progress,
) -> Result<Vec<Object>, ExportError> {
    let mut objects = Vec::new();
    add(product, None, refinement, progress, &mut objects)?;
    Ok(objects)
}

/// Adds the objects of `product`, which lies at `at` in an assembly.
fn add(
    product: &Product,
    at: Option<&Location>,
    refinement: Refinement,
    progress: &Progress,
    objects: &mut Vec<Object>,
) -> Result<(), ExportError> {
    let within = |inner: &Location| at.map_or(*inner, |outer| compose(outer, inner));
    match &product.content {
        Content::Part(shape) => {
            progress.go_on()?;
            let mut mesh = Triangles::of(shape, refinement)?;
            if let Some(at) = at {
                mesh = mesh.placed(at);
            }
            progress.made_one();
            objects.push(Object {
                name: product.name.clone(),
                bodies: vec![(product.name.clone(), mesh)],
            });
        }
        Content::Bodies { placed, bodies } => {
            let mut alone = Vec::new();
            for body in bodies {
                add(body, None, refinement, progress, &mut alone)?;
            }
            let boxes: Vec<_> = alone
                .iter()
                .map(|object| {
                    let meshes = object.bodies.iter();
                    let corners = meshes.flat_map(|(_, mesh)| &mesh.vertices);
                    bounds(corners.map(|corner| corner.map(f64::from)))
                })
                .collect();
            let place = placed.as_ref().map(within).or_else(|| at.copied());
            let mut alone: Vec<_> = alone.into_iter().map(Some).collect();
            for group in overlapping(&boxes) {
                let whole = group.len() == alone.len();
                let mut bodies: Vec<_> = group
                    .into_iter()
                    .filter_map(|body| alone[body].take())
                    .flat_map(|object| object.bodies)
                    .collect();
                let names: Vec<_> = bodies.iter().map(|(name, _)| name.as_str()).collect();
                let name = match place {
                    _ if whole => product.name.clone(),
                    None => named_after(&names),
                    Some(_) => format!("{}, {}", product.name, named_after(&names)),
                };
                if let Some(place) = &place {
                    for (_, mesh) in &mut bodies {
                        *mesh = std::mem::take(mesh).placed(place);
                    }
                }
                objects.push(Object { name, bodies });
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
