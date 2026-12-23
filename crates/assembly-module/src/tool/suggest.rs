//! `Suggest steps` of the Explode dialog: a simple guess at how an assembly comes apart, as
//! ordinary steps the user goes on from. It looks at boxes only and checks no collisions.

use super::explode::{parallel, UP};
use crate::assembly::AssemblyTransaction;
use crate::build::BuiltAssembly;
use crate::explosion::{ranks, Along, ExplodeStep};
use crate::tool::ItemTool;
use modeling_module::persistent_data::BuiltModel;
use nalgebra::{Point3, Vector3};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use uuid::Uuid;

/// Lengths in millimeters below this count as nothing.
const NOTHING: f64 = 1e-6;
/// Turns and lengths in millimeters below this tell no two places apart.
const SAME_PLACE: f64 = 1e-4;
/// The gap between parts taken apart, as a share of the assembly's size.
const GAP: f64 = 0.1;

/// A placed part as the guess sees it.
struct Part<'b> {
    id: Uuid,
    source: &'b Arc<BuiltModel>,
    /// The instance it is, or the one a pattern copies.
    of: Uuid,
    /// Whether that instance is grounded, since the build holds every copy still.
    grounded: bool,
    /// The volume of the box around the part before it is placed, the same for every copy.
    size: f64,
    /// The corners of the box around it, where it stands.
    corners: Vec<Point3<f64>>,
}

/// Copies of one part that leave the same way.
struct Group<'p, 'b> {
    parts: Vec<&'p Part<'b>>,
    /// How many joints lie between the parts and the ones that stay.
    depth: usize,
    parent: Option<Uuid>,
    along: Along,
    direction: Vector3<f64>,
}

impl Part<'_> {
    /// How far the box reaches along the unit vector `direction`.
    fn span(&self, direction: &Vector3<f64>) -> (f64, f64) {
        let along = self.corners.iter().map(|c| c.coords.dot(direction));
        along.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
            (low.min(at), high.max(at))
        })
    }

    fn middle(&self) -> Point3<f64> {
        middle(&self.corners).unwrap_or_else(Point3::origin)
    }
}

/// The corners closest to and farthest from the origin along every axis around `points`.
fn around<'p>(points: impl IntoIterator<Item = &'p Point3<f64>>) -> Option<[Point3<f64>; 2]> {
    points.into_iter().fold(None, |around, at| {
        Some(around.map_or([*at, *at], |[low, high]: [Point3<f64>; 2]| {
            [low.inf(at), high.sup(at)]
        }))
    })
}

fn middle<'p>(points: impl IntoIterator<Item = &'p Point3<f64>>) -> Option<Point3<f64>> {
    around(points).map(|[low, high]| nalgebra::center(&low, &high))
}

/// The parts of `built` that have a size.
fn parts(built: &BuiltAssembly) -> Vec<Part<'_>> {
    let occurrences = &built.model.occurrences;
    let grounded = |of: Uuid| occurrences.iter().any(|o| o.id == of && o.grounded);
    occurrences
        .iter()
        .filter_map(|occurrence| {
            let (low, high) = occurrence.source.enclosing_box()?;
            let size = (0..3).map(|i| high[i] - low[i]).product();
            let place = built.placement(occurrence.id)?;
            let corner = |n: usize| {
                let at = |i: usize| if n >> i & 1 == 0 { low[i] } else { high[i] };
                place * Point3::new(at(0), at(1), at(2))
            };
            let of = occurrence.copy.map_or(occurrence.id, |copy| copy.instance);
            Some(Part {
                id: occurrence.id,
                source: &occurrence.source,
                of,
                grounded: grounded(of),
                size,
                corners: (0..8).map(corner).collect(),
            })
        })
        .collect()
}

