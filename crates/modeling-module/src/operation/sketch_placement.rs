//! Placing what a sketch derives, its polygons and pattern copies, each after what it is placed from.

use super::sketch::{Point2D, Sketch, SketchChange, SketchEntity, SketchPoint};
use super::sketch_pattern::{PatternKind, SketchPattern};
use super::sketch_polygon::{polygon_part, PolygonPart, SketchPolygon};
use crate::operation::Operation;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// How far a copy may lie from where its source puts it before it counts as left behind, in mm.
const BEHIND: f64 = 1e-9;

/// How far a solve may move what a circle is placed from before the walk places it, in mm, more than
/// solving a solved sketch again does.
const WALKED: f64 = 1e-6;

/// Geometry of a sketch that is placed from other geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Derived {
    /// The corners after the first, the sides and the circle of a polygon.
    Polygon(Uuid),
    /// The copies of a pattern.
    Pattern(Uuid),
}

/// Polygons and patterns that are placed together, after everything they need from others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Group {
    One(Derived),
    /// Items with a source on a copy one of them makes, which have every point in place after
    /// `passes` rounds.
    Woven {
        items: Vec<Derived>,
        passes: usize,
    },
    /// Items with a point that is placed from itself, so no round is the last one.
    Circle {
        items: Vec<Derived>,
        /// The points and curves they are placed from that none of them makes.
        reads: Vec<Uuid>,
    },
}

/// The polygons and patterns of a sketch, each after the ones it is placed from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementOrder {
    /// With whether each follows from the point the order was asked for.
    groups: Vec<(Group, bool)>,
    /// Whether any item needs another one or itself.
    nested: bool,
}

impl PlacementOrder {
    pub(crate) fn groups(&self) -> impl Iterator<Item = &Group> {
        self.groups.iter().map(|(group, _)| group)
    }

    fn circles(&self) -> impl Iterator<Item = &[Derived]> {
        self.groups().filter_map(|group| match group {
            Group::Circle { items, .. } => Some(items.as_slice()),
            _ => None,
        })
    }
}

/// What a sketch is placed for, which decides whether the items of a [`Group::Circle`] are placed.
#[derive(Clone, Copy)]
enum Cause<'a> {
    /// A point moved or a circle has a new radius: once when they follow from it.
    Moved(Uuid),
    /// A change of this sketch: once when it reaches what they are placed from.
    Changed(&'a Sketch),
    /// The walk of this stored sketch: once from where it has them, when what they are placed from
    /// is not where it has that, else they stay there.
    Walked(&'a Sketch),
}

/// Which polygon or pattern makes an id. The ids one of them makes from one source differ in their
/// low 32 bits only.
struct Makers<'a> {
    sketch: &'a Sketch,
    patterns: &'a [(Uuid, SketchPattern)],
    by_prefix: HashMap<u128, Vec<(usize, Option<u128>)>>,
}

impl<'a> Makers<'a> {
    fn new(sketch: &'a Sketch, patterns: &'a [(Uuid, SketchPattern)]) -> Self {
        let mut by_prefix: HashMap<u128, Vec<(usize, Option<u128>)>> = HashMap::new();
        for (at, (id, _)) in sketch.polygons.iter().enumerate() {
            let base = polygon_part(*id, PolygonPart::Corner(0)).as_u128();
            by_prefix.entry(base >> 32).or_default().push((at, None));
        }
        let first = sketch.polygons.len();
        for (at, (id, pattern)) in patterns.iter().enumerate() {
            // The copies of a projected edge derive from ids of its own points.
            let keys = pattern
                .copied_points(sketch)
                .into_iter()
                .map(|(key, _)| key);
            let made: HashSet<Uuid> = pattern.sources.iter().copied().chain(keys).collect();
            for source in made {
                let base = pattern.copy_base(*id, source);
                by_prefix
                    .entry(base >> 32)
                    .or_default()
                    .push((first + at, Some(base)));
            }
        }
        Self {
            sketch,
            patterns,
            by_prefix,
        }
    }

