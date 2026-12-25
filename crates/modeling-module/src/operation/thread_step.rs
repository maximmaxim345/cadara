//! Thread steps: a real screw thread cut into round faces, with play for printing.

use super::hole_size::{HoleFit, HoleStandard, MetricSize, ISO_METRIC};
use crate::expression::{LengthUnit, Units};
use crate::number::Unit;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_6, SQRT_2};
use std::hash::{Hash, Hasher};

/// The shape of a thread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThreadKind {
    /// The metric profile of ISO 68-1 with flanks of 60 degrees, cut into the wall.
    #[default]
    Screw,
    /// A coarse ridge raised on the wall with flanks of 45 degrees, for the neck of a jar and its lid.
    /// Its wall keeps its size, so it has no size or diameter of its own.
    JarLid,
}

impl ThreadKind {
    /// The play a new thread of the kind starts with, in mm.
    #[must_use]
    pub const fn usual_play(self) -> f64 {
        match self {
            Self::Screw => 0.15,
            Self::JarLid => 0.2,
        }
    }
}

/// The screw a thread was sized by, only a label: the numbers of the step count.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ThreadSize {
    pub standard: HoleStandard,
    /// The designation of the screw in its standard, like `M10`.
    pub designation: String,
}

impl ThreadSize {
    #[must_use]
    pub fn metric(designation: &str) -> Self {
        Self {
            standard: HoleStandard::IsoMetric,
            designation: designation.to_string(),
        }
    }

    /// The table row of the size, `None` for one this version doesn't list.
    #[must_use]
    pub fn row(&self) -> Option<&'static MetricSize> {
        let table = match self.standard {
            HoleStandard::IsoMetric => ISO_METRIC,
        };
        table.iter().find(|row| row.designation == self.designation)
    }
}

/// The round wall a new thread is fitted to, in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundWall {
    pub diameter: f64,
    pub length: f64,
    /// Whether material lies inside of it, as in a rod.
    pub boss: bool,
    /// The diameter and pitch of the thread the wall is marked with.
    pub marked: Option<[f64; 2]>,
}

/// The numbers of a new thread the user chose, which a fit to its wall leaves alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct ByHand {
    pub kind: bool,
    /// The size, or the diameter or pitch of a custom one.
    pub size: bool,
    pub length: bool,
    pub play: bool,
}

/// How far a thread runs from the end it starts at.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ThreadLength {
    WholeFace,
    /// In mm, to where the last turn has run out of the wall.
    Distance {
        length: f64,
    },
}

impl Eq for ThreadLength {}

impl Hash for ThreadLength {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        if let Self::Distance { length } = self {
            length.to_bits().hash(state);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadStep {
    /// The round faces that get the thread, each outside or inside.
    pub faces: Vec<TopoRef>,
    pub kind: ThreadKind,
    /// `None` for typed numbers.
    pub size: Option<ThreadSize>,
    /// The nominal diameter, the outer one of the screw, in mm. A jar lid follows its wall instead.
    pub diameter: f64,
    pub pitch: f64,
    pub length: ThreadLength,
    /// How far the thread moves away from its partner, in mm across the axis on each side.
    pub play: f64,
    pub left_handed: bool,
    /// Starts at the other end of each face.
    pub flipped: bool,
}

impl Default for ThreadStep {
    fn default() -> Self {
        Self {
            faces: Vec::new(),
            kind: ThreadKind::Screw,
            size: None,
            diameter: 10.0,
            pitch: 1.5,
            length: ThreadLength::WholeFace,
            play: ThreadKind::Screw.usual_play(),
            left_handed: false,
            flipped: false,
        }
    }
}

/// The groove of a thread in a plane through its axis, in mm.
///
/// Every saved thread depends on these numbers, so they stay (`docs/specs/thread.md`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThreadProfile {
    /// The radius of the crest, the part of the wall left between the turns.
    pub crest: f64,
    /// How deep the groove goes below the crest.
    pub depth: f64,
    /// How wide the groove is at the crest.
    pub width: f64,
    pub pitch: f64,
}

impl ThreadProfile {
    /// Half the groove's width `depth` below the crest.
    #[must_use]
    pub fn half_width(&self, depth: f64) -> f64 {
        math::mul_add(depth, -flank(), self.width / 2.0)
    }
}

/// The ridge of a jar lid thread in a plane through its axis, in mm above the wall it stands on.
///
/// Every saved thread depends on these numbers, so they stay (`docs/specs/thread.md`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RidgeProfile {
    /// How far the ridge stands above the wall.
    pub height: f64,
    /// Half the width of the ridge at the wall.
    pub foot: f64,
    /// Half the width of the flat strip between its rounded corners.
    pub tip: f64,
    /// The radius of the corners.
    pub rounding: f64,
    pub pitch: f64,
}

