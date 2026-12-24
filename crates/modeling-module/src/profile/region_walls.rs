//! The curves a new region pick was bounded by, and the regions on each side of them now.

use super::{Profile, ProfileRegion};
use crate::operation::sketch::Point2D;
use crate::topo::name::CurveFragmentKey;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// The curves of a stored boundary in the current profile.
pub(super) struct RegionWalls<'a> {
    profile: &'a Profile,
    /// The fragments each stored curve runs along.
    curves: HashMap<Uuid, Vec<CurveFragmentKey>>,
    solid: HashSet<CurveFragmentKey>,
    beside: HashMap<CurveFragmentKey, Vec<&'a ProfileRegion>>,
    counted: Vec<Wall>,
}

/// A stored piece that counts toward the half a pick has to keep.
struct Wall {
    /// The fragments standing for it, one is enough.
    standing: Vec<CurveFragmentKey>,
    /// All pieces of its circle when the pick held that whole, needed together.
    circle: Vec<CurveFragmentKey>,
}

/// Regions joined across curves that did not bound the pick, all on one side of its walls.
pub(super) struct Side<'a> {
    pub(super) regions: Vec<&'a ProfileRegion>,
    kept: usize,
    /// How many fragments around the regions belong to no stored curve.
    open: usize,
    /// Whether every stored curve still bounds one of the regions.
    holds: bool,
}

impl Side<'_> {
    const fn enclosed(&self) -> bool {
        self.open == 0 && self.holds
    }

    fn has(&self, region: &ProfileRegion) -> bool {
        self.regions.iter().any(|r| r.key == region.key)
    }
}

impl<'a> RegionWalls<'a> {
    pub(super) fn new(
        profile: &'a Profile,
        boundary: &[CurveFragmentKey],
        counts: impl Fn(&CurveFragmentKey) -> bool,
    ) -> Self {
        let curves: HashMap<Uuid, Vec<CurveFragmentKey>> = boundary
            .iter()
            .map(|k| {
                let along = profile.fragments.iter().filter(|f| f.runs_along(k.entity));
                (k.entity, along.map(|f| f.key).collect())
            })
            .collect();
        let mut beside: HashMap<CurveFragmentKey, Vec<&ProfileRegion>> = HashMap::new();
        for region in &profile.regions {
            for key in &region.key.boundary {
                beside.entry(*key).or_default().push(region);
            }
        }
        let counted: Vec<CurveFragmentKey> =
            boundary.iter().filter(|k| counts(k)).copied().collect();
        let counted = profile
            .standing_walls(&counted)
            .into_iter()
            .map(|(wall, standing)| Wall {
                standing,
                circle: if profile.held_whole_circle(boundary, wall.entity) {
                    profile.pieces(wall.entity).map(|f| f.key).collect()
                } else {
                    Vec::new()
                },
            })
            .collect();
        Self {
            profile,
            solid: curves.values().flatten().copied().collect(),
            curves,
            beside,
            counted,
        }
    }

