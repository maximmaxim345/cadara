use super::naming::{name_prism_caps, name_prism_sides_and_spines};
use super::WalkState;
use crate::operation::extrude::RegionSelection;
use crate::operation::revolve::Revolve;
use crate::operation::sketch::SketchRegion;
use crate::step_error::{AxisError, ProfileError, ProfileFeature};
use crate::topo::name::CapSide;
use crate::topo::registry::NameRegistry;
use occara::geom::{self, Direction};
use occara::shape::{OperationError, Shape};
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_revolve(&mut self, step: Uuid, r: &Revolve) {
        let Some(sketch) = self.sketch_outputs.get(&r.sketch_id) else {
            self.fail(step, ProfileError::MissingSketch(ProfileFeature::Revolve));
            return;
        };
        let (frame, all_regions, sketch_2d) = (
            sketch.frame.clone(),
            sketch.regions.clone(),
            sketch.sketch.clone(),
        );
        if r.angle.abs() <= 1e-9 {
            self.fail(step, ProfileError::ZeroAngle);
            return;
        }
        let axis = if let Some(axis) = &r.axis {
            match self.resolve_axis(axis) {
                Ok(axis) => axis,
                Err(e) => {
                    self.fail(step, ProfileError::Axis(e));
                    return;
                }
            }
        } else {
            // A revolve without an axis yet builds nothing.
            if r.axis_entity.is_nil() {
                return;
            }
            let Some((a, b)) = sketch.lines.get(&r.axis_entity).copied() else {
                self.fail(step, ProfileError::Axis(AxisError::MissingLine));
                return;
            };
            let origin = frame.lift(a);
            let tip = frame.lift(b);
            let axis_vec = [
                tip.x() - origin.x(),
                tip.y() - origin.y(),
                tip.z() - origin.z(),
            ];
            let length = axis_vec[0]
                .mul_add(
                    axis_vec[0],
                    axis_vec[1].mul_add(axis_vec[1], axis_vec[2] * axis_vec[2]),
                )
                .sqrt();
            if length <= 1e-12 {
                self.fail(step, ProfileError::Axis(AxisError::DegenerateLine));
                return;
            }
            geom::Axis::new(
                &origin,
                &Direction::new(axis_vec[0], axis_vec[1], axis_vec[2]),
            )
        };
        let selected = self.select_regions(
            step,
            ProfileFeature::Revolve,
            &r.regions,
            r.sketch_id,
            &sketch_2d,
            &frame,
            all_regions,
        );
        if selected.is_empty() {
            if matches!(r.regions, RegionSelection::All) {
                self.fail(step, ProfileError::NoRegions(ProfileFeature::Revolve));
            }
            return;
        }
        self.preview_angle(step, &axis, &selected[0].face.centroid());
        let mut parts: Vec<(Shape, NameRegistry)> = Vec::new();
        for region in &selected {
            let Ok(part) = revolve_region(region, step, &axis, r.angle) else {
                self.fail(step, ProfileError::Kernel(ProfileFeature::Revolve));
                return;
            };
            parts.push(part);
        }
        self.merge_feature_tool(step, parts, r.mode, ProfileFeature::Revolve);
    }
}

/// A full revolution has no caps, so cap naming only happens on partial sweeps.
fn revolve_region(
    region: &SketchRegion,
    step: Uuid,
    axis: &geom::Axis,
    angle: f64,
) -> Result<(Shape, NameRegistry), OperationError> {
    let op = region.face.revolve_op(axis, angle);
    let solid = op.shape()?;
    let mut names = NameRegistry::default();
    if angle.abs() < std::f64::consts::TAU - 1e-9 {
        name_prism_caps(&mut names, &op, step, region, CapSide::Start, CapSide::End);
    }
    name_prism_sides_and_spines(&mut names, &op, step, region);
    Ok((solid, names))
}
