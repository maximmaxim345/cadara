use super::naming::{name_prism_caps, name_prism_sides_and_spines};
use super::WalkState;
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
        self.apply_region_feature(
            step,
            ProfileFeature::Revolve,
            r.sketch_id,
            &r.regions,
            r.mode,
            |state, _, selected| {
                state.preview_angle(step, &axis, &selected[0].face.centroid());
                selected
                    .iter()
                    .map(|region| revolve_region(region, step, &axis, r.angle))
                    .collect::<Result<_, _>>()
                    .map_err(|_| ProfileError::Kernel(ProfileFeature::Revolve))
            },
        );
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
