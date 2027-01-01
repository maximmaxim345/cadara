//! Dimensions as they stand on a sheet: the number read from the model and the lines, arrows and
//! text around it, in millimeters of paper from the middle of their view.

mod cut;
mod item;

pub use cut::{Pick, Picker};
pub use item::{confirmed, reference, Flat};

use crate::font;
use crate::page::{Arrow, Pen, Text};
use drawing_module::tool::place::{fine, number_goes_across};
use drawing_module::{
    Along, Area, Dimension, DimensionText, Finite, ItemRef, LengthUnit, Measures, Quantity, Ray,
    Seen, Sheet, Tolerance,
};
use item::{circle, find, parallel, By, Place, Round, RoundShows};
use modeling_module::persistent_data::BuiltModel;
use nalgebra::{Point3, Vector3};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;
use uuid::Uuid;
use view_lines::{Curve2, Frame};

type P = [f64; 2];

/// Height of the capitals of dimensions and notes, after ISO 3098.
pub const HEIGHT: f64 = 3.5;
/// Length and half the width of an arrow head.
const ARROW: [f64; 2] = [3.0, 0.5];
/// Between what is measured and the line leading out from it, and how far that passes the arrows.
const GAP: f64 = 1.0;
const PAST: f64 = 2.0;
/// Between a line and the number above it.
const LIFT: f64 = 1.0;
/// Between the view and a new dimension beside it.
const BESIDE: f64 = 8.0;
/// The digits a number has after the point when nobody chose them and no tolerance needs more.
const MM_DIGITS: u8 = 2;
const INCH_DIGITS: u8 = 3;
/// The most digits someone can choose for the number of a dimension.
const MOST_DIGITS: u8 = 6;
/// Six places in inches convert exactly to seven places in millimeters.
const CONVERTED_MM_DIGITS: u8 = 7;
/// Nine tell even limits apart of which one was typed in inches and the other in millimeters.
const CONVERTED_INCH_DIGITS: u8 = 9;
const ANGLE_DIGITS: u8 = 1;
/// Positions on paper closer than this are the same.
const NEAR: f64 = 1e-6;
/// A distance is offered between edges closer to parallel than this, since imported files round
/// their corners.
const PARALLEL: f64 = 1e-5;
/// A distance on the sheet keeps its number up to this, so no change below [`PARALLEL`] takes it.
const STILL_PARALLEL: f64 = 2.0 * PARALLEL;

/// How a view shows its model.
#[derive(Debug, Clone, PartialEq)]
pub struct Looking {
    pub frame: Frame,
    /// Which way it looks, along an axis of the model or from a corner.
    pub seen: Seen,
    /// Millimeters of paper for one of the model.
    pub factor: f64,
    /// What lies in the middle of the view, in millimeters of the model.
    pub middle: P,
    /// How far each instance of an assembly stands from its place while the view shows an exploded
    /// view, those that stay left out.
    pub apart: BTreeMap<Uuid, Vector3<f64>>,
    /// The instances of an assembly the view leaves out.
    pub left_out: BTreeSet<Uuid>,
    /// Those a section does not cut.
    pub whole: BTreeSet<Uuid>,
}

/// The kinds of dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Aligned,
    Horizontal,
    Vertical,
    Diameter,
    Radius,
    Angle,
}

impl Kind {
    /// What a tolerance of such a dimension is of.
    #[must_use]
    pub const fn quantity(self) -> Quantity {
        match self {
            Self::Aligned | Self::Horizontal | Self::Vertical | Self::Diameter => Quantity::Size,
            Self::Radius => Quantity::Radius,
            Self::Angle => Quantity::Angle,
        }
    }
}

/// How numbers are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Writing {
    pub unit: LengthUnit,
    /// The most digits after the point, `None` for as many as the unit usually has.
    pub decimals: Option<u8>,
}

/// Why a dimension has no number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unmeasured {
    #[error("What it measured is gone.")]
    Gone,
    /// What it measures turned, or the view looks at it from another side.
    #[error("What it measures lies in a way this kind of dimension can't show.")]
    Turned,
    #[error("The part it measures is left out of the view.")]
    LeftOut,
    /// The plane lies past it, or no longer cuts it where it was measured.
    #[error("The section no longer shows what it measures.")]
    CutAway,
    #[error("The parts it measures between stand apart in an exploded view.")]
    Apart,
    #[error("An Iso view shortens lengths, so only a radius, a diameter or one straight edge can be measured there.")]
    Shortened,
}

/// Why no dimension lies between two items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("{}", Unmeasured::Shortened)]
    Shortened,
    #[error(
        "These two parts stand apart in the exploded view, so no dimension fits between them."
    )]
    Apart,
    #[error("These edges are almost parallel, with neither a distance nor an angle to write.")]
    AlmostParallel,
    #[error("There is no distance and no angle between these two.")]
    Nothing,
}

/// How far the number of a dimension can be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    Sure,
    /// An edge or face may be another one than was picked.
    Repaired,
    /// A part was turned since a side of it that a section cuts was picked, so the number may be of
    /// its other side.
    PartTurned,
    Lost(Unmeasured),
}

impl Trust {
    /// Whether it has a number that a person has to look at and can keep.
    #[must_use]
    pub const fn is_doubted(self) -> bool {
        matches!(self, Self::Repaired | Self::PartTurned)
    }
}

/// A dimension measured, which draws itself wherever its number lies.
#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    pub trust: Trust,
    /// The middle of what it measures, or about the corner of an angle, from which the place of its
    /// number counts.
    pub anchor: P,
    shape: Shape,
    value: Option<f64>,
    /// Its number, without a tolerance or an own text.
    number: String,
    /// It with the digits its tolerance needs, where a person chose so few that it reads as another
    /// size.
    finer: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Shape {
    Between {
        /// The way it is measured, at length 1.
        along: P,
        ends: [End; 2],
        words: String,
    },
    /// A number with a line leading to the nearest place of the outlines.
    Leader {
        outlines: Vec<Vec<P>>,
        words: String,
    },
    /// The diameter of a circle seen face on.
    Across {
        center: P,
        radius: f64,
        words: String,
    },
    Corner {
        corner: P,
        sides: [Side; 2],
        words: String,
    },
    /// Only the number.
    Bare(String),
}

