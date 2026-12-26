//! The thread of a jar lid: a ridge raised on a wall too thin to cut into, whose ends rise out of it
//! (`docs/specs/thread.md`, The ridge of a jar lid).
//!
//! The constants marked final shape every saved ridge, so they stay as they are.

use super::{across, Along, CapSide, Check, Frame, Outline, ThreadFace, Wall, Winding, MAX_TURNS};
use super::{NameRegistry, WalkState, SAMPLES, SPREAD};
use crate::operation::thread_step::{RidgeProfile, ThreadLength, ThreadStep};
use crate::step_error::ThreadError;
use occara::shape::{Compound, Edge, Face, Shape};
use std::f64::consts::{FRAC_PI_4, FRAC_PI_8, TAU};
use uuid::Uuid;

/// The fewest turns a ridge may have.
const MIN_TURNS: f64 = 1.0;
/// How far the ridge reaches below the wall, in pitches, so that it joins a wall that isn't quite round. Final,
/// since the ridge is wound from where it starts below the wall.
const BELOW: f64 = 0.05;
/// How far the ends of the ridge stay from the ends of the wall, in pitches. Final.
const MARGIN: f64 = 0.1;
/// How far the wound section reaches past its trim, in pitches. Final, as it sets where the ridge starts around the axis.
const PAST: f64 = 0.6;
/// The least a ridge stands above its wall, in pitches.
const LEAST: f64 = 0.05;

/// The play that leaves a neck and its lid too little to hold on to, in pitches.
pub(super) const MOST_PLAY: f64 = 0.1;

/// A ridge in the half plane through the axis, its depths counted from the wall.
pub(super) struct Ridge {
    profile: RidgeProfile,
    /// Where the ridge is kept.
    trim: Outline,
    winding: Winding,
}

impl WalkState<'_> {
    /// Raises the ridge of `thread` on `walls`, which all belong to one solid.
    pub(super) fn raise_ridges(
        &mut self,
        step: Uuid,
        thread: &ThreadStep,
        walls: &[&Wall],
    ) -> Result<(), ThreadError> {
        let mut names = NameRegistry::default();
        let mut tool = Compound::builder();
        let mut check = Check::empty();
        for wall in walls {
            let ridge = Ridge::of(thread, wall)?;
            let frame = Frame {
                wall,
                crest: wall.radius,
                left_handed: thread.left_handed,
            };
            let raised = ridge
                .solid(&frame, step, &mut names)
                .ok_or(ThreadError::Kernel)?;
            check.add(raised.volume(), ridge.samples(&frame));
            tool.add(&raised);
        }
        let solids: Vec<Shape> = walls.iter().map(|wall| wall.solid.clone()).collect();
        let own = |solid: &Shape| solids.iter().any(|own| own.is_same(solid));
        self.fuse_into_solids(step, tool.build(), names, Some(check), own)
            .map_err(|_| ThreadError::Kernel)?;
        // The side of a ridge below its wall has no name, so only a gap in the wall shows one.
        let whole = |face: &Face| self.names.name_of(&Shape::from_face(face)).is_some();
        if self.body.faces().all(|face| whole(&face)) {
            Ok(())
        } else {
            Err(ThreadError::NoWall)
        }
    }
}

impl Ridge {
    fn of(thread: &ThreadStep, wall: &Wall) -> Result<Self, ThreadError> {
        let profile = thread.ridge();
        let pitch = profile.pitch;
        if wall.radius <= pitch {
            return Err(ThreadError::TooCoarse);
        }
        if profile.height < LEAST * pitch {
            return Err(ThreadError::NoRidge);
        }
        let turns = thread.turns(wall.length);
        if turns < MIN_TURNS {
            return Err(ThreadError::TooShort);
        }
        if turns > MAX_TURNS {
            return Err(ThreadError::TooLong);
        }
        let length = match thread.length {
            ThreadLength::Distance { length } => length.min(wall.length),
            ThreadLength::WholeFace => wall.length,
        };
        // Both ends lean by 45 degrees, and the outline passes the ridge above and below.
        let [low, high] = [-2.0 * BELOW * pitch, BELOW.mul_add(pitch, profile.height)];
        let from = MARGIN * pitch;
        let to = length - from;
        let end = |side| Some(ThreadFace::RunOut { side });
        let trim = vec![
            ([from + low, -low], end(CapSide::Start)),
            ([from + high, -high], None),
            ([to - high, -high], end(CapSide::End)),
            ([to - low, -low], None),
        ];
        // The section starts and stops outside of its trim, so none of its flat ends is left.
        let past = PAST * pitch;
        Ok(Self {
            winding: Winding {
                from: from + low - past,
                to: to - low + past,
                middle: -profile.height / 2.0,
                pitch,
            },
            profile,
            trim,
        })
    }

