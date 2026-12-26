//! What the crate hands out can move to another thread.

use sync::{Event, Keys, LinkError, LinkId, Peer, Progress, Stuck, Versions};

#[test]
fn the_types_are_send_and_sync() {
    const fn check<T: Send + Sync>() {}
    check::<Peer>();
    check::<Keys>();
    check::<Versions>();
    check::<LinkId>();
    check::<LinkError>();
    check::<Event>();
    check::<Progress>();
    check::<Stuck>();
}
