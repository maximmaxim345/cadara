use super::naming::cap_name;
use super::sketch::ArcSpan;
use super::WalkState;
use crate::operation::extrude::RegionSelection;
use crate::operation::sketch::{ResolvedFrame, SketchRegion};
use crate::operation::sweep::Sweep;
use crate::step_error::{ProfileError, ProfileFeature};
use crate::topo::name::{
    CapSide, CurveFragmentKey, FragmentStart, NameTag, SubshapeKind, TopoName,
};
use crate::topo::registry::NameRegistry;
use nalgebra::Point3;
use occara::shape::{Edge, OperationError, Shape, Wire};
use std::f64::consts::TAU;
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_sweep(&mut self, step: Uuid, s: &Sweep) {
        // A sweep still missing its profiles or path builds nothing.
        let Some(path_entity) = s.path_entity else {
            return;
        };
        if matches!(&s.regions, RegionSelection::Regions(r) if r.is_empty()) {
            return;
        }
        let Some(path) = self.sketch_outputs.get(&s.path_sketch) else {
            self.fail(step, ProfileError::MissingPathSketch);
            return;
        };
        let Some(path_edge) = path.entity_edges.get(&path_entity).cloned() else {
            self.fail(step, ProfileError::MissingPath);
            return;
        };
        let path_arc = path
            .sketch
            .entity(path_entity)
            .and_then(|entity| ArcSpan::of(&entity, &path.sketch));
        let path_frame = path.frame.clone();
        let path_key = CurveFragmentKey {
            entity: path_entity,
            start: FragmentStart::Own,
        };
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
                        let path_edge = path_arc
                            .as_ref()
                            .and_then(|arc| {
                                onto_profile_plane(arc, &path_frame, profile_frame, region)
                            })
                            .unwrap_or_else(|| path_edge.clone());
                        let spine = Wire::new(&[&path_edge]).map_err(|_| ProfileError::PathWire)?;
                        let swept = sweep_region(region, step, &spine, &path_edge, path_key)
                            .map_err(|_| ProfileError::Kernel(ProfileFeature::Sweep))?;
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
/// faces from (profile fragment, path fragment) pairs.
fn sweep_region(
    region: &SketchRegion,
    step: Uuid,
    spine: &occara::shape::Wire,
    path_edge: &Edge,
    path_key: CurveFragmentKey,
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
    let spine_sub = Shape::from_edge(path_edge);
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
                        path: path_key,
                    },
                    parents: vec![],
                },
                face,
            );
        }
    }
    Ok((solid, names))
}
