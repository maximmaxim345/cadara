//! Exploded views: named lists of steps that move parts apart along straight lines, over
//! where the joints put them.

use nalgebra::{Isometry3, Vector3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// A named way of showing the parts apart. It never changes where a part is placed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Explosion {
    pub id: Uuid,
    pub name: String,
    /// In the order the parts move, which changes no end position.
    pub steps: Vec<ExplodeStep>,
    /// Lines show the way each part took.
    pub trails: bool,
}

/// Parts moving together along one line, on top of the steps before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExplodeStep {
    pub id: Uuid,
    /// The placed parts that move, those gone from the assembly included.
    pub instances: BTreeSet<Uuid>,
    pub along: Along,
    /// In millimeters, against `along` when negative.
    pub distance: f64,
}

/// A direction in the frame of the placed part `of`, which it turns with, or of the assembly.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Along {
    pub of: Option<Uuid>,
    pub direction: [f64; 3],
}

impl Eq for ExplodeStep {}

impl Hash for ExplodeStep {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.instances.hash(state);
        self.along.hash(state);
        self.distance.to_bits().hash(state);
    }
}

impl Eq for Along {}

impl Hash for Along {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.of.hash(state);
        for c in self.direction {
            c.to_bits().hash(state);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExplosionChange {
    Rename(String),
    /// Sets the whole list, so of two edits made at once the later one wins whole.
    SetSteps(Vec<ExplodeStep>),
    SetTrails(bool),
}

/// The exploded view a tab shows its parts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Exploded {
    pub explosion: Uuid,
    /// The last step shown, `None` for all of them.
    pub until: Option<Uuid>,
}

/// Why a step moves nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StepProblem {
    #[error("Its parts are gone.")]
    PartsGone,
    #[error("The part this direction follows is gone.")]
    DirectionGone,
}

/// Where each placed part stands when put together.
pub type Places = BTreeMap<Uuid, Isometry3<f64>>;

/// Per part an exploded view moves, how far it is from where it stands at the start, at each
/// corner and at the end of its way.
pub type Trails = BTreeMap<Uuid, Vec<Vector3<f64>>>;

impl Along {
    /// Along `direction` of the assembly.
    #[must_use]
    pub const fn of_assembly(direction: [f64; 3]) -> Self {
        Self {
            of: None,
            direction,
        }
    }

    /// `direction` of the assembly kept in the frame of `part`, which stands at `place`.
    #[must_use]
    pub fn of_part(part: Uuid, place: &Isometry3<f64>, direction: Vector3<f64>) -> Self {
        Self {
            of: Some(part),
            direction: (place.rotation.inverse() * direction).into(),
        }
    }

    /// The unit direction in the assembly, `None` when the part it follows is not among
    /// `places` or it has no length.
    #[must_use]
    pub fn direction(&self, places: &Places) -> Option<Vector3<f64>> {
        let own = Vector3::from(self.direction);
        let turned = match self.of {
            None => own,
            Some(part) => places.get(&part)?.rotation * own,
        };
        turned
            .try_normalize(1e-9)
            .filter(|d| d.iter().all(|c| c.is_finite()))
    }

    /// The same line run the other way.
    #[must_use]
    pub fn flipped(self) -> Self {
        Self {
            direction: self.direction.map(|c| -c),
            ..self
        }
    }
}

impl ExplodeStep {
    /// How far the step moves its parts, `None` when it moves nothing.
    #[must_use]
    pub fn shift(&self, places: &Places) -> Option<Vector3<f64>> {
        self.distance.is_finite().then_some(())?;
        Some(self.along.direction(places)? * self.distance)
    }

    /// Why the step moves nothing in an assembly holding the parts `placed` knows.
    #[must_use]
    pub fn problem(&self, placed: impl Fn(Uuid) -> bool) -> Option<StepProblem> {
        if !self.instances.is_empty() && !self.instances.iter().any(|id| placed(*id)) {
            return Some(StepProblem::PartsGone);
        }
        self.along
            .of
            .is_some_and(|part| !placed(part))
            .then_some(StepProblem::DirectionGone)
    }

    /// Whether the step moves parts some distance, wherever they are.
    #[must_use]
    pub fn moves(&self) -> bool {
        !self.instances.is_empty() && self.distance != 0.0
    }
}

/// Whether a move by `next` goes on straight ahead after one by `last`.
fn runs_on(last: &Vector3<f64>, next: &Vector3<f64>) -> bool {
    let turn = last.cross(next).norm_squared();
    last.dot(next) > 0.0 && turn < 1e-12 * last.norm_squared() * next.norm_squared()
}

impl Explosion {
    pub fn apply_change(&mut self, change: ExplosionChange) {
        match change {
            ExplosionChange::Rename(name) => self.name = name,
            ExplosionChange::SetSteps(steps) => self.steps = steps,
            ExplosionChange::SetTrails(trails) => self.trails = trails,
        }
    }

    /// How far each part of `places` moves with the steps up to `until`, which parts that
    /// stay are not among.
    #[must_use]
    pub fn shifts(&self, places: &Places, until: Option<Uuid>) -> BTreeMap<Uuid, Vector3<f64>> {
        let mut shifts = BTreeMap::new();
        for step in &self.steps {
            if let Some(shift) = step.shift(places) {
                for part in step.instances.iter().filter(|id| places.contains_key(id)) {
                    *shifts.entry(*part).or_insert_with(Vector3::zeros) += shift;
                }
            }
            if Some(step.id) == until {
                break;
            }
        }
        shifts.retain(|_, shift| *shift != Vector3::zeros());
        shifts
    }

    /// The way each part of `places` that moves takes over all steps.
    #[must_use]
    pub fn trails(&self, places: &Places) -> Trails {
        let mut trails = Trails::new();
        for step in &self.steps {
            let Some(shift) = step.shift(places).filter(|s| *s != Vector3::zeros()) else {
                continue;
            };
            for part in step.instances.iter().filter(|id| places.contains_key(id)) {
                let trail = (trails.entry(*part)).or_insert_with(|| vec![Vector3::zeros()]);
                let end = trail[trail.len() - 1] + shift;
                let straight = matches!(trail.as_slice(), [.., corner, last]
                    if runs_on(&(last - corner), &shift));
                if straight {
                    trail.pop();
                }
                trail.push(end);
            }
        }
        trails
    }

    /// The same steps as another exploded view named `name`.
    #[must_use]
    pub fn duplicate(&self, name: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            name,
            steps: self
                .steps
                .iter()
                .map(|step| ExplodeStep {
                    id: Uuid::new_v4(),
                    ..step.clone()
                })
                .collect(),
            trails: self.trails,
        }
    }
}
