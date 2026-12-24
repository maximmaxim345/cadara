use view_lines::{Solid, ViewLine, Work};

#[test]
fn test_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<Solid>();
    assert_send_sync::<Work<'static>>();
    assert_send_sync::<ViewLine>();
}
