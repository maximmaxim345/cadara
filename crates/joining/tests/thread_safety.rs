//! Both sides may move to the thread of their connection.

use joining::{Guest, GuestStep, Host, HostStep};
use wasm_bindgen_test::wasm_bindgen_test;

#[test]
#[wasm_bindgen_test]
fn both_sides_are_send_and_sync() {
    const fn check<T: Send + Sync>() {}
    check::<Host>();
    check::<HostStep>();
    check::<Guest>();
    check::<GuestStep>();
}
