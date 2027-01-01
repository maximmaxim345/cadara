//! The inputs of the Sweep dialog: its profile, its path, its guide rail and how much of the path it
//! runs along, and how a new Sweep starts from the part.

use super::inputs::words;
use super::kind::{Kind, NewStep, Takes};
use super::last_sizes::StartSizes;
use super::newest_sketch;
use super::sizes::Rounding;
use super::StepTool;
use crate::operation::extrude::ExtrudeMode;
use crate::operation::extrude::RegionSelection;
use crate::operation::sweep::SweepOrientation;
use crate::operation::sweep::{
    CurveChain, PartLength, PathEnd, RoundProfile, Sweep, SweepGuide, SweepPart,
};
use crate::operation::ModelingOperation;
use crate::persistent_data::Step;
use std::borrow::Cow;
use uuid::Uuid;

/// How much of its path a sweep runs along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtentKind {
    WholePath,
    Distance,
    Share,
}

impl ExtentKind {
    /// How much of its path `sweep` runs along.
    #[must_use]
    pub const fn of(sweep: &Sweep) -> Self {
        match sweep.part {
            None => Self::WholePath,
            Some(SweepPart {
                length: PartLength::Distance(_),
                ..
            }) => Self::Distance,
            Some(SweepPart {
                length: PartLength::Share(_),
                ..
            }) => Self::Share,
        }
    }
}

/// An input of a Sweep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepInput {
    Profiles,
    Path,
    GuideRail,
}

impl SweepInput {
    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Profiles => words::inputs_sweep_profiles(),
            Self::Path => words::inputs_sweep_path(),
            Self::GuideRail => words::inputs_sweep_guide_rail(),
        }
    }
}

/// The inputs `sweep` has, in the order it asks for them. A round one needs no profiles.
#[must_use]
pub const fn inputs(sweep: &Sweep) -> &'static [SweepInput] {
    if sweep.round.is_some() {
        &[SweepInput::Path]
    } else if sweep.guide.is_some() {
        &[
            SweepInput::Profiles,
            SweepInput::Path,
            SweepInput::GuideRail,
        ]
    } else {
        &[SweepInput::Profiles, SweepInput::Path]
    }
}

/// The first input `sweep` still needs before Accept.
#[must_use]
pub fn missing(sweep: &Sweep) -> Option<SweepInput> {
    let waits = |input: &SweepInput| match input {
        SweepInput::Profiles => sweep.regions.is_empty(),
        SweepInput::Path => sweep.path_len() == 0,
        SweepInput::GuideRail => {
            let rail = sweep.guide.as_ref().map(|guide| &guide.rail);
            rail.is_some_and(|rail| rail.curves.is_empty())
        }
    };
    inputs(sweep).iter().copied().find(waits)
}

/// Starts a new Sweep on the newest unsuppressed sketch of `steps`, the built ones
/// ([`StepTool::built_steps`]), with no profiles picked yet.
pub fn start(sweep: &mut Sweep, steps: &[Step]) {
    if let Some((sketch, _)) = newest_sketch(steps) {
        sweep.profile_sketch = sketch;
    }
    sweep.regions = RegionSelection::Regions(vec![]);
}

/// Sweeps the regions `regions` of the sketch `sketch_id`.
pub fn take_regions(sweep: &mut Sweep, sketch_id: Uuid, regions: RegionSelection) {
    sweep.profile_sketch = sketch_id;
    sweep.regions = regions;
}

/// Empties `input`.
pub fn clear(sweep: &mut Sweep, input: SweepInput) {
    match input {
        SweepInput::Profiles => sweep.regions = RegionSelection::Regions(vec![]),
        SweepInput::Path => sweep.set_path_curves(Vec::new()),
        SweepInput::GuideRail => {
            if let Some(guide) = &mut sweep.guide {
                guide.rail.curves.clear();
            }
        }
    }
}

/// The round profile a sweep starts with, as wide as suits the part.
#[must_use]
pub fn round_profile(from: &StartSizes) -> RoundProfile {
    let default = RoundProfile::default();
    RoundProfile {
        diameter: from.fraction(0.1).unwrap_or(default.diameter),
        ..default
    }
}

/// Gives the sweep the round profile `start`, or the regions of a sketch.
pub fn set_round(sweep: &mut Sweep, round: bool, start: RoundProfile) {
    sweep.round = round.then(|| sweep.round.unwrap_or(start));
}

/// Makes a round sweep hollow, or solid again. It takes the wall it had `before`.
pub fn toggle_hollow(sweep: &mut Sweep, before: Option<f64>) {
    if let Some(round) = &mut sweep.round {
        round.wall = match round.wall {
            Some(_) => None,
            None => Some(before.unwrap_or_else(|| round.default_wall())),
        };
    }
}

/// Gives the sweep a guide rail, still to be picked, or takes it off.
pub fn set_guided(sweep: &mut Sweep, guided: bool) {
    if sweep.guide.is_some() != guided {
        sweep.guide = guided.then(SweepGuide::new);
    }
}

