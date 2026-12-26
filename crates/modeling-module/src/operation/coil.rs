//! Coil steps: a section swept along a helix around an axis, for springs and helical cuts.

use super::extrude::{ExtrudeMode, RegionSelection};
use super::pattern::Axis;
use nalgebra::{Point3, Vector3};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::f64::consts::TAU;
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// The most revolutions a coil builds, more than its field takes.
pub const MAX_TURNS: f64 = 1_000.0;

/// Which two of revolutions, pitch and height a coil is given by, with the one besides revolutions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum CoilSize {
    /// The height follows as revolutions times pitch.
    Pitch { pitch: f64 },
    /// The pitch follows as height divided by revolutions.
    Height { height: f64 },
}

impl Eq for CoilSize {}

impl Hash for CoilSize {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Pitch { pitch } => {
                0u8.hash(state);
                pitch.to_bits().hash(state);
            }
            Self::Height { height } => {
                1u8.hash(state);
                height.to_bits().hash(state);
            }
        }
    }
}

/// The shape a coil sweeps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CoilSection {
    #[default]
    Circle,
    /// Two sides along the axis and two across it.
    Square,
    /// The regions of [`Coil::profile`], where they are drawn.
    Sketch,
}

/// The sketch regions a coil sweeps under [`CoilSection::Sketch`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CoilProfile {
    pub sketch_id: Uuid,
    pub regions: RegionSelection,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Coil {
    /// `None` until picked.
    pub axis: Option<Axis>,
    /// The helix's diameter, to the center of the section, in mm.
    pub diameter: f64,
    pub revolutions: f64,
    pub size: CoilSize,
    pub section: CoilSection,
    /// The circle's diameter or the square's side, in mm.
    pub section_size: f64,
    pub mode: ExtrudeMode,
    /// Kept under every section, read only under [`CoilSection::Sketch`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<CoilProfile>,
}

impl Coil {
    /// The rise along the axis per turn, in mm.
    #[must_use]
    pub fn pitch(&self) -> f64 {
        match self.size {
            CoilSize::Pitch { pitch } => pitch,
            CoilSize::Height { height } => height / self.revolutions,
        }
    }

    /// The rise along the axis from the first section to the last, in mm.
    #[must_use]
    pub fn height(&self) -> f64 {
        match self.size {
            CoilSize::Pitch { pitch } => pitch * self.revolutions,
            CoilSize::Height { height } => height,
        }
    }

    /// Up to `count` points spread evenly through the coil that starts at `origin` reaching `out` and
    /// rises along `along`, each with its weight in the coil's volume.
    #[must_use]
    pub fn samples(
        &self,
        origin: Point3<f64>,
        along: Vector3<f64>,
        out: Vector3<f64>,
        count: u32,
    ) -> Vec<(Point3<f64>, f64)> {
        // The steps of a low discrepancy sequence that spreads points evenly through three dimensions.
        const STEPS: [f64; 3] = [
            0.819_172_513_396_164_4,
            0.671_043_606_703_789,
            0.549_700_477_901_970_1,
        ];
        let side = along.cross(&out);
        let radius = self.diameter / 2.0;
        let pitch = self.pitch();
        (1..=count)
            .filter_map(|n| {
                let [turns, away, up] =
                    STEPS.map(|step| math::mul_add(f64::from(n), step, 0.5).fract());
                let (away, up) = (
                    (away - 0.5) * self.section_size,
                    (up - 0.5) * self.section_size,
                );
                if self.section == CoilSection::Circle
                    && math::hypot(away, up) > self.section_size / 2.0
                {
                    return None;
                }
                let turns = turns * self.revolutions;
                let (sin, cos) = math::sin_cos(turns * TAU);
                let radial = out * cos + side * sin;
                let point =
                    origin + along * math::mul_add(pitch, turns, up) + radial * (radius + away);
                // A helical sweep stands for volume in proportion to the distance from its axis.
                Some((point, radius + away))
            })
            .collect()
    }

    /// The coil sized to wrap a circle of `diameter`: a section a tenth of it and a pitch a quarter of it.
    pub fn wrap(&mut self, diameter: f64) {
        self.diameter = diameter;
        self.section_size = diameter / 10.0;
        self.set_pitch(diameter / 4.0);
    }

