//! Picked edges with the numbers that keep the names of what is built at them apart, as the pieces of a split
//! edge share a name.

use crate::topo::name::TopoRef;

/// Every edge that ever got a number with it, the picked `edges` too. A picked one that isn't in `twins` has number 0.
pub(super) fn given(edges: &[TopoRef], twins: &[(TopoRef, u32)]) -> Vec<(TopoRef, u32)> {
    let mut given = twins.to_vec();
    number(&mut given, edges);
    given
}

/// The number of each of `edges` among those of its name.
pub(super) fn numbers(edges: &[TopoRef], twins: &[(TopoRef, u32)]) -> Vec<u32> {
    let given = given(edges, twins);
    let number = |edge| given.iter().find(|(other, _)| other == edge);
    let numbers = edges.iter().filter_map(number);
    numbers.map(|(_, number)| *number).collect()
}

/// The numbers to store with `edges` picked anew, those of `given` and new ones where an edge has none.
pub(super) fn twins(edges: &[TopoRef], mut given: Vec<(TopoRef, u32)>) -> Vec<(TopoRef, u32)> {
    number(&mut given, edges);
    given.retain(|(edge, number)| *number > 0 || !edges.contains(edge));
    given
}

/// Puts `to` in place of the picked edge `from`, returning the numbers to store. The same edge found again
/// keeps its number, one of another name or that has a number already counts as another pick.
pub(super) fn replace(
    edges: &mut [TopoRef],
    stored: &[(TopoRef, u32)],
    from: &TopoRef,
    to: &TopoRef,
) -> Vec<(TopoRef, u32)> {
    let mut given = given(edges, stored);
    if from.name == to.name && given.iter().all(|(edge, _)| edge != to) {
        for (edge, _) in given.iter_mut().filter(|(edge, _)| edge == from) {
            edge.clone_from(to);
        }
    }
    for edge in edges.iter_mut().filter(|edge| *edge == from) {
        edge.clone_from(to);
    }
    twins(edges, given)
}

/// Gives each of `edges` that has no number in `given` the lowest one no edge of its name was given.
fn number(given: &mut Vec<(TopoRef, u32)>, edges: &[TopoRef]) {
    for edge in edges {
        if given.iter().any(|(other, _)| other == edge) {
            continue;
        }
        let of_name = given.iter().filter(|(other, _)| other.name == edge.name);
        let taken: Vec<u32> = of_name.map(|(_, number)| *number).collect();
        let free = (0..=u32::MAX).find(|number| !taken.contains(number));
        given.push((edge.clone(), free.unwrap_or(u32::MAX)));
    }
}
