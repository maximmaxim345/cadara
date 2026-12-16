use scene::depth::DepthImage;
use scene::{Geometry, Scene};

#[test]
fn test_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<Scene>();
    assert_send_sync::<Geometry>();
    assert_send_sync::<DepthImage>();
}
