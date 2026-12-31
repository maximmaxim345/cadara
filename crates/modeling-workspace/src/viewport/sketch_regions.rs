//! The regions of the shown sketches, found away from the drawing thread and kept until their curves change.

use computegraph::{node, Background};
use modeling_module::free_curve::{Chain, Cubic};
use modeling_module::inputs::{HeldFiles, ProjectInputs};
use modeling_module::operation::sketch::{
    region_face, Point2D, ResolvedFrame, Sketch, SketchEntity,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::oval::OvalPart;
use modeling_module::profile::{
    circle_crossings, shown_profile_after, FragmentCurve, Profile, ProfileRegion,
};
use modeling_module::topo::name::{CurveFragmentKey, RegionKey};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use uuid::Uuid;
use viewport::ProjectState;

use super::outbox::{OpenOutline, Outlines};
use super::sketch_overlay::{idle_sketches, lifted, resolved_sketch};
use model_mesh::mesh_cache::SharedModel;

/// How far a region's fill may lie off its curves, in millimeters.
const REGION_DEFLECTION: f64 = 0.05;

/// All that the regions of a sketch follow from.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionSource {
    pub step: Uuid,
    /// The sketch with only its points, entities and construction marks.
    outline: Sketch,
    /// The font files of its texts.
    files: HeldFiles,
    frame: ResolvedFrame,
}

impl RegionSource {
    #[must_use]
    pub fn new(
        step: Uuid,
        sketch: &Sketch,
        frame: &ResolvedFrame,
        inputs: &dyn ProjectInputs,
    ) -> Self {
        Self {
            step,
            outline: Sketch {
                points: sketch.points.clone(),
                entities: sketch.entities.clone(),
                construction: sketch.construction.clone(),
                ..Sketch::default()
            },
            files: HeldFiles::of(sketch, inputs),
            frame: frame.clone(),
        }
    }

    /// Whether `sketch` has the curves these regions are found from, and its texts the font `files`.
    #[must_use]
    pub fn draws(&self, sketch: &Sketch, files: &HeldFiles) -> bool {
        self.files == *files
            && self.outline.points == sketch.points
            && self.outline.entities == sketch.entities
            && self.outline.construction == sketch.construction
    }
}

/// The sketches whose regions show, and the steps whose regions stay kept.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RegionSources {
    shown: Vec<RegionSource>,
    kept: Vec<Uuid>,
}

/// The sketches whose regions the view shades or picks: the one being edited, else every shown one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionSourcesNode {
    pub data_uuid: project::DataId,
}

#[node(RegionSourcesNode)]
fn run(&self, project: &ProjectState, model: &SharedModel) -> RegionSources {
    let Some(data_view) =
        project.open_data_by_id::<modeling_module::ModelingModule>(self.data_uuid)
    else {
        return RegionSources::default();
    };
    let session = data_view.session_data();
    let steps = data_view.persistent().steps();
    let shown = session.active_sketch.map_or_else(
        || {
            idle_sketches(session, steps, &model.0)
                .map(|(id, sketch, frame)| RegionSource::new(id, &sketch, frame, &**project))
                .collect()
        },
        |id| {
            session
                .step(steps, id)
                .and_then(|step| match &step.operation {
                    ModelingOperation::Sketch(sketch) => Some((step, sketch)),
                    _ => None,
                })
                .zip(model.0.sketch_frames.iter().find(|(step, _)| *step == id))
                .map(|((step, sketch), (_, frame))| {
                    RegionSource::new(
                        id,
                        &resolved_sketch(&model.0, step, sketch),
                        frame,
                        &**project,
                    )
                })
                .into_iter()
                .collect()
        },
    );
    let kept = steps
        .iter()
        .filter(|step| matches!(step.operation, ModelingOperation::Sketch(_)))
        .map(|step| step.id)
        .chain(session.active_sketch)
        .collect();
    RegionSources { shown, kept }
}