/// One end of a distance: where it lies along the way measured, and from where to where across it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct End {
    at: f64,
    reach: [f64; 2],
}

/// One side of an angle.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Side {
    /// Its direction from the corner, at length 1.
    way: P,
    /// Where the edge on its line ends, from the corner along `way`.
    reach: [f64; 2],
}

/// The lines, arrows and text of a dimension.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub lines: Vec<Curve2>,
    pub arrows: Vec<Arrow>,
    pub text: Text,
}

impl Shape {
    fn words(&self) -> &str {
        match self {
            Self::Between { words, .. }
            | Self::Leader { words, .. }
            | Self::Across { words, .. }
            | Self::Corner { words, .. }
            | Self::Bare(words) => words,
        }
    }

    /// Its number to write anew, `None` when it has none.
    const fn words_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Between { words, .. }
            | Self::Leader { words, .. }
            | Self::Across { words, .. }
            | Self::Corner { words, .. } => Some(words),
            Self::Bare(_) => None,
        }
    }
}

impl Looking {
    fn place(&self, point: Point3<f64>) -> P {
        let [x, y, _] = self.frame.project(point.into());
        times(sub([x, y], self.middle), self.factor)
    }

    /// The direction `along` of the model as it lies on the sheet, and toward the viewer.
    fn turned(&self, along: Vector3<f64>) -> [f64; 3] {
        self.frame.project(along.into())
    }

    fn leaves_out(&self, item: &ItemRef) -> bool {
        (item.path.first()).is_some_and(|instance| self.left_out.contains(instance))
    }

    /// `items` of `model` as the view shows them, `None` when one of them is gone, left out or cut
    /// away.
    #[must_use]
    pub fn items(&self, model: &BuiltModel, items: &[ItemRef]) -> Option<Vec<Flat>> {
        if items.iter().any(|item| self.leaves_out(item)) {
            return None;
        }
        let found = items.iter().map(|item| match find(model, self, item) {
            (_, By::Memory | By::CutAway) => None,
            (flat, By::Name | By::Likeness | By::Turned) => flat,
        });
        found.collect()
    }

    /// What `dimension` reads on `model`, with its tolerance and its own text.
    #[must_use]
    pub fn read(&self, model: &BuiltModel, dimension: &Dimension, unit: LengthUnit) -> Measured {
        let angle = dimension.measures.is_angle();
        let writing = Writing {
            unit,
            decimals: dimension.decimals,
        };
        let tolerance = dimension.applied_tolerance();
        let fine = tolerance.map_or(writing, |off| writing.as_fine_as(off, angle));
        let writing = match dimension.decimals {
            Some(_) => writing,
            None => fine,
        };
        // A saved dimension can ask for more, which only its tolerance in inches takes.
        let number = Writing {
            unit,
            decimals: dimension
                .decimals
                .map_or(fine.decimals, |digits| Some(digits.min(MOST_DIGITS))),
        };
        let mut measured = self.measure(model, &dimension.measures, number);
        measured.finer = (measured.value)
            .map(|value| [number, fine].map(|writing| writing.value(value, angle)))
            .filter(|[chosen, fine]| read_back(chosen) != read_back(fine))
            .map(|[_, fine]| fine);
        if let Some(words) = measured.shape.words_mut() {
            *words = writing.words(&measured.number, dimension);
        }
        measured
    }

    /// The number `measures` gives on `model`.
    #[must_use]
    pub fn measure(&self, model: &BuiltModel, measures: &Measures, writing: Writing) -> Measured {
        let found: Vec<_> = (measures.items())
            .map(|item| find(model, self, item))
            .collect();
        let any = |wanted: By| found.iter().any(|(_, by)| *by == wanted);
        let out = measures.items().any(|item| self.leaves_out(item));
        let lost = (any(By::Memory).then_some(Unmeasured::Gone))
            .or_else(|| out.then_some(Unmeasured::LeftOut))
            .or_else(|| any(By::CutAway).then_some(Unmeasured::CutAway));
        let trust = match lost {
            Some(why) => Trust::Lost(why),
            None if any(By::Likeness) => Trust::Repaired,
            None if any(By::Turned) => Trust::PartTurned,
            None => Trust::Sure,
        };
        let whole = found.iter().all(|(flat, _)| flat.is_some());
        let items: Vec<Flat> = found.into_iter().filter_map(|(flat, _)| flat).collect();
        let kind = kind_of(measures);
        let anchor = anchor(kind, &items);
        let shape = if whole {
            self.shape(kind, &items, rays_of(measures), writing)
        } else {
            Err(Unmeasured::Gone)
        };
        match shape {
            Ok((shape, value)) => Measured {
                value: (lost.is_none() && value.is_finite()).then_some(value),
                number: shape.words().to_owned(),
                trust,
                anchor,
                shape,
                finer: None,
            },
            Err(why) => Measured {
                trust: Trust::Lost(lost.unwrap_or(why)),
                anchor,
                shape: Shape::Bare("?".into()),
                value: None,
                number: "?".into(),
                finer: None,
            },
        }
    }

    /// The kinds of dimension `items` can have with that many digits after the point, the usual one
    /// first.
    #[must_use]
    pub fn kinds(&self, items: &[Flat], decimals: Option<u8>) -> Vec<Kind> {
        let round = matches!(items, [Flat { round: Some(round), .. }] if !round.whole);
        let order = if round {
            [Kind::Radius, Kind::Diameter]
        } else {
            [Kind::Diameter, Kind::Radius]
        };
        let writing = Writing {
            unit: LengthUnit::Millimeters,
            decimals,
        };
        let slanted = ways(items).is_some_and(|[a, b]| !parallel(a, b, PARALLEL));
        let has = |kind: &Kind| match self.shape(*kind, items, NO_RAYS, writing) {
            Ok((Shape::Between { ends: [a, b], .. }, _)) => (a.at - b.at).abs() > NEAR && !slanted,
            Ok((Shape::Corner { words, .. }, _)) => !matches!(read_back(&words), Some(0.0 | 180.0)),
            shape => shape.is_ok(),
        };
        let mut kinds: Vec<_> = (order.into_iter()).filter(has).collect();
        kinds.extend(Some(Kind::Aligned).filter(has));
        // Level and upright are ways of their own only between two places that lie askew.
        let askew = ends_of(items).is_some_and(|[a, b]| {
            let level = |way: P| parallel(way, [1.0, 0.0], PARALLEL);
            unit(sub(b, a)).is_some_and(|way| !level(way) && !level(across(way)))
        });
        if askew {
            kinds.extend([Kind::Horizontal, Kind::Vertical].into_iter().filter(has));
        }
        kinds.extend(Some(Kind::Angle).filter(has));
        kinds
    }

