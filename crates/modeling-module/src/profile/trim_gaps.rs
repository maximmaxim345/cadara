//! Finding a new region pick beside a trim in the middle of a curve, which moves the rest of that
//! curve onto a new one with an id and numbers of its own.

use super::region_lookup::PickedRegions;
use super::{
    curve_samples, cut_curves, entity_geom, same_oval, CurveFragment, EntityGeom, Profile,
    ProfileRegion, ProfileVertex, RegionRef, Spans, POINT_TOLERANCE,
};
use crate::operation::sketch::{Point2D, Sketch, SketchEntity};
use crate::oval::OvalPart;
use crate::topo::name::{CurveFragmentKey, FragmentStart};
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use uuid::Uuid;

impl EntityGeom {
    /// How far `next` starts after the end of this curve, when it runs on along the same line,
    /// circle or ellipse in the same direction, as the rest of a curve does behind a trimmed piece. About 0
    /// when they touch, as after the first was extended back.
    fn gap_to(&self, next: &Self) -> Option<f64> {
        let gap = match (self, next) {
            (Self::Line { a, b }, Self::Line { a: c, b: d }) => {
                // The longer one has the better direction.
                let (from, to) = if a.distance(*b) < c.distance(*d) {
                    (c, d)
                } else {
                    (a, b)
                };
                let length = from.distance(*to);
                let (x, y) = ((to.x - from.x) / length, (to.y - from.y) / length);
                let along = |p: &Point2D| (p.x - from.x).mul_add(x, (p.y - from.y) * y);
                let beside = |p: &Point2D| (p.x - from.x).mul_add(y, -(p.y - from.y) * x);
                let on_line = [a, b, c, d]
                    .iter()
                    .all(|p| beside(p).abs() < POINT_TOLERANCE);
                (on_line && along(a) < along(b) && along(c) < along(d))
                    .then(|| along(c) - along(b))?
            }
            (
                Self::Arc { c, r, start, sweep },
                Self::Arc {
                    c: center,
                    r: radius,
                    start: from,
                    sweep: rest,
                },
            ) => {
                let same =
                    c.distance(*center) < POINT_TOLERANCE && (r - radius).abs() < POINT_TOLERANCE;
                let turn = (from - start).rem_euclid(TAU);
                (same && (turn + rest) * r < TAU.mul_add(*r, -POINT_TOLERANCE))
                    .then(|| (turn - sweep) * r)?
            }
            (Self::Ellipse(own), Self::Ellipse(next)) => {
                let around = own.oval.radii()[0].max(own.oval.radii()[1]);
                let turn = (next.start - own.start).rem_euclid(TAU);
                let apart = (turn + next.sweep) * around < TAU.mul_add(around, -POINT_TOLERANCE);
                (same_oval(&own.oval, &next.oval) && apart)
                    .then_some((turn - own.sweep) * around)?
            }
            _ => return None,
        };
        (gap > -POINT_TOLERANCE).then_some(gap)
    }

    /// This curve run on to the end of `rest`, which [`EntityGeom::gap_to`] found behind it.
    fn joined(&self, rest: &Self) -> Self {
        match (self, rest) {
            (Self::Line { a, .. }, Self::Line { b, .. }) => Self::Line { a: *a, b: *b },
            (
                Self::Arc { c, r, start, .. },
                Self::Arc {
                    start: from, sweep, ..
                },
            ) => Self::Arc {
                c: *c,
                r: *r,
                start: *start,
                sweep: (from - start).rem_euclid(TAU) + sweep,
            },
            (Self::Ellipse(own), Self::Ellipse(rest)) => Self::Ellipse(OvalPart {
                sweep: (rest.start - own.start).rem_euclid(TAU) + rest.sweep,
                ..*own
            }),
            (own, _) => own.clone(),
        }
    }
}

/// How many sets of closed gaps a pick is looked for with. A region the trims changed is found with
/// none, and each set costs the crossings of the whole sketch.
const CLOSED_PER_PICK: usize = 8;

/// A drawn curve of the sketch.
#[derive(Clone)]
struct Curve {
    id: Uuid,
    geom: EntityGeom,
    /// Whether Trim could have cut it in two or made it so, not a construction line, a copy or a polygon side.
    trimmed: bool,
}

/// A curve closed up with the older one it runs on from, by their places in the sketch.
type Closing = (usize, usize);

/// The profile of a sketch as it is, its walls named as if some gaps in its curves were closed.
/// Regions with a wall that would be cut elsewhere then are left out.
struct Closed {
    profile: Profile,
    /// The index each region has in the sketch as it is.
    regions: Vec<usize>,
}