/// The regions of one sketch.
#[derive(Debug)]
pub struct SketchRegions {
    source: RegionSource,
    /// The profile picks read and the fill of each of its regions, `None` while the curves cross
    /// too often to find them.
    found: Option<(Arc<Profile>, Vec<RegionMesh>)>,
    /// Its loose ends while the curves enclose nothing.
    open: Option<OpenOutline>,
    /// How long they took to find, which a count drag reads to stay responsive.
    pub took: web_time::Duration,
}

/// The regions of the shown sketches, those of another state of a sketch while its own are found.
#[derive(Debug, Clone, Default)]
pub struct ShownRegions(Vec<Arc<SketchRegions>>);

impl PartialEq for ShownRegions {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| Arc::ptr_eq(a, b))
    }
}

impl ShownRegions {
    /// The last regions found for the sketch of `step`, maybe of another state of it.
    #[must_use]
    pub fn of(&self, step: Uuid) -> Option<&SketchRegions> {
        self.0
            .iter()
            .find(|regions| regions.source.step == step)
            .map(AsRef::as_ref)
    }
}

impl ShownRegions {
    /// What the sketches enclose, for the application.
    #[must_use]
    pub fn outlines(&self, shown: impl Fn(Uuid) -> bool) -> Outlines {
        let shown = || self.0.iter().filter(|regions| shown(regions.source.step));
        Outlines {
            closed: shown().any(|regions| regions.closed()),
            open: shown().filter_map(|regions| regions.open.clone()).collect(),
        }
    }
}

impl SketchRegions {
    /// The profile of `sketch`, empty while its curves cross too often, `None` for another state of it.
    #[must_use]
    pub fn profile(&self, sketch: &Sketch, files: &HeldFiles) -> Option<Arc<Profile>> {
        self.source.draws(sketch, files).then(|| {
            self.found
                .as_ref()
                .map_or_else(Arc::default, |(profile, _)| Arc::clone(profile))
        })
    }

    /// Whether the curves enclose anything, `false` while they cross too often to tell.
    #[must_use]
    pub fn closed(&self) -> bool {
        self.found
            .as_ref()
            .is_some_and(|(profile, _)| profile.all_regions().next().is_some())
    }

    /// The fills to draw for `sketch` on `frame`, `None` while its curves cross too often. Fills
    /// found for another state of it follow its curves, those that can't are left out.
    #[must_use]
    pub fn drawn(
        &self,
        sketch: &Sketch,
        files: &HeldFiles,
        frame: &ResolvedFrame,
    ) -> Option<Vec<RegionMesh>> {
        let (_, meshes) = self.found.as_ref()?;
        if self.source.frame == *frame && self.source.draws(sketch, files) {
            return Some(meshes.clone());
        }
        let same_frame = self.source.frame == *frame;
        let (was, now) = (Curves::of(&self.source.outline), Curves::of(sketch));
        Some(
            meshes
                .iter()
                .filter_map(|mesh| {
                    let stays = |key: &CurveFragmentKey| {
                        let (was, now) = (was.spans.get(&key.entity), now.spans.get(&key.entity));
                        was.is_some() && was == now
                    };
                    if same_frame && mesh.boundary.iter().all(stays) {
                        return Some(mesh.clone());
                    }
                    mesh.along(&was, &now, frame)
                })
                .collect(),
        )
    }

    /// The regions of `source`, with the probes and fills of `last` for the regions that stayed as they were.
    fn find(source: RegionSource, last: Option<&Self>) -> Self {
        let started = web_time::Instant::now();
        let (none, found_last) = (
            Profile::default(),
            last.and_then(|last| last.found.as_ref()),
        );
        let last_profile = found_last.map_or(&none, |(profile, _)| profile);
        let found = shown_profile_after(last_profile, source.step, &source.outline, &source.files)
            .map(|profile| {
                let last = found_last
                    .filter(|_| last.is_some_and(|last| last.source.frame == source.frame))
                    .map_or(&[][..], |(_, meshes)| meshes);
                let meshes = fills(&source, &profile, last).unwrap_or_default();
                (Arc::new(profile), meshes)
            });
        let open = found
            .as_ref()
            .and_then(|(profile, _)| profile.loose_ends())
            .map(|loose| OpenOutline {
                sketch: source.step,
                ends: loose
                    .ends
                    .into_iter()
                    .map(|p| lifted(&source.frame, p))
                    .collect(),
                meant_closed: loose.meant_closed,
            });
        Self {
            source,
            found,
            open,
            took: started.elapsed(),
        }
    }
}

