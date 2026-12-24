use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fillet {
    /// The radius of the first set of edges.
    pub radius: f64,
    /// The first set of edges.
    pub target: FilletTarget,
    /// Further sets of edges, each with its own radius.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_sets: Vec<RadiusSet>,
    /// Lets the radius of the first set change along its edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Box<EndRadius>>,
}

/// Edges a fillet rounds with a radius of their own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RadiusSet {
    pub id: Uuid,
    pub radius: f64,
    pub edges: Vec<TopoRef>,
    /// Lets the radius change along the edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Box<EndRadius>>,
}

/// The radius at the far end of a set's one chain of tangent edges.
/// The set's own radius holds at `start`, and between the ends it changes smoothly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndRadius {
    pub radius: f64,
    pub start: ChainEnd,
}

/// One end of a chain of tangent edges, told from the other by the way a face beside the chain runs.
///
/// The corners at both ends often lie between the same faces, so only a number given by position tells their names apart,
/// and an earlier edit can make the two trade it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChainEnd {
    /// An edge of the chain.
    pub edge: TopoRef,
    /// A face beside `edge`.
    pub face: TopoRef,
    /// Whether the chain runs through `edge` from this end the way the boundary of `face` does,
    /// with the inside of the face to its left seen from outside the body.
    pub along: bool,
    /// The corner at this end, a second witness.
    pub corner: TopoRef,
    /// Whether more than a number given by position tells the name of `corner` from that of the corner at the other end.
    pub named: bool,
}

impl ChainEnd {
    /// The references this end is found by.
    #[must_use]
    pub const fn references(&self) -> [&TopoRef; 3] {
        [&self.edge, &self.face, &self.corner]
    }

    /// The same references as [`Self::references`], mutable.
    pub const fn references_mut(&mut self) -> [&mut TopoRef; 3] {
        [&mut self.edge, &mut self.face, &mut self.corner]
    }
}

impl Eq for EndRadius {}

impl Hash for EndRadius {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.radius.to_bits().hash(state);
        self.start.hash(state);
    }
}

impl Eq for RadiusSet {}

impl Hash for RadiusSet {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.radius.to_bits().hash(state);
        self.edges.hash(state);
        self.end.hash(state);
    }
}

impl Eq for Fillet {}

impl Hash for Fillet {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.radius.to_bits().hash(state);
        self.target.hash(state);
        self.more_sets.hash(state);
        self.end.hash(state);
    }
}

impl Fillet {
    /// One set of edges with one radius.
    #[must_use]
    pub const fn new(radius: f64, target: FilletTarget) -> Self {
        Self {
            radius,
            target,
            more_sets: Vec::new(),
            end: None,
        }
    }

    /// The set with `id` among the further sets.
    #[must_use]
    pub fn set(&self, id: Uuid) -> Option<&RadiusSet> {
        self.more_sets.iter().find(|s| s.id == id)
    }

    fn set_mut(&mut self, id: Uuid) -> Option<&mut RadiusSet> {
        self.more_sets.iter_mut().find(|s| s.id == id)
    }

    /// The id of the set at `place`, `None` for the first, which has none.
    #[must_use]
    pub fn id_of_set(&self, place: usize) -> Option<Uuid> {
        self.more_sets.get(place.checked_sub(1)?).map(|s| s.id)
    }

    /// The end radius of the further set with id `set`, or of the first without one.
    #[must_use]
    pub fn end_of(&self, set: Option<Uuid>) -> Option<&EndRadius> {
        set.map_or(self.end.as_ref(), |id| self.set(id)?.end.as_ref())
            .map(AsRef::as_ref)
    }

    /// Where [`Self::end_of`] is stored, `None` without a set with this id.
    pub fn end_mut(&mut self, set: Option<Uuid>) -> Option<&mut Option<Box<EndRadius>>> {
        match set {
            None => Some(&mut self.end),
            Some(id) => self.set_mut(id).map(|s| &mut s.end),
        }
    }

    /// The end radii of every set.
    pub fn ends(&self) -> impl Iterator<Item = &EndRadius> {
        self.end
            .iter()
            .chain(self.more_sets.iter().filter_map(|s| s.end.as_ref()))
            .map(AsRef::as_ref)
    }

