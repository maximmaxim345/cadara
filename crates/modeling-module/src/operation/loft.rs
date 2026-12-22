//! Loft steps: skin a solid through ordered section sketches of one region each, or of a point at either end.

use super::extrude::ExtrudeMode;
use super::sweep::CurveChain;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Loft {
    /// Section sketch step ids, in loft order.
    pub sections: Vec<Uuid>,
    pub mode: ExtrudeMode,
    /// Gives a New body its own copy of what it shares with another body, see
    /// [`Extrude::owns_faces`](super::extrude::Extrude::owns_faces).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owns_faces: bool,
    /// The transitions between the sections follow it, empty for none.
    #[serde(default, skip_serializing_if = "CurveChain::is_empty")]
    pub centerline: CurveChain,
    /// The sections that are a point instead of a region, empty for none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<LoftPoint>,
}

/// A sketch point the loft runs into, as its first or last section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LoftPoint {
    pub sketch: Uuid,
    pub point: Uuid,
}

impl Loft {
    /// The point the section of `sketch` is, `None` for a region.
    #[must_use]
    pub fn point_of(&self, sketch: Uuid) -> Option<Uuid> {
        self.points
            .iter()
            .find(|p| p.sketch == sketch)
            .map(|p| p.point)
    }

    /// How many of the sections are regions.
    #[must_use]
    pub fn region_count(&self) -> usize {
        self.sections
            .iter()
            .filter(|sketch| self.point_of(**sketch).is_none())
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LoftChange {
    SetSections(Vec<Uuid>),
    SetMode(ExtrudeMode),
    SetCenterline(CurveChain),
    SetOwnsFaces(bool),
    SetPoints(Vec<LoftPoint>),
}

impl crate::operation::Operation for Loft {
    type Change = LoftChange;

    fn apply_change(&mut self, change: LoftChange) {
        match change {
            LoftChange::SetSections(s) => self.sections = s,
            LoftChange::SetMode(m) => self.mode = m,
            LoftChange::SetCenterline(c) => self.centerline = c,
            LoftChange::SetOwnsFaces(owns) => self.owns_faces = owns,
            LoftChange::SetPoints(p) => self.points = p,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<LoftChange> {
        let mut changes = vec![];
        if self.sections != target.sections {
            changes.push(LoftChange::SetSections(target.sections.clone()));
        }
        if self.mode != target.mode {
            changes.push(LoftChange::SetMode(target.mode));
        }
        if self.centerline != target.centerline {
            changes.push(LoftChange::SetCenterline(target.centerline.clone()));
        }
        if self.owns_faces != target.owns_faces {
            changes.push(LoftChange::SetOwnsFaces(target.owns_faces));
        }
        if self.points != target.points {
            changes.push(LoftChange::SetPoints(target.points.clone()));
        }
        changes
    }
}

impl LoftChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetSections(_) | Self::SetPoints(_) => "Set sections",
            Self::SetMode(_) | Self::SetOwnsFaces(_) => "Set mode",
            Self::SetCenterline(_) => "Set centerline",
        }
    }
}