/// The shaded triangles of one region.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionMesh {
    pub boundary: Vec<CurveFragmentKey>,
    pub fill: Arc<Fill>,
}

#[derive(Debug, PartialEq)]
pub struct Fill {
    pub vertices: Vec<glam::Vec3>,
    pub indices: Vec<u32>,
    /// The curves around the region, which its triangles follow from on one frame.
    outline: Outline,
    /// The stretches of curves the outline is made of.
    loops: Vec<Vec<Stretch>>,
    /// Where each vertex lies on the sketch plane, and the loop, stretch and place along it.
    on_plane: Vec<(Point2D, Option<Place>)>,
}

/// The loop of a region a point lies on, the stretch of that loop and how far along it, from 0 to 1.
type Place = (usize, usize, f64);

/// The curves of each loop of a region with the entity each lies on and its direction, numbers by their bits.
type Outline = Vec<Vec<(Uuid, [u64; 5], bool)>>;

/// An unbroken part of one entity on a region's outline, `span` along the entity.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stretch {
    entity: Uuid,
    span: Span,
    /// Whether the loop runs along the entity's direction.
    forward: bool,
}

impl Stretch {
    /// Its two ends in the order the loop passes them.
    fn ends(&self) -> (Point2D, Point2D) {
        let (start, end) = (self.span.at(0.0), self.span.at(1.0));
        if self.forward {
            (start, end)
        } else {
            (end, start)
        }
    }
}

/// The stretches of a loop, pieces of one entity that follow each other joined.
fn stretches(pieces: &[(Uuid, [u64; 5], bool)]) -> Vec<Stretch> {
    let mut joined: Vec<Stretch> = Vec::new();
    for &(entity, numbers, forward) in pieces {
        let [x, y, third, fourth, end] = numbers.map(f64::from_bits);
        let span = if end.is_nan() {
            Span::Free(numbers[0])
        } else if end.is_infinite() {
            Span::Line {
                from: Point2D::new(x, y),
                to: Point2D::new(third, fourth),
            }
        } else {
            Span::Arc {
                center: Point2D::new(x, y),
                radius: third,
                start: fourth,
                sweep: end - fourth,
            }
        };
        let last = joined
            .last_mut()
            .filter(|last| last.entity == entity && last.forward == forward);
        match last {
            Some(last) => last.span = last.span.with(span, forward),
            None => joined.push(Stretch {
                entity,
                span,
                forward,
            }),
        }
    }
    if let [first, .., last] = joined[..] {
        if first.entity == last.entity && first.forward == last.forward {
            joined[0].span = last.span.with(first.span, first.forward);
            joined.pop();
        }
    }
    joined
}

impl RegionMesh {
    /// This fill moved with its curves from `was` to `now`, `None` once they no longer enclose it
    /// the way they did.
    fn along(&self, was: &Curves, now: &Curves, frame: &ResolvedFrame) -> Option<Self> {
        let loops: Vec<Vec<Span>> = self
            .fill
            .loops
            .iter()
            .map(|stretches| follow(stretches, was, now))
            .collect::<Option<_>>()?;
        let moved: Vec<Point2D> = self
            .fill
            .on_plane
            .iter()
            .map(|(_, on)| on.map(|(l, stretch, t)| loops[l][stretch].at(t)))
            .collect::<Option<_>>()?;
        // Where only some triangles turned over, those lie outside of the curves.
        let (mut kept, mut turned) = (false, false);
        for t in self.fill.indices.as_chunks::<3>().0 {
            let corners = t.map(|i| i as usize);
            let before = doubled_area(corners.map(|i| self.fill.on_plane[i].0));
            let after = doubled_area(corners.map(|i| moved[i]));
            if before.abs() > FLAT && after.abs() > FLAT {
                kept |= before * after > 0.0;
                turned |= before * after < 0.0;
            }
        }
        if kept && turned {
            return None;
        }
        Some(Self {
            boundary: self.boundary.clone(),
            fill: Arc::new(Fill {
                vertices: moved.into_iter().map(|p| lifted(frame, p)).collect(),
                indices: self.fill.indices.clone(),
                outline: Vec::new(),
                loops: Vec::new(),
                on_plane: Vec::new(),
            }),
        })
    }
}

