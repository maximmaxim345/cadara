//! The same face or edge in two models of the same steps, one with the part's own values and one
//! with those a placement in an assembly gives it (`docs/specs/comments.md` section 4.2).

use super::{apart, closest, moved, on_it, Compared, Order, PartPins, PinState};
use super::{NOISE, ON_FACE};
use crate::{Pin, Target};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData, Step};
use modeling_module::topo::name::{Fingerprint, GeometryKey, NameTag, TopoName};
use modeling_module::topo::registry::LiveSubshape;
use occara::shape::Shape;
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

/// Why a face or edge of one model has no counterpart in the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoCounterpart {
    /// The other model lacks it.
    Missing,
    /// The other model has some like it and nothing says which one it is.
    Unclear,
}

/// The numbers holes of one model have in the other, by their step and number.
type Renumbered = HashMap<(Uuid, u32), u32>;

impl<'a> PartPins<'a> {
    /// `pin` of a face or edge of `other`, a model of the same steps with other values, on the
    /// same one of this model.
    ///
    /// # Errors
    /// Returns an error when this model lacks it or has several it could be.
    pub fn pin_from(&self, other: &PartPins<'_>, pin: &Pin) -> Result<Pin, NoCounterpart> {
        let Target::Item { at, .. } = &pin.on else {
            return Ok(pin.clone());
        };
        let seat = other.seat(&pin.on).filter(|seat| seat.sure);
        let seat = seat.ok_or(NoCounterpart::Unclear)?;
        let on = self.counterpart(other, seat.shape, &seat.fingerprint, at)?;
        let at = carried(&seat.fingerprint, *at, on);
        self.pin(pin.data, &on.shape, at)
            .ok_or(NoCounterpart::Missing)
    }

    /// The state of `pin` of the part, whose model with its own values is `own`, where this model
    /// has it. It is not shown where this one lacks its face or edge or may have it twice.
    #[must_use]
    pub fn state_from(&self, own: &PartPins<'_>, pin: &Pin) -> PinState {
        let state = own.state(pin);
        let (PinState::Found { at } | PinState::Unsure { at }) = state else {
            return state;
        };
        let found = own.seat(&pin.on).and_then(|seat| {
            let on = self
                .counterpart(own, seat.shape, &seat.fingerprint, &at)
                .ok()?;
            Some(carried(&seat.fingerprint, at, on))
        });
        match (found, state) {
            (Some(at), PinState::Unsure { .. }) => PinState::Unsure { at },
            (Some(at), _) => PinState::Found { at },
            (None, _) => PinState::NotShown,
        }
    }