    /// The kind a number `at` a place gives `items`: level or upright beside two places that lie
    /// askew, else the usual one.
    #[must_use]
    pub fn kind_at(&self, items: &[Flat], decimals: Option<u8>, at: P) -> Option<Kind> {
        let kinds = self.kinds(items, decimals);
        let usual = kinds.first().copied()?;
        if let ([Kind::Aligned, ..], Some([a, b])) = (kinds.as_slice(), ends_of(items)) {
            let within =
                |axis: usize| a[axis].min(b[axis]) < at[axis] && at[axis] < a[axis].max(b[axis]);
            let beside = [
                (Kind::Horizontal, within(0) && !within(1)),
                (Kind::Vertical, within(1) && !within(0)),
            ];
            let beside =
                (beside.into_iter()).find(|(kind, beside)| *beside && kinds.contains(kind));
            return Some(beside.map_or(usual, |(kind, _)| kind))
                .filter(|kind| kinds.contains(kind));
        }
        Some(usual)
    }

    /// The kind of a dimension of `items` nobody chose one for: what a number `at` a place gives
    /// them, else the usual one.
    #[must_use]
    pub fn suggested(&self, items: &[Flat], decimals: Option<u8>, at: Option<P>) -> Option<Kind> {
        at.and_then(|at| self.kind_at(items, decimals, at))
            .or_else(|| self.kinds(items, decimals).first().copied())
    }

    /// What a dimension of `kind` measures of `items`, which show as `flats`. The sides of an angle
    /// are those its number lies in, `pointed` at from the middle of the view, or where a `saved`
    /// number counts from its anchor.
    #[must_use]
    pub fn measures(
        &self,
        kind: Kind,
        items: &[ItemRef],
        flats: &[Flat],
        pointed: Option<P>,
        saved: Option<[Finite; 2]>,
    ) -> Option<Measures> {
        let kept = || Some(add(anchor(kind, flats), saved?.map(Finite::get)));
        measures(kind, items, self.rays(flats, pointed.or_else(kept)))
    }

    /// Why two `items` have no [`Self::kinds`].
    #[must_use]
    pub fn refused(&self, items: &[Flat]) -> Refused {
        if stand_apart(items) {
            return Refused::Apart;
        }
        if self.seen == Seen::Iso {
            return Refused::Shortened;
        }
        if crossing(items).is_some() {
            Refused::AlmostParallel
        } else {
            Refused::Nothing
        }
    }

    /// The sides of the angle between `items` that has a number `at` a place in it, or without one
    /// of the angle both edges lie on.
    #[must_use]
    pub fn rays(&self, items: &[Flat], at: Option<P>) -> [Ray; 2] {
        let Some((corner, lines)) = crossing(items) else {
            return NO_RAYS;
        };
        let ways = lines.map(|(_, way)| way);
        let square = dot(ways[0], across(ways[1]));
        // The place in steps along both lines says between which halves of them it lies.
        let steps = at.map(|at| {
            let off = sub(at, corner);
            let along = [dot(off, across(ways[1])), -dot(off, across(ways[0]))];
            along.map(|along| along / square)
        });
        [0, 1].map(|side| {
            let (ends, way) = lines[side];
            let reach = ends.map(|end| dot(sub(end, corner), way));
            let onto = if reach[0] + reach[1] < 0.0 { -1.0 } else { 1.0 };
            let taken = steps.map_or(onto, |steps| steps[side].signum());
            let along = items[side].along.unwrap_or_default() * taken;
            let along = <[f64; 3]>::from(along)
                .map(|along| Finite::try_from(along).unwrap_or(Finite::ZERO));
            if is_inside(reach) {
                Ray::Along(along)
            } else if taken * onto > 0.0 {
                Ray::Toward(along)
            } else {
                Ray::Away(along)
            }
        })
    }

    /// What the number of one straight edge would be in a view square to it, `None` when that is
    /// the number it has.
    #[must_use]
    pub fn true_length(&self, items: &[Flat], writing: Writing) -> Option<String> {
        let shown = self.shape(Kind::Aligned, items, NO_RAYS, writing);
        match (items, shown) {
            ([only], Ok((Shape::Between { words, .. }, _))) => {
                Some(writing.length(only.length)).filter(|own| *own != words)
            }
            _ => None,
        }
    }

    fn shape(
        &self,
        kind: Kind,
        items: &[Flat],
        rays: [Ray; 2],
        writing: Writing,
    ) -> Result<(Shape, f64), Unmeasured> {
        if stand_apart(items) {
            return Err(Unmeasured::Apart);
        }
        let along = match kind {
            Kind::Radius | Kind::Diameter => {
                let [Flat {
                    round: Some(round), ..
                }] = items
                else {
                    return Err(Unmeasured::Turned);
                };
                let diameter = kind == Kind::Diameter;
                let value = if diameter {
                    round.radius * 2.0
                } else {
                    round.radius
                };
                return Ok((round_shape(round, diameter, writing, value), value));
            }
            Kind::Angle => return self.corner(items, rays, writing),
            Kind::Aligned => Along::Aligned,
            Kind::Horizontal => Along::Horizontal,
            Kind::Vertical => Along::Vertical,
        };
        self.distance(items, along, writing)
    }