/// Twice the area of a triangle, negative when it runs clockwise.
fn doubled_area([a, b, c]: [Point2D; 3]) -> f64 {
    (b.x - a.x).mul_add(c.y - a.y, -((b.y - a.y) * (c.x - a.x)))
}

/// Twice the area of a triangle too thin to tell which way it turns, in square millimeters.
const FLAT: f64 = 1e-6;
/// Points this close count as the same while a fill follows its curves, in millimeters.
const TOGETHER: f64 = 1e-4;

/// Where the stretches of a loop lie once its curves went from `was` to `now`, `None` when the
/// curves no longer meet at its corners the way they did.
fn follow(stretches: &[Stretch], was: &Curves, now: &Curves) -> Option<Vec<Span>> {
    if let [only] = stretches {
        let Span::Arc { start, .. } = only.span else {
            return None;
        };
        return match *now.spans.get(&only.entity)? {
            Span::Arc {
                center,
                radius,
                sweep,
                ..
            } if sweep >= TAU => Some(vec![Span::Arc {
                center,
                radius,
                start,
                sweep,
            }]),
            _ => None,
        };
    }
    let count = stretches.len();
    let corners: Vec<Point2D> = (0..count)
        .map(|i| {
            let (before, after) = (&stretches[(i + count - 1) % count], &stretches[i]);
            corner(before.entity, after.entity, after.ends().0, was, now)
        })
        .collect::<Option<_>>()?;
    (0..count)
        .map(|i| {
            let (mut start, mut end) = (corners[i], corners[(i + 1) % count]);
            if !stretches[i].forward {
                std::mem::swap(&mut start, &mut end);
            }
            now.spans.get(&stretches[i].entity)?.between(start, end)
        })
        .collect()
}

/// Where the corner at `p` between the entities `a` and `b` lies in `now`.
fn corner(a: Uuid, b: Uuid, p: Point2D, was: &Curves, now: &Curves) -> Option<Point2D> {
    let (was_a, was_b) = (was.spans.get(&a)?, was.spans.get(&b)?);
    let (now_a, now_b) = (now.spans.get(&a)?, now.spans.get(&b)?);
    let holds = |p: Point2D| now_a.nearest(p).1 < TOGETHER && now_b.nearest(p).1 < TOGETHER;
    let end = |was: &Span, now: &Span| {
        [0.0, 1.0]
            .into_iter()
            .find(|t| was.at(*t).distance(p) < TOGETHER)
            .map(|t| now.at(t))
    };
    if let (Some(a), Some(b)) = (end(was_a, now_a), end(was_b, now_b)) {
        if a.distance(b) < TOGETHER {
            return Some(a);
        }
    }
    if holds(p) {
        return Some(p);
    }
    // Two curves cross at two points at most, one to each side. Touching curves have no side.
    let turn = |a: &Span, b: &Span, p: Point2D| {
        let ((ax, ay), (bx, by)) = (a.direction(p), b.direction(p));
        ax.mul_add(by, -(ay * bx)) / (ax.hypot(ay) * bx.hypot(by)).max(1e-24)
    };
    let side = turn(was_a, was_b, p);
    if side.abs() < 1e-6 {
        return None;
    }
    now.crossings(a, b)
        .into_iter()
        .find(|q| holds(*q) && turn(now_a, now_b, *q) * side > 0.0)
}

