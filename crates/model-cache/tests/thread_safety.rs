use model_cache::{AskedLines, Kinds, LinesTask, ModelCache, Shown};

#[test]
fn test_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<ModelCache>();
    assert_send_sync::<Shown>();
    assert_send_sync::<Kinds>();
    assert_send_sync::<AskedLines>();
    assert_send_sync::<LinesTask>();
}
