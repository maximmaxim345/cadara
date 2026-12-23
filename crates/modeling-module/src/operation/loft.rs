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
    /// Runs on from the last section to the first and makes a ring without ends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    /// Joins the right corners also where the sections face far apart, which every loft made since
    /// does. One saved without it keeps the shape it had.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follows_turns: bool,
}

/// A sketch point the loft runs into, as its first or last section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LoftPoint {
    pub sketch: Uuid,
    pub point: Uuid,
}

impl Loft {
    /// A loft of a new step.
    #[must_use]
    pub fn new() -> Self {
        Self {
            follows_turns: true,
            ..Self::default()
        }
    }

    /// The point the section of `sketch` is, `None` for a region.
    #[must_use]
    pub fn point_of(&self, sketch: Uuid) -> Option<Uuid> {
        self.points
            .iter()
            .find(|p| p.sketch == sketch)
            .map(|p| p.point)
    }

    /// Whether it is to close around fewer than the three sections a ring needs.
    #[must_use]
    pub const fn closes_too_few(&self) -> bool {
        self.closed && self.centerline.curves.is_empty() && self.sections.len() < 3
    }

    /// The sections with the one at `from` put at `to`, `None` where that puts one more point between two others.
    #[must_use]
    pub fn reordered(&self, from: usize, to: usize) -> Option<Vec<Uuid>> {
        let mut sections = self.sections.clone();
        if from.max(to) >= sections.len() {
            return None;
        }
        let moved = sections.remove(from);
        sections.insert(to, moved);
        let between = |order: &[Uuid]| {
            let inner = order.iter().skip(1).take(order.len().saturating_sub(2));
            inner.filter(|id| self.point_of(**id).is_some()).count()
        };
        (between(&sections) <= between(&self.sections)).then_some(sections)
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
    SetClosed(bool),
    SetFollowsTurns(bool),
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
            LoftChange::SetClosed(closed) => self.closed = closed,
            LoftChange::SetFollowsTurns(follows) => self.follows_turns = follows,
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
        if self.closed != target.closed {
            changes.push(LoftChange::SetClosed(target.closed));
        }
        if self.follows_turns != target.follows_turns {
            changes.push(LoftChange::SetFollowsTurns(target.follows_turns));
        }
        changes
    }
}

impl LoftChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetSections(_) | Self::SetPoints(_) | Self::SetFollowsTurns(_) => "Set sections",
            Self::SetMode(_) | Self::SetOwnsFaces(_) => "Set mode",
            Self::SetCenterline(_) => "Set centerline",
            Self::SetClosed(true) => "Close loft",
            Self::SetClosed(false) => "Open loft",
        }
    }
}
