//! Finding region picks in a sketch as it is now.

use super::trim_gaps::TrimGaps;
use super::{Profile, ProfileRegion, RegionRef};
use crate::operation::sketch::Sketch;
use crate::operation::sketch_pattern::CopyPick;
use crate::topo::name::RegionKey;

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

    /// The regions `r` picks, the ones a step building it uses. `None` when the pick is lost.
    pub fn pick(&mut self, r: &RegionRef) -> Option<PickedRegions<'a>> {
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
        (!regions.is_empty()).then(|| PickedRegions {
            same_outline: matches!(regions.as_slice(), [only] if outlined(only)),
            regions,
        })
    }
}
