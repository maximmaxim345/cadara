//! Which saved extrudes a distance-only edit can change without rewriting
//! a formula, the direction, the profile or the mode.

use desktop_mcp::policy::valid_distance_mm;
use modeling_module::{
    number::{Input, Number},
    operation::{extrude::ExtrudeExtent, ModelingOperation},
    persistent_data::Step,
};

/// Read the stored step. Even plain expressions left on a step can
/// override its stored numbers when a model is built.
pub fn literal_depth(step: &Step) -> Option<f64> {
    let ModelingOperation::Extrude(extrude) = &step.operation else {
        return None;
    };
    let ExtrudeExtent::Blind { depth } = extrude.extent else {
        return None;
    };
    if step.suppressed
        || step.id.is_nil()
        || extrude.sketch_id.is_nil()
        || !extrude.faces.is_empty()
        || extrude.taper != 0.0
        || !depth.is_finite()
        || depth == 0.0
        || step
            .expressions
            .iter()
            .any(|(input, _)| matches!(input, Input::Number(Number::Depth | Number::Taper)))
    {
        return None;
    }
    Some(depth)
}

pub fn new_depth(step: &Step, distance_mm: f64) -> Option<f64> {
    let old = literal_depth(step)?;
    let depth = distance_mm.copysign(old);
    (valid_distance_mm(distance_mm) && depth.to_bits() != old.to_bits()).then_some(depth)
}