/// The gaps that trims cut into the curves of a sketch, or that look like it.
pub(super) struct TrimGaps<'a, 's> {
    profile: &'a Profile,
    sketch: &'s Sketch,
    curves: Vec<Curve>,
    /// The older curves each curve may run on from, by their places in the sketch.
    older: Vec<Vec<usize>>,
    closed: HashMap<Vec<Closing>, Closed>,
}

/// The older curves with the smallest gap to the one at `at`, several where they end at the same place.
fn older(curves: &[Curve], at: usize) -> Vec<usize> {
    let rest = &curves[at];
    if !rest.trimmed {
        return Vec::new();
    }
    let gaps: Vec<(f64, usize)> = (curves[..at].iter().enumerate())
        .filter(|(_, curve)| curve.trimmed)
        .filter_map(|(i, curve)| Some((curve.geom.gap_to(&rest.geom)?, i)))
        .collect();
    let nearest = gaps.iter().map(|(gap, _)| *gap).fold(f64::MAX, f64::min);
    gaps.into_iter()
        .filter(|(gap, _)| *gap < nearest + POINT_TOLERANCE)
        .map(|(_, i)| i)
        .collect()
}

impl<'a, 's> TrimGaps<'a, 's> {
    pub(super) fn new(profile: &'a Profile, sketch: &'s Sketch) -> Self {
        let curves: Vec<Curve> = (sketch.entities.iter())
            .filter(|(id, _)| !sketch.construction.contains(id))
            .filter_map(|(id, entity)| {
                Some(Curve {
                    id: *id,
                    geom: entity_geom(sketch, entity)?,
                    trimmed: matches!(
                        entity,
                        SketchEntity::Line { .. }
                            | SketchEntity::Arc { .. }
                            | SketchEntity::EllipticalArc { .. }
                    ) && sketch.pattern_copy(*id).is_none()
                        && sketch.polygon_of(*id).is_none(),
                })
            })
            .collect();
        Self {
            profile,
            sketch,
            older: (0..curves.len()).map(|at| older(&curves, at)).collect(),
            curves,
            closed: HashMap::new(),
        }
    }

    /// The regions of a new pick that a trim in the middle of a curve left as they were, though
    /// some of their walls are on the new curve now. They are the ones the pick has with the gaps
    /// in its curves closed. None while a region has the outline of the pick by its own names.
    pub(super) fn pick(&mut self, r: &RegionRef) -> Option<PickedRegions<'a>> {
        let closings = self.closings(&r.key.boundary);
        let outlined = |reg: &ProfileRegion| self.profile.same_outline(&r.key, &reg.key);
        if closings.is_empty() || self.profile.regions.iter().any(outlined) {
            return None;
        }
        // With all closed a pick from before every trim is found, with the newest a later one.
        let counts = std::iter::once(closings.len()).chain(1..closings.len());
        for n in counts.take(CLOSED_PER_PICK) {
            let closed = (self.closed.entry(closings[..n].to_vec())).or_insert_with(|| {
                Closed::new(self.profile, self.sketch, &self.curves, &closings[..n])
            });
            if let Some((regions, same_outline)) = closed.pick(r) {
                return Some(PickedRegions {
                    regions: (regions.into_iter())
                        .map(|i| &self.profile.regions[i])
                        .collect(),
                    same_outline,
                });
            }
        }
        None
    }

    /// The gaps in the curves that `boundary` names, the newest first. A trim keeps the id on the
    /// piece at the start and adds the rest as a new curve, so that one comes later in the sketch
    /// and is not named. Curves the user drew in line look the same. Closing the gap between them
    /// too can lose a pick, not move it, since its region has to be in the sketch as it is.
    fn closings(&self, boundary: &[CurveFragmentKey]) -> Vec<Closing> {
        let named: HashSet<Uuid> = boundary
            .iter()
            .flat_map(|key| {
                let by = match key.start {
                    FragmentStart::Cut { by, .. } => Some(by),
                    FragmentStart::Own => None,
                };
                by.into_iter().chain([key.entity])
            })
            .collect();
        let mut own = named.clone();
        // Of curves ending at the same place the one of the pick was trimmed, or else the oldest.
        let before = |older: &[usize], own: &HashSet<Uuid>| {
            let of_pick = older.iter().find(|i| own.contains(&self.curves[**i].id));
            of_pick.or_else(|| older.first()).copied()
        };
        let mut cut_off = Vec::new();
        for (at, older) in self.older.iter().enumerate() {
            let id = self.curves[at].id;
            let of_pick = before(older, &own).is_some_and(|i| own.contains(&self.curves[i].id));
            if of_pick && !named.contains(&id) {
                own.insert(id);
                cut_off.push(at);
            }
        }
        if !self.meet(&own, &named) {
            return Vec::new();
        }
        let mut curves = self.curves.clone();
        let mut closings = Vec::new();
        for at in cut_off.into_iter().rev() {
            let Some(to) = before(&older(&curves, at), &own) else {
                break;
            };
            curves[to].geom = curves[to].geom.joined(&curves[at].geom);
            curves[at].trimmed = false;
            closings.push((at, to));
        }
        closings
    }

    /// Whether a curve of `own` that is not in `named` cuts one that is or is cut by it.
    fn meet(&self, own: &HashSet<Uuid>, named: &HashSet<Uuid>) -> bool {
        let cut_off = |id: &Uuid| own.contains(id) && !named.contains(id);
        self.profile.fragments.iter().any(|f| {
            f.starts.iter().any(|start| match start {
                FragmentStart::Cut { by, .. } => {
                    let entity = &f.key.entity;
                    cut_off(entity) && named.contains(by) || cut_off(by) && named.contains(entity)
                }
                FragmentStart::Own => false,
            })
        })
    }
}

