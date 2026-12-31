use drawing_module::tool::{DrawingTool, Refusal, ViewEdit, Writes};
use drawing_module::{
    Dimension, DimensionText, Drawing, DrawingModule, DrawingTransaction, GivenTolerance, Note,
    Seen, Tolerance,
};

const fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn drawing_types_are_send_and_sync() {
    assert_send_sync::<Drawing>();
    assert_send_sync::<DrawingTransaction>();
    assert_send_sync::<DrawingModule>();
    assert_send_sync::<Seen>();
    assert_send_sync::<Dimension>();
    assert_send_sync::<Tolerance>();
    assert_send_sync::<GivenTolerance>();
    assert_send_sync::<DimensionText>();
    assert_send_sync::<Note>();
    assert_send_sync::<DrawingTool<'_>>();
    assert_send_sync::<Writes>();
    assert_send_sync::<ViewEdit>();
    assert_send_sync::<Refusal>();
}