    fn corner(
        &self,
        items: &[Flat],
        rays: [Ray; 2],
        writing: Writing,
    ) -> Result<(Shape, f64), Unmeasured> {
        if self.seen == Seen::Iso {
            return Err(Unmeasured::Shortened);
        }
        let (corner, lines) = crossing(items).ok_or(Unmeasured::Turned)?;
        let sides = [0, 1].map(|side| {
            let (ends, way) = lines[side];
            let reach = ends.map(|end| dot(sub(end, corner), way));
            // An edit can turn an edge round, so its middle tells better than a direction while it
            // lies on one side of the corner.
            let turn = match rays[side] {
                Ray::Toward(_) if !is_inside(reach) => reach[0] + reach[1],
                Ray::Away(_) if !is_inside(reach) => -reach[0] - reach[1],
                Ray::Toward(along) | Ray::Away(along) | Ray::Along(along) => {
                    let along = Vector3::from(along.map(Finite::get));
                    items[side].along.unwrap_or_default().dot(&along)
                }
            };
            let way = if turn < 0.0 { times(way, -1.0) } else { way };
            let reach = ends.map(|end| dot(sub(end, corner), way));
            Side {
                way,
                reach: [reach[0].min(reach[1]), reach[0].max(reach[1])],
            }
        });
        let between = dot(sides[0].way, sides[1].way).clamp(-1.0, 1.0).acos();
        let degrees = between.to_degrees();
        Ok((
            Shape::Corner {
                corner,
                sides,
                words: writing.angle(degrees),
            },
            degrees,
        ))
    }

    fn distance(
        &self,
        items: &[Flat],
        along: Along,
        writing: Writing,
    ) -> Result<(Shape, f64), Unmeasured> {
        let iso = self.seen == Seen::Iso;
        if iso && (items.len() > 1 || along != Along::Aligned) {
            return Err(Unmeasured::Shortened);
        }
        let axis = match along {
            Along::Horizontal => Some([1.0, 0.0]),
            Along::Vertical => Some([0.0, 1.0]),
            Along::Aligned => None,
        };
        let lines: Vec<P> = (items.iter())
            .filter_map(|item| match item.place {
                Place::Line([a, b]) => unit(sub(b, a)),
                Place::Point(_) => None,
            })
            .collect();
        let way = if let Some([a, b]) = ends_of(items) {
            axis.or_else(|| unit(sub(b, a))).unwrap_or([1.0, 0.0])
        } else {
            // A distance to a line is only one square to it.
            let square = lines.first().map(|line| across(*line));
            let square = square.ok_or(Unmeasured::Turned)?;
            let askew = (lines.iter()).any(|line| !parallel(*line, lines[0], STILL_PARALLEL))
                || axis.is_some_and(|axis| !parallel(axis, square, STILL_PARALLEL));
            if askew || items.len() != 2 {
                return Err(Unmeasured::Turned);
            }
            axis.unwrap_or(square)
        };
        let over = across(way);
        let end = |points: [P; 2]| {
            let reach = points.map(|point| dot(point, over));
            End {
                at: dot(times(add(points[0], points[1]), 0.5), way),
                reach: [reach[0].min(reach[1]), reach[0].max(reach[1])],
            }
        };
        let ends = match items {
            [item] => match item.place {
                Place::Line([a, b]) if item.round.is_none() => [end([a; 2]), end([b; 2])],
                _ => return Err(Unmeasured::Turned),
            },
            [a, b] => [a, b].map(|item| match item.place {
                Place::Point(at) => end([at; 2]),
                Place::Line(ends) => end(ends),
            }),
            _ => return Err(Unmeasured::Turned),
        };
        let apart = if iso {
            items[0].length
        } else {
            (ends[1].at - ends[0].at).abs() / self.factor
        };
        Ok((
            Shape::Between {
                along: way,
                ends,
                words: writing.length(apart),
            },
            apart,
        ))
    }
}

/// The two places a distance lies between, `None` when it is one to a line.
const fn ends_of(items: &[Flat]) -> Option<[P; 2]> {
    match items {
        [Flat {
            place: Place::Line(ends),
            round: None,
            ..
        }] => Some(*ends),
        [Flat {
            place: Place::Point(a),
            ..
        }, Flat {
            place: Place::Point(b),
            ..
        }] => Some([*a, *b]),
        _ => None,
    }
}

/// Whether an exploded view moved the parts of two items apart, so what lies between them is no
/// length of the assembly.
fn stand_apart(items: &[Flat]) -> bool {
    matches!(items, [a, b] if (a.moved - b.moved).norm() > NEAR)
}

/// The directions of two items that show as lines.
fn ways(items: &[Flat]) -> Option<[P; 2]> {
    let way = |item: &Flat| match item.place {
        Place::Line([from, to]) => unit(sub(to, from)),
        Place::Point(_) => None,
    };
    match items {
        [a, b] => Some([way(a)?, way(b)?]),
        _ => None,
    }
}

/// The ends of a straight edge and its direction, at length 1.
type Straight = ([P; 2], P);

/// Where the lines of two straight edges cross, and the ends and direction of each. `None` for
/// other items and parallel edges.
fn crossing(items: &[Flat]) -> Option<(P, [Straight; 2])> {
    let ways = ways(items).filter(|[a, b]| !parallel(*a, *b, PARALLEL))?;
    let [Flat {
        place: Place::Line(a),
        round: None,
        ..
    }, Flat {
        place: Place::Line(b),
        round: None,
        ..
    }] = items
    else {
        return None;
    };
    // Along the first line to where the second one crosses it.
    let far = dot(sub(b[0], a[0]), across(ways[1])) / dot(ways[0], across(ways[1]));
    let corner = add(a[0], times(ways[0], far));
    Some((corner, [(*a, ways[0]), (*b, ways[1])]))
}

/// Whether a corner lies between the ends of an edge that `reach` that far from it along its line.
fn is_inside(reach: [f64; 2]) -> bool {
    reach[0].min(reach[1]) < -NEAR && reach[0].max(reach[1]) > NEAR
}

/// What the place of a number of `kind` counts from: the middle of `items`, for an angle the ends
/// of its edges at the corner, which stay put when an edge or the view gets smaller.
#[must_use]
pub fn anchor(kind: Kind, items: &[Flat]) -> P {
    if let Some((corner, [(a, _), (b, _)])) = crossing(items).filter(|_| kind == Kind::Angle) {
        return times(add(nearest(&a, corner), nearest(&b, corner)), 0.5);
    }
    match items {
        [] => [0.0; 2],
        [only] => only.place.middle(),
        [first, second, ..] => times(add(first.place.middle(), second.place.middle()), 0.5),
    }
}

