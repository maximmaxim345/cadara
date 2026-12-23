use super::naming::{boundary_name, cap_name};
use super::sketch::ArcSpan;
use super::WalkState;
use crate::operation::extrude::RegionSelection;
use crate::operation::sketch::{ResolvedFrame, SketchRegion};
use crate::operation::sweep::{CurveChain, Sweep, SweepOrientation};
use crate::step_error::{ProfileError, ProfileFeature, StepWarning};
use crate::topo::name::{
    CapSide, CurveFragmentKey, FragmentStart, NameTag, SubshapeKind, TopoName,
};
use crate::topo::registry::NameRegistry;
use nalgebra::Point3;
use occara::pipe_shell::{Orientation, PipeShell, PipeShellError};
use occara::shape::{AddableToWire, Edge, OperationError, Shape, Wire};
use std::f64::consts::TAU;
use uuid::Uuid;

impl WalkState<'_> {
    #[allow(clippy::too_many_lines)]
    pub(super) fn apply_sweep(&mut self, step: Uuid, s: &Sweep) {
        // A sweep still missing its profiles, path or guide rail builds nothing.
        if s.path.is_empty()
            || matches!(&s.regions, RegionSelection::Regions(r) if r.is_empty())
            || s.guide.as_ref().is_some_and(|g| g.rail.curves.is_empty())
        {
            return;
        }
        let Some(path) = self.sketch_outputs.get(&s.path_sketch) else {
            self.fail_without(step, s.path_sketch, ProfileError::MissingPathSketch);
            return;
        };
        if s.path
            .iter()
            .any(|entity| !path.entity_edges.contains_key(entity))
        {
            self.lose_curves(step, s.path_sketch, &s.path);
            self.fail(step, ProfileError::MissingPath);
            return;
        }
        let order = match path.sketch.joined_path(&s.path) {
            Ok(order) => order,
            Err(error) => {
                self.fail(step, ProfileError::Path(error));
                return;
            }
        };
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
        let path = &self.sketch_outputs[&s.path_sketch];
        let options = s.has_options().then_some((s, guide.as_ref()));
        let path_edges: Vec<Edge> = order
            .iter()
            .filter_map(|entity| path.entity_edges.get(entity).cloned())
            .collect();
        let path_arc = match s.path[..] {
            [entity] => path
                .sketch
                .entity(entity)
                .and_then(|entity| ArcSpan::of(&entity, &path.sketch)),
            _ => None,
        };
        let path_frame = path.frame.clone();
        let path_keys: Vec<CurveFragmentKey> = order
            .iter()
            .map(|&entity| CurveFragmentKey {
                entity,
                start: FragmentStart::Own,
            })
            .collect();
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
                        let turned = path_arc.as_ref().and_then(|arc| {
                            onto_profile_plane(arc, &path_frame, profile_frame, region)
                        });
                        let edges = turned.map_or_else(|| path_edges.clone(), |edge| vec![edge]);
                        beside |= misses_plane(&edges, profile_frame, region);
                        let profile_plane = s.start_on_profile.then_some(profile_frame);
                        let corner = || {
                            this.sketch_outputs
                                .get(&s.path_sketch)
                                .is_some_and(|path| path.sketch.stops_at_corner(&s.path))
                        };
                        let sweep = |edges: &[Edge]| {
                            checked_sweep(
                                region,
                                step,
                                (edges, &path_keys),
                                (profile_plane, options),
                                corner,
                            )
                        };
                        match sweep(&edges) {
                            Err(ProfileError::SweepFlat) => {
                                reaching_plane(&edges, profile_frame, region)
                                    .and_then(|moved| sweep(&moved).ok())
                                    .ok_or(ProfileError::SweepFlat)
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
                        accept: None,
                        pick_again: Some(ProfileError::MissingPath.into()),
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
    /// The guide rail wire of the sweep and whether it scales the profile.
    fn sweep_guide(&self, sweep: &Sweep) -> Result<Option<(Wire, bool)>, ProfileError> {
        let Some(guide) = &sweep.guide else {
            return Ok(None);
        };
        let wire = self.chain_wire(&guide.rail).map_err(|error| match error {
            ChainError::Missing => ProfileError::MissingGuide,
            ChainError::Wire => ProfileError::GuideWire,
        })?;
        Ok(Some((wire, guide.scale)))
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
type Options<'a> = Option<(&'a Sweep, Option<&'a (Wire, bool)>)>;

/// The region swept along `edges`, refused when it has no volume or intersects itself.
fn checked_sweep(
    region: &SketchRegion,
    step: Uuid,
    (edges, keys): (&[Edge], &[CurveFragmentKey]),
    (profile_plane, options): (Option<&ResolvedFrame>, Options<'_>),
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
            pipe_shell_region(region, step, &pipe, keys, profile_plane).map_err(|e| match e {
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
        None => sweep_region(region, step, (&spine, edges, keys), profile_plane)
            .map_err(|_| ProfileError::Kernel(ProfileFeature::Sweep))?,
    };
    if swept.0.solids().iter().any(|solid| solid.volume() <= 1e-9) {
        return Err(if corner() {
            ProfileError::SweepPathCorner
        } else {
            ProfileError::SweepFlat
        });
    }
    if swept.0.self_intersects() {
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
    let mut sides = [false; 2];
    for edge in edges {
        let Some(points) = edge.sample(64) else {
            return false;
        };
        for p in points {
            let off = (Point3::new(p.x(), p.y(), p.z()) - plane.origin).dot(&plane.normal);
            if off.abs() <= tolerance {
                return false;
            }
            sides[usize::from(off > 0.0)] = true;
        }
    }
    sides[0] != sides[1]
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
    let mut sides = [false; 2];
    for edge in edges {
        for p in edge.sample(64)? {
            let off = off(&point(p));
            if off.abs() <= 1e-7 {
                return None;
            }
            sides[usize::from(off > 0.0)] = true;
        }
    }
    if sides[0] && sides[1] {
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
/// edges the spine was built from, each keyed by `keys`. The start cap is the
/// one on `profile_plane` when given, else the one where the spine starts.
fn sweep_region(
    region: &SketchRegion,
    step: Uuid,
    (spine, edges, keys): (&Wire, &[Edge], &[CurveFragmentKey]),
    profile_plane: Option<&ResolvedFrame>,
) -> Result<(Shape, NameRegistry), OperationError> {
    let op = region.face.pipe_op(spine);
    let solid = op.shape()?;
    let mut names = NameRegistry::default();
    name_caps(
        &mut names,
        step,
        region,
        [op.first_shape(), op.last_shape()],
        profile_plane,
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

/// Names the caps start and end, the start being the one on `profile_plane`, else the first.
fn name_caps(
    names: &mut NameRegistry,
    step: Uuid,
    region: &SketchRegion,
    mut caps: [Option<Shape>; 2],
    profile_plane: Option<&ResolvedFrame>,
) {
    if let Some(plane) = profile_plane {
        let off_plane = |cap: &Option<Shape>| {
            cap.as_ref().map(|cap| {
                let [x, y, z] = NameRegistry::fingerprint(cap).centroid;
                (Point3::new(x, y, z) - plane.origin)
                    .dot(&plane.normal)
                    .abs()
            })
        };
        if let (Some(first), Some(last)) = (off_plane(&caps[0]), off_plane(&caps[1])) {
            if last < first {
                caps.swap(0, 1);
            }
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
    guide: Option<&(Wire, bool)>,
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
    profile_plane: Option<&ResolvedFrame>,
) -> Result<(Shape, NameRegistry), PipeShellError> {
    let solid = pipe.shape()?;
    let mut names = NameRegistry::default();
    name_caps(
        &mut names,
        step,
        region,
        [pipe.first_shape(), pipe.last_shape()],
        profile_plane,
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