    /// The items that place `id`, more than one when copies share an id.
    fn of(&self, id: Uuid) -> impl Iterator<Item = usize> + '_ {
        let polygon_makes = move |at: usize| {
            let (polygon, _) = &self.sketch.polygons[at];
            self.sketch.polygon_of(id).is_some_and(|(of, part)| {
                of == *polygon && !matches!(part, PolygonPart::Corner(0) | PolygonPart::Center)
            })
        };
        let pattern_makes = move |at: usize, base: u128| {
            let (_, pattern) = &self.patterns[at - self.sketch.polygons.len()];
            u32::try_from(id.as_u128() ^ base).is_ok_and(|index| pattern.kind.has_instance(index))
        };
        self.by_prefix
            .get(&(id.as_u128() >> 32))
            .into_iter()
            .flatten()
            .filter(move |(at, base)| {
                base.map_or_else(|| polygon_makes(*at), |base| pattern_makes(*at, base))
            })
            .map(|(at, _)| *at)
    }
}

/// The items that need each other among the ones not `placed`, the first such group that needs no other.
fn next_circle(needs: &[Vec<usize>], placed: &[bool]) -> Vec<usize> {
    let reach = |from: usize| {
        let mut reached = vec![false; needs.len()];
        let mut open = vec![from];
        while let Some(at) = open.pop() {
            for need in needs[at].iter().filter(|need| !placed[**need]) {
                if !std::mem::replace(&mut reached[*need], true) {
                    open.push(*need);
                }
            }
        }
        (0..needs.len()).filter(|at| reached[*at]).collect()
    };
    (0..needs.len())
        .filter(|at| !placed[*at])
        .map(|at| (at, reach(at)))
        .find(|(at, group): &(usize, Vec<usize>)| {
            group.contains(at) && group.iter().all(|other| reach(*other) == *group)
        })
        .map(|(_, group)| group)
        .expect("items that are not ready need each other")
}

impl Sketch {
    /// The polygons and the patterns that make copies in the order they are placed, those of a group in sketch order.
    pub(crate) fn placement_order(&self) -> PlacementOrder {
        self.order_from(None)
    }

    /// The order with whether each group follows from `moved`, a moved point or resized circle, or
    /// all when `None`.
    fn order_from(&self, moved: Option<Uuid>) -> PlacementOrder {
        let curves: HashMap<Uuid, &SketchEntity> =
            self.entities.iter().map(|(id, e)| (*id, e)).collect();
        let with_points = |ids: &mut Vec<Uuid>, curve: Uuid| {
            ids.push(curve);
            if let Some(entity) = curves.get(&curve) {
                ids.extend(entity.points());
            }
        };
        let polygons = self
            .polygons
            .iter()
            .map(|(id, polygon)| vec![polygon.center, polygon_part(*id, PolygonPart::Corner(0))]);
        let patterns = self.copying_patterns();
        let sources = patterns.iter().map(|(_, pattern)| {
            let mut ids = vec![];
            for source in &pattern.sources {
                with_points(&mut ids, *source);
            }
            ids.sort_unstable();
            ids.dedup();
            ids
        });
        let mut reads: Vec<Vec<Uuid>> = polygons.chain(sources).collect();
        let makers = Makers::new(self, patterns);
        for ((_, pattern), ids) in patterns.iter().zip(&mut reads[self.polygons.len()..]) {
            ids.extend(self.measured_from(pattern));
        }
        let needs: Vec<Vec<usize>> = reads
            .iter()
            .map(|ids| {
                let mut needs: Vec<usize> = ids.iter().flat_map(|id| makers.of(*id)).collect();
                needs.sort_unstable();
                needs.dedup();
                needs
            })
            .collect();
        let moving: HashSet<usize> = moved.into_iter().flat_map(|id| makers.of(id)).collect();
        let derived: Vec<Derived> = (self.polygons.iter().map(|(id, _)| Derived::Polygon(*id)))
            .chain(patterns.iter().map(|(id, _)| Derived::Pattern(*id)))
            .collect();

        let mut follows = vec![false; reads.len()];
        let mut placed = vec![false; reads.len()];
        let mut groups = Vec::with_capacity(reads.len());
        while placed.contains(&false) {
            // Each time the first item whose needs are all placed, else the ones that need each other.
            let next = (0..reads.len())
                .find(|at| !placed[*at] && needs[*at].iter().all(|need| placed[*need]));
            let group = next.map_or_else(|| next_circle(&needs, &placed), |at| vec![at]);
            let following = moved.is_none_or(|id| {
                group.iter().any(|at| {
                    moving.contains(at)
                        || reads[*at].contains(&id)
                        || needs[*at].iter().any(|need| follows[*need])
                })
            });
            for at in &group {
                placed[*at] = true;
                follows[*at] = following;
            }
            let items: Vec<Derived> = group.iter().map(|at| derived[*at]).collect();
            let made_here = |id: &Uuid| makers.of(*id).any(|maker| group.contains(&maker));
            let kind = if next.is_some() {
                Group::One(items[0])
            } else if let Some(passes) = self.passes(&items, &made_here) {
                Group::Woven { items, passes }
            } else {
                let mut outside: Vec<Uuid> = group
                    .iter()
                    .flat_map(|at| &reads[*at])
                    .filter(|id| !made_here(id))
                    .copied()
                    .collect();
                outside.sort_unstable();
                outside.dedup();
                Group::Circle {
                    items,
                    reads: outside,
                }
            };
            groups.push((kind, following));
        }
        PlacementOrder {
            groups,
            nested: needs.iter().any(|needs| !needs.is_empty()),
        }
    }

