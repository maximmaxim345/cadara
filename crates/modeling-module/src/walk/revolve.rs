use super::naming::{name_prism_caps, name_prism_sides_and_spines};
use super::WalkState;
use crate::operation::extrude::RegionSelection;
use crate::operation::revolve::Revolve;
use crate::operation::sketch::SketchRegion;
use crate::step_error::{ProfileError, ProfileFeature};
use crate::topo::name::CapSide;
use crate::topo::registry::NameRegistry;
use occara::geom;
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
        // A revolve without an axis yet builds nothing.
        let Some(axis) = &r.axis else {
            return;
        };
        let axis = match self.resolve_axis(axis) {
            Ok(axis) => axis,
            Err(e) => {
                self.fail(step, ProfileError::Axis(e));
                return;
            }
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
