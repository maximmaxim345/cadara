#![cfg(not(target_arch = "wasm32"))]

#[path = "../examples/reducer.rs"]
mod reducer;

#[test]
fn a_refused_edit_preserves_the_resizable_reducer() -> Result<(), design_tools::PlanError> {
    reducer::main()
}