    /// The center, mirror line and directions `pattern` is placed from, with the ends of the lines.
    fn measured_from(&self, pattern: &SketchPattern) -> Vec<Uuid> {
        if let PatternKind::Circular { center, .. } = &pattern.kind {
            return vec![*center];
        }
        let lines = pattern.kind.references();
        let ends = lines.iter().filter_map(|line| self.entity(*line));
        let ends: Vec<Uuid> = ends.flat_map(|line| line.points()).collect();
        lines.into_iter().chain(ends).collect()
    }

    /// How many rounds put every point `items` make in place, `None` when one of them needs itself.
    fn passes(&self, items: &[Derived], made_here: &impl Fn(&Uuid) -> bool) -> Option<usize> {
        let mut known: HashSet<Uuid> = HashSet::new();
        let mut passes = 0;
        loop {
            let before = known.len();
            let mut all = true;
            for item in items {
                // From the points before the item, which places its copies one after the other.
                let is_known = |id: &Uuid| known.contains(id) || !made_here(id);
                let made: Vec<Uuid> = match item {
                    Derived::Polygon(id) => {
                        let mut polygon = self.polygon(*id).into_iter();
                        if polygon.all(|polygon| is_known(&polygon.center)) {
                            self.points_made_by(*item)
                        } else {
                            all = false;
                            vec![]
                        }
                    }
                    Derived::Pattern(id) => {
                        let Some(pattern) = self.pattern(*id) else {
                            continue;
                        };
                        let mut sources = pattern.copied_points(self);
                        let count = sources.len();
                        // A curve is where its points are.
                        let measured = self.measured_from(pattern);
                        let mut points = measured.iter().filter(|id| self.entity(**id).is_none());
                        if !points.all(is_known) {
                            sources.clear();
                        }
                        sources.retain(|(_, point)| is_known(point));
                        all &= sources.len() == count;
                        if sources.len() < count
                            && matches!(pattern.kind, PatternKind::Offset { .. })
                        {
                            sources.clear();
                        }
                        let keys: Vec<Uuid> = sources.iter().map(|(key, _)| *key).collect();
                        pattern.copies_of(*id, &keys)
                    }
                };
                known.extend(made);
            }
            passes += 1;
            if all {
                return Some(passes);
            }
            if known.len() == before {
                return None;
            }
        }
    }