    /// The picked edges of every set.
    pub fn edges(&self) -> impl Iterator<Item = &TopoRef> {
        let first = match &self.target {
            FilletTarget::Edges(edges) => edges.as_slice(),
            FilletTarget::WholeBody | FilletTarget::Face(_) => &[],
        };
        first
            .iter()
            .chain(self.more_sets.iter().flat_map(|s| &s.edges))
    }

    /// The picked edges of the set at `place`, counting the first set as 0. `None` without that set or when the first is no edge list.
    #[must_use]
    pub fn edges_of_set(&self, place: usize) -> Option<&[TopoRef]> {
        match (place.checked_sub(1), &self.target) {
            (Some(further), _) => self.more_sets.get(further).map(|s| s.edges.as_slice()),
            (None, FilletTarget::Edges(edges)) => Some(edges),
            (None, FilletTarget::WholeBody | FilletTarget::Face(_)) => None,
        }
    }

    /// The picked edges of every set but the one at `place`, counting the first set as 0.
    pub fn picks_beside(&self, place: usize) -> impl Iterator<Item = &TopoRef> {
        (0..=self.more_sets.len())
            .filter(move |other| *other != place)
            .filter_map(|other| self.edges_of_set(other))
            .flatten()
    }

    /// A chamfer of the same edges with the radius as its distance, `None` for more than one radius or a target a chamfer can't hold.
    #[must_use]
    pub fn to_chamfer(&self) -> Option<crate::operation::chamfer::Chamfer> {
        let FilletTarget::Edges(edges) = &self.target else {
            return None;
        };
        if !self.more_sets.is_empty() || self.end.is_some() {
            return None;
        }
        Some(crate::operation::chamfer::Chamfer::new(
            self.radius,
            crate::operation::chamfer::ChamferTarget::Edges(edges.clone()),
        ))
    }
}