fn round_shape(round: &Round, across_it: bool, writing: Writing, value: f64) -> Shape {
    let words = if across_it {
        format!("Ø{}", writing.length(value))
    } else {
        format!("R{}", writing.length(value))
    };
    match &round.shows {
        &RoundShows::Circle { center, radius } if across_it => Shape::Across {
            center,
            radius,
            words,
        },
        &RoundShows::Circle { center, radius } => Shape::Leader {
            outlines: vec![circle(center, radius)],
            words,
        },
        RoundShows::Side(sides) if across_it => {
            let along = unit(sub(sides[1][0], sides[0][0])).unwrap_or([1.0, 0.0]);
            let over = across(along);
            let ends = sides.map(|side| {
                let reach = side.map(|point| dot(point, over));
                End {
                    at: dot(side[0], along),
                    reach: [reach[0].min(reach[1]), reach[0].max(reach[1])],
                }
            });
            Shape::Between { along, ends, words }
        }
        RoundShows::Side(sides) => Shape::Leader {
            outlines: sides.map(|side| side.to_vec()).to_vec(),
            words,
        },
        RoundShows::Outline(outlines) => Shape::Leader {
            outlines: outlines.clone(),
            words,
        },
    }
}

/// The kind of `measures`.
#[must_use]
pub const fn kind_of(measures: &Measures) -> Kind {
    match measures {
        Measures::Distance { along, .. } => match along {
            Along::Horizontal => Kind::Horizontal,
            Along::Vertical => Kind::Vertical,
            Along::Aligned => Kind::Aligned,
        },
        Measures::Radius(_) => Kind::Radius,
        Measures::Diameter(_) => Kind::Diameter,
        Measures::Angle { .. } => Kind::Angle,
    }
}

/// The sides of anything but an angle, which nothing reads.
pub const NO_RAYS: [Ray; 2] = [Ray::Toward([Finite::ZERO; 3]); 2];

/// The sides of the angle `measures` is.
#[must_use]
pub const fn rays_of(measures: &Measures) -> [Ray; 2] {
    match measures {
        Measures::Angle { rays, .. } => *rays,
        _ => NO_RAYS,
    }
}

/// The dimension of `kind` of `items`, an angle between `rays`. `None` for a number of items it
/// does not take.
#[must_use]
pub fn measures(kind: Kind, items: &[ItemRef], rays: [Ray; 2]) -> Option<Measures> {
    let mut items = items.to_vec();
    if items.iter().all(|item| item.path == items[0].path) {
        // A part turns as a whole, so what lies in it stays the same.
        for cut in items.iter_mut().filter_map(|item| item.cut.as_mut()) {
            cut.in_model = None;
        }
    }
    let items = items.as_slice();
    let distance = |along| match items {
        [from] => Some(Measures::Distance {
            from: from.clone(),
            to: None,
            along,
        }),
        [from, to] => Some(Measures::Distance {
            from: from.clone(),
            to: Some(to.clone()),
            along,
        }),
        _ => None,
    };
    match (kind, items) {
        (Kind::Aligned, _) => distance(Along::Aligned),
        (Kind::Horizontal, _) => distance(Along::Horizontal),
        (Kind::Vertical, _) => distance(Along::Vertical),
        (Kind::Diameter, [of]) => Some(Measures::Diameter(of.clone())),
        (Kind::Radius, [of]) => Some(Measures::Radius(of.clone())),
        (Kind::Angle, [from, to]) => Some(Measures::Angle {
            from: from.clone(),
            to: to.clone(),
            rays,
        }),
        _ => None,
    }
}

/// `saved` with its items saved anew after what `looking` shows for them in `model`, `None` when
/// one is gone.
#[must_use]
pub fn confirmed_measures(
    model: &BuiltModel,
    looking: &Looking,
    saved: &Measures,
) -> Option<Measures> {
    let items = saved.items().map(|item| confirmed(model, looking, item));
    let items: Option<Vec<_>> = items.collect();
    measures(kind_of(saved), &items?, rays_of(saved))
}

/// The number `words` read as, whatever zeros they end with.
fn read_back(words: &str) -> Option<f64> {
    words.trim_end_matches('°').parse().ok()
}

/// `left` and `right` in a line. A space keeps letters and digits apart, so that a text beside a
/// number never makes another number of it.
fn beside(left: &str, right: &str) -> String {
    let ends = |letter: char| letter.is_alphanumeric() || matches!(letter, '.' | ',' | '°');
    let mut first = right.chars();
    let starts = match first.next() {
        // The point of a number, not the one that ends a sentence.
        Some('.' | ',') => first.next().is_some_and(char::is_numeric),
        letter => letter.is_some_and(char::is_alphanumeric),
    };
    let gap = if starts && left.chars().next_back().is_some_and(ends) {
        " "
    } else {
        ""
    };
    format!("{left}{gap}{right}")
}

impl Writing {
    /// `length` millimeters in the unit.
    #[must_use]
    pub fn length(self, length: f64) -> String {
        match self.unit {
            LengthUnit::Millimeters => self.number(length, MM_DIGITS, true),
            // Drawings in inches write every digit, after ASME Y14.5.
            LengthUnit::Inches => self.number(length / 25.4, INCH_DIGITS, false),
        }
    }

    /// `number` with the tolerance and the text of `dimension`.
    fn words(self, number: &str, dimension: &Dimension) -> String {
        let (before, after) = match &dimension.text {
            None => ("", ""),
            Some(DimensionText::Around { before, after }) => (before.as_str(), after.as_str()),
            Some(DimensionText::Instead(text)) => return text.clone(),
        };
        let angle = dimension.measures.is_angle();
        let off = |limit: Finite| self.deviation(limit.get(), angle);
        // On one line, the upper limit first with a stroke between them, after ISO 129-1.
        let tolerance = match dimension.applied_tolerance() {
            None => String::new(),
            Some(Tolerance::Symmetric(limit)) => format!(" ±{}", off(*limit)),
            Some(Tolerance::Limits { upper, lower })
                if (upper.get() + lower.get()).abs() < f64::EPSILON =>
            {
                format!(" ±{}", off(*upper))
            }
            Some(Tolerance::Limits { upper, lower }) => {
                let [high, low] = self.limits(upper.get(), lower.get(), angle);
                let sign = |limit: Finite| if limit.get() > 0.0 { "+" } else { "" };
                format!(" {}{high}/{}{low}", sign(*upper), sign(*lower))
            }
            Some(Tolerance::Fit(code)) => format!(" {code}"),
        };
        beside(&beside(before, &format!("{number}{tolerance}")), after)
    }