/// A curve of a sketch, points along it named by how far along they lie, from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Span {
    Line {
        from: Point2D,
        to: Point2D,
    },
    Arc {
        center: Point2D,
        radius: f64,
        start: f64,
        sweep: f64,
    },
    /// A spline by the [`shape`] of its pieces or a text by its words and place, which no fill follows.
    Free(u64),
}

/// A number standing for all of an ellipse or a part of one.
fn oval_shape(part: &OvalPart) -> u64 {
    let mut state = std::hash::DefaultHasher::new();
    (part.oval.center, part.oval.first, part.oval.second).hash(&mut state);
    [part.start, part.sweep].map(f64::to_bits).hash(&mut state);
    state.finish()
}

/// What tells `pieces` from those of another curve.
fn shape(pieces: &[Cubic]) -> u64 {
    let mut state = std::hash::DefaultHasher::new();
    for piece in pieces {
        for p in piece.control {
            (p.x.to_bits(), p.y.to_bits()).hash(&mut state);
        }
    }
    state.finish()
}

impl Span {
    fn at(&self, t: f64) -> Point2D {
        match *self {
            Self::Line { from, to } => Point2D::new(
                (to.x - from.x).mul_add(t, from.x),
                (to.y - from.y).mul_add(t, from.y),
            ),
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let (sin, cos) = sweep.mul_add(t, start).sin_cos();
                Point2D::new(radius.mul_add(cos, center.x), radius.mul_add(sin, center.y))
            }
            Self::Free(_) => Point2D::new(f64::NAN, f64::NAN),
        }
    }

    /// How far along the curve its point nearest to `p` lies, and the distance to it.
    fn nearest(&self, p: Point2D) -> (f64, f64) {
        let t = match *self {
            Self::Line { from, to } => {
                let (dx, dy) = (to.x - from.x, to.y - from.y);
                (p.x - from.x).mul_add(dx, (p.y - from.y) * dy) / dx.mul_add(dx, dy * dy).max(1e-24)
            }
            Self::Arc {
                center,
                start,
                sweep,
                ..
            } => {
                let past = ((p.y - center.y).atan2(p.x - center.x) - start).rem_euclid(TAU);
                // Past the end, the nearer of both ends.
                if past > sweep && TAU - past < past - sweep {
                    0.0
                } else {
                    past / sweep.max(1e-24)
                }
            }
            Self::Free(_) => return (0.0, f64::INFINITY),
        }
        .clamp(0.0, 1.0);
        (t, self.at(t).distance(p))
    }

    /// The direction the curve runs in beside `p`.
    fn direction(&self, p: Point2D) -> (f64, f64) {
        match *self {
            Self::Line { from, to } => (to.x - from.x, to.y - from.y),
            Self::Arc { center, .. } => (center.y - p.y, p.x - center.x),
            Self::Free(_) => (0.0, 0.0),
        }
    }

    /// This stretch of a curve and `next`, which the loop passes after it.
    fn with(self, next: Self, forward: bool) -> Self {
        let (first, second) = if forward { (self, next) } else { (next, self) };
        match (first, second) {
            (Self::Line { from, .. }, Self::Line { to, .. }) => Self::Line { from, to },
            (
                Self::Arc {
                    center,
                    radius,
                    start,
                    sweep,
                },
                Self::Arc { sweep: more, .. },
            ) => Self::Arc {
                center,
                radius,
                start,
                sweep: sweep + more,
            },
            _ => first,
        }
    }

    /// The part of the curve from `a` to `b`, `None` when `b` does not come after `a`.
    fn between(&self, a: Point2D, b: Point2D) -> Option<Self> {
        let (from, to) = (self.nearest(a).0, self.nearest(b).0);
        match *self {
            Self::Line { .. } => (from < to).then(|| Self::Line {
                from: self.at(from),
                to: self.at(to),
            }),
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let closed = sweep >= TAU;
                let part = if closed && to <= from {
                    to - from + 1.0
                } else {
                    to - from
                };
                (part > 0.0).then_some(Self::Arc {
                    center,
                    radius,
                    start: sweep.mul_add(from, start),
                    sweep: sweep * part,
                })
            }
            Self::Free(_) => None,
        }
    }
}

