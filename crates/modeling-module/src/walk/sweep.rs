use super::corners::{mitred_sweep, turns_at_corner, Along};
use super::naming::{boundary_name, cap_name};
use super::path_part::{holds_profile, StartNear};
use super::sketch::ArcSpan;
use super::sweep_path::SweepPath;
use super::{point3, WalkState};
use crate::operation::extrude::RegionSelection;
use crate::operation::sketch::{ResolvedFrame, SketchRegion};
use crate::operation::sweep::{CurveChain, PartLength, Sweep, SweepOrientation};
use crate::step_error::{Length, ProfileError, ProfileFeature, StepWarning};
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use nalgebra::Point3;
use occara::pipe_shell::{GuideScale, Orientation, PipeShell, PipeShellError};
use occara::shape::{AddableToWire, Edge, OperationError, Shape, Wire};
use std::cmp::Ordering;
use std::f64::consts::TAU;
use uuid::Uuid;

const SHORT_PATH: &str = "The path ends after ";

impl StepWarning {
    /// The Sweep ran to the end of a path shorter than the requested distance.
    /// The measured length in the message can change as the path is repaired.
    #[must_use]
    pub fn short_sweep_path(&self) -> bool {
        self.message.starts_with(SHORT_PATH)
    }
}

impl WalkState<'_> {
    #[allow(clippy::too_many_lines)]
    pub(super) fn apply_sweep(&mut self, step: Uuid, s: &Sweep) {
        // A sweep still missing its profiles, path or guide rail builds nothing.
        if s.path_len() == 0
            || s.round.is_none()
                && (matches!(&s.regions, RegionSelection::Regions(r) if r.is_empty())
                    || s.guide.as_ref().is_some_and(|g| g.rail.curves.is_empty()))
        {
            return;
        }
        let path = match self.sweep_path(s) {
            Ok(path) => path,
            Err((error, Some(sketch))) => {
                self.fail_without(step, sketch, error);
                return;
            }
            Err((error, None)) => {
                self.lose_path(step, s);
                self.fail(step, error);
                return;
            }
        };
        if let Some((part, length)) = s.part.zip(path.length()) {
            let swept = part.length.of(length);
            if swept <= 1e-6 {
                let error = match part.length {
                    PartLength::Distance(_) => ProfileError::ZeroPart,
                    PartLength::Share(_) => ProfileError::ZeroShare,
                };
                self.fail(step, error);
                return;
            }
            if swept > length + 1e-6 {
                let (end, smaller) = match part.length {
                    PartLength::Distance(_) => (Length::mm(length).to_string(), "distance"),
                    PartLength::Share(_) => ("100 %".into(), "percentage"),
                };
                self.warnings.push(StepWarning {
                    step,
                    message: format!(
                        "{SHORT_PATH}{end}, so the sweep does too. Enter a smaller \
                         {smaller}, or sweep along the whole path."
                    ),
                    accept: vec![],
                    pick_again: None,
                    only_here: false,
                });
            }
        }
        if let Some(round) = &s.round {
            let Some(path) = self.swept_part(step, s, path, StartNear::Start) else {
                self.fail(step, ProfileError::Kernel(ProfileFeature::Sweep));
                return;
            };
            self.apply_round_sweep(step, s, round, &path);
            return;
        }
        let guide = match self.sweep_guide(s) {
            Ok(guide) => guide,
            Err(error) => {
                let rail = s.guide.as_ref().map_or(s.path_sketch, |g| g.rail.sketch);
                if let Some(guide) = &s.guide {
                    self.lose_curves(step, rail, &guide.rail.curves);
                }
                self.fail_without(step, rail, error);
                return;
            }
        };
        let options = s.has_options().then_some((s, guide.as_ref()));
        self.apply_region_feature(
            step,
            ProfileFeature::Sweep,
            s.profile_sketch,
            &s.regions,
            (s.mode, None),
            |this, profile_frame, selected| {
                let mut beside = false;
                let swept = selected
                    .iter()
                    .map(|region| {
                        let turned = path.arc.as_ref().and_then(|(arc, frame)| {
                            onto_profile_plane(arc, frame, profile_frame, region)
                        });
                        let whole = SweepPath {
                            edges: turned.map_or_else(|| path.edges.clone(), |edge| vec![edge]),
                            ..path.clone()
                        };
                        let uncut = s.part.map(|_| whole.edges.clone());
                        let near = StartNear::Profile(profile_frame, region);
                        let SweepPath {
                            edges,
                            keys,
                            closed_in_space,
                            ..
                        } = this
                            .swept_part(step, s, whole, near)
                            .ok_or(ProfileError::Kernel(ProfileFeature::Sweep))?;
                        if uncut.is_some_and(|uncut| {
                            !holds_profile(&edges, &uncut, profile_frame, region)
                        }) {
                            return Err(ProfileError::PartMissesProfile);
                        }
                        beside |= misses_plane(&edges, profile_frame, region);
                        let settled = s.part.is_some() || turns_at_corner(&edges, closed_in_space);
                        let middle = settled.then(|| region.face.centroid()).flatten();
                        let start = match middle {
                            _ if !s.start_on_profile => StartCap::First,
                            Some(middle) => StartCap::Beside(profile_frame, point3(&middle)),
                            None => StartCap::On(profile_frame),
                        };
                        let corner = || {
                            this.sketch_outputs
                                .get(&s.path_sketch)
                                .filter(|_| s.along.is_empty())
                                .is_some_and(|path| path.sketch.stops_at_corner(&s.path))
                        };
                        let sweep = |edges: &[Edge]| {
                            let in_plane = || {
                                s.guide.is_none()
                                    && s.orientation == SweepOrientation::Parallel
                                    && edges.iter().any(|edge| runs_along(edge, profile_frame))
                            };
                            if turns_at_corner(edges, closed_in_space) {
                                // A parallel profile meets itself at a corner without a mitre.
                                if options.is_none() {
                                    let along = Along {
                                        edges,
                                        keys: &keys,
                                        plane: (profile_frame.origin, profile_frame.normal),
                                        round: false,
                                        closed_in_space,
                                    };
                                    return mitred_sweep(region, step, &along, start);
                                }
                                if s.orientation == SweepOrientation::Perpendicular
                                    || s.guide.is_some()
                                {
                                    return Err(ProfileError::CornerOptions);
                                }
                                if in_plane() {
                                    return Err(ProfileError::ParallelInPlane);
                                }
                            }
                            checked_sweep(
                                region,
                                step,
                                (edges, &keys, closed_in_space),
                                (start, options),
                                corner,
                            )
                            .map_err(|error| match error {
                                ProfileError::SweepSelfIntersects if in_plane() => {
                                    ProfileError::ParallelInPlane
                                }
                                error => error,
                            })
                        };
                        match sweep(&edges) {
                            Err(ProfileError::SweepFlat) => {
                                reaching_plane(&edges, profile_frame, region)
                                    .map_or(Err(ProfileError::SweepFlat), |moved| sweep(&moved))
                            }
                            swept => swept,
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if beside {
                    this.warnings.push(StepWarning {
                        step,
                        message:
                            "The path doesn't reach the profile's plane, so the sweep runs \
                                  along a moved copy of it. Pick a path that starts at the profile."
                                .into(),
                        accept: vec![],
                        pick_again: Some(ProfileError::MissingPath.into()),
                        only_here: false,
                    });
                }
                Ok::<_, ProfileError>(swept)
            },
        );
    }
}

/// Why a [`CurveChain`] makes no wire.
pub(super) enum ChainError {
    Missing,
    Wire,
}

impl WalkState<'_> {
    /// The guide rail wire of the sweep and how it scales the profile.
    fn sweep_guide(&self, sweep: &Sweep) -> Result<Option<(Wire, GuideScale)>, ProfileError> {
        let Some(guide) = &sweep.guide else {
            return Ok(None);
        };
        let wire = self.chain_wire(&guide.rail).map_err(|error| match error {
            ChainError::Missing => ProfileError::MissingGuide,
            ChainError::Wire => ProfileError::GuideWire,
        })?;
        let scale = match (guide.scale, guide.scales_from_profile) {
            (false, _) => GuideScale::Off,
            (true, false) => GuideScale::FromSpineStart,
            (true, true) => GuideScale::FromProfile,
        };
        Ok(Some((wire, scale)))
    }

    /// The wire through the chain's curves, joined end to end.
    pub(super) fn chain_wire(&self, chain: &CurveChain) -> Result<Wire, ChainError> {
        let sketch = self
            .sketch_outputs
            .get(&chain.sketch)
            .ok_or(ChainError::Missing)?;
        let edges = chain
            .curves
            .iter()
            .map(|curve| sketch.entity_edges.get(curve).cloned())
            .collect::<Option<Vec<Edge>>>()
            .ok_or(ChainError::Missing)?;
        let order = sketch
            .sketch
            .joined_path(&chain.curves)
            .map_err(|_| ChainError::Wire)?;
        let ordered: Vec<&Edge> = order
            .iter()
            .filter_map(|curve| chain.curves.iter().position(|c| c == curve))
            .map(|i| &edges[i])
            .collect();
        Wire::new(
            &ordered
                .iter()
                .map(|edge| *edge as &dyn AddableToWire)
                .collect::<Vec<_>>(),
        )
        .map_err(|_| ChainError::Wire)
    }
}

/// The sweep's options and guide rail, for a sweep that needs more than a plain pipe.
pub(super) type Options<'a> = Option<(&'a Sweep, Option<&'a (Wire, GuideScale)>)>;

/// Which end of a swept solid is its start.
#[derive(Clone, Copy)]
pub(super) enum StartCap<'a> {
    /// The one where the spine starts.
    First,
    /// The one nearest the profile's plane. When both ends lie in it, rounding or the order the
    /// path was picked in decides, as for every whole sweep without corners.
    On(&'a ResolvedFrame),
    /// The one nearest the profile's plane, and then the one nearest the profile's middle.
    Beside(&'a ResolvedFrame, Point3<f64>),
    /// The one nearest a point.
    At(Point3<f64>),
}

impl StartCap<'_> {
    /// Whether the end around `b` is the start rather than the one around `a`, the first.
    pub(super) fn is_last(&self, a: Point3<f64>, b: Point3<f64>) -> bool {
        let off = |p: Point3<f64>, plane: &ResolvedFrame| (p - plane.origin).dot(&plane.normal);
        match self {
            Self::First => false,
            Self::On(plane) => off(b, plane).abs() < off(a, plane).abs(),
            Self::Beside(plane, middle) => {
                let away = |p| [off(p, plane).abs(), (p - middle).norm()];
                nearer(&away(b), &away(a)).is_lt()
            }
            Self::At(point) => (b - point).norm() < (a - point).norm(),
        }
    }
}

/// Orders by the first distance, and by the second where the first are the same up to rounding.
pub(super) fn nearer(a: &[f64; 2], b: &[f64; 2]) -> Ordering {
    if (a[0] - b[0]).abs() > 1e-6 {
        a[0].total_cmp(&b[0])
    } else {
        a[1].total_cmp(&b[1])
    }
}

/// The region swept along `edges`, refused when it has no volume or intersects itself.
pub(super) fn checked_sweep(
    region: &SketchRegion,
    step: Uuid,
    (edges, keys, closed_in_space): (&[Edge], &[CurveFragmentKey], bool),
    (start, options): (StartCap<'_>, Options<'_>),
    corner: impl Fn() -> bool,
) -> Result<(Shape, NameRegistry), ProfileError> {
    let spine = Wire::new(
        &edges
            .iter()
            .map(|edge| edge as &dyn AddableToWire)
            .collect::<Vec<_>>(),
    )
    .map_err(|_| ProfileError::PathWire)?;
    let swept = match options {
        Some((sweep, guide)) => {
            let pipe = sweep_pipe(region, &spine, sweep, guide);
            pipe_shell_region(region, step, &pipe, keys, start).map_err(|e| match e {
                PipeShellError::TaperVanishes => ProfileError::TaperVanishes,
                PipeShellError::ClosedSpine => ProfileError::ClosedPath,
                PipeShellError::Failed | PipeShellError::Kernel(_) if guide.is_some() => {
                    ProfileError::GuideFailed
                }
                PipeShellError::Failed | PipeShellError::Kernel(_) => {
                    ProfileError::Kernel(ProfileFeature::Sweep)
                }
            })?
        }
        None => sweep_region(region, step, (&spine, edges, keys), start)
            .map_err(|_| ProfileError::Kernel(ProfileFeature::Sweep))?,
    };
    if swept.0.solids().iter().any(|solid| solid.volume() <= 1e-9) {
        return Err(if corner() {
            ProfileError::SweepPathCorner
        } else {
            ProfileError::SweepFlat
        });
    }
    // Along a closed path in no plane the profile comes back turned, which leaves the shell open.
    let planar = || {
        spine
            .face()
            .is_ok_and(|face| face.surface().as_plane().is_some())
    };
    if closed_in_space && !swept.0.shells_are_closed() && !planar() {
        return Err(ProfileError::TurningPath);
    }
    if swept.0.crosses_itself() == Some(true) {
        return Err(ProfileError::SweepSelfIntersects);
    }
    Ok(swept)
}

/// Whether every point of the spine lies on one side of the plane and farther off it than a
/// tenth of the region's size, so the pipe carries the profile along a moved copy of the spine.
fn misses_plane(edges: &[Edge], plane: &ResolvedFrame, region: &SketchRegion) -> bool {
    let size = Shape::from_face(&region.face)
        .bounding_box()
        .map_or(0.0, |(min, max)| {
            (Point3::from(max) - Point3::from(min)).norm()
        });
    let tolerance = (size * 0.1).max(0.01);
    sides(edges, plane, tolerance).is_some_and(|sides| sides[0] != sides[1])
}

/// The sides of the plane the edges lie on, `None` when they come as near to it as `tolerance` or can't be sampled.
fn sides(edges: &[Edge], plane: &ResolvedFrame, tolerance: f64) -> Option<[bool; 2]> {
    let mut sides = [false; 2];
    for edge in edges {
        for p in edge.sample(64)? {
            let off = (Point3::new(p.x(), p.y(), p.z()) - plane.origin).dot(&plane.normal);
            if off.abs() <= tolerance {
                return None;
            }
            sides[usize::from(off > 0.0)] = true;
        }
    }
    Some(sides)
}

/// Whether the edge keeps its distance from the plane from end to end.
fn runs_along(edge: &Edge, plane: &ResolvedFrame) -> bool {
    let points = edge.sample(64).unwrap_or_default();
    let mut off = points
        .iter()
        .map(|p| (point3(p) - plane.origin).dot(&plane.normal));
    off.next()
        .is_some_and(|first| off.all(|off| (off - first).abs() <= 1e-6))
}

/// The spine moved along the plane's normal until its free end nearest the region lies on the
/// plane, `None` when the spine meets the plane or has no free end.
///
/// A sweep along a spine that stays off the profile plane can come out without volume, as along
/// a U path ending equally short of the plane at both ends, and builds along this one.
fn reaching_plane(
    edges: &[Edge],
    plane: &ResolvedFrame,
    region: &SketchRegion,
) -> Option<Vec<Edge>> {
    let point = |p: occara::geom::Point| Point3::new(p.x(), p.y(), p.z());
    let off = |p: &Point3<f64>| (p - plane.origin).dot(&plane.normal);
    if sides(edges, plane, 1e-7)? == [true; 2] {
        return None;
    }
    let centroid = point(region.face.centroid()?);
    let ends: Vec<Point3<f64>> = edges
        .iter()
        .filter_map(Edge::endpoints)
        .flat_map(|(start, end)| [point(start.point()), point(end.point())])
        .collect();
    let anchor = ends
        .iter()
        .filter(|p| ends.iter().filter(|q| (*p - *q).norm() <= 1e-6).count() == 1)
        .min_by(|a, b| (*a - centroid).norm().total_cmp(&(*b - centroid).norm()))?;
    let shift = plane.normal * -off(anchor);
    let transformation = occara::geom::Transformation::translation(&occara::geom::Vector::new(
        shift.x, shift.y, shift.z,
    ));
    edges
        .iter()
        .map(|edge| {
            Shape::from_edge(edge)
                .moved_op(&transformation)
                .shape()
                .ok()?
                .as_edge()
        })
        .collect()
}

/// The arc turned about its axis to start or end on the profile plane nearest the region,
/// `None` when the arc meets that plane or its circle misses it.
///
/// Works around OCCT's pipe placement, which anchors the profile at the spine end nearer its
/// plane, the far end when that one is nearer and either end on a tie. Turning the arc keeps
/// the swept solid and only fixes that end.
fn onto_profile_plane(
    arc: &ArcSpan,
    path: &ResolvedFrame,
    profile: &ResolvedFrame,
    region: &SketchRegion,
) -> Option<Edge> {
    let world = |p| {
        let p = path.lift(p);
        Point3::new(p.x(), p.y(), p.z())
    };
    let normal = profile.normal;
    // Distance of the circle point at angle u from the plane: k + a cos u + b sin u.
    let k = (world(arc.center) - profile.origin).dot(&normal);
    let a = arc.radius * path.x_axis.dot(&normal);
    let b = arc.radius * path.y_axis.dot(&normal);
    let amplitude = a.hypot(b);
    if amplitude < 1e-12 || k.abs() > amplitude {
        return None;
    }
    let phase = b.atan2(a);
    let spread = (-k / amplitude).acos();
    let offset = |angle: f64| (angle - arc.start_angle).rem_euclid(TAU);
    let crossings = [phase - spread, phase + spread];
    if crossings.iter().any(|&angle| {
        let o = offset(angle);
        o <= arc.sweep + 1e-9 || o >= TAU - 1e-9
    }) {
        return None;
    }
    let centroid = region.face.centroid()?;
    let centroid = Point3::new(centroid.x(), centroid.y(), centroid.z());
    let distance = |angle: f64| (world(arc.at(angle)) - centroid).norm();
    let crossing = if distance(crossings[1]) < distance(crossings[0]) {
        crossings[1]
    } else {
        crossings[0]
    };
    let past_end = offset(crossing) - arc.sweep;
    let before_start = TAU - offset(crossing);
    let start = if before_start <= past_end {
        crossing
    } else {
        crossing - arc.sweep
    };
    let lift = |angle: f64| path.lift(arc.at(angle));
    Edge::arc_of_circle(
        &lift(start),
        &lift(arc.sweep.mul_add(0.5, start)),
        &lift(start + arc.sweep),
    )
    .ok()
}

/// Sweeps one region along the spine, naming caps like extrudes and side
/// faces from (profile fragment, path fragment) pairs. `edges` are the path
/// edges the spine was built from, each keyed by `keys`.
pub(super) fn sweep_region(
    region: &SketchRegion,
    step: Uuid,
    (spine, edges, keys): (&Wire, &[Edge], &[CurveFragmentKey]),
    start: StartCap<'_>,
) -> Result<(Shape, NameRegistry), OperationError> {
    let op = region.face.pipe_op(spine);
    let solid = op.shape()?;
    let mut names = NameRegistry::default();
    name_caps(
        &mut names,
        step,
        region,
        [op.first_shape(), op.last_shape()],
        start,
    );
    // The wire holds its own copies of the edges, matched back by their centroids.
    let centroid = |edge: &Edge| edge.centroid().map(|c| Point3::new(c.x(), c.y(), c.z()));
    let sources: Vec<Option<Point3<f64>>> = edges.iter().map(centroid).collect();
    for spine_edge in Shape::from_wire(spine).edges() {
        let Some(at) = centroid(&spine_edge) else {
            continue;
        };
        let Some(path) = sources
            .iter()
            .zip(keys)
            .filter_map(|(c, key)| Some(((c.as_ref()? - at).norm(), key)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, key)| *key)
        else {
            continue;
        };
        let spine_sub = Shape::from_edge(&spine_edge);
        for boundary in &region.boundary_edges {
            for face in op.generated_pipe(&spine_sub, &Shape::from_edge(&boundary.edge)) {
                if face.as_face().is_none() {
                    continue;
                }
                let name = boundary_name(boundary, |profile| TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::SweepSide { profile, path },
                    parents: vec![],
                });
                names.insert(name, face);
            }
        }
    }
    Ok((solid, names))
}