    /// What this model has for the face or edge `shape` of `other`, which measures `was` and holds
    /// the point `at`.
    fn counterpart(
        &self,
        other: &PartPins<'_>,
        shape: &Shape,
        was: &Fingerprint,
        at: &[f64; 3],
    ) -> Result<&'a LiveSubshape, NoCounterpart> {
        // Faces an edit merged hold several names, which this model can have on several faces.
        let mut found: Vec<&'a LiveSubshape> = Vec::new();
        let mut failed = None;
        for name in other.names_on(shape) {
            match self.named_like(other, name, shape, was, at) {
                Ok(live) if found.iter().all(|f| !f.shape.is_same(&live.shape)) => found.push(live),
                Err(why) if failed != Some(NoCounterpart::Unclear) => failed = Some(why),
                Ok(_) | Err(_) => {}
            }
        }
        match found.as_slice() {
            [] => Err(failed.unwrap_or(NoCounterpart::Missing)),
            [only] if failed.is_none() => Ok(only),
            _ => only(found.iter().copied().filter(|live| covers(live, at)))
                .ok_or(NoCounterpart::Unclear),
        }
    }

    fn names_on(&self, shape: &Shape) -> impl Iterator<Item = &'a TopoName> + use<'a, '_> {
        let shape = shape.clone();
        self.built.names.named().filter_map(move |(name, live)| {
            live.iter().any(|l| l.shape.is_same(&shape)).then_some(name)
        })
    }

    /// What this model has under the `name` of the face or edge `shape` in `other`.
    ///
    /// Other values keep every name, but the numbers in one can go to another face: those of holes
    /// when a sketch point is gone, those of an order with the order.
    fn named_like(
        &self,
        other: &PartPins<'_>,
        name: &TopoName,
        shape: &Shape,
        was: &Fingerprint,
        at: &[f64; 3],
    ) -> Result<&'a LiveSubshape, NoCounterpart> {
        let numbers = self.numbers_from(other, name)?;
        let renamed = renumbered(name, &numbers);
        let there = other.with_holes_of(name, name, &numbers);
        let here = self.with_holes_of(name, &renamed, &Renumbered::new());
        let all = each_once(&here, |_| true);
        if all.is_empty() {
            return Err(NoCounterpart::Missing);
        }
        let names = |named: &[(TopoName, &LiveSubshape)]| -> BTreeSet<TopoName> {
            named.iter().map(|(name, _)| name.clone()).collect()
        };
        let (before, now) = (names(&there), names(&here));
        let own = each_once(&here, |n| *n == renamed);
        let same_names = before == now;
        let in_order = before
            .union(&now)
            .any(|n| *n != renamed && n.alike_but_order(&renamed));
        if !in_order {
            // Only cuts tell them apart, and nothing was cut another way when the names are equal.
            return match own.as_slice() {
                [only] if same_names => Ok(*only),
                [] => self.piece_from(other, &all, shape, at),
                _ if same_names => self.piece_from(other, &own, shape, at),
                _ => self.piece_from(other, &all, shape, at),
            };
        }
        if !same_names {
            return Err(NoCounterpart::Unclear);
        }
        let then = each_once(&there, |_| true);
        let then: Vec<_> = then.iter().map(|live| live.fingerprint.centroid).collect();
        match own.as_slice() {
            [only] if Compared::new(&then, &all).order == Order::Kept => return Ok(*only),
            _ => {}
        }
        // The order may have changed, so the place has to name the same one.
        let every = || all.iter().copied();
        only(every().filter(|live| live.fingerprint.matches(was)))
            .or_else(|| only(every().filter(|live| on_it(&live.shape, at))))
            .filter(|live| own.iter().any(|own| own.shape.is_same(&live.shape)))
            .ok_or(NoCounterpart::Unclear)
    }

    /// The numbers that the holes `name` counts in `other` have in this model.
    ///
    /// One at a sketch point is the hole at the same point, whose number changes when other values
    /// take a point before it away. One placed by a click keeps its number.
    fn numbers_from(
        &self,
        other: &PartPins<'_>,
        name: &TopoName,
    ) -> Result<Renumbered, NoCounterpart> {
        let number = |(step, center): (Uuid, u32)| {
            let number = match (other.drilled.get(&step), self.drilled.get(&step)) {
                (None, None) => center,
                (Some(there), Some(here)) => {
                    let point = there.get(usize::try_from(center).ok()?)?;
                    u32::try_from(here.iter().position(|id| id == point)?).ok()?
                }
                _ => return None,
            };
            Some(((step, center), number))
        };
        let numbers = centers(name).into_iter().map(number);
        numbers.collect::<Option<_>>().ok_or(NoCounterpart::Missing)
    }

    /// Whether the holes of `step` have the same numbers in this model and in `other`.
    fn numbers_holes_like(&self, other: &PartPins<'_>, step: Uuid) -> bool {
        self.drilled.get(&step) == other.drilled.get(&step)
    }

    /// The faces or edges named like `name` but for its numbers that count the same holes as
    /// `holes` does, under their names with the holes `numbers` gives.
    fn with_holes_of(
        &self,
        name: &TopoName,
        holes: &TopoName,
        numbers: &Renumbered,
    ) -> Vec<(TopoName, &'a LiveSubshape)> {
        let counted = centers(holes);
        let family = self.alike(name).into_iter();
        let mut named: Vec<_> = family
            .flat_map(|family| {
                let named = family.names.iter().filter(|(n, _)| centers(n) == counted);
                named.map(|(n, place)| (renumbered(n, numbers), family.live[*place]))
            })
            .collect();
        named.sort_by(|(a, _), (b, _)| a.cmp(b));
        named
    }

    /// Which of `pieces` of a cut face the piece `shape` of it in `other` is: the one over or under
    /// the point `at`, or the only one touching all it touches there when no piece is.
    fn piece_from(
        &self,
        other: &PartPins<'_>,
        pieces: &[&'a LiveSubshape],
        shape: &Shape,
        at: &[f64; 3],
    ) -> Result<&'a LiveSubshape, NoCounterpart> {
        let on = (other.built.names)
            .reference(shape, &other.built.shape)
            .ok_or(NoCounterpart::Unclear)?;
        let count = on.adjacency.len();
        let mut around = on.adjacency;
        around.retain(|name| {
            let holes = centers(name);
            holes
                .iter()
                .all(|(step, _)| self.numbers_holes_like(other, *step))
        });
        let touching = self.built.names.touched(pieces, &around);
        let most = touching.iter().copied().max().unwrap_or(0);
        let best = |live: &LiveSubshape| {
            let scored = pieces.iter().zip(&touching);
            let mut best = scored.filter(|(_, touches)| **touches == most);
            best.any(|(piece, _)| piece.shape.is_same(&live.shape))
        };
        let mut covering = pieces.iter().copied().filter(|live| covers(live, at));
        let found = match (covering.next(), covering.next()) {
            (Some(piece), None) if best(piece) => Some(piece),
            (None, _) if most > 0 && most == count => {
                only(pieces.iter().copied().filter(|piece| best(piece)))
            }
            _ => None,
        };
        found.ok_or(NoCounterpart::Unclear)
    }
}

