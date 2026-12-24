use modeling_module::operation::sketch_solve::DragSolver;
use modeling_module::persistent_data::{BuiltModel, PersistentData, WalkCache};
use modeling_module::session_data::SessionData;

#[test]
fn test_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<PersistentData>();
    assert_send_sync::<SessionData>();
    assert_send_sync::<BuiltModel>();
    assert_send_sync::<WalkCache>();
    assert_send_sync::<DragSolver>();
}
