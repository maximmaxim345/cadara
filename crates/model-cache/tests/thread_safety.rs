use model_cache::{AskedLines, Copies, Kinds, LinesTask, ModelCache, Shown};

#[test]
fn test_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<ModelCache>();
    assert_send_sync::<model_cache::PartQuantity>();
    assert_send_sync::<model_cache::PartsListError>();
    assert_send_sync::<Shown>();
    assert_send_sync::<Kinds>();
    assert_send_sync::<AskedLines>();
    assert_send_sync::<LinesTask>();
    assert_send_sync::<Copies>();
    assert_send_sync::<model_cache::Shelf>();
    assert_send_sync::<model_cache::Trials>();
    assert_send_sync::<model_cache::Work>();
}
