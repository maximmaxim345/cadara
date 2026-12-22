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
}

/// Edges a fillet rounds with a radius of their own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RadiusSet {
    pub id: Uuid,
    pub radius: f64,
    pub edges: Vec<TopoRef>,
}

impl Eq for RadiusSet {}

impl Hash for RadiusSet {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.radius.to_bits().hash(state);
        self.edges.hash(state);
    }
}

impl Eq for Fillet {}

impl Hash for Fillet {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.radius.to_bits().hash(state);
        self.target.hash(state);
        self.more_sets.hash(state);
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

    /// A chamfer of the same edges with the radius as its distance, `None` for several radii or a target a chamfer can't hold.
    #[must_use]
    pub fn to_chamfer(&self) -> Option<crate::operation::chamfer::Chamfer> {
        let FilletTarget::Edges(edges) = &self.target else {
            return None;
        };
        if !self.more_sets.is_empty() {
            return None;
        }
        Some(crate::operation::chamfer::Chamfer {
            distance: self.radius,
            target: crate::operation::chamfer::ChamferTarget::Edges(edges.clone()),
        })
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
        }
        changes
    }
}

impl FilletChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetRadius(_) | Self::SetRadiusOf { .. } => "Set radius",
            Self::SetTarget(_) | Self::SetEdgesOf { .. } => "Set target",
            Self::AddSet(_) => "Add radius",
            Self::RemoveSet(_) => "Remove radius",
        }
    }

    /// Whether this edit replaces the value `earlier` set.
    #[must_use]
    pub fn sets_same_field(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetRadius(_), Self::SetRadius(_)) | (Self::SetTarget(_), Self::SetTarget(_)) => {
                true
            }
            (Self::SetRadiusOf { set: a, .. }, Self::SetRadiusOf { set: b, .. })
            | (Self::SetEdgesOf { set: a, .. }, Self::SetEdgesOf { set: b, .. }) => a == b,
            _ => false,
        }
    }
}
