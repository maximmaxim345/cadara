//! Connections and tool calls cross thread boundaries in the desktop app and helper.

#![cfg(not(target_arch = "wasm32"))]

use desktop_mcp::{policy, transport};

const fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn connections_and_calls_are_send_and_sync() {
    assert_send_sync::<transport::Listener>();
    assert_send_sync::<transport::Channel>();
    assert_send_sync::<transport::Request>();
    assert_send_sync::<transport::Client>();
    assert_send_sync::<policy::Call>();
    assert_send_sync::<policy::Role>();
    assert_send_sync::<policy::Tool>();
    assert_send_sync::<policy::Operation>();
    assert_send_sync::<policy::Selection>();
}
