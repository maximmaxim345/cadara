use super::naming::cap_name;
use super::sketch::ArcSpan;
use super::WalkState;
use crate::operation::extrude::RegionSelection;
use crate::operation::sketch::{ResolvedFrame, SketchRegion};
use crate::operation::sweep::{CurveChain, Sweep, SweepOrientation};
use crate::step_error::{ProfileError, ProfileFeature};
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
    pub(super) fn apply_sweep(&mut self, step: Uuid, s: &Sweep) {
        // A sweep still missing its profiles, path or guide rail builds nothing.
        if s.path.is_empty()
            || matches!(&s.regions, RegionSelection::Regions(r) if r.is_empty())
            || s.guide.as_ref().is_some_and(|g| g.rail.curves.is_empty())
        {
            return;
        }
        let Some(path) = self.sketch_outputs.get(&s.path_sketch) else {
            self.fail(step, ProfileError::MissingPathSketch);
            return;
        };
        let Some(path_edges) = s
            .path
            .iter()
            .map(|entity| path.entity_edges.get(entity).cloned())
            .collect::<Option<Vec<Edge>>>()
        else {
            self.fail(step, ProfileError::MissingPath);
            return;
        };
        let path_arc = match s.path[..] {
            [entity] => path
                .sketch
                .entity(entity)
                .and_then(|entity| ArcSpan::of(&entity, &path.sketch)),
            _ => None,
        };
        let guide = match self.sweep_guide(s) {
            Ok(guide) => guide,
            Err(error) => {
                self.fail(step, error);
                return;
            }
        };
        let path_frame = path.frame.clone();
        let path_keys: Vec<CurveFragmentKey> = s
            .path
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
            (s.mode, false),
            |_, profile_frame, selected| {
                selected
                    .iter()
                    .map(|region| {
                        let turned = path_arc.as_ref().and_then(|arc| {
                            onto_profile_plane(arc, &path_frame, profile_frame, region)
                        });
                        let edges = turned.map_or_else(|| path_edges.clone(), |edge| vec![edge]);
                        let spine = Wire::new(
                            &edges
                                .iter()
                                .map(|edge| edge as &dyn AddableToWire)
                                .collect::<Vec<_>>(),
                        )
                        .map_err(|_| ProfileError::PathWire)?;
                        let swept = if s.has_options() {
                            let pipe = sweep_pipe(region, &spine, s, guide.as_ref());
                            pipe_shell_region(region, step, &pipe, &path_keys).map_err(
                                |e| match e {
                                    PipeShellError::TaperVanishes => ProfileError::TaperVanishes,
                                    PipeShellError::ClosedSpine => ProfileError::ClosedPath,
                                    PipeShellError::Failed if guide.is_some() => {
                                        ProfileError::GuideFailed
                                    }
                                    PipeShellError::Failed => {
                                        ProfileError::Kernel(ProfileFeature::Sweep)
                                    }
                                },
                            )?
                        } else {
                            sweep_region(region, step, &spine, &edges, &path_keys)
                                .map_err(|_| ProfileError::Kernel(ProfileFeature::Sweep))?
                        };
                        if swept.0.solids().iter().any(|solid| solid.mass() <= 1e-9) {
                            return Err(ProfileError::SweepFlat);
                        }
                        if swept.0.self_intersects() {
                            return Err(ProfileError::SweepSelfIntersects);
                        }
                        Ok(swept)
                    })
                    .collect()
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

    /// The wire through the chain's curves, end to end.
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
        Wire::new(
            &edges
                .iter()
                .map(|edge| edge as &dyn AddableToWire)
                .collect::<Vec<_>>(),
        )
        .map_err(|_| ChainError::Wire)
    }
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
    Some(Edge::arc_of_circle(
        &lift(start),
        &lift(arc.sweep.mul_add(0.5, start)),
        &lift(start + arc.sweep),
    ))
}

/// Sweeps one region along the spine, naming caps like extrudes and side
/// faces from (profile fragment, path fragment) pairs. `edges` are the path
/// edges the spine was built from, each keyed by `keys`.
fn sweep_region(
    region: &SketchRegion,
    step: Uuid,
    spine: &Wire,
    edges: &[Edge],
    keys: &[CurveFragmentKey],
) -> Result<(Shape, NameRegistry), OperationError> {
    let op = region.face.pipe_op(spine);
    let solid = op.shape()?;
    let mut names = NameRegistry::default();
    if let Some(cap) = op.first_shape() {
        names.insert(cap_name(step, region, CapSide::Start), cap);
    }
    if let Some(cap) = op.last_shape() {
        names.insert(cap_name(step, region, CapSide::End), cap);
    }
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
        for (boundary, edge) in &region.boundary_edges {
            for face in op.generated_pipe(&spine_sub, &Shape::from_edge(edge)) {
                if face.as_face().is_none() {
                    continue;
                }
                names.insert(
                    TopoName {
                        step,
                        kind: SubshapeKind::Face,
                        tag: NameTag::SweepSide {
                            profile: *boundary,
                            path,
                        },
                        parents: vec![],
                    },
                    face,
                );
            }
        }
    }
    Ok((solid, names))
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

/// Names a pipe shell sweep of one region like [`sweep_region`] does. A
/// profile edge sweeps one face per path curve, in path order.
fn pipe_shell_region(
    region: &SketchRegion,
    step: Uuid,
    pipe: &PipeShell,
    keys: &[CurveFragmentKey],
) -> Result<(Shape, NameRegistry), PipeShellError> {
    let solid = pipe.shape()?;
    let mut names = NameRegistry::default();
    if let Some(cap) = pipe.first_shape() {
        names.insert(cap_name(step, region, CapSide::Start), cap);
    }
    if let Some(cap) = pipe.last_shape() {
        names.insert(cap_name(step, region, CapSide::End), cap);
    }
    for (boundary, edge) in &region.boundary_edges {
        let faces: Vec<Shape> = pipe
            .generated(&Shape::from_edge(edge))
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
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::SweepSide {
                        profile: *boundary,
                        path,
                    },
                    parents: vec![],
                },
                face,
            );
        }
    }
    Ok((solid, names))
}
