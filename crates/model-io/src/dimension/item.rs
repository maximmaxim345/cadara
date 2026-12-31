//! The edges and faces dimensions measure, found again in the model and laid onto the view.

use super::cut::{cut_at, goes_away};
use super::{across, add, dot, length, sub, times, unit, Looking, P};
use drawing_module::{Finite, HoleSpot, ItemRef, Seen};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::{GeometryKey, NameTag, RefSelector, TopoName, TopoRef};
use modeling_module::topo::registry::{NameRegistry, Neighbors};
use nalgebra::{Isometry3, Point3, Translation3, Vector3};
use occara::geom::{Direction, Point};
use occara::shape::{Edge, Face, Shape};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::TAU;
use uuid::Uuid;
use view_lines::Item;

/// How many points stand for an arc.
pub(super) const SAMPLES: usize = 181;
/// Directions closer than this are the same.
pub(super) const SAME: f64 = 1e-7;
/// Axes of holes closer than this, in millimeters, are the same.
pub(super) const SAME_AXIS: f64 = 1e-6;

/// What can be measured of an edge or face, in the frame of the model shown.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Solid {
    Line([Point3<f64>; 2]),
    Circle {
        center: Point3<f64>,
        axis: Vector3<f64>,
        radius: f64,
        /// Points along it, the first again as last of a whole one.
        points: Vec<Point3<f64>>,
        whole: bool,
    },
    Cylinder {
        /// The ends of its axis.
        ends: [Point3<f64>; 2],
        radius: f64,
        whole: bool,
    },
}

/// How an item was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Name,
    /// By a name that may be of another one now, its neighbors or its place.
    Likeness,
    /// By its name, on a part that was turned, so that a section may cut it on another side.
    Turned,
    /// It is gone, and this is where it was when it was picked.
    Memory,
    /// A section took it away, or no longer cuts it where it was measured.
    CutAway,
}

/// An item as the view shows it, in millimeters of paper from the middle of the view.
#[derive(Debug, Clone, PartialEq)]
pub struct Flat {
    /// What a distance to it is taken from.
    pub(super) place: Place,
    /// Its length in the model, zero for anything but a straight edge.
    pub(super) length: f64,
    /// Which way a straight edge runs in its part, from the first end of its place.
    pub(super) along: Option<Vector3<f64>>,
    /// How far an exploded view moved its part.
    pub(super) moved: Vector3<f64>,
    pub(super) round: Option<Round>,
    /// It is only where a section cuts a round face or an edge.
    pub(super) cut: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Place {
    Point(P),
    Line([P; 2]),
}

/// A circle, an arc or a cylinder as the view shows it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Round {
    /// In millimeters of the model.
    pub radius: f64,
    pub whole: bool,
    pub shows: RoundShows,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum RoundShows {
    /// Face on, its radius on paper.
    Circle { center: P, radius: f64 },
    /// From its side, as two lines that lie its diameter apart, each a point for a circle.
    Side([[P; 2]; 2]),
    /// Tilted, or only a part of it: the points of its outlines.
    Outline(Vec<Vec<P>>),
}

impl Flat {
    /// Where a section cuts a round face or an edge.
    pub(super) const fn cut(place: Place, length: f64, along: Option<Vector3<f64>>) -> Self {
        Self {
            place,
            length,
            along,
            moved: Vector3::new(0.0, 0.0, 0.0),
            round: None,
            cut: true,
        }
    }

    /// What it is called.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match (&self.round, self.place) {
            (None, Place::Point(_)) if self.cut => "Cut edge",
            (None, Place::Line(_)) if self.cut => "Cut face",
            (None, _) => "Straight edge",
            (Some(_), Place::Line(_)) => "Round face",
            (Some(Round { whole: true, .. }), _) => "Circle",
            (Some(_), _) => "Arc",
        }
    }

    /// The points of the lines that stand for it.
    #[must_use]
    pub fn outline(&self) -> Vec<Vec<P>> {
        match (&self.round, self.place) {
            (None, Place::Point(at)) => vec![vec![at; 2]],
            (None, Place::Line(ends)) => vec![ends.to_vec()],
            (Some(round), _) => match &round.shows {
                &RoundShows::Circle { center, radius } => vec![circle(center, radius)],
                RoundShows::Side([a, b]) => vec![vec![a[0], a[1], b[1], b[0], a[0]]],
                RoundShows::Outline(outlines) => outlines.clone(),
            },
        }
    }
}