impl RidgeProfile {
    /// Half the ridge's width `above` the wall.
    #[must_use]
    pub fn half_width(&self, above: f64) -> f64 {
        // How far the point lies above the middle of the rounding, whose upper eighth is the corner.
        let up = above - (self.height - self.rounding);
        if up > self.rounding * FRAC_1_SQRT_2 {
            math::mul_add(up, -up, self.rounding * self.rounding)
                .max(0.0)
                .sqrt()
                + self.tip
        } else {
            self.foot - above
        }
    }
}

/// How much of a full turn a wall must cover, above half so that the ends of a slot are none. Final.
pub(crate) const MIN_COVER: f64 = 0.55;

/// How far a lid's hole is wider than the neck it goes on, in pitches.
const LID_ROOM: f64 = 0.6;

/// The widest wall a new thread takes for a screw when it is none of the list, in mm.
const WIDEST_SCREW: f64 = 36.0;

/// The turns of a new jar lid.
const LID_TURNS: f64 = 2.0;

/// How far the thread of a new lid ends from its bottom, in pitches, so that one of any depth holds
/// the neck's two turns with a whole one when it is closed.
const LID_REST: f64 = 0.5;

/// The pitch a jar lid on `wall` starts with, in mm. A hole takes the one of the neck it goes on.
fn lid_pitch(wall: &RoundWall) -> f64 {
    let diameter = rounded(wall.diameter);
    let [small, medium] = if wall.boss {
        [30.0, 60.0]
    } else {
        [31.8, 62.4]
    };
    if diameter <= small {
        3.0
    } else if diameter <= medium {
        4.0
    } else {
        5.0
    }
}

/// How far a wall may be off a screw or its tap drill to be taken for one, in pitches.
const FITS: f64 = 0.25;

/// The coarse pitch of the screw nearest to `diameter`, less for a wall thinner than all of them.
fn usual_pitch(diameter: f64) -> f64 {
    ISO_METRIC
        .iter()
        .map(super::hole_size::MetricSize::thread)
        .min_by(|a, b| {
            let off = |other: f64| (other - diameter).abs();
            off(a.diameter).total_cmp(&off(b.diameter))
        })
        .map_or(diameter / 5.0, |thread| thread.pitch.min(diameter / 4.0))
}

/// The screw whose thread `wall` is marked with, else the one it or its tap drill is nearest to.
fn fitting(wall: &RoundWall) -> Option<&'static MetricSize> {
    let nearest = |of: fn(&MetricSize) -> f64| {
        ISO_METRIC
            .iter()
            .min_by(|a, b| {
                let off = |row| (of(row) - wall.diameter).abs();
                off(a).total_cmp(&off(b))
            })
            .filter(|row| (of(row) - wall.diameter).abs() <= FITS * row.thread().pitch)
    };
    match wall.marked {
        Some([diameter, pitch]) => ISO_METRIC.iter().find(|row| {
            let thread = row.thread();
            (thread.diameter - diameter).abs() + (thread.pitch - pitch).abs() < 1e-9
        }),
        None if wall.boss => nearest(|row| row.thread().diameter),
        None => nearest(|row| row.diameter(HoleFit::TapDrill)),
    }
}

