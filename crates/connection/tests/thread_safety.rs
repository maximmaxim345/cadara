//! The app may move a session to another thread.
#![cfg(not(target_arch = "wasm32"))]

use connection::{Connection, Hosting, Network, Socket, Visiting};

#[test]
fn sessions_can_move_between_threads() {
    const fn both<T: Send + Sync>() {}
    const fn send<T: Send>() {}
    both::<Network>();
    both::<Connection>();
    both::<Socket>();
    both::<Visiting>();
    send::<Hosting>();
}