    /// The solid of the ridge, its faces named into `names`.
    fn solid(&self, frame: &Frame<'_>, step: Uuid, names: &mut NameRegistry) -> Option<Shape> {
        let mut found = NameRegistry::default();
        let ridge = frame.wound(
            &self.section(frame)?,
            self.winding,
            &self.trim,
            step,
            &mut found,
        )?;
        let expected = self.volume(frame);
        if (ridge.volume() - expected).abs() > expected * 1e-3 {
            return None;
        }
        names.merge(found);
        Some(ridge)
    }

    /// The sides of the ridge where it starts, each with the face it sweeps.
    fn section(&self, frame: &Frame<'_>) -> Option<Vec<(Edge, Option<ThreadFace>)>> {
        let RidgeProfile {
            height,
            tip,
            rounding,
            pitch,
            ..
        } = self.profile;
        let at = |side: f64, [along, above]: Along| {
            let along = along.mul_add(side, self.winding.from);
            frame.at(&frame.wall.out, [along, -above])
        };
        let below = -BELOW * pitch;
        let foot = [self.profile.half_width(below), below];
        // Where the rounding meets the tip, halfway to the flank and at the flank.
        let round = |angle: f64| {
            [
                rounding.mul_add(angle.sin(), tip),
                rounding.mul_add(angle.cos() - 1.0, height),
            ]
        };
        let corner = [0.0, FRAC_PI_8, FRAC_PI_4].map(round);
        let line = |from: &_, to: &_| Edge::line(from, to).ok();
        let arc = |side: f64, order: [usize; 3]| {
            let [a, b, c] = order.map(|i| at(side, corner[i]));
            Edge::arc_of_circle(&a, &b, &c).ok()
        };
        let flank = |side| Some(ThreadFace::Flank { side });
        let edge = |side| Some(ThreadFace::Corner { side });
        let (start, end) = (CapSide::Start, CapSide::End);
        Some(vec![
            (line(&at(-1.0, foot), &at(-1.0, corner[2]))?, flank(start)),
            (arc(-1.0, [2, 1, 0])?, edge(start)),
            (
                line(&at(-1.0, corner[0]), &at(1.0, corner[0]))?,
                Some(ThreadFace::Tip),
            ),
            (arc(1.0, [0, 1, 2])?, edge(end)),
            (line(&at(1.0, corner[2]), &at(1.0, foot))?, flank(end)),
            (line(&at(1.0, foot), &at(-1.0, foot))?, None),
        ])
    }

    /// Where the ridge begins and ends along the axis at `above` the wall.
    fn trimmed(&self, above: f64) -> [f64; 2] {
        across(&self.trim, -above).unwrap_or([0.0; 2])
    }

    /// The volume of the ridge, which covers the same share of a turn at every place along it.
    fn volume(&self, frame: &Frame<'_>) -> f64 {
        const STEPS: u32 = 400;
        let low = -BELOW * self.profile.pitch;
        let step = (self.profile.height - low) / f64::from(STEPS);
        let slices = (0..STEPS).map(|i| {
            let above = (f64::from(i) + 0.5).mul_add(step, low);
            let [from, to] = self.trimmed(above);
            TAU * frame.radius(-above) * 2.0 * self.profile.half_width(above) / self.profile.pitch
                * (to - from)
        });
        slices.sum::<f64>() * step
    }

    /// Points spread evenly through the ridge, each with its share of the volume.
    fn samples(&self, frame: &Frame<'_>) -> Vec<([f64; 3], f64)> {
        let Winding {
            from: start,
            to: stop,
            pitch,
            ..
        } = self.winding;
        let low = -BELOW * pitch;
        let mut samples = Vec::with_capacity(SAMPLES);
        for n in 1..=SAMPLES * 16 {
            if samples.len() == SAMPLES {
                break;
            }
            #[allow(clippy::cast_precision_loss)]
            let [turn, high, far] = SPREAD.map(|step| (n as f64).mul_add(step, 0.5).fract());
            let above = high.mul_add(self.profile.height - low, low);
            let along = far.mul_add(stop - start, start);
            let [from, to] = self.trimmed(above);
            let turns = (along - start) / pitch - turn;
            let off = (turns - turns.round()).abs() * pitch;
            if along > from && along < to && off < self.profile.half_width(above) {
                samples.push(frame.sample(turn, [along, -above]));
            }
        }
        samples
    }
}