/// `value` in mm with two decimals.
fn rounded(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// `mm` with its unit, as the document shows widths.
fn width(units: Units, mm: f64) -> String {
    let steps = match units.length {
        LengthUnit::Millimeter => 1e2,
        LengthUnit::Centimeter | LengthUnit::Inch => 1e3,
        LengthUnit::Meter => 1e5,
    };
    let shown = mm / units.factor(Unit::Millimeter);
    let suffix = units.suffix(Unit::Millimeter);
    format!("{} {suffix}", (shown * steps).round() / steps)
}

/// The article of a number, as it is read out.
fn article(read: &str) -> &'static str {
    let whole = read.split(['.', ' ']).next().unwrap_or_default();
    let an = whole.starts_with('8') || whole == "11" || whole == "18";
    ["a", "an"][usize::from(an)]
}

/// How much a flank of 60 degrees runs along the axis per length across it.
fn flank() -> f64 {
    math::sin(FRAC_PI_6) / math::cos(FRAC_PI_6)
}

impl ThreadStep {
    /// The groove cut into an outside wall when `boss`, else into the wall of a hole.
    #[must_use]
    pub fn profile(&self, boss: bool) -> ThreadProfile {
        // The height of the sharp triangle the ISO profile is cut from.
        let sharp = self.pitch * math::cos(FRAC_PI_6);
        let nominal = self.diameter / 2.0;
        if boss {
            ThreadProfile {
                crest: nominal - self.play,
                depth: sharp * 17.0 / 24.0,
                width: self.pitch * 0.875,
                pitch: self.pitch,
            }
        } else {
            ThreadProfile {
                crest: math::mul_add(sharp, -0.625, nominal) + self.play,
                depth: sharp * 0.625,
                width: self.pitch * 0.75,
                pitch: self.pitch,
            }
        }
    }

    /// The ridge raised on the wall of a neck or its lid.
    #[must_use]
    pub fn ridge(&self) -> RidgeProfile {
        let rounding = 0.1 * self.pitch;
        RidgeProfile {
            // The play moves the whole ridge into its wall.
            height: math::mul_add(self.pitch, 0.3, -self.play),
            foot: math::mul_add(self.pitch, 0.4, -self.play),
            // A corner of 45 degrees takes this much of the strip, a tenth of the pitch, on each side.
            tip: rounding * (2.0 - SQRT_2),
            rounding,
            pitch: self.pitch,
        }
    }

    /// How many turns the thread has on a wall of `length`.
    #[must_use]
    pub fn turns(&self, length: f64) -> f64 {
        let runs = match self.length {
            ThreadLength::Distance { length: runs } => runs.min(length),
            ThreadLength::WholeFace => length,
        };
        runs / self.pitch
    }

    /// Sizes the thread for a screw. `None` keeps the numbers and only drops the size.
    pub fn pick_size(&mut self, size: Option<ThreadSize>) {
        let row = size.as_ref().map(ThreadSize::row);
        if let Some(Some(row)) = row {
            let thread = row.thread();
            self.diameter = thread.diameter;
            self.pitch = thread.pitch;
        } else if row.is_some() {
            return;
        }
        self.size = size;
    }

