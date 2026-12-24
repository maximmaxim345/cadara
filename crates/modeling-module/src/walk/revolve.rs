use super::naming::{boundary_name, face_has_edge, name_prism_caps, name_prism_sides_and_spines};
use super::{kernel_point, point3, WalkState};
use crate::operation::revolve::Revolve;
use crate::operation::sketch::SketchRegion;
use crate::step_error::{ProfileError, ProfileFeature};
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom::{self, Transformation};
use occara::shape::{OperationError, Shape, ShapeHistory, ShapeOperation, Vertex};
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_revolve(&mut self, step: Uuid, r: &Revolve) {
        let (back, forward) = r.turns();
        if (back + forward).abs() <= 1e-9 {
            self.fail(step, ProfileError::ZeroAngle);
            return;
        }
        // A revolve without an axis yet builds nothing.
        let Some(axis) = &r.axis else {
            return;
        };
        let axis = match self.resolve_axis(axis) {
            Ok(resolved) => resolved,
            Err(e) => {
                self.fail_axis(step, axis, e, |e| ProfileError::Axis(e).into());
                return;
            }
        };
        self.apply_region_feature(
            step,
            ProfileFeature::Revolve,
            r.sketch_id,
            &r.regions,
            (r.mode, None),
            |state, frame, selected| {
                let (x, y, z) = axis.direction().get_components();
                if Vector3::new(x, y, z).dot(&frame.normal).abs() > 1e-6 {
                    return Err(ProfileError::AxisAcrossPlane);
                }
                let ranges: Vec<_> = selected
                    .iter()
                    .map(|region| side_range(region, &axis, &frame.normal))
                    .collect();
                if ranges
                    .iter()
                    .any(|&(min, max)| min < -SIDE_TOLERANCE && max > SIDE_TOLERANCE)
                {
                    return Err(ProfileError::CrossesAxis);
                }
                if let Some(center) = selected[0].face.centroid() {
                    state.preview_angle(step, &axis, &center, r);
                }
                selected
                    .iter()
                    .zip(&ranges)
                    .map(|(region, &(min, max))| {
                        revolve_region(region, step, &axis, back, forward).or_else(|error| {
                            // The kernel allows less overshoot across the axis than `SIDE_TOLERANCE`, so the axis moves onto the farthest point.
                            let overshoot = if max > SIDE_TOLERANCE {
                                min.min(0.0)
                            } else {
                                max.max(0.0)
                            };
                            if overshoot == 0.0 {
                                return Err(error);
                            }
                            let moved = shifted(&axis, &frame.normal, overshoot);
                            revolve_region(region, step, &moved, back, forward)
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .and_then(|parts| state.owned_parts(step, parts))
                    .map_err(|_| ProfileError::Kernel(ProfileFeature::Revolve))
            },
        );
    }
}

/// The smallest and largest signed distance from `axis` of the boundary of `region`, across the sketch plane with `normal`.
fn side_range(region: &SketchRegion, axis: &geom::Axis, normal: &Vector3<f64>) -> (f64, f64) {
    let (x, y, z) = axis.direction().get_components();
    let across = normal.cross(&Vector3::new(x, y, z)).normalize();
    range_along(region, &point3(&axis.location()), &across)
}

/// The smallest and largest distance of the boundary of `region` from `origin` along the unit `direction`, exact for lines and arcs.
pub(super) fn range_along(
    region: &SketchRegion,
    origin: &Point3<f64>,
    direction: &Vector3<f64>,
) -> (f64, f64) {
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    for boundary in &region.boundary_edges {
        let edge = &boundary.edge;
        let mut points = Vec::new();
        if let Some((start, end)) = edge.endpoints() {
            points.extend([point3(&start.point()), point3(&end.point())]);
        }
        if let (Some(circle), Some(radius)) = (edge.circle_axis(), edge.circle_radius()) {
            let center = point3(&circle.location());
            let shape = Shape::from_edge(edge);
            for sign in [-1.0, 1.0] {
                let extreme = center + direction * (sign * radius);
                let vertex = Shape::from_vertex(&Vertex::from_point(&kernel_point(&extreme)));
                if shape
                    .distance(&vertex)
                    .is_some_and(|d| d.value <= SIDE_TOLERANCE)
                {
                    points.push(extreme);
                }
            }
        }
        for point in points {
            let side = (point - origin).dot(direction);
            min = min.min(side);
            max = max.max(side);
        }
    }
    (min, max)
}

pub(super) const SIDE_TOLERANCE: f64 = 1e-6;

/// `axis` moved by `distance` across the sketch plane with `normal`.
fn shifted(axis: &geom::Axis, normal: &Vector3<f64>, distance: f64) -> geom::Axis {
    let direction = axis.direction();
    let (x, y, z) = direction.get_components();
    let across = normal.cross(&Vector3::new(x, y, z)).normalize();
    kernel_point(&(point3(&axis.location()) + across * distance)).axis_with(&direction)
}

/// Turns `region` from `back` radians behind its plane to `forward` ahead of it.
/// A full revolution has no caps, so cap naming only happens on partial sweeps.
fn revolve_region(
    region: &SketchRegion,
    step: Uuid,
    axis: &geom::Axis,
    back: f64,
    forward: f64,
) -> Result<(Shape, NameRegistry), OperationError> {
    let angle = back + forward;
    let full_turn = angle.abs() >= std::f64::consts::TAU - 1e-9;
    // A full turn sweeps the same ring from any start, so it starts at the sketch plane.
    let turned;
    let region = if full_turn || back.abs() <= 1e-12 {
        region
    } else {
        turned = region.transformed(&Transformation::rotation(axis, -back))?;
        &turned
    };
    let op = region.face.revolve_op(axis, angle);
    let solid = op.shape()?;
    let mut names = NameRegistry::default();
    if !full_turn {
        name_prism_caps(&mut names, &op, step, region);
    }
    name_prism_sides_and_spines(&mut names, &op, step, region);
    if full_turn {
        name_full_turn_rings(&mut names, &op, step, region, &solid);
    }
    Ok((solid, names))
}

/// Names the flat rings a full turn sweeps from profile edges square to the axis,
/// which have no kernel history, by the circles their ends sweep.
fn name_full_turn_rings(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    region: &SketchRegion,
    solid: &Shape,
) {
    for boundary in &region.boundary_edges {
        let edge = &boundary.edge;
        if !op.generated(&Shape::from_edge(edge)).is_empty() {
            continue;
        }
        let Some(ends) = edge.endpoints() else {
            continue;
        };
        let ends: [Vertex; 2] = ends.into();
        let circles: Vec<Shape> = ends
            .iter()
            .flat_map(|end| op.generated(&Shape::from_vertex(end)))
            .filter(|swept| {
                swept
                    .as_edge()
                    .and_then(|e| e.length())
                    .is_some_and(|l| l > 1e-9)
            })
            .collect();
        if circles.is_empty() {
            continue;
        }
        for face in solid.faces() {
            let bounded = circles.iter().all(|circle| face_has_edge(&face, circle));
            let face = Shape::from_face(&face);
            if bounded && names.name_of(&face).is_none() {
                let name = boundary_name(boundary, |boundary| TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::ExtrudeSide { boundary },
                    parents: vec![],
                });
                names.insert(name, face);
            }
        }
    }
}
