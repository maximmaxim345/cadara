//! Sweep steps: sweep profile regions along a chain of path entities.

use super::extrude::{ExtrudeMode, RegionSelection};
use crate::topo::name::TopoRef;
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
    /// The curves swept along when they are not all in one sketch, read instead of
    /// `path_sketch` and `path` unless empty.
    #[serde(default, skip_serializing_if = "is_default")]
    pub along: Vec<PathCurve>,
    /// A round profile across the start of the path, swept instead of `regions` and without the
    /// options from `orientation` to `guide`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub round: Option<RoundProfile>,
    /// `None` sweeps along the whole path.
    #[serde(default, skip_serializing_if = "is_default")]
    pub part: Option<SweepPart>,
}

/// The part of a path a sweep runs along, from the path's start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SweepPart {
    pub length: PartLength,
    /// Runs from the other end of the path, or the other way around a closed one.
    pub flipped: bool,
    /// The end of the path the part runs from unless `flipped`, so an earlier change leaves the
    /// part where it is. Without it, or once the path no longer ends there, the names of the
    /// path's ends decide.
    #[serde(default, skip_serializing_if = "is_default")]
    pub start: Option<PathEnd>,
}

/// An end of one curve of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PathEnd {
    /// The sketch curve, or the `id` of [`PathCurve::Edge`].
    pub curve: Uuid,
    /// The end the curve was drawn toward.
    pub last: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PartLength {
    /// Millimeters along the path.
    Distance(f64),
    /// Percent of the path's length.
    Share(f64),
}

impl PartLength {
    /// The length along a path of `total` millimeters.
    #[must_use]
    pub fn of(self, total: f64) -> f64 {
        match self {
            Self::Distance(length) => length,
            Self::Share(percent) => total * (percent / 100.0),
        }
    }
}

impl Eq for SweepPart {}

impl Hash for SweepPart {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(&self.length).hash(state);
        let (PartLength::Distance(value) | PartLength::Share(value)) = self.length;
        value.to_bits().hash(state);
        self.flipped.hash(state);
        self.start.hash(state);
    }
}

/// The section of a rod, or of a tube with a `wall`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RoundProfile {
    pub diameter: f64,
    /// How thick the wall of a tube is, inward from `diameter`. `None` for a full rod.
    pub wall: Option<f64>,
}

impl RoundProfile {
    /// The wall a rod gets when it turns into a tube.
    #[must_use]
    pub const fn default_wall(&self) -> f64 {
        (self.diameter / 4.0).min(1.0)
    }
}

impl Default for RoundProfile {
    fn default() -> Self {
        Self {
            diameter: 10.0,
            wall: None,
        }
    }
}

impl Eq for RoundProfile {}

impl Hash for RoundProfile {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.diameter.to_bits().hash(state);
        self.wall.map(f64::to_bits).hash(state);
    }
}

/// One curve of a sweep path that is not all in one sketch.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PathCurve {
    Sketch {
        sketch: Uuid,
        curve: Uuid,
    },
    /// An edge of the body the sweep builds on. `id` names the faces swept along it and stays
    /// when the edge is picked again.
    Edge {
        id: Uuid,
        reference: Box<TopoRef>,
    },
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
    /// Scales from the end of the path at the profile, which keeps its size there, as every guide picked since does. One
    /// saved without it scales from the first end of the path and keeps the size it had.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scales_from_profile: bool,
}

impl SweepGuide {
    /// A guide rail still to be picked.
    #[must_use]
    pub fn new() -> Self {
        Self {
            scales_from_profile: true,
            ..Self::default()
        }
    }
}

impl Sweep {
    /// The curves swept along, however they are saved.
    #[must_use]
    pub fn path_curves(&self) -> Vec<PathCurve> {
        if !self.along.is_empty() {
            return self.along.clone();
        }
        self.path
            .iter()
            .map(|curve| PathCurve::Sketch {
                sketch: self.path_sketch,
                curve: *curve,
            })
            .collect()
    }

    /// Sweeps along `curves`, saved in `path` when they are all in one sketch and in `along` otherwise.
    pub fn set_path_curves(&mut self, curves: Vec<PathCurve>) {
        let mut only: Option<Uuid> = None;
        let own: Option<Vec<Uuid>> = curves
            .iter()
            .map(|curve| match curve {
                PathCurve::Sketch { sketch, curve } if *only.get_or_insert(*sketch) == *sketch => {
                    Some(*curve)
                }
                _ => None,
            })
            .collect();
        if let Some(path) = own {
            self.path_sketch = only.unwrap_or(self.path_sketch);
            self.path = path;
            self.along = Vec::new();
        } else {
            self.path = Vec::new();
            self.along = curves;
        }
    }

    /// How many curves the sweep runs along.
    #[must_use]
    pub const fn path_len(&self) -> usize {
        if self.along.is_empty() {
            self.path.len()
        } else {
            self.along.len()
        }
    }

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
        self.along.hash(state);
        self.round.hash(state);
        self.part.hash(state);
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
            along: Vec::new(),
            round: None,
            part: None,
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
    SetAlong(Vec<PathCurve>),
    SetRound(Option<RoundProfile>),
    SetPart(Option<SweepPart>),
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
            Self::SetAlong(along) => along.hash(state),
            Self::SetRound(round) => round.hash(state),
            Self::SetPart(part) => part.hash(state),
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
            SweepChange::SetAlong(along) => self.along = along,
            SweepChange::SetRound(round) => self.round = round,
            SweepChange::SetPart(part) => self.part = part,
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
        if self.along != target.along {
            changes.push(SweepChange::SetAlong(target.along.clone()));
        }
        if self.round != target.round {
            changes.push(SweepChange::SetRound(target.round));
        }
        if self.part != target.part {
            changes.push(SweepChange::SetPart(target.part));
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
            Self::SetPath(_) | Self::SetAlong(_) => "Set path",
            Self::SetChain(_) => "Set chain selection",
            Self::SetMode(_) => "Set operation",
            Self::SetOrientation(_) => "Set orientation",
            Self::SetTwist(_) => "Set twist",
            Self::SetTaper(_) => "Set taper",
            Self::SetGuide(_) => "Set guide rail",
            Self::SetRound(_) => "Set round profile",
            Self::SetPart(_) => "Set extent",
        }
    }
}