/// Points around a circle, the first again as last.
pub(super) fn circle(center: P, radius: f64) -> Vec<P> {
    let at = |degree| {
        let (sin, cos) = f64::from(degree).to_radians().sin_cos();
        add(center, [radius * cos, radius * sin])
    };
    (0..=360).map(at).collect()
}

impl Place {
    pub fn middle(self) -> P {
        match self {
            Self::Point(at) => at,
            Self::Line([a, b]) => times(add(a, b), 0.5),
        }
    }
}

impl Solid {
    fn of_edge(edge: &Edge) -> Option<Self> {
        if edge.is_line() {
            let (from, to) = edge.ends()?;
            return Some(Self::Line([from.into(), to.into()]));
        }
        let (axis, radius) = (edge.circle_axis()?, edge.circle_radius()?);
        let points: Vec<_> = edge.sample(SAMPLES)?.iter().map(point).collect();
        let along = edge.length()?;
        Some(Self::Circle {
            center: point(&axis.location()),
            axis: direction(&axis.direction()),
            radius,
            points,
            whole: along > radius * (TAU - 1e-6),
        })
    }

    pub(super) fn of_face(face: &Face) -> Option<Self> {
        let (span, radius) = (face.cylinder_span()?, face.cylinder_radius()?);
        let ends = [span.start.into(), span.end.into()];
        let around = face.area()? / (nalgebra::distance(&ends[0], &ends[1]) * radius);
        Some(Self::Cylinder {
            ends,
            radius,
            // Holes in it take some of its area away.
            whole: around > TAU * 0.6,
        })
    }

    fn of(shape: &Shape) -> Option<Self> {
        shape.as_edge().map_or_else(
            || Self::of_face(&shape.as_face()?),
            |edge| Self::of_edge(&edge),
        )
    }

    /// The item as `reference` remembers it, `None` where that leaves its place open.
    fn remembered(reference: &TopoRef) -> Option<Self> {
        let print = &reference.fingerprint;
        let center = Point3::from(print.centroid);
        match print.geometry {
            GeometryKey::Line { direction } => {
                let half = Vector3::from(direction).try_normalize(1e-9)? * print.size / 2.0;
                Some(Self::Line([center - half, center + half]))
            }
            GeometryKey::Circle { axis, radius } => {
                let whole = print.size > radius * (TAU - 1e-6);
                let axis = Vector3::from(axis).try_normalize(1e-9)?;
                let [x, y] = square_to(axis);
                let at = |i: i32| {
                    let (sin, cos) = (TAU * f64::from(i) / 180.0).sin_cos();
                    center + (x * cos + y * sin) * radius
                };
                whole.then(|| Self::Circle {
                    center,
                    axis,
                    radius,
                    points: (0..=180).map(at).collect(),
                    whole,
                })
            }
            GeometryKey::Cylinder { axis, radius } => {
                let half =
                    Vector3::from(axis).try_normalize(1e-9)? * print.size / (TAU * radius * 2.0);
                Some(Self::Cylinder {
                    ends: [center - half, center + half],
                    radius,
                    whole: true,
                })
            }
            _ => None,
        }
    }

    fn along(&self) -> Option<Vector3<f64>> {
        match self {
            Self::Line([from, to]) => (to - from).try_normalize(1e-9),
            _ => None,
        }
    }

    pub(super) fn moved(self, by: &Isometry3<f64>) -> Self {
        match self {
            Self::Line(ends) => Self::Line(ends.map(|end| by * end)),
            Self::Circle {
                center,
                axis,
                radius,
                points,
                whole,
            } => Self::Circle {
                center: by * center,
                axis: by * axis,
                radius,
                points: points.into_iter().map(|point| by * point).collect(),
                whole,
            },
            Self::Cylinder {
                ends,
                radius,
                whole,
            } => Self::Cylinder {
                ends: ends.map(|end| by * end),
                radius,
                whole,
            },
        }
    }

