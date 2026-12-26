use annotations::{Annotations, AnnotationsChange, PartPins, PinState};

#[test]
fn test_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<Annotations>();
    assert_send_sync::<AnnotationsChange>();
    assert_send_sync::<PartPins<'static>>();
    assert_send_sync::<PinState>();
}