/// The curves of a sketch that bound regions, by entity.
struct Curves<'a> {
    sketch: &'a Sketch,
    spans: HashMap<Uuid, Span>,
}

impl<'a> Curves<'a> {
    fn of(sketch: &'a Sketch) -> Self {
        Self {
            sketch,
            spans: spans(sketch),
        }
    }

    /// Where the curves of `a` and `b` cross, also past their ends.
    fn crossings(&self, a: Uuid, b: Uuid) -> Vec<Point2D> {
        let entity = |id: Uuid| self.sketch.entities.iter().find(|(e, _)| *e == id);
        let (Some(at_a), Some(at_b)) = (self.spans.get(&a), self.spans.get(&b)) else {
            return Vec::new();
        };
        match (at_a, at_b) {
            (Span::Line { from, .. }, Span::Line { from: other, .. }) => {
                let ((ax, ay), (bx, by)) = (at_a.direction(*from), at_b.direction(*other));
                let across = ax.mul_add(by, -(ay * bx));
                if across.abs() < 1e-12 {
                    return Vec::new();
                }
                let along = (other.x - from.x).mul_add(by, -((other.y - from.y) * bx)) / across;
                vec![at_a.at(along)]
            }
            (Span::Free(_), _) | (_, Span::Free(_)) => Vec::new(),
            (Span::Arc { center, radius, .. }, _) => entity(b).map_or_default(|(_, entity)| {
                circle_crossings(self.sketch, *center, *radius, entity)
            }),
            (_, Span::Arc { center, radius, .. }) => entity(a).map_or_default(|(_, entity)| {
                circle_crossings(self.sketch, *center, *radius, entity)
            }),
        }
    }
}

/// The curves of `sketch` that bound regions, by entity.
fn spans(sketch: &Sketch) -> HashMap<Uuid, Span> {
    let points: HashMap<Uuid, Point2D> = sketch.points.iter().map(|(id, p)| (*id, p.pos)).collect();
    let at = |id: &Uuid| {
        points
            .get(id)
            .copied()
            .or_else(|| sketch.point_position(*id))
    };
    sketch
        .entities
        .iter()
        .filter(|(id, _)| !sketch.construction.contains(id))
        .filter_map(|(id, entity)| {
            let span = match entity {
                SketchEntity::Line { start, end } => Span::Line {
                    from: at(start)?,
                    to: at(end)?,
                },
                SketchEntity::Circle { center, radius } => Span::Arc {
                    center: at(center)?,
                    radius: *radius,
                    start: 0.0,
                    sweep: TAU,
                },
                SketchEntity::Arc { center, start, end } => {
                    let (center, start, end) = (at(center)?, at(start)?, at(end)?);
                    let angle = |p: Point2D| (p.y - center.y).atan2(p.x - center.x);
                    Span::Arc {
                        center,
                        radius: center.distance(start),
                        start: angle(start),
                        sweep: (angle(end) - angle(start)).rem_euclid(TAU),
                    }
                }
                SketchEntity::Spline { .. } | SketchEntity::Curve(_) => {
                    Span::Free(shape(Chain::of(sketch, entity)?.pieces()))
                }
                SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. } => {
                    Span::Free(oval_shape(&OvalPart::of(sketch, entity)?))
                }
                SketchEntity::Text(text) => {
                    let mut state = std::hash::DefaultHasher::new();
                    let SketchEntity::Line { start, end } = sketch.entity(text.on)? else {
                        return None;
                    };
                    (text, at(&start)?, at(&end)?).hash(&mut state);
                    Span::Free(state.finish())
                }
                SketchEntity::Projected { .. } => return None,
            };
            Some((*id, span))
        })
        .collect()
}