    fn seen(&self, looking: &Looking) -> Flat {
        let line = |ends: [P; 2]| {
            if length(sub(ends[1], ends[0])) < SAME {
                Place::Point(ends[0])
            } else {
                Place::Line(ends)
            }
        };
        match self {
            Self::Line(ends) => Flat {
                place: line(ends.map(|end| looking.place(end))),
                length: nalgebra::distance(&ends[0], &ends[1]),
                along: None,
                moved: Vector3::zeros(),
                round: None,
                cut: false,
            },
            Self::Circle {
                center,
                axis,
                radius,
                points,
                whole,
            } => {
                let middle = looking.place(*center);
                let on_paper = radius * looking.factor;
                let [x, y, near] = looking.turned(*axis);
                let shows = if near.abs() > 1.0 - SAME && *whole {
                    RoundShows::Circle {
                        center: middle,
                        radius: on_paper,
                    }
                } else if near.abs() < SAME && *whole {
                    let out = unit(across([x, y])).unwrap_or([1.0, 0.0]);
                    let end = |way: f64| [add(middle, times(out, way * on_paper)); 2];
                    RoundShows::Side([end(-1.0), end(1.0)])
                } else {
                    let points = points.iter().map(|point| looking.place(*point)).collect();
                    RoundShows::Outline(vec![points])
                };
                Flat {
                    place: Place::Point(middle),
                    length: 0.0,
                    along: None,
                    moved: Vector3::zeros(),
                    round: Some(Round {
                        radius: *radius,
                        whole: *whole,
                        shows,
                    }),
                    cut: false,
                }
            }
            Self::Cylinder {
                ends,
                radius,
                whole,
            } => {
                let flat = ends.map(|end| looking.place(end));
                let on_paper = radius * looking.factor;
                let [x, y, near] = looking.turned((ends[1] - ends[0]).normalize());
                let place = if near.abs() > 1.0 - SAME {
                    Place::Point(flat[0])
                } else {
                    line(flat)
                };
                let shows = if matches!(place, Place::Point(_)) {
                    RoundShows::Circle {
                        center: flat[0],
                        radius: on_paper,
                    }
                } else {
                    let out = times(unit(across([x, y])).unwrap_or([1.0, 0.0]), on_paper);
                    let sides = [-1.0, 1.0].map(|way| flat.map(|end| add(end, times(out, way))));
                    if near.abs() < SAME {
                        RoundShows::Side(sides)
                    } else {
                        RoundShows::Outline(sides.map(|side| side.to_vec()).to_vec())
                    }
                };
                Flat {
                    place,
                    length: 0.0,
                    along: None,
                    moved: Vector3::zeros(),
                    round: Some(Round {
                        radius: *radius,
                        whole: *whole,
                        shows,
                    }),
                    cut: false,
                }
            }
        }
    }
}

/// The line the plane of a section draws across `face`, a flat one of a part that stands at `place`.
/// `None` for another face, where the plane does not cross it and in a view that is no section.
fn crossed_by(face: &Face, place: &Isometry3<f64>, looking: &Looking) -> Option<Flat> {
    let Seen::Cut { depth, .. } = looking.seen else {
        return None;
    };
    let normal = place * outward(face)?;
    // With the part to the left of it, so its direction stays when the part changes.
    let way = Vector3::from(looking.frame.toward_viewer()).cross(&normal);
    let way = way.try_normalize(SAME)?;
    let mut ends: Option<[(f64, Point3<f64>); 2]> = None;
    for edge in face.edges() {
        for at in crossings(&edge, place, looking, depth.get()) {
            let far = at.coords.dot(&way);
            let [low, high] = ends.get_or_insert([(far, at); 2]);
            if far < low.0 {
                *low = (far, at);
            }
            if far > high.0 {
                *high = (far, at);
            }
        }
    }
    let ends = ends?.map(|(_, at)| at);
    let length = nalgebra::distance(&ends[0], &ends[1]);
    (length > SAME).then(|| Flat {
        place: Place::Line(ends.map(|end| looking.place(end))),
        length,
        along: Some(place.inverse() * way),
        moved: Vector3::zeros(),
        round: None,
        cut: false,
    })
}