    /// Sets the pitch, as the height for its revolutions when the coil is given by its height.
    pub fn set_pitch(&mut self, pitch: f64) {
        self.size = match self.size {
            CoilSize::Pitch { .. } => CoilSize::Pitch { pitch },
            CoilSize::Height { .. } => CoilSize::Height {
                height: pitch * self.revolutions,
            },
        };
    }
}

impl Eq for Coil {}

impl Hash for Coil {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.axis.hash(state);
        self.diameter.to_bits().hash(state);
        self.revolutions.to_bits().hash(state);
        self.size.hash(state);
        self.section.hash(state);
        self.section_size.to_bits().hash(state);
        self.mode.hash(state);
        if let Some(profile) = &self.profile {
            profile.hash(state);
        }
    }
}

impl Default for Coil {
    fn default() -> Self {
        Self {
            axis: None,
            diameter: 20.0,
            revolutions: 5.0,
            size: CoilSize::Pitch { pitch: 5.0 },
            section: CoilSection::Circle,
            section_size: 2.0,
            mode: ExtrudeMode::Add,
            profile: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CoilChange {
    SetAxis(Option<Axis>),
    SetDiameter(f64),
    SetRevolutions(f64),
    SetSize(CoilSize),
    SetSection(CoilSection),
    SetSectionSize(f64),
    SetMode(ExtrudeMode),
    SetProfile(Option<CoilProfile>),
}

impl Eq for CoilChange {}

impl Hash for CoilChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetAxis(axis) => axis.hash(state),
            Self::SetDiameter(v) | Self::SetRevolutions(v) | Self::SetSectionSize(v) => {
                v.to_bits().hash(state);
            }
            Self::SetSize(size) => size.hash(state),
            Self::SetSection(section) => section.hash(state),
            Self::SetMode(mode) => mode.hash(state),
            Self::SetProfile(profile) => profile.hash(state),
        }
    }
}

impl crate::operation::Operation for Coil {
    type Change = CoilChange;

    fn apply_change(&mut self, change: CoilChange) {
        match change {
            CoilChange::SetAxis(axis) => self.axis = axis,
            CoilChange::SetDiameter(v) => self.diameter = v,
            CoilChange::SetRevolutions(v) => self.revolutions = v,
            CoilChange::SetSize(size) => self.size = size,
            CoilChange::SetSection(section) => self.section = section,
            CoilChange::SetSectionSize(v) => self.section_size = v,
            CoilChange::SetMode(mode) => self.mode = mode,
            CoilChange::SetProfile(profile) => self.profile = profile,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<CoilChange> {
        let mut changes = vec![];
        if self.axis != target.axis {
            changes.push(CoilChange::SetAxis(target.axis.clone()));
        }
        if self.diameter.to_bits() != target.diameter.to_bits() {
            changes.push(CoilChange::SetDiameter(target.diameter));
        }
        if self.revolutions.to_bits() != target.revolutions.to_bits() {
            changes.push(CoilChange::SetRevolutions(target.revolutions));
        }
        if self.size != target.size {
            changes.push(CoilChange::SetSize(target.size));
        }
        if self.section != target.section {
            changes.push(CoilChange::SetSection(target.section));
        }
        if self.section_size.to_bits() != target.section_size.to_bits() {
            changes.push(CoilChange::SetSectionSize(target.section_size));
        }
        if self.mode != target.mode {
            changes.push(CoilChange::SetMode(target.mode));
        }
        if self.profile != target.profile {
            changes.push(CoilChange::SetProfile(target.profile.clone()));
        }
        changes
    }
}

impl CoilChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetAxis(_) => "Set axis",
            Self::SetDiameter(_) => "Set diameter",
            Self::SetRevolutions(_) => "Set revolutions",
            Self::SetSize(_) => "Set pitch or height",
            Self::SetSection(_) => "Set section",
            Self::SetSectionSize(_) => "Set section size",
            Self::SetMode(_) => "Set operation",
            Self::SetProfile(_) => "Set profile",
        }
    }

    /// Whether this edit replaces the value `earlier` set.
    /// Switching what sizes the coil or its section drops typed expressions, so switching back does not replace it.
    #[must_use]
    pub fn sets_same_field(&self, earlier: &Self) -> bool {
        use std::mem::discriminant as kind;
        match (self, earlier) {
            (Self::SetSize(a), Self::SetSize(b)) => kind(a) == kind(b),
            (Self::SetSection(a), Self::SetSection(b)) => a == b,
            _ => kind(self) == kind(earlier),
        }
    }
}
