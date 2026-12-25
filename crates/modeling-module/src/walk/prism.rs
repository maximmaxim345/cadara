//! Solids swept straight from an outline whose sides are named.

use crate::topo::name::TopoName;
use crate::topo::registry::NameRegistry;
use occara::geom::{Point, Vector};
use occara::shape::{AddableToWire, Edge, Face, Shape, ShapeHistory, Wire};

/// The outline swept `along`, each side with the name of the face it makes, and the names of the faces at the start and end.
/// `None` when the kernel can't build it.
pub(super) fn prism(
    outline: &[(Option<TopoName>, Edge)],
    along: &Vector,
    caps: [Option<TopoName>; 2],
) -> Option<(Shape, NameRegistry)> {
    let sides: Vec<&dyn AddableToWire> = outline
        .iter()
        .map(|(_, edge)| edge as &dyn AddableToWire)
        .collect();
    let face = Face::from_wires(&Wire::new(&sides).ok()?, &[]).ok()?;
    let prism = face.extrude_op(along);
    let solid = prism.shape().ok()?;
    let mut names = NameRegistry::default();
    for edge in face.edges() {
        let Some(name) = &outline[nearest(&edge, outline)?].0 else {
            continue;
        };
        for side in prism.generated(&Shape::from_edge(&edge)) {
            if side.as_face().is_some() {
                names.insert(name.clone(), side);
            }
        }
    }
    let [start, end] = caps;
    for (name, cap) in [(start, prism.first_shape()), (end, prism.last_shape())] {
        if let (Some(name), Some(cap)) = (name, cap) {
            names.insert(name, cap);
        }
    }
    Some((solid, names))
}

/// The place in the outline of the side that lies where `edge` does, which the kernel copied into a face.
fn nearest(edge: &Edge, outline: &[(Option<TopoName>, Edge)]) -> Option<usize> {
    let middle = |edge: &Edge| edge.sample(3)?.into_iter().nth(1);
    let at = middle(edge)?;
    let apart = |p: &Point| (p.x() - at.x()).hypot(p.y() - at.y()).hypot(p.z() - at.z());
    outline
        .iter()
        .enumerate()
        .filter_map(|(i, (_, edge))| Some((i, apart(&middle(edge)?))))
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(i, _)| i)
}