/// The part each part a joint placed is joined to, those that stay left out. A copy hangs on what
/// the part it copies is joined to, or on the copy of that lying to it as the two parts do.
fn parents(
    built: &BuiltAssembly,
    parts: &[Part<'_>],
    stays: &BTreeSet<Uuid>,
) -> BTreeMap<Uuid, Uuid> {
    let mut parents = BTreeMap::new();
    for ((_, moved), joint) in built.joint_moves.iter().zip(&built.applied) {
        let Some(moved) = moved.filter(|part| !stays.contains(part)) else {
            continue;
        };
        if let Some(other) = joint.parts.into_iter().find(|part| *part != moved) {
            parents.entry(moved).or_insert(other);
        }
    }
    let places = built.places();
    let lies = |part: Uuid, seen_from: Uuid| {
        let (part, from) = (places.get(&part)?, places.get(&seen_from)?);
        Some((from.inverse() * part).to_homogeneous())
    };
    let copies = parts
        .iter()
        .filter(|part| part.id != part.of && !stays.contains(&part.id));
    let hung = copies.filter_map(|copy| {
        let other = *parents.get(&copy.of)?;
        let beside = lies(other, copy.of)?;
        let copied = parts.iter().filter(|part| part.of == other).find(|part| {
            lies(part.id, copy.id).is_some_and(|at| (at - beside).amax() < SAME_PLACE)
        });
        Some((copy.id, copied.map_or(other, |part| part.id)))
    });
    let hung: Vec<(Uuid, Uuid)> = hung.collect();
    parents.extend(hung);
    parents
}

/// What hangs on what among the parts that leave.
struct Holding {
    /// The part each part a joint placed is joined to.
    parents: BTreeMap<Uuid, Uuid>,
    /// How many parts each part hangs on, one on the next.
    depths: BTreeMap<Uuid, usize>,
    /// The parts that hang on each part, however many lie between.
    hanging: BTreeMap<Uuid, Vec<Uuid>>,
}

impl Holding {
    fn of(built: &BuiltAssembly, parts: &[Part<'_>], stays: &BTreeSet<Uuid>) -> Self {
        let parents = parents(built, parts, stays);
        let mut depths = BTreeMap::new();
        let mut hanging: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
        for part in parts {
            let holders = holders(&parents, part.id);
            depths.insert(part.id, holders.len());
            for holder in holders {
                hanging.entry(holder).or_default().push(part.id);
            }
        }
        Self {
            parents,
            depths,
            hanging,
        }
    }

    /// The parts that move along with `part`.
    fn on(&self, part: Uuid) -> &[Uuid] {
        self.hanging.get(&part).map_or(&[], Vec::as_slice)
    }
}

/// The parts `part` hangs on, the nearest first.
fn holders(parents: &BTreeMap<Uuid, Uuid>, part: Uuid) -> Vec<Uuid> {
    let mut holders = Vec::new();
    let mut at = part;
    while let Some(next) = parents.get(&at) {
        if *next == part || holders.contains(next) {
            break;
        }
        holders.push(*next);
        at = *next;
    }
    holders
}

/// `length` rounded up to a whole number of the largest power of ten in `gap`, from a
/// millionth to a thousand.
fn rounded_up(length: f64, gap: f64) -> f64 {
    let whole = |units: f64| (units - NOTHING).ceil();
    if let Some(unit) = [1e3, 1e2, 1e1, 1.0].into_iter().find(|unit| *unit <= gap) {
        return whole(length / unit) * unit;
    }
    // Dividing by a whole number keeps 0.5 from ending in 0.5000000000000001.
    let parts = [1e1, 1e2, 1e3, 1e4, 1e5];
    let parts = parts
        .into_iter()
        .find(|parts| parts * gap >= 1.0)
        .unwrap_or(1e6);
    whole(length * parts) / parts
}

/// Whether `a` moved by `by` and `b` by `with` lie over each other, seen along `direction`.
fn in_line(
    (a, by): (&Part<'_>, Vector3<f64>),
    (b, with): (&Part<'_>, Vector3<f64>),
    direction: &Vector3<f64>,
) -> bool {
    let across = if direction.x.abs() < 0.9 {
        Vector3::x()
    } else {
        Vector3::y()
    };
    let u = direction.cross(&across).normalize();
    let v = direction.cross(&u);
    [u, v].iter().all(|side| {
        let ((a_low, a_high), (b_low, b_high)) = (a.span(side), b.span(side));
        let shift = (by - with).dot(side);
        a_low + shift < b_high - NOTHING && b_low < a_high + shift - NOTHING
    })
}

impl ItemTool<'_> {
    /// The parts that move with who holds them, copies that leave the same way together,
    /// those nearest to the parts that stay first.
    fn groups<'p, 'b>(
        &self,
        built: &BuiltAssembly,
        parts: &'p [Part<'b>],
        stays: &BTreeSet<Uuid>,
        holding: &Holding,
    ) -> Vec<Group<'p, 'b>> {
        let places = built.places();
        let staying = parts.iter().filter(|part| stays.contains(&part.id));
        let base = middle(staying.flat_map(|part| &part.corners)).unwrap_or_else(Point3::origin);
        let mut groups: Vec<Group<'p, 'b>> = Vec::new();
        for part in parts.iter().filter(|part| !stays.contains(&part.id)) {
            let parent = holding.parents.get(&part.id).copied();
            let along = parent.and_then(|_| self.way_out(built, part.of));
            // In the frame of the part, so a copy leaves turned as it is.
            let along = along.map(|along| Along {
                of: along.of.map(|_| part.id),
                ..along
            });
            let along = along.unwrap_or_else(|| {
                let from = part.middle() - base;
                let axis = from.iamax();
                if from[axis].abs() <= NOTHING {
                    return UP;
                }
                let mut direction = [0.0; 3];
                direction[axis] = from[axis].signum();
                Along::of_assembly(direction)
            });
            let Some(direction) = along.direction(&places) else {
                continue;
            };
            let depth = holding.depths.get(&part.id).copied().unwrap_or_default();
            let same = groups.iter_mut().find(|group| {
                Arc::ptr_eq(group.parts[0].source, part.source)
                    && (group.parent, group.depth) == (parent, depth)
                    && parallel(&group.direction, &direction)
                    && group.direction.dot(&direction) > 0.0
            });
            match same {
                Some(group) => group.parts.push(part),
                None => groups.push(Group {
                    parts: vec![part],
                    depth,
                    parent,
                    along,
                    direction,
                }),
            }
        }
        let reach = |group: &Group<'_, '_>| {
            let reaches = group.parts.iter().map(|part| part.middle() - base);
            reaches
                .map(|from| from.dot(&group.direction))
                .fold(f64::INFINITY, f64::min)
        };
        groups.sort_by(|a, b| {
            let by_depth = a.depth.cmp(&b.depth);
            by_depth.then_with(|| reach(a).total_cmp(&reach(b)))
        });
        groups
    }

    /// The steps taking the assembly apart, the outermost parts first. Grounded parts stay, or
    /// the largest part when none or all are grounded. A part held by a joint leaves along it
    /// with what hangs on it, another one along the axis of the assembly it lies farthest off
    /// the staying parts.
    #[must_use]
    pub fn suggested_steps(&self, built: &BuiltAssembly) -> Vec<ExplodeStep> {
        let parts = parts(built);
        let Some([low, high]) = around(parts.iter().flat_map(|part| &part.corners)) else {
            return Vec::new();
        };
        let gap = (high - low).norm() * GAP;
        if gap <= NOTHING {
            return Vec::new();
        }
        let mut stays: BTreeSet<Uuid> = parts
            .iter()
            .filter(|part| part.grounded)
            .map(|part| part.id)
            .collect();
        if stays.is_empty() || stays.len() == parts.len() {
            stays.clear();
            // The first of several as large.
            let largest = parts.iter().rev();
            let largest = largest.max_by(|a, b| a.size.total_cmp(&b.size));
            stays.extend(largest.map(|part| part.id));
        }
        let holding = Holding::of(built, &parts, &stays);

        let mut shifts: BTreeMap<Uuid, Vector3<f64>> = BTreeMap::new();
        let mut settled: Vec<&Part<'_>> = parts
            .iter()
            .filter(|part| stays.contains(&part.id))
            .collect();
        let mut steps = Vec::new();
        for group in self.groups(built, &parts, &stays, &holding) {
            let shift = |part: &Part<'_>| shifts.get(&part.id).copied().unwrap_or_default();
            let line = &group.direction;
            let height = |part: &Part<'_>| part.middle().coords.dot(line);
            let ranks = ranks(group.parts.iter().map(|part| (part.id, height(part))));
            let rank = |part: &Part<'_>| ranks.get(&part.id).copied().unwrap_or(1.0);
            let alone = group
                .parts
                .iter()
                .all(|part| holding.on(part.id).is_empty());
            let stacked = group.parts.iter().enumerate().any(|(n, a)| {
                group.parts[..n].iter().any(|b| {
                    (rank(a) - rank(b)).abs() > 0.5 && in_line((a, shift(a)), (b, shift(b)), line)
                })
            });
            let evenly = alone && stacked;
            let times = |part: &Part<'_>| if evenly { rank(part) } else { 1.0 };
            let clear = |part: &Part<'_>| {
                let low = part.span(line).0 + shift(part).dot(line);
                settled
                    .iter()
                    .filter(|other| in_line((part, shift(part)), (other, shift(other)), line))
                    .map(|other| other.span(line).1 + shift(other).dot(line) - low)
                    .fold(0.0, f64::max)
            };
            let needed = group.parts.iter().map(|part| clear(part) / times(part));
            let distance = rounded_up(needed.fold(0.0, f64::max) + gap, gap);
            let moved: Vec<(Uuid, f64)> = group
                .parts
                .iter()
                .flat_map(|part| {
                    let hanging = holding.on(part.id).iter().copied();
                    hanging.chain([part.id]).map(|id| (id, times(part)))
                })
                .collect();
            let mut instances = BTreeSet::new();
            for (id, times) in moved {
                if instances.insert(id) {
                    *shifts.entry(id).or_default() += line * (distance * times);
                }
            }
            settled.extend(&group.parts);
            steps.push(ExplodeStep {
                id: Uuid::new_v4(),
                instances,
                along: group.along,
                distance,
                evenly,
            });
        }
        steps.reverse();
        steps
    }

    /// The edit filling the dialog with [`Self::suggested_steps`].
    #[must_use]
    pub fn suggest(&self, built: &BuiltAssembly) -> Vec<AssemblyTransaction> {
        let steps = self.suggested_steps(built);
        if steps.is_empty() {
            return Vec::new();
        }
        self.set_steps(steps)
    }
}
