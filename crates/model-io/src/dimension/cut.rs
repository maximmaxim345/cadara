//! What a dimension measures where a section cuts: one side of a round face and a place on an edge.

use super::item::{
    crossings, direction, find, item_ref, located, placed, point, Flat, Place, Solid, Surroundings,
    SAME, SAME_AXIS, SAMPLES,
};
use super::{across, dot, length, sub, times, unit, Looking, P};
use drawing_module::{CutSide, Finite, ItemRef, Seen};
use modeling_module::persistent_data::BuiltModel;
use nalgebra::{Isometry3, Point3, Vector3};
use occara::shape::{Edge, Face, Shape};
use std::collections::HashMap;
use uuid::Uuid;
use view_lines::{Curve2, Item, ViewLine};

/// How far, in millimeters of the model, the line of a cut may be drawn from where it runs.
const DRAWN: f64 = 1e-3;
/// How much of the saved way still has to go toward a side of what is cut, as the cosine of the 60
/// degrees between them. Beyond that the other side would be as likely.
const TOWARD: f64 = 0.5;
/// A saved way shorter than this leads to no side. It is saved at length 1.
const LEAST_WAY: f64 = 0.5;
/// How far a curve that is no circle has to bulge beside the line between its ends to have a side,
/// as a share of that line.
const BULGE: f64 = 0.05;

/// What a click on a line of a view picks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    /// What is measured while it is the only pick: the item, or the two ends of the line where the
    /// cut through a flat face falls into several. Empty if an end cannot be followed.
    pub alone: Vec<ItemRef>,
    /// What is measured from it to another pick.
    pub beside: ItemRef,
}

/// Whether a section shows nothing of `shape`, an edge or a face of `part` that stands at `place`,
/// because all of it lies before the plane. A body that `is_whole` keeps all it has unless it lies
/// there itself.
pub(super) fn goes_away(
    part: &BuiltModel,
    shape: &Shape,
    place: &Isometry3<f64>,
    looking: &Looking,
    is_whole: bool,
) -> bool {
    let Seen::Cut { depth, .. } = looking.seen else {
        return false;
    };
    let viewer = Vector3::from(looking.frame.toward_viewer());
    let is_before = |at: Point3<f64>| viewer.dot(&(place * at).coords) > depth.get() + SAME_AXIS;
    let goes = |edge: Edge| match edge.ends().filter(|_| edge.is_line()) {
        Some((from, to)) => is_before(from.into()) && is_before(to.into()),
        None => (edge.sample(SAMPLES).iter().flatten()).all(|at| is_before(point(at))),
    };
    // No face a dimension measures reaches further than its edges.
    if !shape.edges().all(goes) {
        return false;
    }
    let has = |body: &Shape| {
        let mut edges = body.edges().map(|edge| Shape::from_edge(&edge));
        let mut faces = body.faces().map(|face| Shape::from_face(&face));
        edges.any(|edge| edge.is_same(shape)) || faces.any(|face| face.is_same(shape))
    };
    let body_goes = || {
        let body = part.shape.solids().into_iter().find(has)?;
        let solid = view_lines::Solid::read(&body).ok()?;
        Some(solid.vertices().iter().all(|at| is_before((*at).into())))
    };
    !is_whole || body_goes().unwrap_or(false)
}

/// The one or two places where the plane of a section passes `edge` of a part that stands at
/// `place`, each with the way it lies from the middle of a curve, zero on a straight edge. Empty for
/// another number of them.
fn passes(
    edge: &Edge,
    place: &Isometry3<f64>,
    looking: &Looking,
) -> Vec<(Vector3<f64>, Point3<f64>)> {
    let Seen::Cut { depth, .. } = looking.seen else {
        return Vec::new();
    };
    let mut points: Vec<Point3<f64>> = Vec::new();
    for at in crossings(edge, place, looking, depth.get()) {
        if points
            .iter()
            .all(|known| nalgebra::distance(known, &at) > SAME_AXIS)
        {
            points.push(at);
        }
    }
    if points.len() > 2 {
        return Vec::new();
    }
    let side = |at: Point3<f64>| Some((side_of(edge, place, looking, at, &points)?, at));
    points.iter().copied().filter_map(side).collect()
}