    /// `value` millimeters, or degrees of an `angle`.
    fn value(self, value: f64, angle: bool) -> String {
        if angle {
            self.angle(value)
        } else {
            self.length(value)
        }
    }

    /// It with the usual digits, or as many as `tolerance` has where that is more. A coarser
    /// number would shift what the tolerance allows.
    fn as_fine_as(self, tolerance: &Tolerance, angle: bool) -> Self {
        let digits = |limit: Finite| self.digits(limit.get(), angle);
        let needed = match tolerance {
            Tolerance::Symmetric(off) => digits(*off),
            Tolerance::Limits { upper, lower }
                if !angle && self.unit.merges_limits(upper.get(), lower.get()) =>
            {
                self.converted_digits()
            }
            Tolerance::Limits { upper, lower } => digits(*upper).max(digits(*lower)),
            Tolerance::Fit(_) => 0,
        };
        let usual = match self.unit {
            _ if angle => ANGLE_DIGITS,
            LengthUnit::Millimeters => MM_DIGITS,
            LengthUnit::Inches => INCH_DIGITS,
        };
        Self {
            decimals: Some(needed.max(usual)),
            ..self
        }
    }

    /// The digits after the point `limit` needs, up to 4 of a millimeter or a degree and 6 of an
    /// inch.
    fn digits(self, limit: f64, angle: bool) -> u8 {
        let inches = self.unit == LengthUnit::Inches && !angle;
        let (number, most) = if inches {
            (limit / 25.4, 6)
        } else {
            (limit, 4)
        };
        let text = format!("{number:.most$}");
        let zeros = text.len() - text.trim_end_matches('0').len();
        u8::try_from(most.saturating_sub(zeros)).unwrap_or(6)
    }

    const fn converted_digits(self) -> u8 {
        match self.unit {
            LengthUnit::Millimeters => CONVERTED_MM_DIGITS,
            LengthUnit::Inches => CONVERTED_INCH_DIGITS,
        }
    }

    /// The two deviations of a dimension. Older drawings may already be in a unit
    /// that would round them to the same number. Keep both in the editor and on paper.
    #[must_use]
    pub fn limits(self, upper: f64, lower: f64, angle: bool) -> [String; 2] {
        if angle || !self.unit.merges_limits(upper, lower) {
            return [upper, lower].map(|off| self.deviation(off, angle));
        }
        let fine = Self {
            decimals: Some(self.converted_digits()),
            ..self
        };
        [upper, lower].map(|off| fine.length(off))
    }

    /// How far a size may be off, `limit` millimeters or degrees. It has the digits it needs, so
    /// that no rounding widens it, and in inches at least those of the number, after ASME Y14.5.
    #[must_use]
    pub fn deviation(self, limit: f64, angle: bool) -> String {
        let inches = self.unit == LengthUnit::Inches && !angle;
        let (number, least) = if inches {
            (limit / 25.4, self.decimals.unwrap_or(INCH_DIGITS))
        } else {
            (limit, 0)
        };
        if number == 0.0 {
            return "0".into();
        }
        let digits = usize::from(self.digits(limit, angle).max(least));
        let text = format!("{number:.digits$}");
        if angle {
            text + "°"
        } else {
            text
        }
    }

    fn angle(self, degrees: f64) -> String {
        format!("{}°", self.number(degrees, ANGLE_DIGITS, true))
    }

    fn number(self, number: f64, usual: u8, short: bool) -> String {
        let decimals = usize::from(self.decimals.unwrap_or(usual).min(CONVERTED_INCH_DIGITS));
        let text = format!("{number:.decimals$}");
        if short && text.contains('.') {
            return text.trim_end_matches('0').trim_end_matches('.').to_owned();
        }
        text
    }
}

impl Measured {
    /// The unrounded number in millimeters, or degrees for an angle.
    /// A lost association has no current value, even if its old label remains.
    #[must_use]
    pub const fn value(&self) -> Option<f64> {
        self.value
    }

    /// What a number `at` a place from the middle of the view is saved as, counted from
    /// [`Self::anchor`].
    #[must_use]
    pub fn offset(&self, at: P) -> [Finite; 2] {
        sub(at, self.anchor).map(fine)
    }

    /// It drawn with its number `at` a place counted from [`Self::anchor`].
    #[must_use]
    pub fn mark(&self, at: P) -> Mark {
        let at = add(self.anchor, at);
        let mut mark = match &self.shape {
            Shape::Between { along, ends, words } => between(*along, *ends, at, words),
            Shape::Leader { outlines, words } => leader(outlines, at, words),
            Shape::Across {
                center,
                radius,
                words,
            } => through(*center, *radius, at, words),
            Shape::Corner {
                corner,
                sides,
                words,
            } => corner_mark(*corner, *sides, at, words),
            Shape::Bare(words) => Mark {
                lines: Vec::new(),
                arrows: Vec::new(),
                text: number(at, [1.0, 0.0], words),
            },
        };
        if matches!(self.trust, Trust::Lost(_)) {
            mark.lines.push(mark.strike());
        }
        mark
    }