/// Which way a flat `face` looks out of its part, `None` for any other face.
fn outward(face: &Face) -> Option<Vector3<f64>> {
    let normal = direction(&face.surface().as_plane()?.surface_normal());
    Some(if face.is_reversed() { -normal } else { normal })
}

/// Where `edge` of a part that stands at `place` passes the plane of a section at `depth`.
pub(super) fn crossings(
    edge: &Edge,
    place: &Isometry3<f64>,
    looking: &Looking,
    depth: f64,
) -> Vec<Point3<f64>> {
    /// How many points stand for a curve that is no circle.
    const FINE: usize = 1001;
    let viewer = Vector3::from(looking.frame.toward_viewer());
    let ahead = |at: &Point3<f64>| viewer.dot(&at.coords) - depth;
    let circle = edge.circle_axis().zip(edge.circle_radius());
    let points: Option<Vec<_>> = if edge.is_line() {
        edge.ends().map(|(from, to)| vec![from.into(), to.into()])
    } else {
        let count = if circle.is_some() { SAMPLES } else { FINE };
        let points = edge.sample(count);
        points.map(|points| points.iter().map(point).collect())
    };
    let points: Vec<Point3<f64>> = points.unwrap_or_default();
    let points: Vec<_> = points.iter().map(|at| place * at).collect();
    let mut found = Vec::new();
    for ends in points.windows(2) {
        let [a, b] = [ahead(&ends[0]), ahead(&ends[1])];
        if a.abs() < SAME_AXIS || b.abs() < SAME_AXIS {
            let on = [(a, ends[0]), (b, ends[1])].into_iter();
            found.extend(on.filter(|(off, _)| off.abs() < SAME_AXIS).map(|on| on.1));
        } else if (a < 0.0) != (b < 0.0) {
            let mut at = ends[0] + (ends[1] - ends[0]) * (a / (a - b));
            if let Some((axis, radius)) = &circle {
                let center = place * point(&axis.location());
                let axis = place * direction(&axis.direction());
                at = onto_circle(at, center, axis, *radius, &viewer, depth);
            }
            found.push(at);
        }
    }
    found
}

/// Where the circle around `center` passes the plane at `depth` toward the `viewer`, next to `at`.
fn onto_circle(
    at: Point3<f64>,
    center: Point3<f64>,
    axis: Vector3<f64>,
    radius: f64,
    viewer: &Vector3<f64>,
    depth: f64,
) -> Point3<f64> {
    // The middle of the chord the plane cuts off, and half of that chord.
    let across = axis.cross(viewer);
    let steep = across.norm_squared();
    let off = depth - viewer.dot(&center.coords);
    let middle = center + (viewer - axis * axis.dot(viewer)) * (off / steep);
    let half = radius
        .mul_add(radius, -(middle - center).norm_squared())
        .max(0.0);
    let half = across * (half / steep).sqrt();
    let ends = [middle - half, middle + half];
    let far = ends.map(|end| nalgebra::distance_squared(&end, &at));
    if far[0] < far[1] {
        ends[0]
    } else {
        ends[1]
    }
}

/// The part `item` names something of, with where it stands in `model`. `None` when an instance on
/// the way is gone.
fn part_of<'a>(model: &'a BuiltModel, item: &ItemRef) -> Option<(&'a BuiltModel, Isometry3<f64>)> {
    let mut place = Isometry3::identity();
    let mut part = model;
    for instance in &item.path {
        let occurrence = part.occurrences.iter().find(|o| o.id == *instance)?;
        place *= occurrence.placement;
        part = &occurrence.source;
    }
    Some((part, place))
}

