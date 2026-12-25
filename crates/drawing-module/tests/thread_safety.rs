use drawing_module::{Drawing, DrawingModule, DrawingTransaction, Seen};

const fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn drawing_types_are_send_and_sync() {
    assert_send_sync::<Drawing>();
    assert_send_sync::<DrawingTransaction>();
    assert_send_sync::<DrawingModule>();
    assert_send_sync::<Seen>();
}
