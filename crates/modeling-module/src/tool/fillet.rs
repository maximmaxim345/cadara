//! The inputs of the Fillet dialog: the edges of each of its sets, the radii that go with them,
//! and how a new Fillet starts from the part.

use super::inputs::words;
use super::kind::{FirstPick, Kind, NewStep, NoSwitch, Takes};
use super::last_sizes::StartSizes;
use super::sizes::{start_radius, Rounding};
use crate::built_model::BuiltModel;
use crate::number::Number;
use crate::operation::fillet::{ChainEnd, EndRadius, Fillet, FilletTarget, RadiusSet};
use crate::operation::ModelingOperation;
use crate::topo::name::TopoRef;
use std::borrow::Cow;
use uuid::Uuid;

/// An input of a Fillet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilletInput {
    /// The edges of the first set.
    Edges,
    /// The edges of the further set with this id.
    SetEdges(Uuid),
}

impl FilletInput {
    /// The sentence asking for this input's picks in `fillet`.
    #[must_use]
    pub fn hint(self, fillet: &Fillet) -> Cow<'static, str> {
        match place_of(fillet, self) {
            Some(place) if !fillet.more_sets.is_empty() => {
                words::inputs_fillet_set(place + 1).into()
            }
            _ => words::inputs_fillet_edges().into(),
        }
    }
}

/// The edges of every set of `fillet`, in order.
#[must_use]
pub fn inputs(fillet: &Fillet) -> Vec<FilletInput> {
    let further = fillet.more_sets.iter().map(|s| FilletInput::SetEdges(s.id));
    std::iter::once(FilletInput::Edges).chain(further).collect()
}

/// The place among the sets of `fillet` whose edges `input` holds, counting from 0.
#[must_use]
pub fn place_of(fillet: &Fillet, input: FilletInput) -> Option<usize> {
    inputs(fillet).iter().position(|held| *held == input)
}

/// The first input `fillet` still needs before Accept: the edges of the first set without any.
#[must_use]
pub fn missing(fillet: &Fillet) -> Option<FilletInput> {
    let mut inputs = inputs(fillet).into_iter().enumerate();
    let empty = |place| fillet.edges_of_set(place).is_some_and(<[_]>::is_empty);
    inputs.find_map(|(place, input)| empty(place).then_some(input))
}

/// Starts a new Fillet with the radius accepted last, else one that suits the part.
pub fn start(fillet: &mut Fillet, from: &StartSizes) {
    let radius = from.last.fillet.or_else(|| from.fraction(0.1));
    fillet.radius = radius.unwrap_or_else(|| from.rounding.radius());
}

/// The edges `input` holds, none while the first set rounds the whole body or a face.
#[must_use]
pub fn edges(fillet: &Fillet, input: FilletInput) -> &[TopoRef] {
    match (input, &fillet.target) {
        (FilletInput::Edges, FilletTarget::Edges(edges)) => edges,
        (FilletInput::Edges, _) => &[],
        (FilletInput::SetEdges(id), _) => fillet.set(id).map_or(&[], |set| &set.edges),
    }
}

/// Rounds the edges `edges` in the set of `input`, in place of those it held.
pub fn take_edges(fillet: &mut Fillet, input: FilletInput, edges: Vec<TopoRef>) {
    match input {
        FilletInput::Edges => fillet.target = FilletTarget::Edges(edges),
        FilletInput::SetEdges(id) => {
            if let Some(set) = fillet.more_sets.iter_mut().find(|s| s.id == id) {
                set.edges = edges;
            }
        }
    }
}

/// Empties `input`.
pub fn clear(fillet: &mut Fillet, input: FilletInput) {
    take_edges(fillet, input, Vec::new());
}

/// Sizes a new Fillet to its first edges in `model`: the radius accepted `last` where it fits.
pub fn size_to_edges(
    fillet: &mut Fillet,
    model: &BuiltModel,
    last: Option<f64>,
    rounding: Rounding,
) {
    if let FilletTarget::Edges(edges) = &fillet.target {
        fillet.radius = start_radius(last, edges, model.fillet_room(edges), rounding);
    }
}

/// Takes the edges `input` newly holds over `before` out of the other sets, with the edges
/// `model` rounds together with them.
pub fn take_from_others(
    fillet: &mut Fillet,
    before: &Fillet,
    input: FilletInput,
    model: Option<&BuiltModel>,
) {
    let Some(place) = place_of(fillet, input).filter(|_| !fillet.more_sets.is_empty()) else {
        return;
    };
    // A notch leaves both halves under one name. A stored pick may also have
    // an older fingerprint than a fresh click on the very same half.
    let same = |a: &TopoRef, b: &TopoRef| {
        a == b
            || a.name == b.name
                && model.is_some_and(|model| {
                    model
                        .names
                        .resolve_single(a)
                        .zip(model.names.resolve_single(b))
                        .is_some_and(|(a, b)| a.is_same(b))
                })
    };
    let held = before.edges_of_set(place).unwrap_or_default();
    let added: Vec<TopoRef> = fillet
        .edges_of_set(place)
        .unwrap_or_default()
        .iter()
        .filter(|edge| !held.iter().any(|h| same(h, edge)))
        .cloned()
        .collect();
    if added.is_empty() {
        return;
    }
    let others: Vec<TopoRef> = fillet.picks_beside(place).cloned().collect();
    let chained = model.map_or_else(Vec::new, |m| m.edges_rounded_with(&added, &others));
    let taken = |edge: &TopoRef| chained.contains(edge) || added.iter().any(|a| same(a, edge));
    if place != 0 {
        if let FilletTarget::Edges(edges) = &mut fillet.target {
            edges.retain(|e| !taken(e));
        }
    }
    for (further, set) in fillet.more_sets.iter_mut().enumerate() {
        if further + 1 != place {
            set.edges.retain(|e| !taken(e));
        }
    }
}