/// Makes `rail` the guide rail of the sweep, if it has one. With a curve it didn't have before the rail was picked again,
/// so the profile scales from its own end of the path as in a new sweep.
pub fn take_rail(sweep: &mut Sweep, rail: CurveChain) {
    if let Some(guide) = &mut sweep.guide {
        let before = &guide.rail;
        let held = |curve| before.sketch == rail.sketch && before.curves.contains(curve);
        guide.scales_from_profile |= !rail.curves.iter().all(held);
        guide.rail = rail;
    }
}

/// What a build says about the path of the open sweep.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuiltPath {
    pub length: Option<f64>,
    /// The end the sweep's part runs from unless flipped.
    pub start: Option<PathEnd>,
}

impl StepTool<'_> {
    /// The part of its path the open sweep runs along once it is given as `kind`.
    ///
    /// `sweep` is the draft with the values its expressions have now. Between a distance and a share
    /// it ends where it did, and a part it had before keeps its side.
    #[must_use]
    pub fn sweep_part(
        &self,
        sweep: &Sweep,
        kind: ExtentKind,
        path: BuiltPath,
        rounding: Rounding,
    ) -> Option<SweepPart> {
        let before = |fits: fn(&PartLength) -> bool| {
            self.drafted_before(|operation| match operation {
                ModelingOperation::Sweep(s) => s.part.map(|part| part.length).filter(fits),
                _ => None,
            })
        };
        let ends = sweep.part.zip(path.length);
        let end = ends.map(|(part, path)| (part.length.of(path).min(path), path));
        let hundredths = |value: f64| (value * 100.0).round() / 100.0;
        let length = match (kind, end) {
            (ExtentKind::WholePath, _) => return None,
            (ExtentKind::Distance, Some((end, path))) => {
                PartLength::Distance(hundredths(end).min(path))
            }
            (ExtentKind::Share, Some((end, path))) => {
                PartLength::Share(hundredths(end / path * 100.0))
            }
            (ExtentKind::Distance, None) => {
                let typed = before(|length| matches!(length, PartLength::Distance(_)));
                typed.unwrap_or_else(|| {
                    let half = path.length.map(|path| rounding.nice(path / 2.0));
                    PartLength::Distance(half.unwrap_or(10.0))
                })
            }
            (ExtentKind::Share, None) => {
                let typed = before(|length| matches!(length, PartLength::Share(_)));
                typed.unwrap_or(PartLength::Share(50.0))
            }
        };
        let part = sweep.part.or_else(|| {
            self.drafted_before(|operation| match operation {
                ModelingOperation::Sweep(s) => s.part,
                _ => None,
            })
        });
        Some(SweepPart {
            length,
            flipped: part.is_some_and(|part| part.flipped),
            start: part.and_then(|part| part.start).or(path.start),
        })
    }
}

/// A switch of a Sweep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SweepSwitch {
    /// How the profile stands along the path.
    Orientation(SweepOrientation),
    /// Follows the path past the picked curves while it runs on smoothly.
    Chain(bool),
    /// Has a guide rail, still to be picked, or none.
    Guided(bool),
    /// Scales the profile to its guide rail.
    GuideScales(bool),
    /// How much of the path it runs along, see [`StepTool::sweep_part`].
    Part(Option<SweepPart>),
    /// Measures its part from the other end of the path.
    Flipped(bool),
    /// The end of the path its part runs from unless flipped.
    StartsAt(PathEnd),
}

impl Kind for Sweep {
    type Input = SweepInput;
    type Switch = SweepSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<SweepInput> {
        inputs(self).to_vec()
    }

    fn missing(&self, _end_face_pending: bool) -> Option<SweepInput> {
        missing(self)
    }

    fn hint(&self, input: SweepInput) -> Cow<'static, str> {
        input.hint().into()
    }

    fn takes(input: SweepInput) -> Takes {
        match input {
            SweepInput::Profiles | SweepInput::Path | SweepInput::GuideRail => Takes::Other,
        }
    }

    fn clear(&mut self, input: SweepInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: SweepSwitch) {
        match switch {
            SweepSwitch::Orientation(orientation) => self.orientation = orientation,
            SweepSwitch::Chain(chain) => self.chain = chain,
            SweepSwitch::Guided(guided) => set_guided(self, guided),
            SweepSwitch::GuideScales(scales) => {
                if let Some(guide) = &mut self.guide {
                    // Nothing was built with a size to keep.
                    guide.scales_from_profile |= scales && !guide.scale;
                    guide.scale = scales;
                }
            }
            SweepSwitch::Part(part) => self.part = part,
            SweepSwitch::Flipped(flipped) => {
                if let Some(part) = &mut self.part {
                    part.flipped = flipped;
                }
            }
            SweepSwitch::StartsAt(end) => {
                if let Some(part) = &mut self.part {
                    part.start = Some(end);
                }
            }
        }
    }

    fn set_mode(&mut self, mode: ExtrudeMode, _owns_faces: bool) {
        self.mode = mode;
    }

    fn start(&mut self, from: &NewStep) {
        start(self, from.steps);
    }
}
