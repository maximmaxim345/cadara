//! Solids grown by a distance on every side, checked since the kernel hands out broken ones as sound.

use super::edge_feature::round_down;
use super::preview::nearest_on;
use super::WalkState;
use crate::body::Body;
use crate::inputs::ProjectInputs;
use crate::step_error::{CombineError, Length};
use occara::geom::Point;
use occara::shape::{Face, Growth, PointState, Shape, ShapeOperation, SurfaceType, Vertex};
use std::cell::Cell;
use std::time::Duration;

/// The least distance in mm, below which the kernel's tolerance hides what it did.
const SMALLEST: f64 = 1e-3;
/// How many points beside the solid are checked at most, and at least on each face.
const MOST_POINTS: usize = 240;
const LEAST_ON_FACE: usize = 3;
/// How far beside the new faces the points lie, as a share of the distance.
const BESIDE: f64 = 0.1;
/// At most one in so many points may lie inside when moved out too far, as some do at inner corners.
const ONE_BEYOND_IN: usize = 4;
/// The least distance every way but the first has to leave between the shells of a tool and what it grew to, as a share
/// of the gap. They remove, split or drop faces, and the neighbors of a face that is gone can open into the room.
const LEAST_KEPT: f64 = 0.99;
/// The smaller gaps tried to name one that works, as shares of the gap.
const TRIALS: [f64; 3] = [0.5, 0.25, 0.1];

/// How much the other ways to grow a tool may take together when the kernel can't at once.
#[derive(Clone, Copy)]
pub(super) struct Limit {
    /// How often the kernel may ask whether to go on. That is the same in the preview, on Accept and on every device,
    /// so a tool grows everywhere or nowhere.
    asks: u32,
    /// A net for a device on which even that takes too long.
    time: Duration,
}

impl Limit {
    /// The bodies of the saved projects that grow need 3500 asks at most, and a plate with 36 small holes 230,000.
    /// A laptop takes 6 s at most for all of them.
    pub(super) const FULL: Self = Self {
        asks: 250_000,
        time: Duration::from_secs(60),
    };
    /// Only what the kernel can do at once.
    const NONE: Self = Self {
        asks: 0,
        time: Duration::ZERO,
    };
}

/// What ended the other ways before the kernel had an answer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EndedBy {
    Asks,
    Clock,
}

/// A solid that didn't grow.
pub(super) struct Ungrown {
    /// How long the kernel took to say that it can't at once.
    spent: Duration,
    ended_by: Option<EndedBy>,
}

/// `solid` with every face moved out by `distance` and its sharp edges still sharp, with the history from it.
/// Closed hollows count as full.
///
/// What the kernel can't do at once it is asked again in other ways, up to `limit`.
pub(super) fn grown(
    solid: &Shape,
    distance: f64,
    sources: &dyn ProjectInputs,
    limit: Limit,
) -> Result<(ShapeOperation, Shape), Ungrown> {
    let started = sources.now();
    let since = |start| sources.now().duration_since(start);
    let ungrown = |spent, ended_by| Ungrown { spent, ended_by };
    let Some(solid) = solid.without_hollows() else {
        return Err(ungrown(since(started), None));
    };
    let attempt = |how: Growth, stop: &dyn Fn() -> bool| {
        let growth = solid.grow_op(distance, how, stop);
        let made = growth.shape().ok()?;
        let first = how == Growth::default();
        (is_grown(&solid, &made, distance) && (first || keeps_room(&solid, &made, distance)))
            .then_some((growth, made))
    };
    // What closes comes out inside out, or keeps the kernel busy for minutes, unless it is removed first.
    let closes = solid.closes_by(distance).unwrap_or_default();
    let flat = solid
        .faces()
        .all(|face| matches!(face.surface_type(), Some(SurfaceType::Plane { .. })));
    // Only the second way closes a slot narrower than the growth, and only between flat faces.
    let at_once = [false, true]
        .into_iter()
        .filter(|cross_all| !closes && (!cross_all || flat))
        .find_map(|cross_all| {
            let how = Growth {
                cross_all,
                ..Growth::default()
            };
            attempt(how, &|| false)
        });
    if let Some(grown) = at_once {
        return Ok(grown);
    }
    let spent = since(started);
    if limit.asks == 0 {
        return Err(ungrown(spent, None));
    }
    let started = sources.now();
    let asks = Cell::new(0);
    let ended_by = Cell::new(None);
    let over = || {
        asks.set(asks.get() + 1);
        if asks.get() > limit.asks {
            ended_by.set(Some(EndedBy::Asks));
        } else if since(started) >= limit.time {
            ended_by.set(Some(EndedBy::Clock));
        }
        ended_by.get().is_some()
    };
    [false, true]
        .into_iter()
        .filter(|split_round| (closes || *split_round) && ended_by.get().is_none())
        .find_map(|split_round| {
            let how = Growth {
                without_closing: closes,
                split_round,
                ..Growth::default()
            };
            attempt(how, &over)
        })
        .ok_or_else(|| ungrown(spent, ended_by.get()))
}

/// Whether the shell of `made` lies nowhere much nearer to `solid` than `distance`.
fn keeps_room(solid: &Shape, made: &Shape, distance: f64) -> bool {
    made.shell_distance(solid)
        .is_some_and(|room| room >= distance * LEAST_KEPT)
}