/// Which way `at`, one of the `points` where the plane passes `edge`, lies from the middle of the
/// curve, zero on one that does not bend. `None` where it lies on neither side.
fn side_of(
    edge: &Edge,
    place: &Isometry3<f64>,
    looking: &Looking,
    at: Point3<f64>,
    points: &[Point3<f64>],
) -> Option<Vector3<f64>> {
    if edge.is_line() {
        return Some(Vector3::zeros());
    }
    let viewer = Vector3::from(looking.frame.toward_viewer());
    if let Some(axis) = edge.circle_axis() {
        let chord = (place * direction(&axis.direction())).cross(&viewer);
        let chord = chord.try_normalize(SAME)?;
        let off = (at - place * point(&axis.location())).dot(&chord);
        return (off.abs() > SAME_AXIS).then(|| chord * off.signum());
    }
    if let Some(other) = points.iter().find(|other| **other != at) {
        return (at - other).try_normalize(SAME);
    }
    let (from, to) = edge.ends()?;
    let (from, to) = (place * Point3::from(from), place * Point3::from(to));
    let line = to - from;
    let bulge = (at - from) - line * ((at - from).dot(&line) / line.norm_squared());
    if bulge.norm() < line.norm() * BULGE {
        return Some(Vector3::zeros());
    }
    (bulge - viewer * viewer.dot(&bulge)).try_normalize(SAME)
}

/// What a section cuts, with where it stands: the side it was measured on.
pub(super) struct Side {
    pub flat: Flat,
    /// The way there now, in the model the view shows.
    way: Vector3<f64>,
    /// The part was turned, so it may be the other side than was meant.
    pub turned: bool,
}

impl Side {
    /// The way to it now, as an item of a part that stands at `place` saves it.
    pub(super) fn saved(&self, place: &Isometry3<f64>, item: &ItemRef) -> Option<CutSide> {
        saved(self.way, place, item)
    }
}

/// `way` in the model as `item` of a part that stands at `place` saves it.
fn saved(way: Vector3<f64>, place: &Isometry3<f64>, item: &ItemRef) -> Option<CutSide> {
    let finite = |way: Vector3<f64>| {
        let [x, y, z] = <[f64; 3]>::from(way).map(|along| Finite::try_from(along).ok());
        Some([x?, y?, z?])
    };
    Some(CutSide {
        in_part: finite(place.inverse() * way)?,
        in_model: if item.path.is_empty() {
            None
        } else {
            Some(finite(way)?)
        },
    })
}

/// The one of `sides`, each after the way there, that was saved as `cut` of a part that stands at
/// `place`, and whether the part was turned since, so that it may be another one.
fn same_side<T: Copy>(
    sides: &[(Vector3<f64>, T)],
    place: &Isometry3<f64>,
    cut: &CutSide,
) -> Option<(Vector3<f64>, T, bool)> {
    let toward = |way: Vector3<f64>| {
        let way = way.try_normalize(LEAST_WAY);
        let mut ways = sides.iter().map(|(side, _)| side);
        match way {
            Some(way) => ways.position(|side| side.dot(&way) > TOWARD),
            None => ways.position(|side| *side == Vector3::zeros()),
        }
    };
    let way = |way: [Finite; 3]| Vector3::from(way.map(Finite::get));
    let in_part = toward(place * way(cut.in_part));
    let in_model = cut.in_model.map_or(in_part, |shown| toward(way(shown)));
    // A part turned with its joint mostly still shows what was picked where it was.
    let (way, at) = *sides.get(in_model.or(in_part)?)?;
    Some((way, at, in_model != in_part))
}

/// The place where a section cuts `shape`, which stands at `place`, on the side saved as `cut`.
/// `None` where it doesn't cut it there.
pub(super) fn cut_at(
    shape: &Shape,
    place: &Isometry3<f64>,
    looking: &Looking,
    cut: &CutSide,
) -> Option<Side> {
    if let Some(edge) = shape.as_edge() {
        let (way, at, turned) = same_side(&passes(&edge, place, looking), place, cut)?;
        let flat = Flat::cut(Place::Point(looking.place(at)), 0.0, None);
        return Some(Side { flat, way, turned });
    }
    let sides = sides(&shape.as_face()?, place, looking)?;
    let (way, [from, to], turned) = same_side(&sides, place, cut)?;
    if from == to {
        return None;
    }
    let along = place.inverse() * (to - from);
    let line = Place::Line([from, to].map(|end| looking.place(end)));
    let flat = Flat::cut(line, along.norm(), along.try_normalize(SAME));
    Some(Side { flat, way, turned })
}