    /// The side the pick is on now, `None` when no side keeps half of the walls or several could be it.
    pub(super) fn picked(&self, probe: Point2D) -> Option<Side<'a>> {
        let probed = self.profile.region_containing(probe);
        let touching = self
            .profile
            .regions
            .iter()
            .filter(|r| r.key.boundary.iter().any(|k| self.solid.contains(k)));
        let mut sides: Vec<Side> = Vec::new();
        for region in probed.into_iter().chain(touching) {
            if !sides.iter().any(|side| side.has(region)) {
                sides.push(self.side(region));
            }
        }
        let most = sides.iter().map(|side| side.kept).max()?;
        sides.retain(|side| side.kept == most && self.enough(side));
        // Both sides of a wall keep it, so the curves around them that are new have to tell them apart.
        let fewest = sides.iter().map(|side| side.open).min()?;
        let at_probe =
            |side: &Side| side.open == fewest && probed.is_some_and(|region| side.has(region));
        if let Some(i) = sides.iter().position(at_probe) {
            return Some(sides.swap_remove(i));
        }
        if sides.len() > 1 {
            // While all walls stand, only what lies around the pick has further curves of its own.
            let all_stand = most == self.counted.len();
            sides.retain(|side| side.enclosed() || all_stand && side.open == fewest);
        }
        (sides.len() == 1).then(|| sides.remove(0))
    }

    /// The regions around `probe` when the walls enclose them and keep half.
    pub(super) fn enclosing(&self, probe: Point2D) -> Option<Side<'a>> {
        self.enclosed_at(probe).filter(|side| self.enough(side))
    }

    /// The regions around `probe` when the walls enclose them.
    pub(super) fn enclosed_at(&self, probe: Point2D) -> Option<Side<'a>> {
        let side = self.side(self.profile.region_containing(probe)?);
        side.enclosed().then_some(side)
    }

    const fn enough(&self, side: &Side) -> bool {
        side.kept > 0 && 2 * side.kept >= self.counted.len()
    }

    fn side(&self, start: &'a ProfileRegion) -> Side<'a> {
        let alone = self.measured(vec![start]);
        // More new curves around all of them than around one mean the search left the pick through a gap.
        let whole = |side: &Side| side.open <= alone.open;
        let all = self.measured(self.joined(start, |_| true));
        if all.holds && whole(&all) {
            return all;
        }
        // With a wall gone the pick may have a neighbor's space, whose other curves still hold.
        let stands = |region: &ProfileRegion| {
            let mut pieces = self
                .counted
                .iter()
                .flat_map(|w| w.standing.iter().chain(&w.circle));
            pieces.any(|k| region.key.boundary.contains(k))
        };
        let own = self.measured(self.joined(start, stands));
        if whole(&own) {
            own
        } else {
            alone
        }
    }

    /// The regions reached from `start` across new curves, of those that `may` join.
    fn joined(
        &self,
        start: &'a ProfileRegion,
        may: impl Fn(&ProfileRegion) -> bool,
    ) -> Vec<&'a ProfileRegion> {
        let solid = |region: &'a ProfileRegion| {
            let boundary = region.key.boundary.iter();
            boundary.filter(|k| self.solid.contains(k))
        };
        let mut joined = vec![start];
        let mut seen = HashSet::from([&start.key]);
        let mut walls: HashSet<&CurveFragmentKey> = solid(start).collect();
        let mut next = 0;
        while let Some(region) = joined.get(next).copied() {
            next += 1;
            let new = region.key.boundary.iter();
            for other in new
                .filter(|k| !self.solid.contains(k))
                .flat_map(|k| &self.beside[k])
            {
                // Two regions sharing a piece of a wall lie on its two sides.
                let across = || solid(other).any(|k| walls.contains(k));
                if !seen.contains(&other.key) && !across() && may(other) {
                    seen.insert(&other.key);
                    walls.extend(solid(other));
                    joined.push(other);
                }
            }
        }
        joined
    }

    fn measured(&self, regions: Vec<&'a ProfileRegion>) -> Side<'a> {
        let mut around: HashMap<&CurveFragmentKey, usize> = HashMap::new();
        for key in regions.iter().flat_map(|r| &r.key.boundary) {
            *around.entry(key).or_default() += 1;
        }
        let bounds = |k: &CurveFragmentKey| around.contains_key(k);
        Side {
            kept: self
                .counted
                .iter()
                .filter(|wall| {
                    wall.standing.iter().any(bounds)
                        || !wall.circle.is_empty() && wall.circle.iter().all(bounds)
                })
                .count(),
            open: around
                .iter()
                .filter(|(k, sides)| **sides == 1 && !self.solid.contains(k))
                .count(),
            holds: self.curves.values().all(|along| along.iter().any(bounds)),
            regions,
        }
    }
}