/// What `item` names now and whether it is surely the same. `None` when it is gone.
///
/// Names count holes, the pieces of a cut and the edges between two faces, and an edit can give
/// such a position to another one. A hole is known by its axis. Of the others it stands for the
/// same one while as many share the name but for it and those beside it lie the same way, else
/// only one that is exactly where it was is surely the same.
pub(super) fn located<'a>(names: &'a NameRegistry, item: &ItemRef) -> Option<(&'a Shape, By)> {
    let (on, same_holes) = with_its_holes(names, item);
    let own = names.resolve_or_twins(&on.name);
    let alike = names.alike(&on.name);
    let as_many = u32::try_from(alike.len()) == Ok(item.alike);
    let sure = |sure: bool| if sure { By::Name } else { By::Likeness };
    let same: Vec<_> = (alike.iter())
        .filter(|live| live.fingerprint.matches(&on.fingerprint))
        .collect();
    if let [only] = same.as_slice() {
        let is_own = own.iter().any(|live| live.shape.is_same(&only.shape));
        return Some((&only.shape, sure(same_holes && (is_own || !as_many))));
    }
    if own.is_empty() {
        return Some((names.resolve_single(&on)?, By::Likeness));
    }
    let shape = names.resolve_single(&on)?;
    let now = alike.iter().find(|live| live.shape.is_same(shape));
    let beside = now.map_or([None; 2], |now| {
        ways_beside(names, &on.name, now.fingerprint.centroid)
    });
    let swapped = beside.iter().zip(&item.beside).any(|(now, was)| {
        let was = was.map(|was| Vector3::from(was.map(Finite::get)));
        now.zip(was).is_some_and(|(now, was)| now.dot(&was) < 0.0)
    });
    Some((shape, sure(same_holes && as_many && !swapped)))
}

/// Which way the items named before and after `name` but for an order lie from `at`, `None` for
/// one that is missing or in the same place.
fn ways_beside(names: &NameRegistry, name: &TopoName, at: [f64; 3]) -> [Option<Vector3<f64>>; 2] {
    names.beside(name).map(|other| {
        let way = Vector3::from(other?.fingerprint.centroid) - Vector3::from(at);
        way.try_normalize(SAME_AXIS)
    })
}

/// What `item` is on, named after the holes that stand now where those of its name stood, and
/// whether they are surely the same.
fn with_its_holes<'a>(names: &NameRegistry, item: &'a ItemRef) -> (Cow<'a, TopoRef>, bool) {
    let mut moved = BTreeMap::new();
    let mut sure = true;
    for ((step, center), was) in item.on.name.holes().into_iter().zip(&item.holes) {
        let Some(now) = names.holes(step) else {
            continue;
        };
        let stands = |at: &[f64; 3], axis: Option<[Finite; 3]>| {
            axis.is_some_and(|axis| (0..3).all(|i| (at[i] - axis[i].get()).abs() < SAME_AXIS))
        };
        let [before, own, after] = was.axes;
        let as_many = u32::try_from(now.len()) == Ok(was.count);
        if now.get(&center).is_some_and(|at| stands(at, own)) {
            continue;
        }
        if let Some((&other, _)) = now.iter().find(|(_, at)| stands(at, own)) {
            moved.insert((step, center), other);
            // As many holes may also have moved on by one.
            sure &= !as_many;
        } else {
            sure &= as_many
                && now.get(&center).is_some_and(|at| {
                    !stands(at, before)
                        && !stands(at, after)
                        && (was.count == 1 || resized_together(was, center, now))
                });
        }
    }
    if moved.is_empty() {
        return (Cow::Borrowed(&item.on), sure);
    }
    let other = |step, center| moved.get(&(step, center)).copied().unwrap_or(center);
    let name = item.on.name.with_holes(&other);
    let on = TopoRef {
        name,
        ..item.on.clone()
    };
    (Cow::Owned(on), sure)
}

/// Moving every hole can leave the same axes as removing one and adding another.
/// Keep trusting the name on a resize only when the saved neighbors bear out
/// the same change of scale from the part origin in each coordinate.
fn resized_together(was: &HoleSpot, center: u32, now: &BTreeMap<u32, [f64; 3]>) -> bool {
    let [before, own, after] = was.axes;
    if own.is_none() || (before.is_none() && after.is_none()) {
        return false;
    }
    let indices = [center.checked_sub(1), Some(center), center.checked_add(1)];
    let mut previous = [[0.0; 3]; 3];
    let mut current = [[0.0; 3]; 3];
    for (i, axis) in was.axes.into_iter().enumerate() {
        let Some(axis) = axis else { continue };
        let Some(at) = indices[i].and_then(|index| now.get(&index)) else {
            return false;
        };
        previous[i] = axis.map(Finite::get);
        current[i] = *at;
    }
    (0..3).all(|i| {
        let from = Vector3::from(previous.map(|p| p[i]));
        let to = Vector3::from(current.map(|p| p[i]));
        // The picked hole itself can be at zero in this coordinate.
        let largest = from.iamax();
        if from[largest].abs() < SAME_AXIS {
            return to.amax() < SAME_AXIS;
        }
        let scale = to[largest] / from[largest];
        scale > 0.0 && (to - from * scale).amax() < SAME_AXIS
    })
}

