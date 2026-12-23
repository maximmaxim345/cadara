//! Sweep steps: sweep profile regions along a chain of path entities.

use super::extrude::{ExtrudeMode, RegionSelection};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sweep {
    pub profile_sketch: Uuid,
    pub regions: RegionSelection,
    pub path_sketch: Uuid,
    /// Sketch entities swept along, in the path sketch, joined end to end. Empty until picked.
    pub path: Vec<Uuid>,
    /// Whether a click in the Path field picks the clicked curve's whole tangent chain.
    #[serde(default = "picks_chains")]
    pub chain: bool,
    pub mode: ExtrudeMode,
    /// Names the cap on the profile's plane the start, else the cap where the path starts, as a sweep saved without this field does.
    #[serde(default)]
    pub start_on_profile: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub orientation: SweepOrientation,
    /// Turn about the path from the profile to the path's far end, in radians.
    /// Perpendicular sweeps only.
    #[serde(default, skip_serializing_if = "is_default")]
    pub twist: f64,
    /// Angle the profile grows at along the path, in radians, negative shrinks.
    #[serde(default, skip_serializing_if = "is_default")]
    pub taper: f64,
    /// `None` sweeps along the path alone.
    #[serde(default, skip_serializing_if = "is_default")]
    pub guide: Option<SweepGuide>,
}

/// How a sweep's profile keeps its orientation along the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SweepOrientation {
    /// Turns with the path.
    #[default]
    Perpendicular,
    /// Keeps the orientation it was drawn in.
    Parallel,
}

/// Sketch curves of one sketch, end to end. Empty until picked.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct CurveChain {
    pub sketch: Uuid,
    pub curves: Vec<Uuid>,
}

impl CurveChain {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.curves.is_empty()
    }
}

/// A rail the profile turns toward along the path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct SweepGuide {
    pub rail: CurveChain,
    /// Scales the profile to keep touching the rail.
    pub scale: bool,
}

impl Sweep {
    /// Whether the sweep needs more than a plain pipe along its path.
    #[must_use]
    pub fn has_options(&self) -> bool {
        self.guide.is_some()
            || self.orientation == SweepOrientation::Parallel
            || self.twist != 0.0
            || self.taper != 0.0
    }
}

impl Eq for Sweep {}

impl Hash for Sweep {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.profile_sketch.hash(state);
        self.regions.hash(state);
        self.path_sketch.hash(state);
        self.path.hash(state);
        self.chain.hash(state);
        self.mode.hash(state);
        self.start_on_profile.hash(state);
        self.orientation.hash(state);
        self.twist.to_bits().hash(state);
        self.taper.to_bits().hash(state);
        self.guide.hash(state);
    }
}

impl Default for Sweep {
    fn default() -> Self {
        Self {
            profile_sketch: Uuid::nil(),
            regions: RegionSelection::All,
            path_sketch: Uuid::nil(),
            path: Vec::new(),
            chain: true,
            mode: ExtrudeMode::Add,
            start_on_profile: true,
            orientation: SweepOrientation::Perpendicular,
            twist: 0.0,
            taper: 0.0,
            guide: None,
        }
    }
}

const fn picks_chains() -> bool {
    true
}

/// Leaves an option at its default out of the saved step, so steps saved before it read the same.
pub(super) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SweepChange {
    SetProfileSketch(Uuid),
    SetRegions(RegionSelection),
    SetPathSketch(Uuid),
    SetPath(Vec<Uuid>),
    SetChain(bool),
    SetMode(ExtrudeMode),
    SetOrientation(SweepOrientation),
    SetTwist(f64),
    SetTaper(f64),
    SetGuide(Option<SweepGuide>),
}

impl Eq for SweepChange {}

impl Hash for SweepChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetProfileSketch(id) | Self::SetPathSketch(id) => id.hash(state),
            Self::SetRegions(r) => r.hash(state),
            Self::SetPath(path) => path.hash(state),
            Self::SetChain(chain) => chain.hash(state),
            Self::SetMode(m) => m.hash(state),
            Self::SetOrientation(o) => o.hash(state),
            Self::SetTwist(a) | Self::SetTaper(a) => a.to_bits().hash(state),
            Self::SetGuide(g) => g.hash(state),
        }
    }
}

impl crate::operation::Operation for Sweep {
    type Change = SweepChange;

    fn apply_change(&mut self, change: SweepChange) {
        match change {
            SweepChange::SetProfileSketch(id) => self.profile_sketch = id,
            SweepChange::SetRegions(r) => self.regions = r,
            SweepChange::SetPathSketch(id) => self.path_sketch = id,
            SweepChange::SetPath(path) => self.path = path,
            SweepChange::SetChain(chain) => self.chain = chain,
            SweepChange::SetMode(m) => self.mode = m,
            SweepChange::SetOrientation(o) => self.orientation = o,
            SweepChange::SetTwist(a) => self.twist = a,
            SweepChange::SetTaper(a) => self.taper = a,
            SweepChange::SetGuide(g) => self.guide = g,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<SweepChange> {
        let mut changes = vec![];
        if self.profile_sketch != target.profile_sketch {
            changes.push(SweepChange::SetProfileSketch(target.profile_sketch));
        }
        if self.regions != target.regions {
            changes.push(SweepChange::SetRegions(target.regions.clone()));
        }
        if self.path_sketch != target.path_sketch {
            changes.push(SweepChange::SetPathSketch(target.path_sketch));
        }
        if self.path != target.path {
            changes.push(SweepChange::SetPath(target.path.clone()));
        }
        if self.chain != target.chain {
            changes.push(SweepChange::SetChain(target.chain));
        }
        if self.mode != target.mode {
            changes.push(SweepChange::SetMode(target.mode));
        }
        if self.orientation != target.orientation {
            changes.push(SweepChange::SetOrientation(target.orientation));
        }
        if self.twist.to_bits() != target.twist.to_bits() {
            changes.push(SweepChange::SetTwist(target.twist));
        }
        if self.taper.to_bits() != target.taper.to_bits() {
            changes.push(SweepChange::SetTaper(target.taper));
        }
        if self.guide != target.guide {
            changes.push(SweepChange::SetGuide(target.guide.clone()));
        }
        changes
    }
}

impl SweepChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetProfileSketch(_) => "Set profile sketch",
            Self::SetRegions(_) => "Set regions",
            Self::SetPathSketch(_) => "Set path sketch",
            Self::SetPath(_) => "Set path",
            Self::SetChain(_) => "Set chain selection",
            Self::SetMode(_) => "Set mode",
            Self::SetOrientation(_) => "Set orientation",
            Self::SetTwist(_) => "Set twist",
            Self::SetTaper(_) => "Set taper",
            Self::SetGuide(_) => "Set guide rail",
        }
    }
}
