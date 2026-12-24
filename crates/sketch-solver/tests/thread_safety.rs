use sketch_solver::{Plan, SolveResult, System};

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn solver_types_are_send_sync() {
    assert_send_sync::<System>();
    assert_send_sync::<SolveResult>();
    assert_send_sync::<Plan>();
}