/// The points the Hole steps of `part` on a sketch drill at in `built`, by the number of the hole.
pub(super) fn drilled(part: &PersistentData, built: &BuiltModel) -> HashMap<Uuid, Vec<Uuid>> {
    let of = |step: &Step| {
        let ModelingOperation::Hole(hole) = &step.operation else {
            return None;
        };
        let points = hole.points.as_ref().filter(|_| hole.drill.is_some())?;
        let mut sketches = built.sketches.iter();
        let (_, sketch) = sketches.find(|(id, _)| *id == points.sketch)?;
        let left = points.left_in(sketch).map(|(id, _)| id);
        Some((step.id, left.collect()))
    };
    part.steps().iter().filter_map(of).collect()
}

/// The item of `items` when there is exactly one.
fn only<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

/// What the names passing `keep` name, each once.
fn each_once<'a>(
    named: &[(TopoName, &'a LiveSubshape)],
    keep: impl Fn(&TopoName) -> bool,
) -> Vec<&'a LiveSubshape> {
    let mut once: Vec<&'a LiveSubshape> = Vec::new();
    for (_, live) in named.iter().filter(|(name, _)| keep(name)) {
        if once.iter().all(|other| !other.shape.is_same(&live.shape)) {
            once.push(live);
        }
    }
    once
}

/// The holes `name` counts, each by its step and its number among the centers.
fn centers(name: &TopoName) -> BTreeSet<(Uuid, u32)> {
    let mut found: BTreeSet<_> = name.parents.iter().flat_map(centers).collect();
    if let NameTag::HoleWall { center, .. } | NameTag::HoleFloor { center, .. } = name.tag {
        found.insert((name.step, center));
    }
    found
}

/// `name` with the holes in it numbered as `numbers` says and all parents sorted.
fn renumbered(name: &TopoName, numbers: &Renumbered) -> TopoName {
    let number = |center: u32| {
        let new = numbers.get(&(name.step, center)).copied();
        new.unwrap_or(center)
    };
    let tag = match name.tag {
        NameTag::HoleWall { center, section } => NameTag::HoleWall {
            center: number(center),
            section,
        },
        NameTag::HoleFloor { center, section } => NameTag::HoleFloor {
            center: number(center),
            section,
        },
        _ => name.tag.clone(),
    };
    let mut parents: Vec<_> = (name.parents.iter())
        .map(|parent| renumbered(parent, numbers))
        .collect();
    parents.sort_unstable();
    TopoName {
        step: name.step,
        kind: name.kind,
        tag,
        parents,
    }
}

/// Where `at`, on what measured `then` in one model, lies on its counterpart `live` in the other. A
/// resized one takes the point over or under it, else it moves like [`moved`].
fn carried(then: &Fingerprint, at: [f64; 3], live: &LiveSubshape) -> [f64; 3] {
    let resized = (live.fingerprint.size - then.size).abs() > NOISE * then.size.max(1.0);
    let foot = resized.then(|| foot(live, &at)).flatten();
    foot.unwrap_or_else(|| moved(then, at, &live.shape, &live.fingerprint))
}

fn covers(live: &LiveSubshape, at: &[f64; 3]) -> bool {
    foot(live, at).is_some()
}

/// The point of `live` at `at`, or straight over or under it when `live` is flat, or square to it
/// when it is a line.
fn foot(live: &LiveSubshape, at: &[f64; 3]) -> Option<[f64; 3]> {
    let (away, on) = closest(&live.shape, *at)?;
    let covered = away <= ON_FACE
        || match &live.fingerprint.geometry {
            GeometryKey::Plane { normal } => beside(at, &on, normal) <= ON_FACE,
            GeometryKey::Line { direction } => along(at, &on, direction).abs() <= ON_FACE,
            _ => false,
        };
    covered.then_some(on)
}

/// How far `b` is from `a` along `direction`.
fn along(a: &[f64; 3], b: &[f64; 3], direction: &[f64; 3]) -> f64 {
    (0..3).map(|i| (b[i] - a[i]) * direction[i]).sum()
}

/// How far `b` is from the line through `a` along `direction`.
fn beside(a: &[f64; 3], b: &[f64; 3], direction: &[f64; 3]) -> f64 {
    let along = along(a, b, direction);
    let foot = std::array::from_fn(|i| along.mul_add(direction[i], a[i]));
    apart(&foot, b)
}