/// Keeps the changing radius of every set of `fillet` whose edges differ from `before` starting at an end of
/// their chain in `model`. The start stays where it is while it still is one.
pub fn follow_ends(fillet: &mut Fillet, before: &Fillet, model: &BuiltModel) {
    for place in 0..=fillet.more_sets.len() {
        let id = fillet.id_of_set(place);
        let edges = fillet.edges_of_set(place).unwrap_or_default();
        if fillet.end_of(id).is_none() || before.edges_of_set(place) == Some(edges) {
            continue;
        }
        let Ok(ends) = model.radius_ends(edges) else {
            continue;
        };
        let at = fillet
            .end_of(id)
            .and_then(|end| model.radius_end_at(edges, &end.start));
        let [first, last] = ends;
        if let Some(end) = fillet.end_mut(id).and_then(Option::as_mut) {
            end.start = if at == Some(1) { last } else { first };
        }
    }
}

/// Whether `fillet` takes another set: it rounds picked edges and no set waits for any.
#[must_use]
pub fn takes_set(fillet: &Fillet) -> bool {
    matches!(fillet.target, FilletTarget::Edges(_)) && missing(fillet).is_none()
}

/// Adds the set `id` without edges to `fillet`, with the radius the last set of `resolved` has,
/// the same fillet with the values its expressions have now.
pub fn add_set(fillet: &mut Fillet, id: Uuid, resolved: &Fillet) {
    let last = resolved.more_sets.last();
    fillet.more_sets.push(RadiusSet {
        id,
        radius: last.map_or(resolved.radius, |set| set.radius),
        edges: Vec::new(),
        end: None,
    });
}

/// Removes the set at `place`, which only one of several can be, the second set taking the place of the first.
///
/// Returns the numbers the second set brings, as the ones they become and the ones they were, whose
/// expressions move along.
pub fn remove_set(fillet: &mut Fillet, place: usize) -> Vec<(Number, Number)> {
    let further = place.saturating_sub(1);
    if further >= fillet.more_sets.len() {
        return vec![];
    }
    let gone = fillet.more_sets.remove(further);
    if place != 0 {
        return vec![];
    }
    let mut moved = vec![(Number::Radius, Number::RadiusOf(gone.id))];
    if gone.end.is_some() {
        moved.push((Number::EndRadius, Number::EndRadiusOf(gone.id)));
    }
    fillet.radius = gone.radius;
    fillet.target = FilletTarget::Edges(gone.edges);
    fillet.end = gone.end;
    moved
}

/// The radius the set at `place` of `resolved` ends with once it changes along its chain from
/// `start`, the one it has. `None` when it changes already.
#[must_use]
pub fn changing_end(resolved: &Fillet, place: usize, start: ChainEnd) -> Option<Box<EndRadius>> {
    let numbers = Number::of_set(resolved, resolved.id_of_set(place));
    let [number] = numbers.as_slice() else {
        return None;
    };
    let radius = number.get(&ModelingOperation::Fillet(resolved.clone()))?;
    Some(Box::new(EndRadius { radius, start }))
}

/// The changing radius of the set at `place` started at the other one of the `ends` its chain has in `model`.
#[must_use]
pub fn swapped_end(
    fillet: &Fillet,
    place: usize,
    [first, last]: [ChainEnd; 2],
    model: &BuiltModel,
) -> Option<Box<EndRadius>> {
    let mut end = fillet.end_of(fillet.id_of_set(place))?.clone();
    let edges = fillet.edges_of_set(place)?;
    let at_first = model.radius_end_at(edges, &end.start) == Some(0);
    end.start = if at_first { last } else { first };
    Some(Box::new(end))
}

impl Kind for Fillet {
    type Input = FilletInput;
    type Switch = NoSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<FilletInput> {
        inputs(self)
    }

    fn missing(&self, _end_face_pending: bool) -> Option<FilletInput> {
        missing(self)
    }

    fn hint(&self, input: FilletInput) -> Cow<'static, str> {
        input.hint(self)
    }

    fn takes(_input: FilletInput) -> Takes {
        Takes::Edges
    }

    fn clear(&mut self, input: FilletInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: NoSwitch) {
        match switch {}
    }

    fn held(&self, input: FilletInput) -> &[TopoRef] {
        edges(self, input)
    }

    fn take(&mut self, input: FilletInput, refs: Vec<TopoRef>) {
        take_edges(self, input, refs);
    }

    fn start(&mut self, from: &NewStep) {
        start(self, &from.sizes);
    }

    fn size_to_first_pick(&mut self, pick: &FirstPick) {
        size_to_edges(self, pick.model, pick.last.fillet, pick.rounding);
    }
}