/// Names the caps start and end.
fn name_caps(
    names: &mut NameRegistry,
    step: Uuid,
    region: &SketchRegion,
    mut caps: [Option<Shape>; 2],
    start: StartCap<'_>,
) {
    if let [Some(first), Some(last)] = &caps {
        let center = |cap| Point3::from(NameRegistry::fingerprint(cap).centroid);
        if start.is_last(center(first), center(last)) {
            caps.swap(0, 1);
        }
    }
    let [start, end] = caps;
    if let Some(cap) = start {
        names.insert(cap_name(step, region, CapSide::Start), cap);
    }
    if let Some(cap) = end {
        names.insert(cap_name(step, region, CapSide::End), cap);
    }
}

/// The pipe shell sweep of one region with the sweep's options.
fn sweep_pipe(
    region: &SketchRegion,
    spine: &Wire,
    sweep: &Sweep,
    guide: Option<&(Wire, GuideScale)>,
) -> PipeShell {
    if let Some((rail, scale)) = guide {
        return PipeShell::guided(&region.face, spine, rail, *scale);
    }
    let (orientation, twist) = match sweep.orientation {
        SweepOrientation::Perpendicular => (Orientation::Perpendicular, sweep.twist),
        SweepOrientation::Parallel => (Orientation::Parallel, 0.0),
    };
    PipeShell::sweep(&region.face, spine, orientation, twist, sweep.taper)
}

/// Names a region's pipe shell sweep like [`sweep_region`], a face per profile edge and path curve.
fn pipe_shell_region(
    region: &SketchRegion,
    step: Uuid,
    pipe: &PipeShell,
    keys: &[CurveFragmentKey],
    start: StartCap<'_>,
) -> Result<(Shape, NameRegistry), PipeShellError> {
    let solid = pipe.shape()?;
    let mut names = NameRegistry::default();
    name_caps(
        &mut names,
        step,
        region,
        [pipe.first_shape(), pipe.last_shape()],
        start,
    );
    for boundary in &region.boundary_edges {
        let faces: Vec<Shape> = pipe
            .generated(&Shape::from_edge(&boundary.edge))
            .into_iter()
            .filter(|face| face.as_face().is_some())
            .collect();
        let count = faces.len();
        for (i, face) in faces.into_iter().enumerate() {
            let path = if count == keys.len() {
                keys[i]
            } else {
                keys[0]
            };
            let name = boundary_name(boundary, |profile| TopoName {
                step,
                kind: SubshapeKind::Face,
                tag: NameTag::SweepSide { profile, path },
                parents: vec![],
            });
            names.insert(name, face);
        }
    }
    Ok((solid, names))
}