impl Default for Fillet {
    fn default() -> Self {
        // No target yet: a freshly added fillet stays inert until the user
        // picks edges, so the pickable edges remain the upstream ones.
        Self::new(0.1, FilletTarget::Edges(Vec::new()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FilletTarget {
    WholeBody,
    /// All edges of the referenced face. Boxed: a face reference dwarfs the other variants.
    Face(Box<TopoRef>),
    Edges(Vec<TopoRef>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FilletChange {
    SetRadius(f64),
    SetTarget(FilletTarget),
    /// Adds a further set at the end, ignored when its id is taken.
    AddSet(RadiusSet),
    RemoveSet(Uuid),
    SetRadiusOf {
        set: Uuid,
        radius: f64,
    },
    SetEdgesOf {
        set: Uuid,
        edges: Vec<TopoRef>,
    },
    /// Lets the radius of the set with this id, or of the first, change along its edge, or holds it constant again.
    SetEnd {
        set: Option<Uuid>,
        end: Option<Box<EndRadius>>,
    },
    /// Ignored for a set with one radius.
    SetEndRadius {
        set: Option<Uuid>,
        radius: f64,
    },
}

impl Eq for FilletChange {}

impl Hash for FilletChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetRadius(r) => {
                0u8.hash(state);
                r.to_bits().hash(state);
            }
            Self::SetTarget(t) => {
                1u8.hash(state);
                t.hash(state);
            }
            Self::AddSet(set) => {
                2u8.hash(state);
                set.hash(state);
            }
            Self::RemoveSet(set) => {
                3u8.hash(state);
                set.hash(state);
            }
            Self::SetRadiusOf { set, radius } => {
                4u8.hash(state);
                set.hash(state);
                radius.to_bits().hash(state);
            }
            Self::SetEdgesOf { set, edges } => {
                5u8.hash(state);
                set.hash(state);
                edges.hash(state);
            }
            Self::SetEnd { set, end } => {
                6u8.hash(state);
                set.hash(state);
                end.hash(state);
            }
            Self::SetEndRadius { set, radius } => {
                7u8.hash(state);
                set.hash(state);
                radius.to_bits().hash(state);
            }
        }
    }
}

impl crate::operation::Operation for Fillet {
    type Change = FilletChange;

    fn apply_change(&mut self, change: FilletChange) {
        match change {
            FilletChange::SetRadius(r) => self.radius = r,
            FilletChange::SetTarget(t) => self.target = t,
            FilletChange::AddSet(set) => {
                if self.set(set.id).is_none() {
                    self.more_sets.push(set);
                }
            }
            FilletChange::RemoveSet(id) => self.more_sets.retain(|s| s.id != id),
            FilletChange::SetRadiusOf { set, radius } => {
                if let Some(set) = self.set_mut(set) {
                    set.radius = radius;
                }
            }
            FilletChange::SetEdgesOf { set, edges } => {
                if let Some(set) = self.set_mut(set) {
                    set.edges = edges;
                }
            }
            FilletChange::SetEnd { set, end } => {
                if let Some(slot) = self.end_mut(set) {
                    *slot = end;
                }
            }
            FilletChange::SetEndRadius { set, radius } => {
                if let Some(end) = self.end_mut(set).and_then(Option::as_mut) {
                    end.radius = radius;
                }
            }
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<FilletChange> {
        let mut changes = vec![];
        if self.radius.to_bits() != target.radius.to_bits() {
            changes.push(FilletChange::SetRadius(target.radius));
        }
        if self.target != target.target {
            changes.push(FilletChange::SetTarget(target.target.clone()));
        }
        changes.extend(end_change(None, self.end.as_deref(), target.end.as_deref()));
        for gone in self.more_sets.iter().filter(|s| target.set(s.id).is_none()) {
            changes.push(FilletChange::RemoveSet(gone.id));
        }
        for set in &target.more_sets {
            let Some(was) = self.set(set.id) else {
                changes.push(FilletChange::AddSet(set.clone()));
                continue;
            };
            if was.radius.to_bits() != set.radius.to_bits() {
                changes.push(FilletChange::SetRadiusOf {
                    set: set.id,
                    radius: set.radius,
                });
            }
            if was.edges != set.edges {
                changes.push(FilletChange::SetEdgesOf {
                    set: set.id,
                    edges: set.edges.clone(),
                });
            }
            changes.extend(end_change(
                Some(set.id),
                was.end.as_deref(),
                set.end.as_deref(),
            ));
        }
        changes
    }
}

/// The change taking the end radius of `set` from `was` to `target`, `None` when they are alike.
fn end_change(
    set: Option<Uuid>,
    was: Option<&EndRadius>,
    target: Option<&EndRadius>,
) -> Option<FilletChange> {
    match (was, target) {
        (Some(was), Some(target)) if was.start == target.start => (was.radius.to_bits()
            != target.radius.to_bits())
        .then_some(FilletChange::SetEndRadius {
            set,
            radius: target.radius,
        }),
        (None, None) => None,
        (_, target) => Some(FilletChange::SetEnd {
            set,
            end: target.cloned().map(Box::new),
        }),
    }
}

impl FilletChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetRadius(_) | Self::SetRadiusOf { .. } | Self::SetEndRadius { .. } => {
                "Set radius"
            }
            Self::SetEnd { end: Some(_), .. } => "Change radius along edge",
            Self::SetEnd { end: None, .. } => "Use one radius",
            Self::SetTarget(_) | Self::SetEdgesOf { .. } => "Set target",
            Self::AddSet(_) => "Add radius",
            Self::RemoveSet(_) => "Remove radius",
        }
    }

    /// Whether this edit replaces the value `earlier` set.
    /// Going back to one radius drops what the end radius was typed as, so a new end radius after it does not replace it.
    #[must_use]
    pub fn sets_same_field(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetRadius(_), Self::SetRadius(_)) | (Self::SetTarget(_), Self::SetTarget(_)) => {
                true
            }
            (Self::SetEnd { end: Some(_), .. }, Self::SetEnd { end: None, .. }) => false,
            (Self::SetRadiusOf { set: a, .. }, Self::SetRadiusOf { set: b, .. })
            | (Self::SetEdgesOf { set: a, .. }, Self::SetEdgesOf { set: b, .. }) => a == b,
            (Self::SetEndRadius { set: a, .. }, Self::SetEndRadius { set: b, .. })
            | (Self::SetEnd { set: a, .. }, Self::SetEnd { set: b, .. }) => a == b,
            _ => false,
        }
    }
}
