//! Finding region picks in a sketch as it is now.

use super::trim_gaps::TrimGaps;
use super::{Profile, ProfileRegion, RegionRef};
use crate::operation::sketch::Sketch;
use crate::operation::sketch_pattern::CopyPick;
use crate::topo::name::{CurveFragmentKey, RegionKey};
use uuid::Uuid;

/// The regions a pick covers now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickedRegions<'a> {
    /// None for a copy that a pattern the pick follows no longer makes.
    pub regions: Vec<&'a ProfileRegion>,
    /// Whether they are what was picked, not regions found again whose outline changed.
    pub same_outline: bool,
}

/// Looks up region picks in one sketch, sharing what they need of it.
pub struct RegionLookup<'a, 's> {
    profile: &'a Profile,
    sketch: &'s Sketch,
    gaps: Option<TrimGaps<'a, 's>>,
}

impl<'a, 's> RegionLookup<'a, 's> {
    /// Looks in `profile`, the one of `sketch`.
    #[must_use]
    pub const fn new(profile: &'a Profile, sketch: &'s Sketch) -> Self {
        Self {
            profile,
            sketch,
            gaps: None,
        }
    }

    /// The letters `r` picks, a pick of `text`, with those of its copies when it follows a pattern.
    fn letters(&self, r: &RegionRef, text: Uuid) -> Option<PickedRegions<'a>> {
        let texts: Vec<Uuid> = match self.sketch.copy_pick(r, std::iter::empty()) {
            Some(CopyPick::Family { all, .. }) => {
                all.iter().flatten().map(|key| key.entity).collect()
            }
            Some(CopyPick::Dropped) => Vec::new(),
            Some(CopyPick::Gone) => return None,
            None => {
                self.sketch.text(text)?;
                vec![text]
            }
        };
        let picked = self
            .profile
            .texts
            .iter()
            .filter(|t| texts.contains(&t.text));
        Some(PickedRegions {
            regions: picked.flat_map(|t| &t.letters.regions).collect(),
            same_outline: true,
        })
    }

    /// The current members of a sketch pattern followed by a region pick.
    ///
    /// Reports each missing boundary to `missing`, including those of copies
    /// added since the pick. A reduced count leaves those copies out entirely.
    /// Unlike [`Self::pick`], this still returns surviving members when the
    /// picked member itself is missing, as the modeling walk does.
    ///
    /// Returns `None` for text or when the pick no longer identifies a family.
    pub fn followed_regions(
        &self,
        r: &RegionRef,
        mut missing: impl FnMut(Vec<CurveFragmentKey>),
    ) -> Option<PickedRegions<'a>> {
        if r.key.text().is_some() || !r.pattern?.follows {
            return None;
        }
        let keys = self.profile.regions.iter().map(|reg| &reg.key);
        let CopyPick::Family { all, .. } = self.sketch.copy_pick(&r.sought(), keys)? else {
            return None;
        };
        let regions = all
            .into_iter()
            .filter_map(|boundary| {
                let hit = self
                    .profile
                    .regions
                    .iter()
                    .find(|reg| reg.key.boundary == boundary);
                if hit.is_none() {
                    missing(boundary);
                }
                hit
            })
            .collect();
        Some(PickedRegions {
            regions,
            same_outline: true,
        })
    }

    /// The regions `r` picks, the ones a step building it uses. `None` when the pick is lost.
    pub fn pick(&mut self, r: &RegionRef) -> Option<PickedRegions<'a>> {
        if let Some(text) = r.key.text() {
            return self.letters(r, text);
        }
        let r = &*r.sought();
        let (profile, sketch) = (self.profile, self.sketch);
        let as_picked = |regions| PickedRegions {
            regions,
            same_outline: true,
        };
        let keys = || profile.regions.iter().map(|reg| &reg.key);
        match sketch.copy_pick(r, keys()) {
            Some(CopyPick::Family { own, all }) => {
                let bounded =
                    |by: &Vec<_>| profile.regions.iter().find(|reg| reg.key.boundary == *by);
                bounded(&own)?;
                return Some(as_picked(all.iter().filter_map(bounded).collect()));
            }
            Some(CopyPick::Dropped) => return Some(as_picked(Vec::new())),
            Some(CopyPick::Gone) => return None,
            None => {}
        }
        let keyed = |key: &RegionKey| profile.regions.iter().find(|reg| reg.key == *key);
        let region = keyed(&r.key)
            .or_else(|| sketch.following_polygon(&r.key, keys()).and_then(keyed))
            .or_else(|| profile.traced_region(sketch, r));
        if let Some(region) = region {
            return Some(as_picked(vec![region]));
        }
        let outlined = |reg: &ProfileRegion| profile.same_outline(&r.key, &reg.key);
        if r.must_keep_half {
            let gaps = self
                .gaps
                .get_or_insert_with(|| TrimGaps::new(profile, sketch));
            if let Some(picked) = gaps.pick(r) {
                return Some(picked);
            }
        }
        let regions = profile
            .around_removed_copies(sketch, r)
            .unwrap_or_else(|| profile.covered_by(r));
        if regions.is_empty() {
            return Some(PickedRegions {
                regions: vec![profile.drawn_again(r)?],
                same_outline: false,
            });
        }
        Some(PickedRegions {
            same_outline: matches!(regions.as_slice(), [only] if outlined(only)),
            regions,
        })
    }
}