/// The fill of every region of `profile`, taken from `last` where its curves are the same, `None`
/// for a sketch the kernel can't make a region of.
fn fills(source: &RegionSource, profile: &Profile, last: &[RegionMesh]) -> Option<Vec<RegionMesh>> {
    let kept: HashMap<&Outline, &Arc<Fill>> = last
        .iter()
        .map(|mesh| (&mesh.fill.outline, &mesh.fill))
        .collect();
    let parts = || std::iter::once(profile).chain(profile.texts.iter().map(|text| &text.letters));
    let regions: Vec<(&Profile, &ProfileRegion)> = parts()
        .flat_map(|part| part.regions.iter().map(move |region| (part, region)))
        .collect();
    let curves: HashMap<CurveFragmentKey, FragmentCurve> = parts()
        .flat_map(|part| &part.fragments)
        .map(|f| (f.key, f.curve.clone()))
        .collect();
    let mut found: Vec<Option<Arc<Fill>>> = Vec::with_capacity(regions.len());
    let mut fresh: Vec<(usize, Outline)> = Vec::new();
    let mut compound = occara::shape::Compound::builder();
    for (index, &(part, region)) in regions.iter().enumerate() {
        let outline = outline(region, &curves);
        let fill = kept.get(&outline).map(|fill| Arc::clone(fill));
        if fill.is_none() {
            let face = region_face(part, region, &source.frame).ok()?;
            compound.add(&occara::shape::Shape::from_face(&face));
            fresh.push((index, outline));
        }
        found.push(fill);
    }
    if !fresh.is_empty() {
        let compound = compound.build();
        compound.triangulate_bounded(REGION_DEFLECTION).ok()?;
        let mapped = compound.mesh_mapped(REGION_DEFLECTION).ok()?;
        for ((index, outline), face) in fresh.into_iter().zip(mapped.face_spans()) {
            let indices = &mapped.indices()[face.start..face.start + face.count];
            found[index] = Some(Arc::new(fill(
                mapped.vertices(),
                indices,
                outline,
                &source.frame,
            )));
        }
    }
    regions
        .into_iter()
        .zip(found)
        .map(|((_, region), fill)| {
            // Hovering or picking a letter takes the whole text.
            let boundary = region.text.map_or_else(
                || region.key.boundary.clone(),
                |text| RegionKey::of_text(source.step, text).boundary,
            );
            Some(RegionMesh {
                boundary,
                fill: fill?,
            })
        })
        .collect()
}

fn outline(region: &ProfileRegion, curves: &HashMap<CurveFragmentKey, FragmentCurve>) -> Outline {
    std::iter::once(&region.outer)
        .chain(&region.holes)
        .map(|curve_loop| {
            curve_loop
                .fragments
                .iter()
                .filter_map(|(key, forward)| {
                    let numbers = match curves.get(key)? {
                        FragmentCurve::Spline { pieces } => {
                            [f64::from_bits(shape(pieces)), 0.0, 0.0, 0.0, f64::NAN]
                        }
                        FragmentCurve::Ellipse(part) => {
                            [f64::from_bits(oval_shape(part)), 0.0, 0.0, 0.0, f64::NAN]
                        }
                        FragmentCurve::Line { from, to } => {
                            [from.x, from.y, to.x, to.y, f64::INFINITY]
                        }
                        FragmentCurve::Arc {
                            center,
                            radius,
                            start,
                            end,
                        } => [center.x, center.y, *radius, *start, *end],
                    };
                    Some((key.entity, numbers.map(f64::to_bits), *forward))
                })
                .collect()
        })
        .collect()
}

/// A vertex this close to a curve lies on it, in millimeters.
const ON_CURVE: f64 = 1e-6;