/// The two lines the plane of a section draws along a round `face` that stands at `place`, each
/// with the way it lies from the axis, and both ends the same where the face does not reach. `None`
/// for another face and a plane that does not run along the axis or misses the face.
#[expect(clippy::type_complexity, reason = "a side is a way and two ends")]
fn sides(
    face: &Face,
    place: &Isometry3<f64>,
    looking: &Looking,
) -> Option<[(Vector3<f64>, [Point3<f64>; 2]); 2]> {
    let Seen::Cut { depth, .. } = looking.seen else {
        return None;
    };
    let Solid::Cylinder { ends, radius, .. } = Solid::of_face(face)?.moved(place) else {
        return None;
    };
    let viewer = Vector3::from(looking.frame.toward_viewer());
    let axis = (ends[1] - ends[0]).try_normalize(SAME)?;
    let off = depth.get() - viewer.dot(&ends[0].coords);
    let half = radius.mul_add(radius, -off * off);
    if axis.dot(&viewer).abs() > SAME || half <= 0.0 {
        return None;
    }
    let points: Vec<_> = (face.edges())
        .flat_map(|edge| crossings(&edge, place, looking, depth.get()))
        .collect();
    let out = axis.cross(&viewer);
    Some([out, -out].map(|out| {
        let start = ends[0] + viewer * off + out * half.sqrt();
        let on = |far: f64| start + axis * far;
        // Only as far as the face reaches, such as one that a slot opens.
        let far = points.iter().map(|at| (at - start).dot(&axis));
        let own = far.zip(&points);
        let own = own.filter(|(far, at)| nalgebra::distance(*at, &on(*far)) < DRAWN);
        let reach = own.fold(None, |reach: Option<[f64; 2]>, (far, _)| {
            let [low, high] = reach.unwrap_or([far; 2]);
            Some([low.min(far), high.max(far)])
        });
        (out, reach.unwrap_or_default().map(on))
    }))
}

/// What clicks on the lines of one view pick.
///
/// It works out only once where a section cuts a face, since the many lines of one with many holes
/// all ask for it.
pub struct Picker<'a> {
    model: &'a BuiltModel,
    looking: &'a Looking,
    /// By the instance, the solid of the lines and the face.
    cuts: HashMap<(Option<Uuid>, u32, u32), Option<CutFace>>,
    around: Surroundings<'a>,
}

/// A face where a section cuts it.
#[derive(Debug)]
struct CutFace {
    item: ItemRef,
    place: Isometry3<f64>,
    shows: Shows,
}

#[derive(Debug)]
enum Shows {
    /// The ways from the axis of a round face to the two lines of it.
    Sides([Vector3<f64>; 2]),
    /// The line of a flat face from end to end, and where each edge passes the plane, with the way
    /// there.
    Line {
        ends: [P; 2],
        /// Nothing interrupts it, though a line of another body may cover a part of it.
        single: bool,
        passes: Vec<(Shape, Vector3<f64>, P)>,
    },
    /// Only all of the face can be measured.
    Whole,
}

impl<'a> Picker<'a> {
    /// For a view that shows `model` as `looking` says.
    #[must_use]
    pub fn new(model: &'a BuiltModel, looking: &'a Looking) -> Self {
        Self {
            model,
            looking,
            cuts: HashMap::new(),
            around: Surroundings::default(),
        }
    }

    /// What `line` picks, where it is one of the `body` of the model or of its instance. `None` for
    /// one no dimension measures or without a name.
    #[must_use]
    pub fn picked(
        &mut self,
        (instance, body): (Option<Uuid>, &Shape),
        line: &ViewLine,
    ) -> Option<Pick> {
        let Self {
            model,
            looking,
            cuts,
            around,
        } = self;
        let (model, looking) = (*model, *looking);
        if let (Item::Cut(face), Curve2::Line(ends)) = (line.from.item, &line.curve) {
            let key = (instance, line.from.solid, face);
            let new = || {
                let item = around.reference(model, instance, body, line.from.item)?;
                Some(CutFace::new(model, looking, item))
            };
            let cut = cuts.entry(key).or_insert_with(new).as_ref()?;
            let drawn = ends.map(|end| times(sub(end, looking.middle), looking.factor));
            let of_cut = cut.picked(model, looking, around, drawn);
            return Some(of_cut.unwrap_or_else(|| Pick::whole(cut.item.clone())));
        }
        let whole = around.reference(model, instance, body, line.from.item);
        whole.map(Pick::whole)
    }

    /// See [`super::reference`].
    #[must_use]
    pub fn reference(
        &mut self,
        (instance, body): (Option<Uuid>, &Shape),
        item: Item,
    ) -> Option<ItemRef> {
        self.around.reference(self.model, instance, body, item)
    }
}

