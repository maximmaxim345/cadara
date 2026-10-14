use model_cache::{ModelCache, Shown};

#[test]
fn test_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<ModelCache>();
    assert_send_sync::<Shown>();
}