/// One region's triangles, `indices` into the `mapped` vertices of all of them.
#[allow(clippy::cast_possible_truncation)]
fn fill(mapped: &[[f64; 3]], indices: &[usize], outline: Outline, frame: &ResolvedFrame) -> Fill {
    // Each face's vertices form one block of the shared mesh.
    let first = indices.iter().copied().min().unwrap_or(0);
    let last = indices.iter().copied().max().map_or(first, |i| i + 1);
    let block = &mapped[first..last];
    let loops: Vec<Vec<Stretch>> = outline.iter().map(|pieces| stretches(pieces)).collect();
    let all: Vec<(usize, usize, Span)> = loops
        .iter()
        .enumerate()
        .flat_map(|(l, stretches)| {
            let numbered = stretches.iter().enumerate();
            numbered.map(move |(i, stretch)| (l, i, stretch.span))
        })
        .collect();
    // Vertices come curve by curve, so the search starts at the curve of the one before.
    let mut start = 0;
    let on_plane = block
        .iter()
        .map(|p| {
            let p = frame.project(nalgebra::Point3::from(*p));
            let mut best: Option<(f64, usize, f64)> = None;
            for i in (start..all.len()).chain(0..start) {
                let (t, distance) = all[i].2.nearest(p);
                if best.is_none_or(|(least, ..)| distance < least) {
                    best = Some((distance, i, t));
                }
                if distance < ON_CURVE {
                    break;
                }
            }
            let on = best
                .filter(|(distance, ..)| *distance < TOGETHER)
                .map(|(_, i, t)| {
                    start = i;
                    (all[i].0, all[i].1, t)
                });
            (p, on)
        })
        .collect();
    Fill {
        vertices: block
            .iter()
            .map(|p| glam::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32))
            .collect(),
        indices: indices.iter().map(|i| (i - first) as u32).collect(),
        outline,
        loops,
        on_plane,
    }
}

/// The regions found last for the sketches of a project, by the data that holds them.
#[derive(Debug, Default)]
pub struct RegionCache(Mutex<HashMap<project::DataId, Vec<Arc<SketchRegions>>>>);

impl RegionCache {
    /// The regions of the shown sketches, found again only for a sketch whose curves or frame changed.
    fn regions(&self, data: project::DataId, sources: RegionSources) -> ShownRegions {
        let kept = self.lock().get(&data).cloned().unwrap_or_default();
        let shown: Vec<Arc<SketchRegions>> = sources
            .shown
            .into_iter()
            .map(|source| {
                let last = kept.iter().find(|last| last.source.step == source.step);
                match last {
                    Some(last) if last.source == source => Arc::clone(last),
                    _ => Arc::new(SketchRegions::find(source, last.map(AsRef::as_ref))),
                }
            })
            .collect();
        let others = kept.into_iter().filter(|last| {
            let step = last.source.step;
            sources.kept.contains(&step) && !shown.iter().any(|s| s.source.step == step)
        });
        let all = shown.iter().cloned().chain(others).collect();
        self.lock().insert(data, all);
        ShownRegions(shown)
    }

    /// What was found before for the shown sketches.
    fn known(&self, data: project::DataId, sources: &RegionSources) -> ShownRegions {
        let shown = |found: &Arc<SketchRegions>| {
            let step = found.source.step;
            sources.shown.iter().any(|source| source.step == step)
        };
        let kept = self.lock().get(&data).cloned().unwrap_or_default();
        ShownRegions(kept.into_iter().filter(shown).collect())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<project::DataId, Vec<Arc<SketchRegions>>>> {
        self.0
            .lock()
            .expect("no code panics while holding the region cache lock")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchRegionsNode {
    pub data_uuid: project::DataId,
    pub cache: super::SharedCache,
}

#[node(SketchRegionsNode)]
fn run(&self, sources: &RegionSources) -> Background<ShownRegions> {
    let (data, cache, sources) = (self.data_uuid, self.cache.clone(), sources.clone());
    let known = cache.0.attached::<RegionCache>().known(data, &sources);
    Background::new(move || cache.0.attached::<RegionCache>().regions(data, sources)).or(known)
}
