#[test]
fn plans_and_geometry_keys_can_cross_worker_boundaries() {
    const fn shared<T: Send + Sync>() {}
    shared::<design_tools::assembly_edit::Plan>();
    shared::<design_tools::inspection::GeometryKey>();
    shared::<design_tools::effects::Effects>();
    shared::<design_tools::effects::State>();
}