    /// Fits what is not chosen `by_hand` to `wall`. A long wall gets a short thread, and one too wide for
    /// a screw a jar lid.
    pub fn fit_wall(&mut self, wall: &RoundWall, by_hand: ByHand) {
        if !by_hand.kind && !by_hand.size {
            let unmarked = wall.marked.is_none();
            let lid = unmarked && wall.diameter > WIDEST_SCREW && fitting(wall).is_none();
            self.kind = [ThreadKind::Screw, ThreadKind::JarLid][usize::from(lid)];
        }
        if !by_hand.size {
            match self.kind {
                ThreadKind::Screw => self.fit_size(wall),
                ThreadKind::JarLid => {
                    self.size = None;
                    self.diameter = rounded(wall.diameter);
                    self.pitch = lid_pitch(wall);
                }
            }
        }
        let longest = match self.kind {
            ThreadKind::Screw => 2.0 * self.diameter,
            ThreadKind::JarLid if wall.boss => LID_TURNS * self.pitch,
            ThreadKind::JarLid => {
                let deep = math::mul_add(self.pitch, -LID_REST, wall.length);
                rounded(deep.max(LID_TURNS * self.pitch))
            }
        };
        if by_hand.length {
            return;
        }
        self.length = if wall.length > longest {
            ThreadLength::Distance { length: longest }
        } else {
            ThreadLength::WholeFace
        };
    }

    /// Takes the screw that fits `wall`, else numbers of its own.
    fn fit_size(&mut self, wall: &RoundWall) {
        if let Some(row) = fitting(wall) {
            self.pick_size(Some(ThreadSize::metric(row.designation)));
        } else {
            self.size = None;
            [self.diameter, self.pitch] = wall.marked.unwrap_or_else(|| {
                let pitch = usual_pitch(wall.diameter);
                let across = if wall.boss { 0.0 } else { pitch };
                [rounded(wall.diameter + across), pitch]
            });
        }
    }

    /// What to make the other half of a thread on `wall`, its width in `units`: the hole for a rod, the rod
    /// for a hole.
    #[must_use]
    pub fn other_half(&self, wall: &RoundWall, units: Units) -> String {
        let (across, what) = match self.kind {
            ThreadKind::Screw => {
                let row = self.size.as_ref().and_then(ThreadSize::row);
                let name = row.map_or_else(|| self.label(), |row| row.designation.to_string());
                if wall.boss {
                    let hole = row.map_or_else(
                        || self.diameter - self.pitch,
                        |row| row.diameter(HoleFit::TapDrill),
                    );
                    (hole, format!("hole with an inside thread, {name}"))
                } else {
                    let what = format!("rod with an outside thread, {name}");
                    (self.diameter, what)
                }
            }
            ThreadKind::JarLid => {
                let room = LID_ROOM * self.pitch;
                let same = "with the same pitch and play";
                if wall.boss {
                    (wall.diameter + room, format!("hole in the lid {same}"))
                } else {
                    (wall.diameter - room, format!("neck {same}"))
                }
            }
        };
        let across = width(units, across);
        let hand = if self.left_handed { ", left hand" } else { "" };
        format!(
            "The other half: {} {across} {what}{hand}.",
            article(&across)
        )
    }

    /// What to know about a hole as wide as a screw, which takes a larger one, while the thread has the size
    /// it was fitted to. The widths are in `units`.
    #[must_use]
    pub fn wide_hole_hint(&self, wall: &RoundWall, units: Units) -> Option<String> {
        let as_wide = |row: &&MetricSize| (row.thread().diameter - wall.diameter).abs() < 0.05;
        let row = ISO_METRIC.iter().find(as_wide)?;
        let mut fitted = self.clone();
        fitted.fit_size(wall);
        let lid = self.kind == ThreadKind::JarLid;
        if lid || wall.boss || wall.marked.is_some() || fitted != *self {
            return None;
        }
        let across = width(units, row.thread().diameter);
        let article = ["A", "An"][usize::from(article(&across) == "an")];
        let fits = self.size.as_ref();
        let fits = fits.map_or("no size in the list", |size| size.designation.as_str());
        Some(format!(
            "{article} {across} hole fits {fits}. {} needs {}.",
            row.designation,
            width(units, row.diameter(HoleFit::TapDrill))
        ))
    }

