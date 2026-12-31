//! The step dialogs driven through their tools, without a UI: what each asks for, how a reference
//! enters its step and what a new one starts with. The longer ones have a file of their own beside
//! this one, as `extrude_tool.rs`.

#[path = "../common/mod.rs"]
mod common;

mod bodies;
mod chamfer;
mod datum;
mod every_input;
mod faces;
mod hole;
mod sheets;
mod shell;
mod sketched;
mod waiting;

use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::tool::last_sizes::{LastSizes, StartSizes};
use modeling_module::tool::sizes::Rounding;
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;

/// The face of `part` with its middle at `at`.
fn face_at(part: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = part.build();
    let mut faces = built.shape.faces().map(|face| Shape::from_face(&face));
    let is_there = |face: &Shape| {
        let middle = NameRegistry::fingerprint(face).centroid;
        (0..3).all(|i| (middle[i] - at[i]).abs() < 1e-6)
    };
    let face = faces.find(is_there).expect("the part has a face there");
    let reference = built.names.reference(&face, &built.shape);
    reference.expect("the face has a name")
}

/// What a new step in millimeters starts its sizes from, after `accepted` and in a view of
/// something `side` wide.
fn started<T>(
    accepted: Option<ModelingOperation>,
    side: Option<f64>,
    start: impl FnOnce(&StartSizes) -> T,
) -> T {
    let rounding = Rounding::Millimeters;
    let mut last = LastSizes::default();
    if let Some(accepted) = accepted {
        last.remember(&accepted, rounding);
    }
    start(&StartSizes {
        last: last.of(rounding),
        side,
        rounding,
    })
}