impl Closed {
    fn new(profile: &Profile, sketch: &Sketch, curves: &[Curve], closings: &[Closing]) -> Self {
        let mut geoms: Vec<Option<EntityGeom>> =
            curves.iter().map(|c| Some(c.geom.clone())).collect();
        for &(at, to) in closings {
            let rest = geoms[at].take();
            let curve = geoms[to].take();
            geoms[to] = curve.zip(rest).map(|(curve, rest)| curve.joined(&rest));
        }
        let geoms: Vec<(Uuid, EntityGeom)> = (curves.iter().zip(geoms))
            .filter_map(|(curve, geom)| Some((curve.id, geom?)))
            .collect();
        let nowhere = ProfileVertex {
            point: None,
            ordinal: 0,
        };
        let named = cut_curves(sketch, &geoms, |_| |_| nowhere);
        let mut spans = Spans::default();
        for fragment in &named {
            spans.push(curve_samples(&fragment.curve));
        }
        let mut renames: HashMap<CurveFragmentKey, CurveFragmentKey> = HashMap::new();
        let mut fragments = Vec::new();
        for fragment in &profile.fragments {
            let Some(i) = spans.find(curve_samples(&fragment.curve)) else {
                continue;
            };
            renames.insert(fragment.key, named[i].key);
            fragments.push(CurveFragment {
                start: fragment.start,
                end: fragment.end,
                curve: fragment.curve.clone(),
                ..named[i].clone()
            });
        }
        let (regions, at) = (profile.regions.iter().enumerate())
            .filter_map(|(i, region)| Some((renamed(region, &renames)?, i)))
            .unzip();
        Self {
            profile: Profile {
                fragments,
                regions,
                too_large: profile.too_large,
                texts: profile.texts.clone(),
            },
            regions: at,
        }
    }

    /// The regions `r` has here while every stored piece of it bounds one of them, and whether
    /// they are one region with the stored outline.
    fn pick(&self, r: &RegionRef) -> Option<(Vec<usize>, bool)> {
        let profile = &self.profile;
        let stored = &r.key.boundary;
        let stands = |key: &CurveFragmentKey, bounds: &dyn Fn(&CurveFragmentKey) -> bool| {
            (profile.fragments.iter()).any(|f| profile.stands_for(f, key) && bounds(&f.key))
                || profile.held_whole_circle(stored, key.entity)
                    && profile.pieces(key.entity).all(|f| bounds(&f.key))
        };
        // Mostly a wall is gone altogether, which is cheaper to see.
        if !stored.iter().all(|key| stands(key, &|_| true)) {
            return None;
        }
        let covered = profile.covered_by(r);
        let bounds = |key: &CurveFragmentKey| covered.iter().any(|c| c.key.boundary.contains(key));
        if covered.is_empty() || !stored.iter().all(|key| stands(key, &bounds)) {
            return None;
        }
        let same = matches!(covered.as_slice(), [only] if profile.same_outline(&r.key, &only.key));
        let places = (covered.iter())
            .filter_map(|region| profile.regions.iter().position(|r| r.key == region.key));
        Some((places.map(|i| self.regions[i]).collect(), same))
    }
}

/// `region` with its walls named by `names`, `None` when one has no name there.
fn renamed(
    region: &ProfileRegion,
    names: &HashMap<CurveFragmentKey, CurveFragmentKey>,
) -> Option<ProfileRegion> {
    let mut region = region.clone();
    for key in &mut region.key.boundary {
        *key = *names.get(key)?;
    }
    region.key.boundary.sort_unstable();
    let loops = std::iter::once(&mut region.outer).chain(&mut region.holes);
    for (key, _) in loops.flat_map(|l| &mut l.fragments) {
        *key = *names.get(key)?;
    }
    Some(region)
}