    /// The screw and the pitch, like `M10 x 1.5`, or the pitch of a jar lid.
    #[must_use]
    pub fn label(&self) -> String {
        if self.kind == ThreadKind::JarLid {
            return format!("Jar lid, {} mm pitch", self.pitch);
        }
        self.size.as_ref().map_or_else(
            || format!("{} x {}", self.diameter, self.pitch),
            |size| format!("{} x {}", size.designation, self.pitch),
        )
    }
}

impl Eq for ThreadStep {}

impl Hash for ThreadStep {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.faces.hash(state);
        self.kind.hash(state);
        self.size.hash(state);
        self.diameter.to_bits().hash(state);
        self.pitch.to_bits().hash(state);
        self.length.hash(state);
        self.play.to_bits().hash(state);
        self.left_handed.hash(state);
        self.flipped.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ThreadChange {
    SetFaces(Vec<TopoRef>),
    SetKind(ThreadKind),
    SetSize(Option<ThreadSize>),
    SetDiameter(f64),
    SetPitch(f64),
    SetLength(ThreadLength),
    SetPlay(f64),
    SetLeftHanded(bool),
    SetFlipped(bool),
}

impl Eq for ThreadChange {}

impl Hash for ThreadChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetFaces(faces) => faces.hash(state),
            Self::SetKind(kind) => kind.hash(state),
            Self::SetSize(size) => size.hash(state),
            Self::SetDiameter(v) | Self::SetPitch(v) | Self::SetPlay(v) => {
                v.to_bits().hash(state);
            }
            Self::SetLength(length) => length.hash(state),
            Self::SetLeftHanded(on) | Self::SetFlipped(on) => on.hash(state),
        }
    }
}

impl crate::operation::Operation for ThreadStep {
    type Change = ThreadChange;

    fn apply_change(&mut self, change: ThreadChange) {
        match change {
            ThreadChange::SetFaces(faces) => self.faces = faces,
            ThreadChange::SetKind(kind) => self.kind = kind,
            ThreadChange::SetSize(size) => self.size = size,
            ThreadChange::SetDiameter(v) => self.diameter = v,
            ThreadChange::SetPitch(v) => self.pitch = v,
            ThreadChange::SetLength(length) => self.length = length,
            ThreadChange::SetPlay(v) => self.play = v,
            ThreadChange::SetLeftHanded(on) => self.left_handed = on,
            ThreadChange::SetFlipped(on) => self.flipped = on,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ThreadChange> {
        let mut changes = vec![];
        if self.faces != target.faces {
            changes.push(ThreadChange::SetFaces(target.faces.clone()));
        }
        if self.kind != target.kind {
            changes.push(ThreadChange::SetKind(target.kind));
        }
        if self.size != target.size {
            changes.push(ThreadChange::SetSize(target.size.clone()));
        }
        if self.diameter.to_bits() != target.diameter.to_bits() {
            changes.push(ThreadChange::SetDiameter(target.diameter));
        }
        if self.pitch.to_bits() != target.pitch.to_bits() {
            changes.push(ThreadChange::SetPitch(target.pitch));
        }
        if self.length != target.length {
            changes.push(ThreadChange::SetLength(target.length));
        }
        if self.play.to_bits() != target.play.to_bits() {
            changes.push(ThreadChange::SetPlay(target.play));
        }
        if self.left_handed != target.left_handed {
            changes.push(ThreadChange::SetLeftHanded(target.left_handed));
        }
        if self.flipped != target.flipped {
            changes.push(ThreadChange::SetFlipped(target.flipped));
        }
        changes
    }
}

impl ThreadChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetFaces(_) => "Set faces",
            Self::SetKind(_) => "Set kind",
            Self::SetSize(_) => "Set size",
            Self::SetDiameter(_) => "Set diameter",
            Self::SetPitch(_) => "Set pitch",
            Self::SetLength(_) => "Set length",
            Self::SetPlay(_) => "Set play",
            Self::SetLeftHanded(_) => "Set left hand",
            Self::SetFlipped(_) => "Flip start",
        }
    }
}