/// Whether `made` is one sound solid holding everything nearer to `solid` than `distance`.
fn is_grown(solid: &Shape, made: &Shape, distance: f64) -> bool {
    // The kernel's checks can crash on a solid without volume, so they run only on one with volume.
    made.solids().len() == 1
        && made.volume() > solid.volume()
        && made.shells_are_closed()
        && made.is_valid()
        && covers(solid, made, distance)
        && made.self_intersects() == Some(false)
}

/// Whether points spread over `solid` lie inside `made` when moved out by a little less than `distance`,
/// and most of them outside when moved out by a little more.
fn covers(solid: &Shape, made: &Shape, distance: f64) -> bool {
    // Meshing writes into the shape, so it works on a copy.
    let Some((copy, mesh)) = solid.deep_copy().ok().and_then(|copy| {
        let (min, max) = copy.enclosing_box()?;
        let size = (0..3).map(|i| max[i] - min[i]).fold(0.0, f64::max);
        let mesh = copy.mesh_mapped(size * 0.01).ok()?;
        Some((copy, mesh))
    }) else {
        return false;
    };
    let faces: Vec<Face> = copy.faces().collect();
    let on_face = (MOST_POINTS / faces.len().max(1)).max(LEAST_ON_FACE);
    let mut inner = Vec::new();
    let mut outer = Vec::new();
    for (face, span) in faces.iter().zip(mesh.face_spans()) {
        let triangles: Vec<&[usize]> = mesh.indices()[span.start..span.start + span.count]
            .chunks(3)
            .collect();
        for triangle in triangles
            .iter()
            .step_by(triangles.len().div_ceil(on_face).max(1))
        {
            let middle = std::array::from_fn(|i| {
                triangle.iter().map(|v| mesh.vertices()[*v][i]).sum::<f64>() / 3.0
            });
            let Some(at) = nearest_on(face, middle) else {
                continue;
            };
            let Some(normal) = face.normal_at(&Point::new(at[0], at[1], at[2])) else {
                continue;
            };
            let normal: [f64; 3] = normal.get_components().into();
            let moved = |share: f64| -> [f64; 3] {
                std::array::from_fn(|i| (normal[i] * distance).mul_add(share, at[i]))
            };
            inner.push(moved(1.0 - BESIDE));
            outer.push(moved(1.0 + BESIDE));
        }
    }
    let held = |points: &[[f64; 3]]| -> Option<Vec<[f64; 3]>> {
        let states = made.classify_points(points, 1e-6)?;
        let inside = points
            .iter()
            .zip(states)
            .filter(|(_, state)| *state == PointState::Inside);
        Some(inside.map(|(at, _)| *at).collect())
    };
    if inner.is_empty() || held(&inner).is_none_or(|held| held.len() < inner.len()) {
        return false;
    }
    let few = |points: &[[f64; 3]]| points.len() * ONE_BEYOND_IN <= outer.len();
    held(&outer).is_some_and(|mut beyond| {
        if !few(&beyond) {
            // Between the windings of a spring they lie near the next one. Measuring that takes far longer.
            beyond.retain(|at| {
                Shape::from_vertex(&Vertex::from_point(&Point::new(at[0], at[1], at[2])))
                    .distance(&copy)
                    .is_none_or(|to| to.value > distance)
            });
        }
        few(&beyond)
    })
}

impl WalkState<'_> {
    /// Why `tool` can't grow by `gap`, with a smaller gap that works when one is found in time.
    pub(super) fn growth_error(
        &mut self,
        tool: &Body,
        gap: f64,
        ungrown: &Ungrown,
    ) -> CombineError {
        let id = Box::new(tool.id.clone());
        if ungrown.ended_by == Some(EndedBy::Clock) {
            self.ended_by_clock = true;
            return CombineError::GapClock { tool: id };
        }
        let sources = self.sources;
        let started = sources.now();
        let budget = self.diagnosis_left;
        let trials = TRIALS
            .map(|share| round_down(gap * share))
            .into_iter()
            .filter(|trial| *trial >= SMALLEST);
        let mut works = None;
        let mut untried = false;
        // The ways that take longer come second, for the gaps larger than one that works at once.
        for other_ways in [false, true] {
            for trial in trials.clone() {
                if works >= Some(trial) {
                    break;
                }
                let taken = sources.now().duration_since(started);
                // A smaller gap takes about as long as the one that failed.
                if taken + ungrown.spent >= budget {
                    untried = true;
                    break;
                }
                let limit = if other_ways {
                    Limit {
                        time: budget.saturating_sub(taken),
                        ..Limit::FULL
                    }
                } else {
                    Limit::NONE
                };
                match grown(&tool.shape, trial, sources, limit) {
                    Ok(_) => works = Some(trial),
                    Err(smaller) => untried |= smaller.ended_by.is_some(),
                }
            }
        }
        let error = match works {
            Some(works) => CombineError::GapTooLarge {
                tool: id,
                works: Length::mm(works),
            },
            None if untried => CombineError::GapUntried { tool: id },
            None => CombineError::GapKernel { tool: id },
        };
        self.diagnosis_left = budget.saturating_sub(sources.now().duration_since(started));
        error
    }
}