/// `item` of `model` as `looking` shows it, `None` where nothing tells, and how it was found.
pub(super) fn find(model: &BuiltModel, looking: &Looking, item: &ItemRef) -> (Option<Flat>, By) {
    let Some((part, place)) = placed(model, looking, item) else {
        // Nothing says where a part that is gone stood.
        return (None, By::Memory);
    };
    let instance = item.path.first();
    let moved = instance.and_then(|instance| looking.apart.get(instance));
    let moved = moved.copied().unwrap_or_default();
    let located = located(&part.names, item);
    let is_whole = instance.is_some_and(|instance| looking.whole.contains(instance));
    let takes_away = if let Some((shape, by)) = located {
        let face = shape.as_face();
        if let Some(cut) = &item.cut {
            let side = (!is_whole).then(|| cut_at(shape, &place, looking, cut));
            return match side.flatten() {
                Some(side) => {
                    let turned = side.turned && by == By::Name;
                    let flat = Flat { moved, ..side.flat };
                    (Some(flat), if turned { By::Turned } else { by })
                }
                None => (None, By::CutAway),
            };
        }
        let crossed = face.as_ref().filter(|_| !is_whole);
        if let Some(flat) = crossed.and_then(|face| crossed_by(face, &place, looking)) {
            return (Some(Flat { moved, ..flat }), by);
        }
        if face.is_some_and(|face| outward(&face).is_some()) {
            // Only a cut shows a flat face as a line.
            return (None, By::CutAway);
        }
        goes_away(part, shape, &place, looking, is_whole)
    } else {
        false
    };
    let found = located.and_then(|(shape, by)| Some((Solid::of(shape)?, by)));
    let remembered = || Some((Solid::remembered(&item.on)?, By::Memory));
    let Some((solid, by)) = found.or_else(remembered) else {
        return (None, By::Memory);
    };
    let along = solid.along();
    let flat = solid.moved(&place).seen(looking);
    let flat = Flat {
        along,
        moved,
        ..flat
    };
    (Some(flat), if takes_away { By::CutAway } else { by })
}

/// The part `item` names something of, with where the view shows it.
pub(super) fn placed<'a>(
    model: &'a BuiltModel,
    looking: &Looking,
    item: &ItemRef,
) -> Option<(&'a BuiltModel, Isometry3<f64>)> {
    let (part, place) = part_of(model, item)?;
    let moved = (item.path.first()).and_then(|instance| looking.apart.get(instance));
    Some((
        part,
        Translation3::from(moved.copied().unwrap_or_default()) * place,
    ))
}

/// `item` saved anew after what `looking` shows for it in `model`, `None` when it is gone.
#[must_use]
pub fn confirmed(model: &BuiltModel, looking: &Looking, item: &ItemRef) -> Option<ItemRef> {
    let (part, place) = placed(model, looking, item)?;
    let (found, _) = located(&part.names, item)?;
    let on = part.names.reference(found, &part.shape)?;
    let anew = |cut| cut_at(found, &place, looking, cut)?.saved(&place, item);
    Some(ItemRef {
        cut: item.cut.as_ref().map(|cut| anew(cut).unwrap_or(*cut)),
        ..item_ref(&part.names, item.path.clone(), on)
    })
}

pub(super) fn item_ref(names: &NameRegistry, path: Vec<Uuid>, on: TopoRef) -> ItemRef {
    let alike = u32::try_from(names.alike(&on.name).len()).unwrap_or(u32::MAX);
    let spot = |(step, center): (Uuid, u32)| {
        let holes = names.holes(step);
        let axis = |at: Option<u32>| {
            let [x, y, z] = holes?.get(&at?)?.map(|at| Finite::try_from(at).ok());
            Some([x?, y?, z?])
        };
        HoleSpot {
            count: u32::try_from(holes.map_or(0, BTreeMap::len)).unwrap_or(u32::MAX),
            axes: [center.checked_sub(1), Some(center), center.checked_add(1)].map(axis),
        }
    };
    let holes = on.name.holes().into_iter().map(spot).collect();
    let beside = ways_beside(names, &on.name, on.fingerprint.centroid).map(|way| {
        let [x, y, z] = <[f64; 3]>::from(way?).map(|way| Finite::try_from(way).ok());
        Some([x?, y?, z?])
    });
    ItemRef {
        path,
        on,
        alike,
        beside,
        holes,
        cut: None,
    }
}