    /// Where its number goes beside `view`, the box around the view, counted from
    /// [`Self::anchor`], and where on the other side of the view, the same without one.
    #[must_use]
    pub fn beside(&self, view: Area) -> [P; 2] {
        let at = match &self.shape {
            Shape::Between { along, ends, words } => {
                let over = across(*along);
                let corners = [
                    view.low,
                    view.high,
                    [view.low[0], view.high[1]],
                    [view.high[0], view.low[1]],
                ];
                let heights = corners.map(|corner| dot(corner, over));
                let low = heights.into_iter().fold(f64::INFINITY, f64::min) - BESIDE;
                let high = heights.into_iter().fold(f64::NEG_INFINITY, f64::max) + BESIDE;
                let middle = f64::midpoint(
                    f64::midpoint(ends[0].reach[0], ends[1].reach[0]),
                    f64::midpoint(ends[0].reach[1], ends[1].reach[1]),
                );
                // Below and on the right where both are as near, the sides numbers read from.
                let nearer_low = if dot(readable(over), over) > 0.0 {
                    middle - low <= high - middle + NEAR
                } else {
                    middle - low < high - middle - NEAR
                };
                let heights = if nearer_low { [low, high] } else { [high, low] };
                let (from, to) = (ends[0].at.min(ends[1].at), ends[0].at.max(ends[1].at));
                let wide = font::width(words, HEIGHT);
                let place = if wide + 1.0 < to - from {
                    f64::midpoint(from, to)
                } else {
                    to + ARROW[0] + PAST + wide / 2.0 + 1.0
                };
                let at = |height| add(times(*along, place), times(over, height));
                return heights.map(|height| sub(at(height), self.anchor));
            }
            Shape::Leader { outlines, .. } => {
                let points = outlines.iter().flatten();
                let out = points.max_by(|a, b| (a[0] + a[1]).total_cmp(&(b[0] + b[1])));
                add(out.copied().unwrap_or(self.anchor), [BESIDE * 1.5, BESIDE])
            }
            Shape::Across { center, radius, .. } => {
                let out = radius * std::f64::consts::FRAC_1_SQRT_2;
                add(*center, [BESIDE.mul_add(1.5, out), out + BESIDE])
            }
            Shape::Corner { corner, sides, .. } => {
                let way = unit(add(sides[0].way, sides[1].way)).unwrap_or([1.0, 0.0]);
                add(*corner, times(way, 2.0 * BESIDE))
            }
            Shape::Bare(_) => self.anchor,
        };
        [sub(at, self.anchor); 2]
    }

    /// Where the number of a new one goes that nobody placed: beside the `view` it lies in on
    /// `sheet`, or on the other side when it would lie on the title block here and clear of what
    /// is `taken` there.
    #[must_use]
    pub fn new_place(
        &self,
        sheet: &Sheet,
        view: Area,
        taken: impl FnOnce() -> Vec<Area>,
    ) -> [Finite; 2] {
        let [usual, other] = self.beside(Area::around([0.0; 2], view.size()));
        let areas = [usual, other].map(|at| {
            let mark = self.mark(at).moved(view.middle());
            Area::of(mark.points())
        });
        let on_title = areas[0].is_some_and(|area| sheet.title_block().overlaps(&area));
        let at = if on_title && number_goes_across(sheet, areas, &taken()) {
            other
        } else {
            usual
        };
        at.map(fine)
    }

    /// All that is written on the sheet: its number with its tolerance and own text.
    #[must_use]
    pub fn words(&self) -> &str {
        self.shape.words()
    }

    /// The number the model gives, also when a text stands in its place.
    #[must_use]
    pub fn number(&self) -> &str {
        &self.number
    }

    /// The number with the digits its tolerance needs, where those a person chose make it read as
    /// another size.
    #[must_use]
    pub fn finer(&self) -> Option<&str> {
        self.finer.as_deref()
    }
}

impl Mark {
    /// A line through the number.
    fn strike(&self) -> Curve2 {
        let [start, end, above, over] = self.text.corners();
        let ends = [times(add(start, over), 0.5), times(add(end, above), 0.5)];
        let past = unit(sub(ends[1], ends[0])).unwrap_or_default();
        Curve2::Line([sub(ends[0], past), add(ends[1], past)])
    }

    /// How far `at` lies from its number or its lines, zero on the number.
    #[must_use]
    pub fn distance(&self, at: P) -> f64 {
        let lines =
            (self.lines.iter()).map(|line| length(sub(nearest(&line.points(0.05), at), at)));
        lines.fold(self.text.distance(at), f64::min)
    }

    /// Points on all it is drawn with, none of it reaching past the box around them.
    pub fn points(&self) -> impl Iterator<Item = P> + '_ {
        let lines = self.lines.iter().flat_map(|line| line.points(0.05));
        let arrows = self.arrows.iter().flatten().copied();
        lines.chain(arrows).chain(self.text.corners())
    }

    /// It moved by `by`.
    #[must_use]
    pub fn moved(mut self, by: P) -> Self {
        for line in &mut self.lines {
            match line {
                Curve2::Line(ends) => *ends = ends.map(|end| add(end, by)),
                Curve2::Arc { center, .. } | Curve2::Ellipse { center, .. } => {
                    *center = add(*center, by);
                }
                Curve2::Polyline(points) => {
                    for point in points {
                        *point = add(*point, by);
                    }
                }
            }
        }
        for arrow in &mut self.arrows {
            *arrow = arrow.map(|corner| add(corner, by));
        }
        self.text.at = add(self.text.at, by);
        self
    }
}

/// `way`, or against it when text along it would stand on its head or read from the left.
fn readable(way: P) -> P {
    if way[0] < -NEAR || (way[0] < NEAR && way[1] < 0.0) {
        times(way, -1.0)
    } else {
        way
    }
}

/// `words` with their middle over `at` of a line that runs `way`.
fn number(at: P, way: P, words: &str) -> Text {
    let way = readable(way);
    let half = font::width(words, HEIGHT) / 2.0;
    let start = add(add(at, times(way, -half)), times(across(way), LIFT));
    Text::new(start, HEIGHT, words).turned(way[1].atan2(way[0]), Pen::Dimension)
}

/// The arrow head whose tip points `way` at `tip`.
fn arrow(tip: P, way: P) -> Arrow {
    let [long, half] = ARROW;
    let back = sub(tip, times(way, long));
    let side = times(across(way), half);
    [tip, add(back, side), sub(back, side)]
}

fn between(along: P, ends: [End; 2], at: P, words: &str) -> Mark {
    let over = across(along);
    let (middle, height) = (dot(at, along), dot(at, over));
    let on = |x: f64, y: f64| add(times(along, x), times(over, y));
    let mut lines = Vec::new();
    for end in &ends {
        let from = height.clamp(end.reach[0], end.reach[1]);
        let way = (height - from).signum();
        if (height - from).abs() > GAP {
            lines.push(Curve2::Line([
                on(end.at, way.mul_add(GAP, from)),
                on(end.at, way.mul_add(PAST, height)),
            ]));
        }
    }
    let (low, high) = (ends[0].at.min(ends[1].at), ends[0].at.max(ends[1].at));
    let tight = high - low < 2.0f64.mul_add(ARROW[0], PAST);
    let half = font::width(words, HEIGHT) / 2.0;
    let out = if tight { ARROW[0] + PAST } else { 0.0 };
    // The line runs on under a number beside it.
    let mut line = [low - out, high + out];
    if middle < low || middle > high {
        line = [line[0].min(middle - half), line[1].max(middle + half)];
    }
    lines.push(Curve2::Line(line.map(|x| on(x, height))));
    let outward = if tight { -1.0 } else { 1.0 };
    Mark {
        lines,
        arrows: vec![
            arrow(on(low, height), times(along, -outward)),
            arrow(on(high, height), times(along, outward)),
        ],
        text: number(at, along, words),
    }
}