    /// Whether `id`, a point or line, moves with a copy that pattern `pattern` makes, so that measuring
    /// the pattern from it would place the copies from themselves.
    #[must_use]
    pub fn follows_copies_of(&self, id: Uuid, pattern: Uuid) -> bool {
        let mut seen: HashSet<Uuid> = HashSet::new();
        let mut open = vec![id];
        while let Some(id) = open.pop() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(copy) = self.pattern_copy(id) {
                if copy.pattern == pattern {
                    return true;
                }
                open.push(copy.source);
                if let Some(maker) = self.pattern(copy.pattern) {
                    open.extend(self.measured_from(maker));
                    // An offset point lies where the offsets of two curves meet.
                    if matches!(maker.kind, PatternKind::Offset { .. }) {
                        open.extend(maker.source_points(self));
                    }
                }
            } else if let Some((polygon, part)) = self.polygon_of(id) {
                if !matches!(part, PolygonPart::Corner(0) | PolygonPart::Center) {
                    open.push(polygon_part(polygon, PolygonPart::Corner(0)));
                    open.extend(self.polygon(polygon).map(|polygon| polygon.center));
                }
            } else if let Some(curve) = self.entity(id) {
                open.extend(curve.points());
            }
        }
        false
    }

    /// Whether `id` moves with the copies of a pattern that is placed from curve `curve`.
    pub(crate) fn follows_from(&self, id: Uuid, curve: Uuid) -> bool {
        self.patterns.iter().any(|(pattern, p)| {
            let offset = matches!(p.kind, PatternKind::Offset { .. });
            (p.kind.references().contains(&curve) || offset && p.sources.contains(&curve))
                && self.follows_copies_of(id, *pattern)
        })
    }

    /// Places the corners of every polygon and the copies of every pattern as the walk of the
    /// sketch `stored` does, which places what is placed from itself once from there when it moved
    /// what that is placed from, and else leaves it.
    pub(crate) fn place_derived(&mut self, stored: &Self) {
        if self.settles {
            self.place_settled(Cause::Walked(stored));
        } else {
            self.place_on_projections();
        }
    }

    /// Places everything after a change of `before`, adding what is missing.
    pub(crate) fn place_changed(&mut self, before: &Self) {
        self.place_settled(Cause::Changed(before));
    }

    /// Places everything that follows from `moved`, a point that moved or a circle with a new radius.
    pub(crate) fn place_derived_from(&mut self, moved: Uuid) {
        if self.settles {
            self.place_settled(Cause::Moved(moved));
        } else {
            if !self.polygons.is_empty() {
                self.place_polygons();
            }
            if !self.patterns.is_empty() {
                self.place_copies_from(moved);
            }
        }
    }

    /// Places polygons after a change of the sketch and before the patterns, all but those that are
    /// placed from themselves and have all their parts.
    pub(crate) fn place_polygons_first(&mut self) {
        if !self.settles {
            self.place_polygons();
            return;
        }
        let order = self.placement_order();
        let circles: Vec<Derived> = order.circles().flatten().copied().collect();
        let ids: Vec<Uuid> = self.polygons.iter().map(|(id, _)| *id).collect();
        for id in ids {
            if !circles.contains(&Derived::Polygon(id)) || self.lacks_part(Derived::Polygon(id)) {
                self.place_polygon(id);
            }
        }
    }

    fn place_settled(&mut self, cause: Cause<'_>) {
        let moved = match cause {
            Cause::Moved(id) => Some(id),
            Cause::Changed(_) | Cause::Walked(_) => None,
        };
        let mut single: Vec<Derived> = Vec::new();
        for (group, follows) in self.order_from(moved).groups {
            if !follows {
                continue;
            }
            if let Group::One(item) = group {
                single.push(item);
                continue;
            }
            self.place_items(&std::mem::take(&mut single));
            match group {
                Group::One(_) => {}
                Group::Woven { items, passes } => {
                    for _ in 0..passes {
                        self.place_items(&items);
                    }
                }
                Group::Circle { items, reads } => {
                    let reached = match cause {
                        Cause::Moved(_) => true,
                        Cause::Changed(before) => self.reached(&items, &reads, before, 0.0),
                        Cause::Walked(stored) => {
                            self.restore(&items, stored);
                            self.reached(&items, &reads, stored, WALKED)
                        }
                    };
                    if reached {
                        self.place_items(&items);
                    }
                }
            }
        }
        self.place_items(&single);
    }

    /// Whether `items`, or what they read, are not as in `before` by more than `tolerance` in mm, or
    /// lack a part.
    fn reached(&self, items: &[Derived], reads: &[Uuid], before: &Self, tolerance: f64) -> bool {
        items.iter().any(|item| {
            let changed = match item {
                Derived::Polygon(id) => self.polygon(*id) != before.polygon(*id),
                Derived::Pattern(id) => self.pattern(*id) != before.pattern(*id),
            };
            changed || self.lacks_part(*item)
        }) || reads.iter().any(|id| {
            let moved = match (self.point_position(*id), before.point_position(*id)) {
                (Some(now), Some(then)) => now.distance(then) > tolerance,
                (now, then) => now != then,
            };
            let changed = match (self.entity(*id), before.entity(*id)) {
                (Some(now), Some(then))
                    if now.saved_radius().is_some() && then.saved_radius().is_some() =>
                {
                    let apart = now.saved_radius().zip(then.saved_radius());
                    now.center() != then.center()
                        || now.points() != then.points()
                        || apart.is_some_and(|(now, then)| (now - then).abs() > tolerance)
                }
                // The walk draws a projected edge as the curve it projects to, on points of its own.
                (now, Some(SketchEntity::Projected { .. })) => now.is_none(),
                (now, then) => now != then,
            };
            moved || changed
        })
    }

    /// Puts what `items` make back where `stored` has it.
    fn restore(&mut self, items: &[Derived], stored: &Self) {
        let points: HashSet<Uuid> = (items.iter())
            .flat_map(|item| self.points_made_by(*item))
            .collect();
        let curves: HashSet<Uuid> = (items.iter())
            .flat_map(|item| self.curves_made_by(*item))
            .collect();
        for (id, point) in stored.points.iter().filter(|(id, _)| points.contains(id)) {
            if let Some((_, own)) = self.points.iter_mut().find(|(own, _)| own == id) {
                *own = *point;
            }
        }
        for (id, curve) in stored.entities.iter().filter(|(id, _)| curves.contains(id)) {
            if let Some((_, own)) = self.entities.iter_mut().find(|(own, _)| own == id) {
                own.clone_from(curve);
            }
        }
    }

    /// The points `item` places.
    pub(crate) fn points_made_by(&self, item: Derived) -> Vec<Uuid> {
        match item {
            Derived::Polygon(id) => self.polygon(id).map_or_else(Vec::new, |polygon| {
                (1..polygon.sides)
                    .map(|k| polygon_part(id, PolygonPart::Corner(k)))
                    .collect()
            }),
            Derived::Pattern(id) => self.pattern(id).map_or_else(Vec::new, |pattern| {
                let points = pattern.copied_points(self);
                let keys: Vec<Uuid> = points.into_iter().map(|(key, _)| key).collect();
                pattern.copies_of(id, &keys)
            }),
        }
    }

    /// The curves `item` places.
    fn curves_made_by(&self, item: Derived) -> Vec<Uuid> {
        match item {
            Derived::Polygon(id) => self.polygon_curves(id),
            Derived::Pattern(id) => self
                .pattern(id)
                .map_or_else(Vec::new, |pattern| pattern.copies_of(id, &pattern.sources)),
        }
    }

    /// Whether the sketch lacks a point or curve that `item` makes.
    fn lacks_part(&self, item: Derived) -> bool {
        let mut points = self.points_made_by(item).into_iter();
        points.any(|id| self.point_position(id).is_none())
            || (self.curves_made_by(item).into_iter()).any(|id| self.entity(id).is_none())
    }

    fn place_items(&mut self, items: &[Derived]) {
        // Patterns in a row go together, since placing copies indexes the whole sketch once.
        for run in
            items.chunk_by(|a, b| matches!((a, b), (Derived::Pattern(_), Derived::Pattern(_))))
        {
            if let [Derived::Polygon(id)] = run {
                self.place_polygon(*id);
                continue;
            }
            let patterns: Vec<Uuid> = run
                .iter()
                .filter_map(|item| match item {
                    Derived::Pattern(id) => Some(*id),
                    Derived::Polygon(_) => None,
                })
                .collect();
            self.place_copies(&patterns);
        }
    }

    /// The change that lets every copy follow from now on, when only the placing from before places
    /// geometry from polygons or copies.
    pub(crate) fn settling_nested(&self) -> Option<SketchChange> {
        (!self.settles && self.placement_order().nested).then_some(SketchChange::SettleCopies)
    }

    /// The change that lets every copy follow from now on, when this sketch, an edit of `before`,
    /// needs it: it leaves a copy behind its source, has a point placed from itself, or the edit set
    /// a pattern or polygon.
    pub(crate) fn settling_change(&self, before: Option<&Self>) -> Option<SketchChange> {
        if self.settles {
            return None;
        }
        let order = self.placement_order();
        let set = |before: &Self| {
            let old = |(id, pattern): &(Uuid, SketchPattern)| before.pattern(*id) == Some(pattern);
            let kept = |(id, polygon): &(Uuid, SketchPolygon)| before.polygon(*id) == Some(polygon);
            !self.patterns.iter().all(old) || !self.polygons.iter().all(kept)
        };
        let needed = order.nested
            && (order.circles().next().is_some()
                || before.is_some_and(set)
                || self.leaves_copies_behind());
        needed.then_some(SketchChange::SettleCopies)
    }

    /// Whether some copy lies behind its source.
    fn leaves_copies_behind(&self) -> bool {
        let mut placed = self.clone();
        placed.apply_change(SketchChange::SettleCopies);
        let positions: HashMap<Uuid, Point2D> =
            placed.points.iter().map(|(id, p)| (*id, p.pos)).collect();
        let behind = |(id, p): &(Uuid, SketchPoint)| {
            (positions.get(id)).is_some_and(|to| p.pos.distance(*to) > BEHIND)
        };
        self.points.iter().any(behind)
    }
}
