use design_commands::{assembly_edit::Sample, Exposure, Operation, PlanError, Selection};

#[test]
fn commands_and_results_can_cross_worker_boundaries() {
    const fn shared<T: Send + Sync>() {}
    shared::<Operation>();
    shared::<Selection>();
    shared::<Sample>();
    shared::<Exposure>();
    shared::<PlanError>();
}