/// The level line under a number `at` a place, its end toward `to` first.
fn shelf(at: P, to: P, words: &str) -> [P; 2] {
    let half = font::width(words, HEIGHT) / 2.0;
    let way = if to[0] <= at[0] { -half } else { half };
    [[at[0] + way, at[1]], [at[0] - way, at[1]]]
}

fn leader(outlines: &[Vec<P>], at: P, words: &str) -> Mark {
    let nearest_to = |at: P| {
        let found = outlines.iter().map(|outline| nearest(outline, at));
        found
            .min_by(|a, b| length(sub(*a, at)).total_cmp(&length(sub(*b, at))))
            .unwrap_or(at)
    };
    let shelf = shelf(at, nearest_to(at), words);
    let tip = nearest_to(shelf[0]);
    let way = unit(sub(tip, shelf[0]));
    Mark {
        lines: vec![Curve2::Polyline(vec![tip, shelf[0], shelf[1]])],
        arrows: way.into_iter().map(|way| arrow(tip, way)).collect(),
        text: number(at, [1.0, 0.0], words),
    }
}

/// The diameter of a circle: a line across it with the number on it, or with one beside it.
fn through(center: P, radius: f64, at: P, words: &str) -> Mark {
    let inside = length(sub(at, center)) < radius;
    let shelf = shelf(at, center, words);
    let toward = if inside { at } else { shelf[0] };
    let slope = [std::f64::consts::FRAC_1_SQRT_2; 2];
    let way = unit(sub(toward, center)).unwrap_or(slope);
    let on = |x: f64| add(center, times(way, x));
    if inside {
        let end = |at: f64| End {
            at,
            reach: [0.0; 2],
        };
        let own = [end(-radius), end(radius)];
        return between(way, own, sub(at, center), words).moved(center);
    }
    let tight = radius < ARROW[0] + 1.0;
    let mut arrows = vec![arrow(
        on(radius),
        times(way, if tight { -1.0 } else { 1.0 }),
    )];
    let mut points = vec![on(radius), shelf[0], shelf[1]];
    if !tight {
        arrows.push(arrow(on(-radius), times(way, -1.0)));
        points.insert(0, on(-radius));
    }
    Mark {
        lines: vec![Curve2::Polyline(points)],
        arrows,
        text: number(at, [1.0, 0.0], words),
    }
}

fn corner_mark(corner: P, mut sides: [Side; 2], at: P, words: &str) -> Mark {
    let off = sub(at, corner);
    let radius = length(off).max(1.0);
    if dot(across(sides[0].way), sides[1].way) < 0.0 {
        sides.swap(0, 1);
    }
    let [from, to] = sides.map(|side| side.way);
    let sweep = dot(from, to).clamp(-1.0, 1.0).acos();
    let start = from[1].atan2(from[0]);
    let mut lines = Vec::new();
    for Side { way, reach } in sides {
        let [low, high] = reach;
        let ends = if radius > high {
            [high + GAP, radius + PAST]
        } else if radius < low {
            [low - GAP, radius - PAST]
        } else {
            continue;
        };
        if (ends[1] - ends[0]) * (radius - f64::midpoint(low, high)) > 0.0 {
            lines.push(Curve2::Line(ends.map(|far| add(corner, times(way, far)))));
        }
    }
    let tight = radius * sweep < 2.0f64.mul_add(ARROW[0], PAST);
    let out = if tight {
        (ARROW[0] + PAST) / radius
    } else {
        0.0
    };
    // The arc runs on to a number beside the angle, the shorter way round.
    let turn = dot(across(from), off).atan2(dot(from, off));
    let past = turn.rem_euclid(TAU) - sweep;
    let short = TAU - turn.rem_euclid(TAU);
    let [before, after] = if past <= 0.0 {
        [out, out]
    } else if past < short {
        [out, out.max(past)]
    } else {
        [out.max(short), out]
    };
    lines.push(Curve2::Arc {
        center: corner,
        radius,
        start: start - before,
        sweep: before + sweep + after,
    });
    // The head lies on the arc, so it turns a little against its tangent.
    let lean = ARROW[0] / 2.0 / radius;
    let arrows = [(start, -1.0), (start + sweep, 1.0)].map(|(angle, end): (f64, f64)| {
        let (sin, cos) = angle.sin_cos();
        let tip = add(corner, [radius * cos, radius * sin]);
        let outward = if tight { -end } else { end };
        let (sin, cos) = outward.mul_add(-lean, angle).sin_cos();
        arrow(tip, times([-sin, cos], outward))
    });
    let around = across(unit(off).unwrap_or([0.0, 1.0]));
    Mark {
        lines,
        arrows: arrows.to_vec(),
        text: number(at, around, words),
    }
}

/// The place of the line through `points` nearest to `at`.
#[must_use]
pub fn nearest(points: &[P], at: P) -> P {
    let mut best = points.first().copied().unwrap_or(at);
    for ends in points.windows(2) {
        let run = sub(ends[1], ends[0]);
        let part = dot(sub(at, ends[0]), run) / dot(run, run);
        let part = if part.is_finite() {
            part.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let on = add(ends[0], times(run, part));
        if length(sub(on, at)) < length(sub(best, at)) {
            best = on;
        }
    }
    best
}

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn times(a: P, by: f64) -> P {
    a.map(|along| along * by)
}

fn dot(a: P, b: P) -> f64 {
    a[0].mul_add(b[0], a[1] * b[1])
}

/// `a` turned a quarter counterclockwise.
const fn across(a: P) -> P {
    [-a[1], a[0]]
}

fn length(a: P) -> f64 {
    a[0].hypot(a[1])
}

/// `a` at length 1, `None` when it has none.
fn unit(a: P) -> Option<P> {
    let long = length(a);
    (long > 1e-12).then(|| times(a, 1.0 / long))
}
