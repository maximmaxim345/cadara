//! Exploded views: named lists of steps that move parts apart along straight lines, over
//! where the joints put them.

use nalgebra::{Isometry3, Point3, Vector3};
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
    /// The parts move by one, two, three times the distance, the farthest that way the most.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub evenly: bool,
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
        self.evenly.hash(state);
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
    pub extent: Extent,
}

/// How far an exploded view shows its parts apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Extent {
    /// The steps up to this one in full, all of them once it is gone.
    UpTo(Uuid),
    /// So far on the way from together at 0 to apart at [`Extent::FULL`], where the steps that
    /// move parts go one after another, each taking an equal share.
    Amount(u16),
}

impl Extent {
    /// The amount showing every step in full.
    pub const FULL: u16 = 1000;
    pub const APART: Self = Self::Amount(Self::FULL);

    /// The amount of a slider, `None` for the steps up to one.
    #[must_use]
    pub const fn amount(self) -> Option<u16> {
        match self {
            Self::Amount(amount) => Some(amount),
            Self::UpTo(_) => None,
        }
    }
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

/// Gives the middle of a placed part when put together, asked only for parts a step spaces
/// evenly, `None` for one without a shape, which then counts by its origin.
pub type Middles<'m> = &'m dyn Fn(Uuid) -> Option<Point3<f64>>;

/// Parts whose middles are closer than this along a line, in millimeters, lie at one height.
///
/// A middle is that of the box around the triangles of a part, which leave a round one by up to
/// 0.01 mm (`model-cache` makes them), so it can be off by half of that. Saved steps read this,
/// so another value moves their parts.
const SAME_HEIGHT: f64 = 0.05;

/// Which of `heights` each part is at, counted from 1 for the lowest, parts at one height alike.
pub(crate) fn ranks(heights: impl IntoIterator<Item = (Uuid, f64)>) -> BTreeMap<Uuid, f64> {
    let mut sorted: Vec<(Uuid, f64)> = heights.into_iter().collect();
    sorted.sort_by(|(_, a), (_, b)| a.total_cmp(b));
    let (mut rank, mut last) = (0.0, f64::NEG_INFINITY);
    let ranked = sorted.into_iter().map(|(part, height)| {
        if height - last > SAME_HEIGHT {
            rank += 1.0;
        }
        last = height;
        (part, rank)
    });
    ranked.collect()
}

/// A step so far on its way.
struct Move<'e> {
    step: &'e ExplodeStep,
    shift: Vector3<f64>,
    /// How many times `shift` each part moves, empty when all move once.
    times: BTreeMap<Uuid, f64>,
}

impl Move<'_> {
    /// The parts of `places` it moves, each with how far.
    fn parts<'p>(&'p self, places: &'p Places) -> impl Iterator<Item = (Uuid, Vector3<f64>)> + 'p {
        let parts = self.step.instances.iter().copied();
        parts.filter(|part| places.contains_key(part)).map(|part| {
            (
                part,
                self.shift * self.times.get(&part).copied().unwrap_or(1.0),
            )
        })
    }
}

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

    /// How many times the distance each part of `places` moves by `shift`, empty when all move once.
    fn times(
        &self,
        places: &Places,
        shift: &Vector3<f64>,
        middles: Middles<'_>,
    ) -> BTreeMap<Uuid, f64> {
        let Some(line) = shift.try_normalize(0.0).filter(|_| self.evenly) else {
            return BTreeMap::new();
        };
        let heights = self.instances.iter().filter_map(|part| {
            let origin = places.get(part)?.translation.vector;
            let middle = middles(*part).map_or(origin, |middle| middle.coords);
            Some((*part, middle.dot(&line)))
        });
        ranks(heights)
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

    /// The steps that move parts of `places`, each with how far.
    fn moves(&self, places: &Places) -> Vec<(&ExplodeStep, Vector3<f64>)> {
        let moves = self.steps.iter().filter_map(|step| {
            let shift = step.shift(places).filter(|s| *s != Vector3::zeros())?;
            let moves = step.instances.iter().any(|id| places.contains_key(id));
            moves.then_some((step, shift))
        });
        moves.collect()
    }

    /// How many steps move parts of `places`, which share the way from together to apart.
    #[must_use]
    pub fn moving_steps(&self, places: &Places) -> usize {
        self.moves(places).len()
    }

    /// The steps shown at `extent`, each with how far it moves its parts there.
    fn moves_at(&self, places: &Places, extent: Extent, middles: Middles<'_>) -> Vec<Move<'_>> {
        let moves: Vec<_> = match extent {
            Extent::UpTo(last) => {
                let last = self.steps.iter().position(|step| step.id == last);
                let shown = &self.steps[..last.map_or(self.steps.len(), |last| last + 1)];
                self.moves(places)
                    .into_iter()
                    .filter(|(step, _)| shown.iter().any(|s| s.id == step.id))
                    .collect()
            }
            Extent::Amount(amount) => {
                let full = usize::from(Extent::FULL);
                let moves = self.moves(places);
                let way = usize::from(amount).min(full) * moves.len();
                moves
                    .into_iter()
                    .enumerate()
                    .map(|(before, (step, shift))| {
                        let share = way.saturating_sub(before * full).min(full);
                        let share = u16::try_from(share).unwrap_or(Extent::FULL);
                        (step, shift * (f64::from(share) / f64::from(Extent::FULL)))
                    })
                    .filter(|(_, shift)| *shift != Vector3::zeros())
                    .collect()
            }
        };
        let moves = moves.into_iter().map(|(step, shift)| Move {
            step,
            shift,
            times: step.times(places, &shift, middles),
        });
        moves.collect()
    }

    /// How far each part of `places` moves at `extent`, which parts that stay are not among.
    #[must_use]
    pub fn shifts(
        &self,
        places: &Places,
        extent: Extent,
        middles: Middles<'_>,
    ) -> BTreeMap<Uuid, Vector3<f64>> {
        let mut shifts = BTreeMap::new();
        for moved in self.moves_at(places, extent, middles) {
            for (part, shift) in moved.parts(places) {
                *shifts.entry(part).or_insert_with(Vector3::zeros) += shift;
            }
        }
        shifts.retain(|_, shift| *shift != Vector3::zeros());
        shifts
    }

    /// The way each part of `places` that moves takes to where `extent` shows it.
    pub(crate) fn trails(&self, places: &Places, extent: Extent, middles: Middles<'_>) -> Trails {
        let mut trails = Trails::new();
        for moved in self.moves_at(places, extent, middles) {
            for (part, shift) in moved.parts(places) {
                let trail = trails.entry(part).or_insert_with(|| vec![Vector3::zeros()]);
                let Some(end) = trail.last().map(|end| end + shift) else {
                    continue;
                };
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