/// The reference to `item` of `solid`, a body of `model` or of its instance `instance`. `None` for
/// one no dimension measures or without a name.
#[must_use]
pub fn reference(
    model: &BuiltModel,
    instance: Option<Uuid>,
    solid: &Shape,
    item: Item,
) -> Option<ItemRef> {
    Surroundings::default().reference(model, instance, solid, item)
}

/// What lies around the subshapes of each part, by the instances leading to it, worked out once
/// for the many items of one view.
#[derive(Default)]
pub(super) struct Surroundings<'a>(HashMap<Vec<Uuid>, Neighbors<'a>>);

impl<'a> Surroundings<'a> {
    /// The name of `shape` in the `part` that `path` leads to.
    pub(super) fn name(
        &mut self,
        part: &'a BuiltModel,
        path: &[Uuid],
        shape: &Shape,
    ) -> Option<TopoRef> {
        let new = || part.names.neighbors(&part.shape);
        let around = self.0.entry(path.to_vec()).or_insert_with(new);
        around.reference(shape)
    }

    /// See [`reference()`].
    pub(super) fn reference(
        &mut self,
        model: &'a BuiltModel,
        instance: Option<Uuid>,
        solid: &Shape,
        item: Item,
    ) -> Option<ItemRef> {
        let index = |at: u32| usize::try_from(at).ok();
        let shape = match item {
            Item::Edge(at) => Shape::from_edge(&solid.edges().nth(index(at)?)?),
            Item::Face(at) | Item::Cut(at) => Shape::from_face(&solid.faces().nth(index(at)?)?),
            Item::Trail(_) | Item::Hatch => return None,
        };
        // A flat face is measured where a section cuts it.
        let is_flat = || shape.as_face().is_some_and(|face| outward(&face).is_some());
        if !(matches!(item, Item::Cut(_)) && is_flat()) {
            Solid::of(&shape)?;
        }
        let mut path = Vec::new();
        let mut part = model;
        if let Some(instance) = instance {
            let occurrence = part.occurrences.iter().find(|o| o.id == instance)?;
            path.push(instance);
            part = &occurrence.source;
        }
        let mut on = self.name(part, &path, &shape)?;
        // An assembly names what its instances bring after the names in their own parts.
        while on.name.tag == NameTag::Inserted {
            let instance = on.name.step;
            let occurrence = part.occurrences.iter().find(|o| o.id == instance)?;
            let own = |name: &TopoName| name.parents.first().cloned();
            on = TopoRef {
                name: own(&on.name)?,
                selector: RefSelector::Single,
                fingerprint: on.fingerprint.transformed(&occurrence.placement.inverse()),
                adjacency: on.adjacency.iter().filter_map(own).collect(),
            };
            path.push(instance);
            part = &occurrence.source;
        }
        Some(item_ref(&part.names, path, on))
    }
}

pub(super) fn point(at: &Point) -> Point3<f64> {
    let (x, y, z) = at.get_coordinates();
    Point3::new(x, y, z)
}

pub(super) fn direction(along: &Direction) -> Vector3<f64> {
    let (x, y, z) = along.get_components();
    Vector3::new(x, y, z)
}

/// Two directions square to `axis` and each other.
fn square_to(axis: Vector3<f64>) -> [Vector3<f64>; 2] {
    let least = axis.iamin();
    let x = axis.cross(&Vector3::ith(least, 1.0)).normalize();
    [x, axis.cross(&x)]
}

/// Whether the two run the same way or against each other, but for `limit`.
pub(super) fn parallel(a: P, b: P, limit: f64) -> bool {
    dot(a, across(b)).abs() < limit
}
