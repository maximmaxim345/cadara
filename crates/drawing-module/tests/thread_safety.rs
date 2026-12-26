use drawing_module::{Dimension, Drawing, DrawingModule, DrawingTransaction, Note, Seen};

const fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn drawing_types_are_send_and_sync() {
    assert_send_sync::<Drawing>();
    assert_send_sync::<DrawingTransaction>();
    assert_send_sync::<DrawingModule>();
    assert_send_sync::<Seen>();
    assert_send_sync::<Dimension>();
    assert_send_sync::<Note>();
}