impl Pick {
    fn whole(item: ItemRef) -> Self {
        Self {
            alone: vec![item.clone()],
            beside: item,
        }
    }
}

/// Where the view shows `item` of `model`.
fn place_of(model: &BuiltModel, looking: &Looking, item: &ItemRef) -> Option<Place> {
    Some(find(model, looking, item).0?.place)
}

impl CutFace {
    fn new(model: &BuiltModel, looking: &Looking, item: ItemRef) -> Self {
        let found = Self::shows(model, looking, &item);
        let (place, shows) = found.unwrap_or((Isometry3::identity(), Shows::Whole));
        Self { item, place, shows }
    }

    fn shows(
        model: &BuiltModel,
        looking: &Looking,
        item: &ItemRef,
    ) -> Option<(Isometry3<f64>, Shows)> {
        let (part, place) = placed(model, looking, item)?;
        let face = located(&part.names, item)?.0.as_face()?;
        if let Some(sides) = sides(&face, &place, looking) {
            return Some((place, Shows::Sides(sides.map(|(way, _)| way))));
        }
        let Place::Line(ends) = place_of(model, looking, item)? else {
            return None;
        };
        let Seen::Cut { depth, .. } = looking.seen else {
            return None;
        };
        let near = DRAWN * looking.factor;
        let single = face.edges().all(|edge| {
            let mut crossed = crossings(&edge, &place, looking, depth.get()).into_iter();
            crossed.all(|at| {
                let at = looking.place(at);
                ends.iter().any(|end| length(sub(at, *end)) < near)
            })
        });
        let of_edge = |edge: Edge| {
            let passes = passes(&edge, &place, looking).into_iter();
            let on_paper = |(way, at)| (Shape::from_edge(&edge), way, looking.place(at));
            passes.map(on_paper).collect::<Vec<_>>()
        };
        let passes = face.edges().flat_map(of_edge).collect();
        let line = Shows::Line {
            ends,
            single,
            passes,
        };
        Some((place, line))
    }

    /// What the line `drawn` where a section cuts it picks other than all of it.
    fn picked<'a>(
        &self,
        model: &'a BuiltModel,
        looking: &Looking,
        around: &mut Surroundings<'a>,
        drawn: [P; 2],
    ) -> Option<Pick> {
        let Self { item, place, shows } = self;
        let near = DRAWN * looking.factor;
        match shows {
            Shows::Whole => None,
            Shows::Sides(ways) => {
                let side = ways.iter().find_map(|way| {
                    let side = ItemRef {
                        cut: Some(saved(*way, place, item)?),
                        ..item.clone()
                    };
                    let Place::Line([from, to]) = place_of(model, looking, &side)? else {
                        return None;
                    };
                    let over = across(unit(sub(to, from))?);
                    let is_on = |end: &P| dot(sub(*end, from), over).abs() < near;
                    drawn.iter().all(is_on).then_some(side)
                });
                Some(Pick {
                    alone: vec![item.clone()],
                    beside: side?,
                })
            }
            Shows::Line { single: true, .. } => None,
            Shows::Line { ends, passes, .. } => {
                let whole = |[a, b]: [P; 2]| {
                    length(sub(ends[0], a)) < near && length(sub(ends[1], b)) < near
                };
                if whole(drawn) || whole([drawn[1], drawn[0]]) {
                    return None;
                }
                let part = placed(model, looking, item).map(|(part, _)| part);
                let on_edge = |end: P| {
                    let part = part?;
                    let is_there = |at: P| length(sub(at, end)) < near;
                    let mut there = passes.iter().filter(|(_, _, at)| is_there(*at));
                    there.find_map(|(edge, way, _)| {
                        let on = around.name(part, &item.path, edge)?;
                        let item = ItemRef {
                            cut: Some(saved(*way, place, item)?),
                            ..item_ref(&part.names, item.path.clone(), on)
                        };
                        let place = place_of(model, looking, &item)?;
                        matches!(place, Place::Point(at) if is_there(at)).then_some(item)
                    })
                };
                // A missing end must not fall back to the full span of the face.
                // Its line can still measure a distance or an angle to a second pick.
                let alone = match drawn.map(on_edge) {
                    [Some(a), Some(b)] => vec![a, b],
                    _ => Vec::new(),
                };
                Some(Pick {
                    alone,
                    beside: item.clone(),
                })
            }
        }
    }
}
